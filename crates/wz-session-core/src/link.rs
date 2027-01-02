// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Link-layer types shared between LinkDriver impls and dispatch code.
//!
//! Carries the small wire-shape value types (TxFrame / RxFrame / LinkEvent
//! / LostCause) so MCU runtime profiles can express the same LinkDriver
//! contract without dragging in std / tokio. The LinkDriver trait itself
//! and its concrete TcpDriver / UdpDriver impls stay in wz-runtime-tokio
//! because those are tokio-specific (TcpStream / UdpSocket).
//!
//! Layer: §5.C link-tier value-type surface.

#[cfg(feature = "alloc")]
use alloc::string::String;
#[cfg(feature = "alloc")]
use alloc::vec::Vec;
use core::net::SocketAddr;
use wz_runtime_core::Runtime;

use crate::endpoint::{AddressText, ConfigText, EndpointText};
#[cfg(feature = "session-slot")]
use crate::text_out::FixedText;
use crate::text_out::TextOut;

use crate::reliability::Reliability;

// The `ActionsHandle` GAT below references `SessionLinkActions`, which lives
// behind the same gate as the action bundle itself (lib.rs: a heap or a slot
// profile, and `session-unicast`); these imports + the GAT are therefore gated
// identically so the `SessionRuntime` trait still compiles on a
// minus-session-unicast subset.
#[cfg(all(feature = "storage-profile", feature = "session-unicast"))]
use crate::session_actions::SessionLinkActions;
#[cfg(all(feature = "storage-profile", feature = "session-unicast"))]
use core::ops::Deref;
#[cfg(all(feature = "storage-profile", feature = "session-unicast"))]
use wz_runtime_core::TimeSource;

mod interface_names;
// A link's outbound records in lanes of blocks of the heap, as upstream's transmission pipeline
// holds its batches: what a link's region lends from where its buffers are its pipeline's.
#[cfg(all(feature = "link-pipeline", not(feature = "session-slot")))]
mod lanes;
pub mod records;
pub use interface_names::{InterfaceBounds, InterfaceNames};

/// R311y453 — which LINK PROTOCOL a transport speaks, as a RULE sees it: the wz
/// mirror of zenoh's `InterceptorLink` (`zenoh-config/src/lib.rs:317-327`), and
/// the vocabulary of the §5.16 `link_protocols` subject axis.
///
/// Deliberately NOT `crate::locator::Proto`, which was the first thing tried
/// and does not fit: `Proto` is the IP-locator scheme set, because serial,
/// unixsock, unixpipe and vsock locators are not `SocketAddr`-based and carry
/// their own parsed types.
///
/// R2794 (open-debt item 814) — EXACTLY UPSTREAM'S NINE, and no longer a
/// superset; a build that carries wz's own DTLS link (`link-dtls`) adds `dtls` beside them,
/// a protocol upstream has no link of. This enum used to carry a tenth value, `QuicDatagram`, on the stated
/// ground that "zenoh has no such transport". It has one
/// (`io/zenoh-links/zenoh-link-quic_datagram`, locator prefix `"quic"`), and it
/// files it under `Quic` on this axis, because upstream reads the axis off the
/// link's auth id and the datagram link carries the same `LinkAuthId::Quic` the
/// stream link does. So one rule narrowed to `quic` governs both there, while
/// here the same rule silently missed the datagram link -- for a deny rule, a
/// bypass -- and wz accepted a `quic-datagram` rule zenohd refuses as unknown.
///
/// The extra value existed because ONE enum was answering two questions: which
/// protocol a rule matches, and what KIND of link this is (streamed, reliable,
/// how it advertises itself). Those have different answers for the same link,
/// so they are now two types. The kind is [`LinkKind`]; a link STORES its kind
/// and derives this protocol from it, so the two cannot disagree.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InterceptorLink {
    /// `tcp/...` — the TCP stream link.
    Tcp,
    /// `udp/...` — the UDP datagram link.
    Udp,
    /// `tls/...` — TLS over TCP.
    Tls,
    /// `quic/...` — QUIC, over a stream OR over datagrams: upstream files both of
    /// its QUIC links under this one protocol, and so does wz.
    Quic,
    /// `serial/...` — the COBS-framed tty link.
    Serial,
    /// `unixpipe/...` — the named-FIFO link.
    Unixpipe,
    /// `unixsock-stream/...` — the Unix-domain stream socket link. Named as zenoh
    /// names it (`UnixsockStream`), not as wz's shorter locator scheme spells it.
    UnixsockStream,
    /// `vsock/...` — the AF_VSOCK host/guest link.
    Vsock,
    /// `ws/...` — WebSocket over TCP, one batch per BINARY message.
    Ws,
    /// `dtls/...` — datagrams sealed by DTLS, a protocol of wz's beside upstream's nine, which a
    /// rule names `dtls` where the build carries the link (`link-dtls`): a rule written for
    /// `udp` does not govern a sealed link, as one written for `tcp` does not govern `tls`.
    #[cfg(feature = "link-dtls")]
    Dtls,
}

impl InterceptorLink {
    /// The config spelling of this link protocol — zenoh serialises
    /// `InterceptorLink` with `#[serde(rename_all = "kebab-case")]`
    /// (`zenoh-config/src/lib.rs:314-327`), so `UnixsockStream` is
    /// `unixsock-stream`, not the shorter scheme wz's own locator grammar uses.
    /// A deploy config is written against UPSTREAM's vocabulary.
    pub fn as_str(&self) -> &'static str {
        match self {
            InterceptorLink::Tcp => "tcp",
            InterceptorLink::Udp => "udp",
            InterceptorLink::Tls => "tls",
            InterceptorLink::Quic => "quic",
            InterceptorLink::Serial => "serial",
            InterceptorLink::Unixpipe => "unixpipe",
            InterceptorLink::UnixsockStream => "unixsock-stream",
            InterceptorLink::Vsock => "vsock",
            InterceptorLink::Ws => "ws",
            #[cfg(feature = "link-dtls")]
            InterceptorLink::Dtls => "dtls",
        }
    }

    /// R2650 — every variant, so the INVERSE of [`Self::as_str`] can be derived
    /// rather than written a second time.
    ///
    /// A config reader has to turn upstream's spelling back into a variant, and
    /// a hand-written reverse `match` would be a second copy of this vocabulary,
    /// free to disagree with the one above. [`Self::from_upstream_str`] searches
    /// THIS list through `as_str`, so there is one table and the inverse cannot
    /// drift from it.
    ///
    /// Its completeness is held by `every_link_variant_is_listed_in_all`, which
    /// carries an exhaustive `match`: adding a variant stops that test
    /// compiling, which is the only way a list like this stays honest.
    pub const ALL: &'static [InterceptorLink] = &[
        InterceptorLink::Tcp,
        InterceptorLink::Udp,
        InterceptorLink::Tls,
        InterceptorLink::Quic,
        InterceptorLink::Serial,
        InterceptorLink::Unixpipe,
        InterceptorLink::UnixsockStream,
        InterceptorLink::Vsock,
        InterceptorLink::Ws,
        #[cfg(feature = "link-dtls")]
        InterceptorLink::Dtls,
    ];

    /// The variant upstream spells `text`, or `None`.
    ///
    /// Upstream deserializes this axis into an enum, so an unknown protocol is a
    /// parse error there; a reader that shrugged one off would accept a document
    /// a real zenohd refuses.
    pub fn from_upstream_str(text: &str) -> Option<InterceptorLink> {
        InterceptorLink::ALL
            .iter()
            .copied()
            .find(|link| link.as_str() == text)
    }

    /// Parse a config spelling back, or `None` for an unknown name. Every config
    /// surface (the demo knobs today, a `deploy.yaml` loader later) parses
    /// through this one function rather than growing its own table.
    ///
    /// R2794 — this used to carry its OWN hand-written list of the values,
    /// beside the `ALL` that [`Self::from_upstream_str`] searches: a second copy
    /// of one vocabulary, free to disagree with the first. It now IS that search.
    /// The config spelling and upstream's are the same words on this axis (see
    /// [`Self::as_str`]), so there was never a second vocabulary to keep.
    pub fn from_config_str(s: &str) -> Option<Self> {
        Self::from_upstream_str(s)
    }
}

/// R2794 (open-debt item 814) — the KIND of link a transport is: what the
/// link itself answers, as opposed to which protocol a rule sees it as
/// ([`InterceptorLink`]).
///
/// The two differ for real links, which is why they are two types. Upstream's
/// QUIC datagram link is protocol `quic` to every rule, yet it is not streamed
/// and not reliable, and it advertises itself as `quic/…?rel=0`; its reliable
/// UDP link is protocol `udp` to every rule, yet it IS streamed and reliable.
/// One enum answering both questions had to either give a rule a protocol
/// upstream does not have, or give a link the wrong answers for itself -- and
/// wz had done the first.
///
/// A link STORES its kind (see `LinkSubject`) and DERIVES its protocol
/// through [`Self::interceptor_protocol`], so there is one fact and the two
/// answers cannot drift apart.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkKind {
    /// `tcp/...` — the TCP stream link.
    Tcp,
    /// `udp/...` — the UDP datagram link.
    Udp,
    /// `udp/...?rel=1` — upstream's RELIABLE UDP link (R2810): QUIC under a
    /// plaintext session, one bidirectional stream. A distinct KIND, and the
    /// SAME protocol as [`Self::Udp`] to a rule, because upstream gives every
    /// variant of its udp link one auth id
    /// (`io/zenoh-links/zenoh-link-udp/src/unicast.rs` @ `&LinkAuthId::Udp`).
    UdpReliable,
    /// `tls/...` — TLS over TCP.
    Tls,
    /// `quic/...` — QUIC, batch over one bidirectional stream.
    Quic,
    /// `quic/...?rel=0` — QUIC unreliable datagrams (RFC9221). A distinct KIND,
    /// and the SAME protocol as [`Self::Quic`] to a rule.
    QuicDatagram,
    /// `serial/...` — the COBS-framed tty link.
    Serial,
    /// `unixpipe/...` — the named-FIFO link.
    Unixpipe,
    /// `unixsock-stream/...` — the Unix-domain stream socket link.
    UnixsockStream,
    /// `vsock/...` — the AF_VSOCK host/guest link.
    Vsock,
    /// `ws/...` — WebSocket over TCP, one batch per BINARY message.
    Ws,
    /// `dtls/...` — datagrams sealed by DTLS 1.2 (RFC 6347), one record per datagram, over the
    /// datagram link's own framing (`link-dtls`).
    #[cfg(feature = "link-dtls")]
    Dtls,
}

/// One row of [`LinkKind::facts`]: what a kind of link is to its locators, to a rule and to a
/// reader of the link.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct KindFacts {
    /// The scheme a locator of the kind opens with, before its `/`.
    scheme: &'static str,
    /// The metadata a locator of the kind carries after its address's `?`, empty for none.
    metadata: &'static str,
    /// The protocol a rule sees the link as.
    protocol: InterceptorLink,
    /// Whether the link carries a byte stream rather than framed datagrams.
    streamed: bool,
    /// Whether the link delivers reliably.
    reliable: bool,
    /// Whether the link names its peer by the certificate the peer proved.
    certified: bool,
}

/// The kinds whose row of [`LinkKind::facts`] answers yes to one question, a bit each at the kind's
/// place in the enum: the answer of any kind is a shift of one word, where a match over the rows
/// would keep a byte of the image for each kind.
#[derive(Clone, Copy)]
struct KindSet(u32);

impl KindSet {
    /// Whether the kind's row answers yes.
    const fn holds(self, kind: LinkKind) -> bool {
        (self.0 >> kind as u32) & 1 != 0
    }
}

/// The [`KindSet`] of one yes-or-no column of [`LinkKind::facts`], read off the rows as the crate
/// is compiled.
macro_rules! kinds_where {
    ($column:ident) => {{
        let mut set = 0;
        let mut kinds = LinkKind::ALL;
        while let [kind, rest @ ..] = kinds {
            if kind.facts().$column {
                set |= 1 << *kind as u32;
            }
            kinds = rest;
        }
        KindSet(set)
    }};
}

impl LinkKind {
    /// The kinds that carry a byte stream.
    const STREAMED: KindSet = kinds_where!(streamed);

    /// The kinds that deliver reliably.
    const RELIABLE: KindSet = kinds_where!(reliable);

    /// The kinds that name their peer by the certificate it proved.
    const CERTIFIED: KindSet = kinds_where!(certified);

    /// Every kind. Its completeness is held by
    /// `every_link_kind_is_listed_in_all`, whose exhaustive `match` stops
    /// compiling when a kind is added -- the same device `InterceptorLink::ALL`
    /// uses, for the same reason.
    pub const ALL: &'static [LinkKind] = &[
        LinkKind::Tcp,
        LinkKind::Udp,
        LinkKind::UdpReliable,
        LinkKind::Tls,
        LinkKind::Quic,
        LinkKind::QuicDatagram,
        LinkKind::Serial,
        LinkKind::Unixpipe,
        LinkKind::UnixsockStream,
        LinkKind::Vsock,
        LinkKind::Ws,
        #[cfg(feature = "link-dtls")]
        LinkKind::Dtls,
    ];

    /// What the kind is, one row per kind: the scheme its locators open with, the metadata after
    /// their address, the protocol a rule sees it as, whether it carries a byte stream and delivers
    /// reliably, and whether it names its peer by the certificate the peer proved. Every answer a
    /// kind gives of itself is read here, and the match is wildcard-free, so a new kind is one row
    /// that states each of them.
    const fn facts(self) -> KindFacts {
        match self {
            LinkKind::Tcp => KindFacts {
                scheme: "tcp",
                metadata: "",
                protocol: InterceptorLink::Tcp,
                streamed: true,
                reliable: true,
                certified: false,
            },
            LinkKind::Udp => KindFacts {
                scheme: "udp",
                metadata: "",
                protocol: InterceptorLink::Udp,
                streamed: false,
                reliable: false,
                certified: false,
            },
            // `udp` to a rule, as upstream files every variant of its udp link; `rel=1` makes it
            // dialable as itself, since a peer reading `udp/{address}` alone dials the datagram
            // link, which cannot talk to a reliable listener. Upstream gives it the UDP auth id
            // although it runs over QUIC, so it names no certificate.
            LinkKind::UdpReliable => KindFacts {
                scheme: "udp",
                metadata: "rel=1",
                protocol: InterceptorLink::Udp,
                streamed: true,
                reliable: true,
                certified: false,
            },
            LinkKind::Tls => KindFacts {
                scheme: "tls",
                metadata: "",
                protocol: InterceptorLink::Tls,
                streamed: true,
                reliable: true,
                certified: true,
            },
            LinkKind::Quic => KindFacts {
                scheme: "quic",
                metadata: "",
                protocol: InterceptorLink::Quic,
                streamed: true,
                reliable: true,
                certified: true,
            },
            // `quic` to a rule, as upstream files both its QUIC links, and told apart from the
            // stream link by `rel=0`.
            LinkKind::QuicDatagram => KindFacts {
                scheme: "quic",
                metadata: "rel=0",
                protocol: InterceptorLink::Quic,
                streamed: false,
                reliable: false,
                certified: true,
            },
            LinkKind::Serial => KindFacts {
                scheme: "serial",
                metadata: "",
                protocol: InterceptorLink::Serial,
                streamed: false,
                reliable: false,
                certified: false,
            },
            LinkKind::Unixpipe => KindFacts {
                scheme: "unixpipe",
                metadata: "",
                protocol: InterceptorLink::Unixpipe,
                streamed: true,
                reliable: true,
                certified: false,
            },
            LinkKind::UnixsockStream => KindFacts {
                scheme: "unixsock-stream",
                metadata: "",
                protocol: InterceptorLink::UnixsockStream,
                streamed: true,
                reliable: true,
                certified: false,
            },
            LinkKind::Vsock => KindFacts {
                scheme: "vsock",
                metadata: "",
                protocol: InterceptorLink::Vsock,
                streamed: true,
                reliable: true,
                certified: false,
            },
            // Unstreamed and reliable: discrete binary messages over a TCP connection.
            LinkKind::Ws => KindFacts {
                scheme: "ws",
                metadata: "",
                protocol: InterceptorLink::Ws,
                streamed: false,
                reliable: true,
                certified: false,
            },
            // A datagram link as `udp` is, sealed with a key both ends hold: it proves no
            // certificate, and a rule names it apart from `udp`.
            #[cfg(feature = "link-dtls")]
            LinkKind::Dtls => KindFacts {
                scheme: "dtls",
                metadata: "",
                protocol: InterceptorLink::Dtls,
                streamed: false,
                reliable: false,
                certified: false,
            },
        }
    }

    /// The protocol a RULE sees this link as -- upstream's reading of the axis,
    /// which it takes from the link's auth id
    /// (`zenoh/src/net/routing/interceptor/mod.rs` @ `LinkAuthId::Quic(_) => Self(InterceptorLink::Quic),`).
    ///
    /// Every kind states it in its row of `Self::facts`, which is exactly the decision the old
    /// single enum let a new link skip.
    pub const fn interceptor_protocol(self) -> InterceptorLink {
        self.facts().protocol
    }

    /// Whether the link names its peer by the common name of the leaf certificate the peer
    /// proved: a TLS or a QUIC link, upstream's `LinkAuthId::Tls` and `LinkAuthId::Quic`.
    pub const fn names_peer_by_certificate(self) -> bool {
        Self::CERTIFIED.holds(self)
    }

    /// R2259 (open-debt item 593) — whether this protocol carries a BYTE STREAM
    /// rather than framed datagrams, which is what zenoh-c's `z_link_is_streamed`
    /// reports.
    ///
    /// ⛔ R2260 CORRECTED THIS AGAINST UPSTREAM AND IT WAS WRONG IN TWO ARMS.
    /// R2259 derived it from what wz's own framing does — "the two datagram
    /// schemes are the unstreamed ones" — and asserted in prose that `Ws` was
    /// streamed "as upstream classifies it". Read at the pin, upstream says the
    /// opposite for `Ws`, and for `Serial` too. This is `z_link_is_streamed`, a
    /// zenoh-c accessor, so upstream's answer IS the specification and a
    /// derivation from wz's framing is not a second opinion — it is a bug.
    ///
    /// The table below is TRANSCRIBED from each link's own `LinkUnicastTrait`
    /// impl at the pin and is held to it by `scripts/lib/upstream_link_axis_gate.py`,
    /// which reads the rows of `Self::facts` and this table and grades both
    /// against the pinned upstream links, so it cannot drift back into prose.
    /// (R2794: this line used to name a test,
    /// `crates/wz-integration-tests/tests/upstream_link_axis_oracle.rs`, that does
    /// not exist in the tree -- the gate is the only thing holding the table.)
    ///
    /// | link             | streamed | reliable |
    /// |------------------|----------|----------|
    /// | tcp              | true     | true     |
    /// | udp              | false    | false    |
    /// | udp-reliable     | true     | true     |
    /// | tls              | true     | true     |
    /// | quic             | true     | true     |
    /// | quic-datagram    | false    | false    |
    /// | serial           | false    | false    |
    /// | unixpipe         | true     | true     |
    /// | unixsock-stream  | true     | true     |
    /// | vsock            | true     | true     |
    /// | ws               | false    | TRUE     |
    /// | dtls             | false    | false    |
    ///
    /// ⚠ `udp` is upstream's one CONDITIONAL: its impl matches on a variant and
    /// answers `true` only for the reliable-UDP one, `false` for the connected
    /// and unconnected forms. R2810 gave wz that variant as its own kind,
    /// [`LinkKind::UdpReliable`] (row `udp-reliable`), so the conditional is two
    /// rows here and the gate grades each against the upstream ARM it stands
    /// for rather than skipping the link.
    pub const fn is_streamed(&self) -> bool {
        Self::STREAMED.holds(*self)
    }

    /// R2259 (open-debt item 593) — whether this protocol delivers RELIABLY,
    /// the input to zenoh-c's `z_link_reliability`.
    ///
    /// ⛔⛔ R2259 wrote this as its own match "so the coincidence does not look
    /// like a definition", and then gave it the SAME arms as
    /// [`is_streamed`](Self::is_streamed) anyway. R2260 read upstream and the
    /// coincidence is not one: **`ws` is the link where the two axes disagree**
    /// — unstreamed and reliable, because a WebSocket delivers discrete BINARY
    /// messages over a TCP connection that retransmits. Writing two matches was
    /// right; filling them identically was the mistake, and only reading
    /// upstream could have caught it.
    ///
    /// Upstream keeps this as a per-crate `IS_RELIABLE` constant rather than a
    /// method body (except `udp`, which matches on its variant like its
    /// streamed twin) — `io/zenoh-links/zenoh-link-ws/src/lib.rs`
    /// @ `IS_RELIABLE`. The table on `is_streamed` carries both columns.
    pub const fn is_reliable(&self) -> bool {
        Self::RELIABLE.holds(*self)
    }

    /// Whether a link brings its peer each message once, and its end when it is closed with
    /// nothing written on it: a stream, told by the length its batches are written behind
    /// (`prefixed`), or a `kind` that delivers reliably, whose protocol closes with its peer. A
    /// datagram may be lost or come again and has no end to read, nor has a serial line, and a
    /// driver that says neither is taken for one of them: its peer learns that the link is gone
    /// from a Close alone.
    pub fn brings_each_once(prefixed: bool, kind: Option<Self>) -> bool {
        prefixed || kind.is_some_and(|kind| kind.is_reliable())
    }

    /// Whether the link `scheme` names delivers reliably where its locator states no class: the
    /// answer of the kind whose locators carry no metadata of their own. No scheme no link is named
    /// by does.
    pub fn scheme_is_reliable(scheme: &str) -> bool {
        Self::ALL.iter().any(|kind| {
            let facts = kind.facts();
            facts.reliable && facts.metadata.is_empty() && facts.scheme == scheme
        })
    }

    /// R311y473 — the DIALABLE LOCATOR for this protocol at `address`: the string
    /// a foreign peer has to be able to parse and connect to.
    ///
    /// Deliberately NOT [`InterceptorLink::as_str`]. That is a CONFIG spelling,
    /// and the two roles differ -- zenoh gives both its QUIC links the `quic`
    /// scheme and selects with the `rel` metadata key
    /// (`io/zenoh-link/src/lib.rs:165-171`), so the datagram kind advertises
    /// `?rel=0`; and `unixsock-stream` coincides only because the config spelling
    /// was already written as the scheme. R311y470 shipped a round fixing exactly this
    /// confusion at the listener-advertise sites, where a log word had been reused
    /// as a scheme and produced two locators no zenoh peer could dial.
    ///
    /// This is the ONE table. `BoundListener::advertised_locator` (the R311y470
    /// site) delegates here rather than carrying a second copy, so a new
    /// transport's scheme is stated once and every emitter inherits it. The match
    /// is the kind's row of `Self::facts` for the same reason: a new variant must state
    /// its scheme rather than inherit a plausible-looking neighbour's.
    ///
    /// Heap profile only: the locator is built as a `String`.
    #[cfg(feature = "alloc")]
    pub fn locator_for(&self, address: &str) -> String {
        let mut locator = String::new();
        self.text_at(AddressText::Text(address)).write(&mut locator);
        locator
    }

    /// The scheme a locator of this kind opens with, before its `/`: the table
    /// `Self::locator_for` and [`LinkEnds`] write every locator with, from the kind's row of
    /// `Self::facts`.
    pub const fn scheme(self) -> &'static str {
        self.facts().scheme
    }

    /// The metadata a locator of this kind carries after its address's `?`, empty for none. The
    /// `rel=1` is what makes the reliable udp link DIALABLE as itself: a peer reading
    /// `udp/{address}` alone dials the datagram link, which cannot talk to a reliable listener. Upstream's listener keeps its
    /// endpoint's metadata on the locator it returns for the same reason
    /// (`io/zenoh-link-commons/src/quic/unicast.rs` @ `endpoint.metadata(),`); the QUIC
    /// datagram link is told apart from the stream one by `rel=0` likewise.
    pub const fn locator_metadata(self) -> &'static str {
        self.facts().metadata
    }

    /// The locator of a link of this kind whose end is `end`, `<scheme>/<address>[?<metadata>]`,
    /// as the endpoint's one writer writes it: the one text every locator of a link is written
    /// as, for a reader that keeps it (`Self::locator_for`) and for one lent its ends
    /// ([`write_locator`]).
    pub const fn locator_text(self, end: LinkEnd<'_>) -> EndpointText<'_> {
        self.text_at(match end {
            LinkEnd::Ip(at) => AddressText::Socket(at),
            #[cfg(feature = "link-end-names")]
            LinkEnd::Named(name) => AddressText::Text(name),
            #[cfg(not(feature = "link-end-names"))]
            LinkEnd::Never(never, _) => match never {},
        })
    }

    /// The locator of a link of this kind at `address`.
    const fn text_at(self, address: AddressText<'_>) -> EndpointText<'_> {
        EndpointText {
            scheme: self.scheme(),
            address,
            metadata: self.locator_metadata(),
            config: ConfigText::Span(""),
        }
    }
}

/// The link MTU a [`BoxedLinkDriver`] reports when it has no fixed
/// frame-size bound of its own — zenoh-pico's `_z_get_link_mtu_tcp`
/// (`src/link/unicast/tcp.c:86`) returns the identical `65535`, the
/// u16 ceiling a stream link never exceeds. A driver whose link DOES
/// cap the frame (serial = `_Z_SERIAL_MTU_SIZE` 1500) overrides
/// [`BoxedLinkDriver::link_mtu`]; everything else inherits this and the
/// `min` against it is therefore a no-op (own / peer `batch_size` are
/// `u16`, so they never exceed it).
pub const DEFAULT_LINK_MTU: usize = 65_535;

/// The largest frame a unicast UDP link sends in one datagram, zenoh-pico's
/// (`vendor/zenoh-pico/src/link/unicast/udp.c` @
/// `uint16_t _z_get_link_mtu_udp_unicast(void) {`), which bounds its transmit
/// batch below the negotiated batch size
/// (`vendor/zenoh-pico/src/transport/unicast/transport.c` @
/// `uint16_t mtu = (zl->_mtu < param->_batch_size) ? zl->_mtu : param->_batch_size;`).
///
/// A batch size that is not bounded by it is sent whole as one datagram, and past
/// the largest an IPv4 socket takes (65,507 bytes) the send is refused, which a
/// datagram link reads as its writer gone: a session that batches at zenoh-pico's
/// host value of 65,535 then loses its link to the first full batch. Within it, a
/// frame also fits one Ethernet frame, so no batch is cut into IP fragments of
/// which the loss of one loses the whole.
///
/// What a UDP link RECEIVES is not bounded by it: it reads a whole datagram, and
/// the batch it advertises is that (`BoxedLinkDriver::link_rx_capacity`).
pub const UDP_LINK_MTU: usize = 1450;

/// The largest datagram a zenoh UDP link declares it receives, zenoh's
/// (`io/zenoh-links/zenoh-link-udp/src/lib.rs` @
/// `const UDP_MAX_MTU: BatchSize = u16::MAX - 8 - 40;`): the 16-bit length, less a UDP
/// header and an IPv6 one. Its listener reads each datagram into a buffer of that many bytes
/// (`io/zenoh-links/zenoh-link-udp/src/unicast.rs` @
/// `let mut buff = zenoh_buffers::vec::uninit(UDP_MAX_MTU as usize);`), and so does a datagram
/// link of the zenoh preset. A datagram longer than the buffer is cut by the socket, which the
/// receive tells and the link refuses whole, a handshake message too: zenoh reads none past it.
pub const UDP_MAX_MTU: u16 = u16::MAX - 8 - 40;

/// The width of the length a streamed link writes in front of every batch: the
/// `StreamEnvelope` `payload_len`, a little-endian `u16` (zenoh's `BatchSize`).
///
/// It is counted INSIDE the batch size. zenoh allocates a batch's buffer at
/// the batch mtu and writes the length into it before the first message
/// (`io/zenoh-transport/src/common/batch.rs` @ `buffer: BBuf::with_capacity(config.mtu as usize)`
/// and @ `let _ = writer.write_exact(&BatchSize::MIN.to_be_bytes());`), and its
/// receiver reads the length and the batch into one buffer of the batch mtu
/// (`io/zenoh-transport/src/unicast/link.rs` @ `.get_mut(len.len()..len.len() + l)`),
/// so a batch of `n` negotiated bytes carries at most `n - 2` bytes of
/// messages. zenoh-pico sizes its write buffer and its read buffer the same way
/// (`src/transport/unicast/transport.c` @ `size_t wbuf_size = mtu;`).
pub const STREAM_BATCH_LENGTH_BYTES: usize = 2;

/// What a [`BoxedLinkDriver::send_blocking`] did with the bytes it was handed —
/// the DRIVER-LEVEL DROP HOOK (R2371).
///
/// Until R2371 that method returned `()`, so a driver that refused a write
/// dropped it silently: the UDP and QUIC-datagram writers discard a datagram
/// past their link MTU, and every channel-backed writer discards a write onto a
/// closed channel, and in both cases the transport above was told nothing. The
/// `transport-stats` atom carried that as its named blocker — a faithful
/// `n_dropped` counter "needs a driver-level hook first" — and this is that
/// hook.
///
/// It is deliberately a RETURN VALUE rather than a counter the driver owns.
/// A driver counting its own drops would put the number somewhere the session
/// cannot reach and the adminspace cannot render, and would leave every OTHER
/// consumer of a refused write (a caller that wants to retry, a lane that wants
/// to assert a drop happened) with nothing. The transport is where the outcome
/// is already known to belong to a session.
///
/// `#[must_use]` is the point: a caller that ignores the outcome is back to the
/// silent drop this type exists to end.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[must_use = "a refused write is the drop `transport-stats` counts; ignoring it \
              restores the silent-drop behaviour this type replaced"]
pub enum LinkSendOutcome {
    /// The driver accepted the bytes — they are on the wire, or queued on a
    /// writer that owns them now.
    Sent,
    /// The driver refused the bytes and they will never reach the wire.
    Dropped(LinkDropCause),
}

impl LinkSendOutcome {
    /// Whether this outcome is a drop — the predicate the stats seam charges on.
    pub fn is_dropped(self) -> bool {
        matches!(self, LinkSendOutcome::Dropped(_))
    }
}

/// Why a driver refused a write.
///
/// These are wz's real drop reasons, and they are NOT upstream's: zenoh drops on
/// CONGESTION, at a bounded priority queue wz does not have (see
/// [`StatDrop::Transport`](crate::stats::StatDrop::Transport)). Naming them
/// keeps a later reader from reading `n_dropped` as a congestion signal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkDropCause {
    /// The payload exceeded what this link can put in one write — a datagram
    /// past the link MTU on UDP / QUIC-datagram, or a frame past the stream
    /// envelope's length field. A well-formed session fragments to the
    /// negotiated budget before reaching the driver, so this is the backstop
    /// firing rather than the normal path.
    Oversize,
    /// The writer this driver feeds is gone — the task exited, or the channel's
    /// receiver dropped. Every subsequent write on this link drops the same way
    /// until the session notices the link is down.
    WriterGone,
    /// The link lent no slot to encode the frame into, so the frame was never
    /// built: both of the driver's slots were out, its buffer pool was dry, or
    /// the slot it lent was too short to hold the frame.
    ///
    /// This is the refusal of the lend-only profile (`tx-lend-only`, fixed-memory
    /// step S4), where the answer to "no slot" is NOT a frame built on the heap:
    /// there is no heap to build it on, and a fallback that allocated exactly
    /// when the pool ran dry would be a failure mode that appears only under
    /// load. The session raises it itself, before any driver write, and counts
    /// it (`SessionLinkActions::tx_refusals`); a driver may also report it from
    /// `send_blocking` when it can take a write only into a buffer of its own.
    ///
    /// Not terminal: the pool refills as frames are written, so the next send
    /// finds a slot. Closing the F2 gate on it would turn a moment of
    /// congestion into a dead session.
    NoTxSlot,
    /// The link had no room for the frame now and keeps none of it: a datagram
    /// link whose socket would block on the datagram (its buffer full, or the
    /// program's transport not taking it yet) loses it, as a datagram a full
    /// socket buffer drops is lost on its way.
    ///
    /// Not terminal: the link takes the next frame once it has room, so closing
    /// the F2 gate on it would turn one full buffer into a dead session.
    NoRoom,
    /// The host refused the frame's one datagram for a reason of its own (a
    /// filter, a route that is not there now), and the link keeps none of it.
    /// Apart from [`Self::NoRoom`], as no wait for room answers it: a link that
    /// keeps what its socket has no room for loses it.
    ///
    /// Not terminal: the next datagram may meet no such refusal.
    Refused,
}

/// R2921 — what [`BoxedLinkDriver::wait_for_room`] found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkRoom {
    /// The queue has room; build and send the frame.
    Free,
    /// The queue stayed full for the whole wait — zenoh's congestion.
    Congested,
    /// The writer is gone; nothing more will be written on this link.
    Gone,
}

/// R2926 — what [`BoxedLinkDriver::wait_for_room`] answers: the room it found,
/// and how long the ask actually waited for it.
///
/// The wait is what lets a sender keep ONE deadline across several asks. A
/// fragment chain in upstream waits against a single deadline that each
/// fragment sent pushes out (`io/zenoh-transport/src/common/pipeline.rs` @
/// `fn on_next_fragment(&mut self) {`); the session has no clock fine enough
/// to hold that deadline itself, and the link's queue, which does the waiting,
/// knows exactly how much of it each ask spent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RoomAnswer {
    /// The room found.
    pub room: LinkRoom,
    /// Microseconds the ask spent waiting; `0` when it was answered at once.
    pub waited_us: u64,
}

impl RoomAnswer {
    /// An answer given without waiting.
    pub const fn at_once(room: LinkRoom) -> Self {
        Self { room, waited_us: 0 }
    }
}

/// Room on a link's outbound queue that [`BoxedLinkDriver::try_reserve_room`] promised to one
/// sender: while the permit lives, the queue counts the room as taken, so no other sender is
/// given it, and the holder may put its frame on the queue without asking again.
///
/// Dropping the permit gives the room back, whether or not a frame was sent under it. A frame
/// sent while the permit is still held is counted by the queue as well, so the lane reads fuller
/// than it is for as long as the two overlap, and never emptier: the holder drops the permit when
/// its send returns.
///
/// A driver with no queue to fill (the MCU sockets) always has room, and its permit is the
/// trivial one, which holds nothing. The permit is `Send`, so a registry can reserve on every
/// link from one thread and send under each reservation from another.
///
/// A link whose promises are counted in its row's word (`crate::promise_word`) holds its room
/// there, and its permit takes no memory of its own.
#[must_use = "a permit that is dropped at once promises nothing: send under it, or do not ask"]
pub struct RoomPermit {
    /// What gives the room back when it drops; `None` for a driver that has no queue.
    #[cfg(feature = "alloc")]
    held: Option<alloc::boxed::Box<dyn Send>>,
    /// The room a promise holds in its row's word, given back as it drops.
    #[cfg(all(feature = "room-promises", target_has_atomic = "ptr"))]
    counted: Option<crate::promise_word::Counted>,
}

impl RoomPermit {
    /// The permit of a driver with no queue: it promises nothing, because nothing can be full.
    pub const fn trivial() -> Self {
        Self {
            #[cfg(feature = "alloc")]
            held: None,
            #[cfg(all(feature = "room-promises", target_has_atomic = "ptr"))]
            counted: None,
        }
    }

    /// The permit of a promise counted in its row's word (`crate::promise_word::PromiseSeat`).
    #[cfg(all(feature = "room-promises", target_has_atomic = "ptr"))]
    pub(crate) fn counted(counted: crate::promise_word::Counted) -> Self {
        Self {
            #[cfg(feature = "alloc")]
            held: None,
            counted: Some(counted),
        }
    }

    /// A permit that gives its room back by dropping `guard`.
    #[cfg(feature = "alloc")]
    pub fn held(guard: impl Send + 'static) -> Self {
        Self {
            held: Some(alloc::boxed::Box::new(guard)),
            #[cfg(all(feature = "room-promises", target_has_atomic = "ptr"))]
            counted: None,
        }
    }

    /// Whether the permit holds room of a queue, and not the trivial promise of a driver that
    /// has none.
    pub fn is_held(&self) -> bool {
        #[cfg(all(feature = "room-promises", target_has_atomic = "ptr"))]
        let counted = self.counted.is_some();
        #[cfg(not(all(feature = "room-promises", target_has_atomic = "ptr")))]
        let counted = false;
        #[cfg(feature = "alloc")]
        let held = self.held.is_some();
        #[cfg(not(feature = "alloc"))]
        let held = false;
        counted || held
    }
}

impl core::fmt::Debug for RoomPermit {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("RoomPermit")
            .field("held", &self.is_held())
            .finish()
    }
}

/// Whether this build's session keeps a batch its link refuses to begin
/// ([`BoxedLinkDriver::tx_offer`] answering `None`) in its send place and offers it again
/// later. Where it does, a link that still owes a frame may answer a message that must not be
/// dropped with room: the message waits in its place, whole. Where it does not, the link answers
/// room only while it can keep the message's frame itself, behind the owed one.
pub const SESSION_KEEPS_REFUSED: bool = cfg!(wz_link_keeps);

/// R2923 — how a sender asks [`BoxedLinkDriver::wait_for_room`] for room: the
/// wait it may spend, and whether its message may be dropped.
///
/// The two differ in more than the wait. zenoh marks a priority queue
/// CONGESTED once a push to it gives up, and while the mark stands a droppable
/// message is dropped without waiting at all; a blocking message always waits
/// out its deadline. The mark clears when the queue's consumer returns a batch
/// (`io/zenoh-transport/src/common/pipeline.rs` @
/// `if msg.is_droppable() && self.status.is_congested(priority) {` and
/// @ `self.status.set_congested(priority, false);`). So the queue, which is
/// where the mark lives, has to be told which kind of message is asking.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RoomWait {
    /// A droppable message — best effort, or `CongestionControl::Drop` — that
    /// may wait `wait_us` microseconds, and none while its queue is marked
    /// congested.
    Drop {
        /// zenoh's `wait_before_drop`.
        wait_us: u64,
    },
    /// A message that may not be dropped, waiting up to `wait_us`
    /// microseconds whatever the mark says.
    Block {
        /// zenoh's `wait_before_close`.
        wait_us: u64,
    },
}

/// How long a link's writer holds an open batch back for producers that are still adding to
/// it, at most, when the configuration states no `transport/link/tx/queue/batching/time_limit`:
/// 200 microseconds.
///
/// Upstream's default is a millisecond (`commons/zenoh-config/src/defaults.rs` @
/// `time_limit: 1,`). The writer holds back only when its flush found a producer holding an
/// open batch ([`IdleFlush::SenderHeld`]), so a lone message or the end of a burst leaves at
/// once whatever the bound, and the bound is reached only by a stream that does not stop; this
/// is the bound the writer kept before the key was read.
pub const BATCHING_TIME_LIMIT_US: u64 = 200;

/// How soon after the last write of a link's batches a sender's own message still joins the open
/// batch rather than writing it: 8 microseconds. Messages that come faster than a write is made
/// are a stream, and a write per message would be a system call per message; a request and its
/// reply are a round trip apart, tens of microseconds, and leave at once.
///
/// The floor of the link writer's rule for a sender that writes its own message on its thread,
/// and of a window the session's senders pace where the link has no writer
/// (`SessionLinkActions::pace_link_window`): past it, such a sender writes the batch where the
/// link heard something since its last write or the batching time limit has passed; else what it
/// leaves is written by a later sender that may, by a batch that fills, or by the thread that
/// writes it at the limit.
pub const SENDER_QUIET_FLOOR_US: u64 = 8;

/// What the flush a link's writer runs at idle found (`BoxedLinkDriver::set_idle_flush`):
/// whether every open batch frame was taken, or a producer held one and it was left open.
///
/// The second answer is what upstream's writer reads off the batch's lock: it pulls the open
/// batch when it can take the lock, and backs off for the batching threshold when a producer
/// holds it (`io/zenoh-transport/src/common/pipeline.rs` @
/// `if let Ok(mut g) = self.current.try_lock() {`). A writer told only that it ran the flush
/// has to guess whether producers are still adding, and a guess from their progress over a few
/// microseconds reads a producer that lost its CPU for one that stopped.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IdleFlush {
    /// Every open frame was taken and handed to the link, or there was none.
    Drained,
    /// A producer held an open frame's lock, so that frame was left open: the producer is in
    /// the middle of adding to it.
    SenderHeld,
}

/// When a link's queue takes the memory of its batches: `transport/link/tx/queue/allocation/mode`,
/// upstream's `QueueAllocMode` (`commons/zenoh-config/src/lib.rs` @ `pub enum QueueAllocMode {`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QueueAllocation {
    /// Every batch the queue's lanes may hold is allocated when the queue is shaped, so the
    /// first messages of a session allocate nothing: upstream fills each priority's refill
    /// ring at construction (`io/zenoh-transport/src/common/pipeline.rs` @
    /// `if *config.queue_alloc.mode() == QueueAllocMode::Init {`).
    Init,
    /// A batch is allocated the first time one is wanted and kept for the next: upstream's
    /// default.
    Lazy,
}

impl QueueAllocation {
    /// The mode as zenoh's configuration spells it (`#[serde(rename_all = "snake_case")]`).
    pub const fn zenoh_name(self) -> &'static str {
        match self {
            Self::Init => "init",
            Self::Lazy => "lazy",
        }
    }

    /// The mode zenoh's configuration names `text`, or `None` for a text it refuses.
    pub fn from_zenoh_name(text: &str) -> Option<Self> {
        [Self::Init, Self::Lazy]
            .into_iter()
            .find(|mode| mode.zenoh_name() == text)
    }
}

/// What a link's writer does with the batches of its queue, beside the lanes' bounds: the half
/// of upstream's `TransmissionPipelineConf` that is not a queue size
/// (`io/zenoh-transport/src/common/pipeline.rs` @ `pub(crate) batching_time_limit: Duration,`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TxPipeline {
    /// `transport/link/tx/queue/batching/time_limit`, in microseconds: the longest the writer
    /// holds an open batch back while producers keep adding to it, upstream's backoff threshold
    /// (`io/zenoh-transport/src/common/pipeline.rs` @ `if diff >= self.backoff.threshold {`).
    /// `0` holds nothing back: the writer flushes as soon as it falls idle.
    pub batching_time_limit_us: u64,
    /// `transport/link/tx/queue/allocation/mode`: when the queue's batches are allocated.
    pub allocation: QueueAllocation,
    /// How long the link's close waits with its stack taking none of what its queue still holds
    /// and the Close behind it, in microseconds, before it ends its stream whatever is left: the
    /// session's keep-alive interval, its lease over its keep-alives. Every write the stack takes
    /// part of gives the close the whole wait again, so a peer that still reads is not cut off
    /// and one that reads nothing holds the close one interval. Upstream's transmit task drains
    /// its pipeline onto the link before the link goes, each batch's write bounded by the same
    /// interval (`io/zenoh-transport/src/unicast/universal/link.rs` @
    /// `keep_alive_tracker.timeout(),`).
    pub close_wait_us: u64,
    /// How long a link that writes each frame whole in the call that sends it waits there with its
    /// stack taking nothing, in microseconds: as long as a blocking send waits for room, which is
    /// `transport/link/tx/queue/congestion_control/block/wait_before_close` within what the lease
    /// leaves (`crate::lease::lease_left_us`). What its end costs is the message: a frame no byte of
    /// which went is let go, and the rest of one its stack began is written on by the session's read
    /// or the link's next send. The link ends for its time by its lease alone.
    pub write_wait_us: u64,
}

impl TxPipeline {
    /// The writer's own settings when the configuration states none.
    pub const DEFAULT: Self = Self {
        batching_time_limit_us: BATCHING_TIME_LIMIT_US,
        allocation: QueueAllocation::Lazy,
        close_wait_us: DEFAULT_KEEP_ALIVE_US,
        write_wait_us: crate::session_init_params::WAIT_BEFORE_CLOSE_US,
    };
}

/// Upstream's default keep-alive interval, in microseconds: its default lease over its default
/// keep-alives in one (`commons/zenoh-config/src/defaults.rs` @ `lease: 10_000,`), what a link
/// shaped by no session waits for its stack at its close ([`TxPipeline::close_wait_us`]).
pub const DEFAULT_KEEP_ALIVE_US: u64 =
    10_000_000 / crate::session_init_params::KEEP_ALIVE_PER_LEASE as u64;

impl Default for TxPipeline {
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// R2924 — the shape of a link's outbound queue once its session is
/// established: how many batches each priority's queue holds, and whether the
/// session negotiated QoS at all.
///
/// zenoh builds a transport's transmission pipeline when the link is added to
/// an ESTABLISHED transport, from the manager's `queue_size` and the
/// transport's `is_qos`: a QoS transport gets one queue per priority, sized per
/// priority, and a non-QoS transport ONE queue sized `queue_size[DEFAULT]`,
/// which its transport messages share with its data
/// (`io/zenoh-transport/src/common/pipeline.rs` @ `let size_iter = if priority.len() == 1 {`).
/// wz's writer queue exists from the moment the link is wired, before the
/// handshake, so the session hands it this shape at Established instead.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TxQueueShape {
    /// Batches each priority's queue holds, indexed by `Priority` wire byte;
    /// each in upstream's `1..=16`.
    pub sizes: [usize; crate::qos::Priority::NUM],
    /// Whether the session negotiated QoS: `false` folds every priority onto
    /// the `Priority::DEFAULT` queue.
    pub qos: bool,
    /// R2925 — the bytes one batch holds on this link: the link's negotiated
    /// batch MTU, as upstream sizes a pipeline's batches by the link's
    /// `batch.mtu`
    /// (`io/zenoh-transport/src/unicast/universal/link.rs` @ `mtu: link.config.batch.mtu,`).
    /// What a frame may weigh on the wire; it packs and fragments by it.
    pub batch_bytes: usize,
    /// The bytes one batch counts for when a queue size bounds a lane, which
    /// is the session's configured batch size and never less than
    /// [`Self::batch_bytes`].
    ///
    /// This departs from upstream, which counts the lane in negotiated
    /// batches (`io/zenoh-transport/src/unicast/universal/link.rs` @
    /// `mtu: link.config.batch.mtu,`). On a link whose batch is a datagram
    /// (UDP sends 1450 bytes) that bound is `queue_size * 1450` = 2,900 bytes
    /// by default: three replies of 1 KiB fill the lane, the fourth waits
    /// `wait_before_drop` and is dropped, and the query it answered times out.
    /// Upstream's router stalls on the same load. The bound is the sender's
    /// memory policy, so it follows the sender's configuration and not the
    /// size of the datagram the peer can read.
    pub queue_unit_bytes: usize,
    /// What the writer does with the batches, beside the bounds above.
    pub pipeline: TxPipeline,
}

/// The receive pool a link keeps once its session is established: how many buffers it holds
/// for its life, each of its negotiated batch, as upstream's receive task pools them when it
/// starts (`io/zenoh-transport/src/unicast/universal/link.rs` @ `let mut n = rx_buffer_size / mtu;`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RxPoolShape {
    /// The buffers the link keeps: `transport/link/rx/buffer_size` over the batch, at least one.
    pub buffers: usize,
    /// The bytes of one batch on this link: its negotiated batch MTU, upstream's `batch.mtu`.
    pub batch_bytes: usize,
}

impl TxQueueShape {
    /// Upstream's default queue size for every priority
    /// (`commons/zenoh-config/src/defaults.rs` @ `impl Default for QueueSizeConf {`).
    pub const DEFAULT_SIZE: usize = 2;

    /// The smallest queue size upstream's config accepts.
    pub const MIN_SIZE: usize = 1;

    /// The largest queue size upstream's config accepts
    /// (`commons/zenoh-config/src/defaults.rs` @ `pub const MAX: usize = 16;`).
    pub const MAX_SIZE: usize = 16;

    /// The bytes the queue a frame of `priority` goes to holds before it refuses another: its
    /// size in units, the `Priority::DEFAULT` queue's when the session negotiated no QoS (every
    /// priority shares that one). A frame is accepted while the queue holds less than this, so a
    /// run of frames of at most `batch_bytes` fits whole only while it is shorter than this by
    /// the last frame.
    pub fn lane_bytes(&self, priority: crate::qos::Priority) -> usize {
        let lane = if self.qos {
            priority
        } else {
            crate::qos::Priority::DEFAULT
        };
        lane.of(&self.sizes).saturating_mul(self.queue_unit_bytes)
    }
}

impl RoomWait {
    /// The longest this request may wait, in microseconds.
    pub const fn wait_us(self) -> u64 {
        match self {
            Self::Drop { wait_us } | Self::Block { wait_us } => wait_us,
        }
    }

    /// Whether the message asking may be dropped.
    pub const fn is_droppable(self) -> bool {
        matches!(self, Self::Drop { .. })
    }

    /// The wait a session asks its link for: this one where its runtime's links wait for room
    /// (`links_wait`, [`SessionRuntime::LINKS_WAIT_FOR_ROOM`]), and none where they answer at
    /// once, the message's kind kept. A link that can wait is then never made to under the holds a
    /// send of such a runtime is made under, whose owner waits for the room with them let go of.
    // Compiled with the sends that ask it: a transport's, which a data send compiles.
    #[cfg(all(
        wz_data_send,
        feature = "storage-profile",
        any(feature = "session-unicast", feature = "session-multicast")
    ))]
    #[inline(always)]
    pub(crate) const fn for_links(self, links_wait: bool) -> Self {
        if links_wait {
            return self;
        }
        match self {
            Self::Drop { .. } => Self::Drop { wait_us: 0 },
            Self::Block { .. } => Self::Block { wait_us: 0 },
        }
    }
}

/// What a bounded lane answers a sender that asks it for room, before anyone waits, as zenoh's
/// pipeline answers it
/// (`io/zenoh-transport/src/common/pipeline.rs` @ `if msg.is_droppable() && self.status.is_congested(priority) {`):
/// a droppable message that meets the lane's congestion mark is `Congested` at once; a lane with
/// room is `Free` and lowers the mark; a request that may not wait finds none, raises the mark and
/// is `Congested`. `None` is a sender that has to wait for the lane's writer to make room.
///
/// `congested` is the lane's mark and `has_room` whether the lane holds less than its bound. The
/// one rule for every queue that bounds a lane: the tokio engine's writer queue and the group
/// queue a cooperative session's producers push onto.
pub fn lane_room_at_once(congested: &mut bool, has_room: bool, wait: RoomWait) -> Option<LinkRoom> {
    if wait.is_droppable() && *congested {
        return Some(LinkRoom::Congested);
    }
    if has_room {
        *congested = false;
        return Some(LinkRoom::Free);
    }
    if wait.wait_us() == 0 {
        *congested = true;
        return Some(LinkRoom::Congested);
    }
    None
}

/// Synchronous outbound link-write seam the session FSM action layer
/// drives. The link a session's half is made over (`R::LinkSink`, placed as
/// [`SessionRuntime::LinkPlace`] and resolved by each send through
/// [`SessionRuntime::hold_link`]) decouples the runtime-agnostic
/// `SessionLinkActions` from the concrete transport: the tokio AP
/// profile wraps an async `LinkDriver` behind a blocking-enqueue
/// adapter (`TokioLinkDriverAdapter` / `UdpWriteDriver` /
/// `TcpWriteDriver`); the lwIP MCU profile wraps a synchronous
/// `LwipUdpSocket::send_to`.
///
/// The trait is deliberately *pure* — it carries no `Send + Sync`
/// supertrait. Auto-trait requirements are a per-profile *storage*
/// decision, not a contract of the write seam itself: the tokio
/// profile shares the driver across worker threads so it binds
/// [`SessionRuntime::LinkSink`] to `Arc<dyn BoxedLinkDriver + Send +
/// Sync>`, while the single-task lwIP MCU profile shares the same
/// `udp_pcb` between its sync drive loop and its driver, so it binds
/// `LinkSink` to a `Rc<dyn BoxedLinkDriver>` that is intentionally
/// `!Send` (the MCU socket holds raw `*mut udp_pcb` pointers that
/// cannot satisfy `Send` without an `unsafe impl`). Baking `Send +
/// Sync` onto the trait would force that `unsafe` hack onto the MCU
/// impl; keeping the trait pure lets each profile's `LinkSink` carry
/// the auto-traits its concurrency model actually needs.
///
/// R2794 — this text sat at the top of the file, left behind when the
/// "hoist frame encoders + BoxedLinkDriver" refactor moved this trait down, and
/// so it documented [`InterceptorLink`] instead of the seam it describes. It is
/// back on the trait it is about.
pub trait BoxedLinkDriver {
    /// Hand `bytes` to the link, reporting whether they were accepted.
    ///
    /// R2371 — the return value is the drop hook; see [`LinkSendOutcome`]. A
    /// driver that cannot refuse a write returns
    /// [`LinkSendOutcome::Sent`] unconditionally, which is most of them.
    fn send_blocking(&self, bytes: &[u8], reliability: Reliability) -> LinkSendOutcome;

    /// R2919 — hand `bytes` to the link AT `priority`: the priority of the
    /// frame the bytes carry (a data frame's conduit, `Priority::Control` for
    /// a keepalive, `Priority::Background` for a close). The session emits
    /// every frame through this seam.
    ///
    /// A driver whose writer drains a queue orders that queue by it — zenoh's
    /// consumer pulls the lowest non-empty priority queue first — so a frame
    /// queued behind lower-priority frames leaves before them. A driver that
    /// writes synchronously (the MCU sockets) has no queue to order, and the
    /// default hands straight to [`Self::send_blocking`].
    ///
    /// R2923 — a driver that WRAPS another must forward this: the default
    /// would hand the inner driver every frame at `send_blocking`'s priority,
    /// which is how a reconnecting session's frames all left at
    /// `Priority::DEFAULT` from R2919 until the swap seam forwarded it.
    fn send_prioritized(
        &self,
        bytes: &[u8],
        reliability: Reliability,
        priority: crate::qos::Priority,
    ) -> LinkSendOutcome {
        let _ = priority;
        self.send_blocking(bytes, reliability)
    }

    /// R2921 — wait for room on `priority`'s outbound queue: zenoh's "wait for
    /// an available batch until deadline", asked BEFORE a frame is built so a
    /// sender that gives up has spent no sequence number. A driver whose
    /// writer drains a bounded queue answers from it; a driver that writes
    /// synchronously (the MCU sockets) has no queue to fill, and the default
    /// says there is always room.
    ///
    /// R2923 — `wait` says how long, and whether the asking message may be
    /// dropped, which decides whether a queue already marked congested makes
    /// it wait at all (see [`RoomWait`]). A driver that WRAPS another must
    /// forward this, or every session behind the wrapper is never congested.
    ///
    /// R2926 — the answer carries how long the ask waited ([`RoomAnswer`]),
    /// which a fragment chain spends out of one shared deadline.
    fn wait_for_room(&self, priority: crate::qos::Priority, wait: RoomWait) -> RoomAnswer {
        let _ = (priority, wait);
        RoomAnswer::at_once(LinkRoom::Free)
    }

    /// Promise one frame of room on `priority`'s outbound queue to the caller, if there is some
    /// now, without waiting and without marking the queue congested: a question, and not the
    /// give-up of a send that waited its deadline out. `None` is a queue with no room, or one
    /// that is closed. While the returned permit lives the queue counts that room as taken, so a
    /// sender that asks [`Self::wait_for_room`] or this method meanwhile is never given it, and
    /// the holder can send a frame without asking for room again.
    ///
    /// This is what lets one publish take room on every link it reaches before it sends on any:
    /// a question answered `Free` and a send made afterwards are not atomic, since another sender
    /// can fill the lane in between, and a reservation is.
    ///
    /// The default is a driver with no queue to fill (the MCU sockets), which always has room and
    /// grants the trivial permit. A driver that WRAPS another must forward this, or every session
    /// behind the wrapper promises room that nothing holds.
    fn try_reserve_room(&self, priority: crate::qos::Priority) -> Option<RoomPermit> {
        let _ = priority;
        Some(RoomPermit::trivial())
    }

    /// Count the room this link promises in `word`, its holder's row's, from now on
    /// (`crate::promise_word`): a permit outlives the link it was promised on, and gives its room
    /// back to the row. The default is a driver whose promises hold nothing of its own, or that
    /// counts them itself. A driver that WRAPS another must forward this, or the link behind the
    /// wrapper promises room that nothing holds.
    #[cfg(all(feature = "room-promises", target_has_atomic = "ptr"))]
    fn lend_promises(&self, word: crate::promise_word::PromiseLend) {
        let _ = word;
    }

    /// Read what is left of the session's close in `word` from now on (`crate::close_time`): a send
    /// that waits in this link gives up once nothing is. The default is a driver no send waits in. A
    /// driver that WRAPS another must forward this, or a close waits out the sends in the link behind
    /// the wrapper.
    #[cfg(all(target_has_atomic = "32", target_has_atomic = "ptr"))]
    fn lend_close_time(&self, word: crate::close_time::CloseTimeLend) {
        let _ = word;
    }

    /// [`Self::wait_for_room`] for a frame of one reliability class: the room of
    /// the queue that frame leaves by. A link that carries best-effort frames
    /// apart (`Self::carries_apart`) answers for that carriage and not for its
    /// streams' queue, as upstream's companion link has a transmission pipeline
    /// of its own (`io/zenoh-transport/src/unicast/universal/transport.rs` @
    /// `associated_link.map(|l| TransportLinkUnicastUniversal::new(self, l, &self.priority_tx));`).
    /// The session asks this one, since it always knows the class.
    ///
    /// The default is the link with one queue for both classes. A driver that
    /// WRAPS another must forward this.
    fn wait_for_room_for(
        &self,
        class: Reliability,
        priority: crate::qos::Priority,
        wait: RoomWait,
    ) -> RoomAnswer {
        let _ = class;
        self.wait_for_room(priority, wait)
    }

    /// [`Self::wait_for_room_for`] with the room taken: a `Free` answer may carry the slot the
    /// frame is to be written in, lent as [`Self::tx_lend`] lends one, and the session
    /// writes the frame there without asking for a slot again. A link whose slots other
    /// sessions' links lend too (a pool) answers so, since between a `Free` that only looked
    /// and the acquire that follows another link can take the slot the answer saw, and the
    /// frame is then refused for a slot after it was told it had room. A slot that comes with
    /// any other answer, or that the session does not write, it gives back unsent
    /// ([`Self::tx_slot_abort`]).
    ///
    /// The default lends nothing with its answer: a link whose slots are its own, which the
    /// session's lock of the conduit already keeps from being taken in between. A driver that
    /// WRAPS another must forward this, or the session behind it asks for its slot apart again.
    fn wait_for_room_lent(
        &self,
        class: Reliability,
        priority: crate::qos::Priority,
        wait: RoomWait,
    ) -> (RoomAnswer, Option<TxLent>) {
        (self.wait_for_room_for(class, priority, wait), None)
    }

    /// [`Self::try_reserve_room`] for a frame of one reliability class, as
    /// [`Self::wait_for_room_for`] is for [`Self::wait_for_room`]. A driver that
    /// WRAPS another must forward this.
    fn try_reserve_room_for(
        &self,
        class: Reliability,
        priority: crate::qos::Priority,
    ) -> Option<RoomPermit> {
        let _ = class;
        self.try_reserve_room(priority)
    }

    /// [`Self::try_reserve_room_for`] for `frames` frames at once: the room of a whole fragment
    /// chain, promised before any frame of it is sent, or `None` and nothing held. The frames are
    /// asked one by one through [`Self::try_reserve_room_for`] and the promises held together, so
    /// a driver (and a wrapper) that forwards that one answers this one as well; when one frame
    /// finds no room the frames already promised are given back. A driver whose promises are all
    /// trivial (it has no queue) grants the trivial permit.
    #[cfg(feature = "alloc")]
    fn try_reserve_rooms_for(
        &self,
        class: Reliability,
        priority: crate::qos::Priority,
        frames: usize,
    ) -> Option<RoomPermit> {
        let mut held = alloc::vec::Vec::new();
        for _ in 0..frames.max(1) {
            let permit = self.try_reserve_room_for(class, priority)?;
            if permit.is_held() {
                held.push(permit);
            }
        }
        if held.is_empty() {
            Some(RoomPermit::trivial())
        } else {
            Some(RoomPermit::held(held))
        }
    }

    /// R2952 (open-debt item 835) — take this link's block-first slot for
    /// `priority`, waiting up to `wait_us` for it: zenoh's per-link,
    /// per-priority `block_first_waiters`
    /// (`io/zenoh-transport/src/unicast/universal/link.rs` @ `pub block_first_waiters: [Waiter; Priority::NUM],`),
    /// waited on with `wait_before_drop`. `false` means the slot stayed taken
    /// and the message is a congestion drop.
    ///
    /// The default always grants, which is the honest answer for a driver
    /// with no second thread to hold the slot on (the MCU sockets): there a
    /// block-first message is sent as a blocking one. A driver that WRAPS
    /// another must forward this and [`Self::block_first_release`].
    fn block_first_acquire(&self, priority: crate::qos::Priority, wait_us: u64) -> bool {
        let _ = (priority, wait_us);
        true
    }

    /// R2952 — give back the slot [`Self::block_first_acquire`] granted, once
    /// the block-first message it covered has been pushed: zenoh's
    /// `block_first_notifier.notify()` after the background push.
    fn block_first_release(&self, priority: crate::qos::Priority) {
        let _ = priority;
    }

    /// [`Self::block_first_acquire`] for a message of one reliability class: the
    /// slot of the link that message leaves by, as upstream keeps one set of
    /// waiters per transport link, the companion's apart from its main link's
    /// (`io/zenoh-transport/src/unicast/universal/tx.rs` @
    /// `if transport_link.block_first_waiters[priority as usize]`). A driver that
    /// WRAPS another must forward this and [`Self::block_first_release_for`].
    fn block_first_acquire_for(
        &self,
        class: Reliability,
        priority: crate::qos::Priority,
        wait_us: u64,
    ) -> bool {
        let _ = class;
        self.block_first_acquire(priority, wait_us)
    }

    /// [`Self::block_first_release`] for the class [`Self::block_first_acquire_for`]
    /// was asked for.
    fn block_first_release_for(&self, class: Reliability, priority: crate::qos::Priority) {
        let _ = class;
        self.block_first_release(priority)
    }

    /// R2924 — give the link's outbound queue the shape its established
    /// session needs ([`TxQueueShape`]): zenoh's pipeline built at
    /// establishment. A driver whose writer drains a bounded queue reshapes
    /// it; a driver with no queue (the MCU sockets) has nothing to shape. A
    /// driver that WRAPS another must forward this.
    fn shape_tx_queue(&self, shape: TxQueueShape) {
        let _ = shape;
    }

    /// Pace the fragments the link writes as `pacer` says, where the `datagram-fragment-pacing`
    /// policy of its established session is on, and answer whether the link keeps frames it must
    /// be told the time for: one that paces, and one that keeps what its socket had no room for
    /// (`multicast-send-hold`), whatever the pacer. A link that paces keeps a fragment that is not
    /// due yet in its own queue, behind which every later frame waits, and writes it once the
    /// session tells it a time at or past its due ([`Self::pace_to`]); a sender waits only while
    /// that queue is full. The default paces nothing: a link whose writer
    /// keeps a clock of its own paces by its own snapshot, and a link that is not a datagram link
    /// has no datagram to pace. A driver that WRAPS another must forward this and the three below.
    #[cfg(feature = "fragment-pacing")]
    fn pace_fragments(&self, pacer: Option<crate::fragment_pacing::FragmentPacer>) -> bool {
        let _ = pacer;
        false
    }

    /// The session's clock reads `now_us` (microseconds): a link that paces its fragments
    /// writes what of its queue has come due by then, and judges the frames handed to it and the
    /// room asked of it after this call at that time.
    #[cfg(feature = "fragment-pacing")]
    fn pace_to(&self, now_us: u64) {
        let _ = now_us;
    }

    /// When the first frame the link keeps is due, on the session's clock in microseconds: `None`
    /// where it keeps none, or where what it keeps waits behind a frame
    /// its session has not handed it yet, whose hand-over tells the link the time. One that waits
    /// for its socket's room alone is due at no time (`due_word::NO_DUE`): a step made once the
    /// socket has room writes it. Asked under what the link's sends are made under, as
    /// [`Self::pace_to`] is: a send moves what the answer is read from.
    #[cfg(feature = "fragment-pacing")]
    fn paced_due_us(&self) -> Option<u64> {
        None
    }

    /// Whether the link keeps a frame [`Self::paced_due_us`] is to be asked of, asked with nothing
    /// held that its sends are made under: a link that several threads send on answers off an atomic
    /// word. The default is of a link one thread reaches.
    #[cfg(feature = "fragment-pacing")]
    fn keeps_paced(&self) -> bool {
        self.paced_due_us().is_some()
    }

    /// Give the link's receive memory the pool its established session keeps
    /// ([`RxPoolShape`]), told beside [`Self::shape_tx_queue`]: upstream makes a link's pool when
    /// its receive task starts on the established transport. A driver whose receive memory is
    /// fixed (a pool the session's arena lends, the MCU sockets) keeps it. A driver that WRAPS
    /// another must forward this.
    fn shape_rx_pool(&self, shape: RxPoolShape) {
        let _ = shape;
    }

    /// The lease the link's established session adopted, the one its peer said, in milliseconds: the
    /// longest a link that waits for its stream to take what it owes may see none of it taken before
    /// it ends as lost, as upstream's link ends once its lease runs out
    /// (`io/zenoh-transport/src/unicast/universal/link.rs` @
    /// `bail!("{link}: expired after {} milliseconds", lease_tracker.timeout().as_millis());`), and
    /// all a peer says of how long it is silent, which a close listens for ([`CloseWait::PeerEnd`]).
    /// A driver that waits for neither has nothing to bound. A driver that WRAPS another must
    /// forward this.
    fn set_lease(&self, lease_ms: u64) {
        let _ = lease_ms;
    }

    /// The link's close listens for nothing of its peer once the peer's stack has every byte
    /// ([`Self::set_lease`]): the link carried nothing its session's program would miss. Told before the
    /// close begins, under the link's send place. A driver whose close listens to no peer has nothing to
    /// leave out. A driver that WRAPS another must forward this.
    #[cfg(feature = "alloc")]
    fn listen_no_more(&self) {}

    /// How long, in milliseconds up to `now_ms` on the session's clock, the link has owed its
    /// stream bytes and seen it take none, counted from the first of these questions that found it
    /// so: naught where it owes nothing or the stream took some since the last. A session that
    /// bounds it (`LINK_TX_NO_PROGRESS_MS`) asks, and none else. The default is a link that owes
    /// nothing between two sends. A driver that WRAPS another must forward this.
    #[cfg(feature = "reader-never-waits")]
    fn takes_nothing_ms(&self, now_ms: u64) -> u32 {
        let _ = now_ms;
        0
    }

    /// Have the link's writer run `hook` whenever it is about to wait with nothing to write,
    /// and answer whether it will: the seam that lets a session stage frames and have the link
    /// pull them when it has room, which is zenoh's transmission pipeline (its writer takes
    /// whatever the producers have staged, so a burst leaves in few large batches and a lone
    /// message leaves at once, with no timer between them).
    ///
    /// The hook is the session's flush of its open batch frames, answering what it found
    /// ([`IdleFlush`]): a writer that is told a producer held a frame backs off for the batching
    /// time limit, as upstream's does. It may take the session's conduit locks and hand frames
    /// to this very link, so the writer calls it holding nothing of its own. The default answers `false`, which keeps the session's frame-per-message
    /// send: a driver that writes synchronously has no writer to ask, and a driver that WRAPS
    /// another must forward this or every session behind it stays unbatched.
    #[cfg(all(feature = "alloc", target_has_atomic = "ptr"))]
    fn set_idle_flush(&self, hook: alloc::sync::Arc<dyn Fn() -> IdleFlush + Send + Sync>) -> bool {
        let _ = hook;
        false
    }

    /// Have the link call `waker` whenever room is made on its outbound queue (its writer took a
    /// frame, or the queue was reshaped or closed), or stop calling the one it has when given
    /// `None`: the notice a sender that HOLDS messages for a full link, in place of waiting
    /// inside the send, needs to go on at once and not on a timer.
    ///
    /// The waker is called on whatever thread made the room, holding nothing the caller can
    /// wait on, so it must do no more than wake a task. A link has one waker: a second call
    /// replaces the first. A driver that is not asked costs the writer one atomic read per
    /// notice and nothing else, so a sender sets the waker while it holds messages and clears
    /// it when it holds none.
    ///
    /// The default is a driver with no queue to fill (the MCU sockets), whose `wait_for_room`
    /// always says there is room and which has nothing to notify. A driver that WRAPS another
    /// must forward this.
    #[cfg(all(feature = "alloc", target_has_atomic = "ptr"))]
    fn watch_room(&self, waker: Option<alloc::sync::Arc<dyn Fn() + Send + Sync>>) {
        let _ = waker;
    }

    /// The session has staged frames for this link that no write carries yet: wake the writer so
    /// it reaches the hook above. Called after a send that left a frame open, so it must cost
    /// next to nothing when the writer is already awake; the default is the driver that has no
    /// writer to wake.
    fn tx_staged(&self) {}

    /// Leave every data frame handed to this link to the link's own writer from now on: no
    /// sender writes on its own thread what it hands over, neither a lone message it flushes at
    /// once nor a datagram as it lands. What a node that sends on behalf of other links (a
    /// router) asks of each link it routes to: its routing thread serves every destination, and
    /// a write made there per destination is a system call per message that no writer batches,
    /// where each link's writer coalesces what it finds. A keepalive is still written from the
    /// thread that sends it, which carries liveness and no data.
    ///
    /// The default is the driver whose senders never write on their own thread. A driver that
    /// WRAPS another must forward this.
    fn tx_writer_only(&self) {}

    /// Everything handed to this link so far is to leave before the Control-priority message
    /// handed to it next, whatever the priorities. The session calls it for a control message
    /// (a declaration, its retraction, an OAM) after it has handed over the data it staged
    /// before it, which is what makes the message a barrier: a retraction that overtook the
    /// puts sent before it would reach the peer ahead of data that still names what it retracts.
    ///
    /// A link that serves its priorities in strict order says so here, by holding the Control
    /// lane back until the frames queued before this call have left. What is queued after that
    /// message leaves after it, whatever its priority: a put must not pass the declaration it is
    /// sent on. Keepalives are unaffected. A driver that WRAPS another must forward this. The default is the driver whose hand-over order is its wire
    /// order, where there is nothing to hold.
    fn tx_fence(&self) {}

    /// Send a transport message that carries no sequence number (the keepalive) so that it
    /// passes whatever the link has queued: at the next frame boundary, ahead of every lane, and
    /// from the calling thread when the link can write from one. Upstream's tx task writes its
    /// keepalive between batches, never behind them
    /// (`io/zenoh-transport/src/unicast/universal/link.rs` @ `fn write_loop`), and a link whose
    /// writer is short of CPU or behind a long lane would otherwise hold it for as long as the
    /// data, which is a peer's lease spent for nothing.
    ///
    /// Only for a message that may overtake queued frames: a Frame or Fragment carries a
    /// sequence number the receiver checks, and reordering one is a lost message.
    ///
    /// On a link that carries a class apart (`Self::carries_apart`), `reliability` names the
    /// carriage the message goes on: the keepalive of that carriage is sent with its class.
    ///
    /// The default is the driver with no queue to pass, where this is the send it always was.
    fn send_urgent(&self, bytes: &[u8], reliability: Reliability) -> LinkSendOutcome {
        self.send_prioritized(bytes, reliability, crate::qos::Priority::Control)
    }

    /// Whether this driver answers [`Self::ms_since_wire_write`], which is to say whether it has
    /// a queue between the hand-over of a frame and the write of its bytes and can tell the two
    /// apart. Constant for the life of the driver, and cheap: the session asks it on every send.
    ///
    /// The default is the driver that writes inline, whose hand-over IS the write.
    ///
    /// This and the three methods after it exist with `link-wire-reports` alone: only a
    /// runtime whose drivers queue their writes or carry a class apart answers them otherwise,
    /// and without the feature the session asks none of them, so a driver of a build without
    /// it cannot answer one the session would not read.
    #[cfg(feature = "link-wire-reports")]
    fn reports_wire_writes(&self) -> bool {
        false
    }

    /// How long ago, in milliseconds, this link last finished putting bytes on its wire; `None`
    /// when it has written nothing yet. Meaningful only where [`Self::reports_wire_writes`]
    /// holds.
    ///
    /// The keepalive emitter asks the line whether it has been idle for a lease interval. The
    /// mark the session sets itself is made when a frame is HANDED to the link, and that is
    /// when it was written only while the link's queue is empty: a link whose writer is
    /// behind holds frames that have not left, and counting them as line activity silences the
    /// keepalive exactly when the peer is hearing nothing. zenoh-pico sets its `_transmitted`
    /// flag where the bytes are written (`src/transport/common/tx.c`), and zenoh resets its
    /// keepalive tracker after `send_batch(..).await` has returned
    /// (`io/zenoh-transport/src/unicast/universal/link.rs` @ `fn write_loop`); this is that
    /// point for a driver with a queue. The answer is an elapsed time and not a timestamp, so
    /// the driver's clock and the session's never have to agree on an epoch.
    ///
    /// A driver that WRAPS another must forward both methods, or the session behind it keeps
    /// marking the hand-over, which overstates the line's activity.
    #[cfg(feature = "link-wire-reports")]
    fn ms_since_wire_write(&self) -> Option<u64> {
        None
    }

    /// Whether frames of `class` leave by a carriage of their own that the peer
    /// leases on its own: a QUIC link's datagram companion, which upstream runs
    /// as a link with its own transmit task and keepalive
    /// (`io/zenoh-transport/src/unicast/universal/transport.rs` @
    /// `associated_link.start_tx(transport, al_consumer, keep_alive);`) and its
    /// own receive lease, whose expiry ends the main link with it
    /// (`io/zenoh-transport/src/unicast/universal/transport.rs` @
    /// `// Associated link must also be closed. run both close calls, return whichever failed first`).
    ///
    /// The session keeps such a carriage alive by its own clock: it reads the
    /// carriage's last write from [`Self::ms_since_wire_write_for`], sends it a
    /// keepalive through [`Self::send_urgent`] with `class`, and does not count
    /// its frames as the link's own line activity. The default is a link with one
    /// carriage. A driver that WRAPS another must forward this.
    #[cfg(feature = "link-wire-reports")]
    fn carries_apart(&self, class: Reliability) -> bool {
        let _ = class;
        false
    }

    /// [`Self::ms_since_wire_write`] of the carriage that frames of `class`
    /// leave by: on a link that carries `class` apart ([`Self::carries_apart`]),
    /// how long ago that carriage last wrote, `None` before its first write.
    /// The default is the link with one carriage. A driver that WRAPS another
    /// must forward this.
    #[cfg(feature = "link-wire-reports")]
    fn ms_since_wire_write_for(&self, class: Reliability) -> Option<u64> {
        let _ = class;
        self.ms_since_wire_write()
    }

    fn open_blocking(&self);

    /// Close the link as its session lets go of it: what it holds is written, its Close behind it,
    /// its stream ends behind that, and the close waits for what `wait` names. A link closed
    /// beside the session's other links is closed on the thread that may read them, each unread for
    /// as long as this takes, so only a link ended alone waits for its peer's end
    /// ([`CloseWait::PeerEnd`]).
    fn close(&self, wait: CloseWait);

    /// The link's peer closed the session, ended its stream or went quiet past its lease, and reads
    /// nothing more: a wait for the link's room ends, and the link's close, when it comes, writes
    /// what its stream takes at once, its Close behind it, and waits for no room
    /// ([`CloseWait::Room`] is then a wait for nothing). A wait for room that never comes
    /// would hold the thread that closes the link, and the session's other links that thread
    /// reads, for the close's whole wait. The provided form is a link whose close waits for
    /// nothing already. A driver that WRAPS another must forward this.
    fn peer_gone(&self) {}

    /// The largest single frame this link can carry, in bytes — the wz
    /// analogue of zenoh-pico's per-link `zl->_mtu` (set by the link's
    /// `_z_get_link_mtu_*` at open, `tcp.c:111` / `serial.c:71`). The
    /// transport TX path bounds its outbound budget by it:
    /// `min(link mtu, negotiated batch)` is the wbuf size pico computes
    /// at `transport/unicast/transport.c:47`, so a message past the
    /// budget fragments to chunks the link can actually emit rather than
    /// being handed a frame the driver can only drop.
    ///
    /// Defaults to [`DEFAULT_LINK_MTU`] (a stream link with no fixed
    /// frame cap — TCP / UDP / the lwIP MCU socket). A frame-bounded
    /// link (serial) overrides this with its real cap; the default's
    /// `min` term is then inert for every unbounded link.
    fn link_mtu(&self) -> usize {
        DEFAULT_LINK_MTU
    }

    /// [`Self::link_mtu`] for the frames of one reliability class. A link that
    /// carries best-effort frames apart from reliable ones (a QUIC link with a
    /// datagram companion: its streams take reliable frames of any size, its
    /// datagrams best-effort frames of a fixed one) answers each class's bound,
    /// and the session sizes, batches and fragments each class's frames by its
    /// own, as upstream sizes the companion link's batches by the companion's
    /// MTU (`io/zenoh-transport/src/unicast/establishment/open.rs` @
    /// `let mtu = state.transport.batch_size.min(best_effort.get_mtu());`).
    ///
    /// The default is the link that carries both classes the same way. A
    /// driver that WRAPS another must forward this.
    fn link_mtu_for(&self, class: Reliability) -> usize {
        let _ = class;
        self.link_mtu()
    }

    /// The largest single frame this link can RECEIVE, in bytes: the bound
    /// the session's own batch advertisement is capped by, so a peer is never
    /// invited to send a batch the link has no room to take. zenoh caps the
    /// advertised batch the same way, `config.batch_size.min(link mtu)` on
    /// both the opening and the accepting side
    /// (`io/zenoh-transport/src/unicast/establishment/open.rs` @
    /// `.min(link_unicast.config.batch.mtu)`,
    /// `io/zenoh-transport/src/unicast/establishment/accept.rs` @
    /// `manager.config.batch_size.min(batch_size::UNICAST).min(mtu)`).
    ///
    /// Distinct from [`Self::link_mtu`], which is the SEND fragment budget:
    /// the tokio UDP link fragments to pico's 1450 but receives a whole
    /// 65507-byte datagram, so advertising its send budget would shrink every
    /// peer's batches for nothing. A link whose receive buffer is the frame
    /// bound (the lwIP session socket's slot, serial's `SERIAL_MTU`) declares
    /// it here; a stream link has no frame bound and inherits
    /// [`DEFAULT_LINK_MTU`], inert against the `u16` advertisement.
    fn link_rx_capacity(&self) -> usize {
        DEFAULT_LINK_MTU
    }

    /// The TCP connection the link runs over, read when the link was made: its
    /// local address's family and the MSS its socket answered. `None`, the
    /// default, for a link over none. The session bounds the batch it
    /// advertises by the MTU its ABI's rule gives the connection
    /// ([`TcpLinkMtu`](crate::session_init_params::TcpLinkMtu)), as zenoh's TCP
    /// and TLS links size their MTU when they are made
    /// (`io/zenoh-links/zenoh-link-tcp/src/unicast.rs` @
    /// `let mss = socket.mss().unwrap_or(mtu as u32) / 2;`). A driver that
    /// wraps another forwards it. Asked by a build that carries such a rule
    /// alone (`tcp-mss-batch`).
    fn tcp_connection(&self) -> Option<crate::session_init_params::TcpConnection> {
        None
    }

    /// Whether this link writes every batch behind the
    /// [`STREAM_BATCH_LENGTH_BYTES`] length, as a streamed link does: the
    /// session then spends that many bytes of the negotiated batch on the length
    /// and sizes its frames to the rest
    /// (`crate::session_actions::SessionLinkActions::batch_envelope_bytes`).
    ///
    /// A driver that frames batches this way MUST answer `true`; answering
    /// `false` lets a frame fill the whole batch, and a zenoh or zenoh-pico
    /// receiver whose buffer is the batch size cannot take it. The default is
    /// the datagram links and the test doubles, which hand the session's frame
    /// to the wire with no length in front of it.
    fn batch_length_prefixed(&self) -> bool {
        false
    }

    /// [`Self::batch_length_prefixed`] for the frames of one reliability class:
    /// a QUIC link with a datagram companion writes its reliable batches behind
    /// the length on its streams and its best-effort batches bare, one to a
    /// datagram, as upstream's companion link is not streamed
    /// (`io/zenoh-transport/src/unicast/establishment/open.rs` @
    /// `is_streamed: best_effort.is_streamed(),`).
    ///
    /// The default is the link that frames both classes the same way. A driver
    /// that WRAPS another must forward this.
    fn batch_length_prefixed_for(&self, class: Reliability) -> bool {
        let _ = class;
        self.batch_length_prefixed()
    }

    /// R311y453 — the LINK-DERIVED SUBJECT of this driver's transport: what the
    /// §5.16 interceptors scope their rules by, or `None` for a driver that
    /// carries no subject at all (the test doubles).
    ///
    /// Resolved ONCE, at link open, and stored — so this is a field read on the
    /// per-message admission path, never a syscall. Returning a reference rather
    /// than an owned [`LinkSubject`] is what makes that true: an owned return
    /// would clone the interface-name vector per message.
    ///
    /// Read here, on the link driver, because it is the only object that knows
    /// its own scheme and its own local address — deriving it from a dial
    /// locator instead would be wrong for an ACCEPTED link, which never had one.
    fn link_subject(&self) -> Option<&LinkSubject> {
        None
    }

    /// The kind of this driver's link: its subject's ([`LinkSubject::kind`]), `None` where the
    /// subject names none. The one fact of the subject every link's placement reads
    /// (`crate::link_facts`), so a driver whose subject is a constant of its kind answers it
    /// without one, and an image that reads nothing else of a subject holds none.
    fn link_kind(&self) -> Option<LinkKind> {
        self.link_subject().and_then(|subject| subject.kind)
    }

    /// The zid the key the PEER PROVED on this link names
    /// ([`crate::credential_identity::zid_from_spki_der`] over its
    /// `SubjectPublicKeyInfo`), or `None` for a link whose peer proved no key
    /// inside a secure channel (decisions D1 and D9 of
    /// `docs/session-lifecycle-intent.md`).
    ///
    /// The one read `crate::session_actions::SessionLinkActions::peer_identity_verified`
    /// makes, on every profile: a value, not a reference, so a driver that
    /// holds its link behind a lock (the reconnect seams) can hand it on, and
    /// the slot profile, which has no `LinkSubject`, can answer it too. The
    /// default reads the subject's `LinkSubject::cert_credential_zid` where
    /// there is one; a stack of the slot profile answers it from its channel.
    fn peer_credential_zid(
        &self,
    ) -> Option<[u8; crate::credential_identity::CREDENTIAL_ZID_BYTES]> {
        #[cfg(feature = "alloc")]
        {
            self.link_subject()
                .and_then(|subject| subject.cert_credential_zid)
        }
        #[cfg(not(feature = "alloc"))]
        {
            None
        }
    }

    /// The ends of this driver's transport and its kind, which the `{src,dst}` locator pair
    /// zenoh's adminspace renders per link (`link_to_json`,
    /// `net/runtime/adminspace.rs:608-613`) is written from, or `None` for a driver that
    /// cannot name them (the test doubles, a datagram link whose peer is not known yet).
    ///
    /// The ends are FACTS the driver holds anyway (its socket's two addresses, or the names of
    /// an addressless link's two ends), lent as they are: the locator text is written by the
    /// reader that reports it, into its own row ([`LinkEnds::write_src`],
    /// [`LinkEnds::endpoints`]), so a build that reports no link writes no locator and a
    /// driver keeps no text beside the addresses it names. The scheme is the kind's
    /// ([`LinkKind::scheme`]), the one table, so the text is a DIALABLE LOCATOR and not a log
    /// word (R311y470).
    fn link_ends(&self) -> Option<LinkEnds<'_>> {
        None
    }

    /// ARCHITECTURE section 9.1, the link's half: LEND the session a buffer to
    /// encode an outbound frame into, so the frame is never built in a place
    /// the link would then have to copy out of.
    ///
    /// The buffer is the LINK's and not the session's because only the link
    /// knows what it needs of one. A stream link frames what it writes (a
    /// length prefix in front) and hands the result to a writer task by
    /// ownership, so its slot carries room for that prefix ([`TxSlotGrant::headroom`])
    /// and the writer is given the slot itself; a DMA link needs the bytes in
    /// memory its controller can read. A session-side arena could not give
    /// either, and a multilink session sends over links with different pools.
    ///
    /// `None` (the default) is "this link lends nothing": the session builds
    /// the frame in a heap `Vec` and calls [`Self::send_prioritized`], which is
    /// what every driver did before this seam existed. It is also the answer of
    /// a link whose slots are all in flight, so the pool running dry is a
    /// fallback to the heap and never an error.
    ///
    /// `want` is the most the message can need, not its length: the codec's worst
    /// case for it, the capacity the heap path would reserve (for a handshake
    /// message sent lend-only, `handshake_encode::HANDSHAKE_LEND_WANT`),
    /// and so far past any ordinary frame. A link lends a slot of UP TO `want`
    /// bytes and need not be able to hold it: the session writes the message
    /// into the slot once and hands [`Self::tx_slot_send`] the length it wrote. A
    /// frame that turns out not to fit the slot is given back and encoded again on
    /// the heap, or, on the lend-only profile, refused. So a link with one slot
    /// size lends it whatever `want` says, and a link with several size classes
    /// may pick by it; one a lend-only session writes to answers `None` only when
    /// it has no slot free, since there that answer refuses the message.
    ///
    /// A granted slot is the session's alone until it is passed to exactly one
    /// of [`Self::tx_slot_send`] or [`Self::tx_slot_abort`]. A driver that
    /// WRAPS another must forward all four slot methods, as it does
    /// `send_prioritized`.
    ///
    /// Kept for the tokio engine's drivers, which lend through it and
    /// [`Self::tx_slot_storage`]; a cooperative driver answers [`Self::tx_lend`] alone. Both go
    /// with the tokio engine (`docs/design/tokio-engine-exit.md`, T9).
    fn tx_slot_acquire(&self, want: usize, priority: crate::qos::Priority) -> Option<TxSlotGrant> {
        let _ = (want, priority);
        None
    }

    /// The memory of a slot [`Self::tx_slot_acquire`] granted: its first byte and
    /// its whole length (the headroom is the first part of it). A raw pointer
    /// and not a slice, because the slot is shared memory a controller or a
    /// writer task will read once it is sent, and handing out a `&mut [u8]`
    /// from `&self` is the aliasing a lend must not pretend away; the session
    /// builds its slice in [`crate::tx_lease::TxLease`], where the exclusivity
    /// this contract states is the SAFETY argument.
    ///
    /// Valid only between the grant and the slot's send or abort. A driver that
    /// grants nothing is never asked, and answers a null pointer.
    fn tx_slot_storage(&self, slot: TxSlot) -> (*mut u8, usize) {
        let _ = slot;
        (core::ptr::null_mut(), 0)
    }

    /// The slot the session writes a frame of up to `want` bytes in, with its memory: what the
    /// session asks, once, where it lends a slot. Its memory is the session's alone, as a grant's
    /// is, until the slot is passed to exactly one of [`Self::tx_slot_send`] or
    /// [`Self::tx_slot_abort`]; it is not null, and the headroom lies in it.
    ///
    /// The default is [`Self::tx_slot_acquire`] and [`Self::tx_slot_storage`] asked in turn,
    /// and a grant whose memory is none a frame can be written in handed back
    /// ([`TxLent::of`]), so a driver that implements those two, or forwards them to one it wraps,
    /// lends through this unchanged. A driver that keeps its slots' memory itself answers in one
    /// step what it lends, as every cooperative driver does; the default goes with the tokio
    /// engine's drivers.
    fn tx_lend(&self, want: usize, priority: crate::qos::Priority) -> Option<TxLent> {
        TxLent::of(self, self.tx_slot_acquire(want, priority)?)
    }

    /// [`Self::tx_lend`] of a frame whose room its sender holds a promise of
    /// (`Self::try_reserve_rooms_for`), asked under that promise: a link whose promises hold
    /// room back from its other lends lends it here, and answers [`Self::tx_lend`], which every
    /// other frame of the session is lent by, its KeepAlive among them, past the room promised.
    ///
    /// The default is [`Self::tx_lend`]: a link whose promises are trivial has no room held back.
    /// A driver that WRAPS another must forward this, or a promised frame behind the wrapper is
    /// lent past its own promise and refused.
    #[cfg(feature = "room-promises")]
    fn tx_lend_promised(&self, want: usize, priority: crate::qos::Priority) -> Option<TxLent> {
        self.tx_lend(want, priority)
    }

    /// Send `len` bytes of a granted slot, starting `start` bytes in (the
    /// headroom the grant named, where the frame begins): the bytes the session
    /// wrote, however far short of the `want` the slot was asked for. Take the slot: it
    /// is the link's from this call on, and returns to the pool once the bytes
    /// are written. The outcome is [`Self::send_prioritized`]'s.
    ///
    /// A driver that grants nothing is never asked; its answer is a drop.
    fn tx_slot_send(
        &self,
        slot: TxSlot,
        start: usize,
        len: usize,
        reliability: Reliability,
        priority: crate::qos::Priority,
    ) -> LinkSendOutcome {
        let _ = (slot, start, len, reliability, priority);
        LinkSendOutcome::Dropped(LinkDropCause::WriterGone)
    }

    /// [`Self::tx_slot_send`] of a frame that carries `carried`, which a link that answers a frame
    /// sent before its wire took it counts where it drops the frame unwritten
    /// ([`Self::take_unwritten`]). The default is a link that keeps no such count.
    fn tx_slot_send_carrying(
        &self,
        slot: TxSlot,
        start: usize,
        len: usize,
        reliability: Reliability,
        priority: crate::qos::Priority,
        carried: Carried,
    ) -> LinkSendOutcome {
        let _ = carried;
        self.tx_slot_send(slot, start, len, reliability, priority)
    }

    /// The frames this link answered sent and its wire never took, dropped as the link ended or gave
    /// up on its wire, and what they carried, since this was last asked: asked of a link that
    /// writes nothing more, it drops what it holds unwritten first. So does one its session has
    /// `given_up`, which is given no further step to write it in. The default is a link that
    /// answers a frame sent once its wire took it, or that keeps no count.
    #[cfg(feature = "link-loss-count")]
    fn take_unwritten(&self, given_up: bool) -> LostFrames {
        let _ = given_up;
        LostFrames::NONE
    }

    /// What the link's stream took and the peer's host had not acknowledged as the link closed, at the
    /// limit of its close or behind a peer that ended the stream or fell silent first, since this was last
    /// asked: none, too, where the peer's host has every byte. The default is a link whose close waits for
    /// no peer.
    #[cfg(feature = "link-loss-count")]
    fn take_unacknowledged(&self) -> Unacknowledged {
        Unacknowledged::NONE
    }

    /// [`Self::tx_slot_send_carrying`] of a frame its sender can keep: `None` where the link cannot begin a
    /// frame now, as a stream link still writing the rest of an earlier one and a datagram link whose
    /// socket has no room cannot, and
    /// `slot` still the sender's, to offer again or give back; otherwise what
    /// `tx_slot_send` answers, the slot taken. A send place offers its batch through this and
    /// keeps a batch the link answers `None` for (`crate::send_place::SendPlace::offer_held`).
    ///
    /// The default begins every frame: a link that writes each frame whole, or queues it, has
    /// no frame of its own to finish first.
    fn tx_offer(
        &self,
        slot: TxSlot,
        start: usize,
        len: usize,
        reliability: Reliability,
        priority: crate::qos::Priority,
        carried: Carried,
    ) -> Option<LinkSendOutcome> {
        Some(self.tx_slot_send_carrying(slot, start, len, reliability, priority, carried))
    }

    /// [`Self::send_prioritized`] of a frame its sender can keep, handed over as bytes: `None`
    /// where the link has no slot to copy it into or cannot begin it now, nothing of `bytes`
    /// taken, for the sender to offer again; otherwise what `send_prioritized` answers. A send
    /// place offers through this a batch it built in a buffer of its own, and keeps one the link
    /// answers `None` for, as it keeps a lent batch [`Self::tx_offer`] answers `None` for.
    ///
    /// The default takes every frame: a link that queues bytes, or writes them whole, has no
    /// frame of its own to finish first.
    fn tx_offer_copied(
        &self,
        bytes: &[u8],
        reliability: Reliability,
        priority: crate::qos::Priority,
        carried: Carried,
    ) -> Option<LinkSendOutcome> {
        let _ = carried;
        Some(self.send_prioritized(bytes, reliability, priority))
    }

    /// Write `close`, a bare Close of this link, as the link's last write: behind every frame the
    /// link holds and every batch a send place keeps for it ([`Self::tx_kept_none`]). A link
    /// whose storage has no room for it once what it holds is written as far as its wire takes it
    /// writes none: a wire that takes nothing is the unresponsive link upstream writes no Close on
    /// (`io/zenoh-transport/src/unicast/universal/tx.rs` @
    /// `// Do not enqueue a Close frame on an unresponsive pipeline:`). Storage
    /// whose every record (`tx_ring::RING_RECORDS`) holds a frame its wire has yet to take has no
    /// room behind them: where the build's sessions tell their end (`close-tells-peers` of the
    /// engine), the link's close writes the Close once those frames are written, if the wire takes
    /// them before the close gives up.
    /// Upstream's Close leaves behind every batch staged before it, the more urgent conduits' too:
    /// its transmit pipeline pulls the most urgent conduit that holds a batch first, and the Close
    /// waits in the least urgent
    /// (`io/zenoh-transport/src/common/pipeline.rs` @ `while let Some(prio) = self.status.get_pending() {`).
    /// `at_once` marks a link taken down at once.
    ///
    /// The default queues it at the lowest priority, or, `at_once`, ahead of what the link has
    /// queued ([`Self::send_urgent`]): a link that writes each frame whole has nothing of its
    /// own to finish first.
    fn tx_last(&self, close: &[u8], reliability: Reliability, at_once: bool) -> LinkSendOutcome {
        if at_once {
            self.send_urgent(close, reliability)
        } else {
            self.send_prioritized(close, reliability, crate::qos::Priority::Background)
        }
    }

    /// No send place keeps a batch for this link now: what the link held back to write last
    /// ([`Self::tx_last`]) may go. Told by the walk that offers the kept batches again once it
    /// leaves none kept. The default holds nothing back.
    fn tx_kept_none(&self) {}

    /// Whether a frame the session handed back waits behind a slot it still holds: the link writes
    /// its frames in the order it lent their slots, so what is behind a batch a window keeps open
    /// leaves only once that batch does. A sender whose frame may not wait for another conduit's
    /// window asks, and sends that batch. The default has no such order.
    #[cfg(wz_bands_share_ring)]
    fn tx_held_back(&self) -> bool {
        false
    }

    /// Whether the link is written on the one thread a program steps its session on
    /// (`app-link`), so that a message another thread sends waits for a step
    /// ([`Self::left_to_step`]). The default is a link any thread writes.
    #[cfg(feature = "app-link")]
    fn is_stepped(&self) -> bool {
        false
    }

    /// Whether a message of the calling thread's waits for the program's next step, asked before it
    /// is written of a link that is stepped ([`Self::is_stepped`]): the link then says that it owes
    /// a write until that step made it ([`Self::step_writes`]).
    #[cfg(feature = "app-link")]
    fn left_to_step(&self) -> bool {
        false
    }

    /// The program's step writes what the link was left ([`Self::left_to_step`]), as far as the
    /// program takes it now.
    #[cfg(feature = "app-link")]
    fn step_writes(&self) {}

    /// Whether the link ended as a send waited in it for room, or for what that send had begun,
    /// asked by that send's owner once the send failed and forgotten as it is answered: such a send
    /// is one its link failed, where one made as the link had ended is one more made after its
    /// end. The default is a link no send waits in.
    fn ended_a_wait(&self) -> bool {
        false
    }

    /// Why the link writes nothing more, as whichever of its holders met its failure found it: known
    /// before the session is told of the link's end, which its next receive tells. Unstated while the
    /// link stands. The default knows of no failure.
    #[cfg(feature = "call-cause")]
    fn failed_for(&self) -> LinkCause {
        LinkCause::UNSTATED
    }

    /// Whether the rest of a frame its stream took in part waits in the link for the session to
    /// write it on, as its read does once the stream has room, and any send of the link before its
    /// own frame: the peer can use no byte of that frame yet, so it is no speech in its keep-alive
    /// tick. None of a link that writes nothing more. The default is a link that leaves none to the
    /// session.
    fn leaves_rest(&self) -> bool {
        false
    }

    /// Give a granted slot back unsent: the frame did not fit, or the session
    /// is unwinding. The slot returns to the pool as it is.
    fn tx_slot_abort(&self, slot: TxSlot) {
        let _ = slot;
    }

    /// Whether a slot the session holds past the call that took it (a batch frame left open
    /// across messages) leaves the link's slots for the session's other links: `false` from a
    /// link whose slots come from a pool its session's links share and which has none free
    /// besides, so the session sends the frame now rather than keep it, and a link that asks for
    /// a slot always finds one. The default is a link whose slots are its own.
    fn tx_slot_spare(&self) -> bool {
        true
    }

    /// Whether a slot would be lent now as far as the link's pool goes: `false` from a link whose
    /// slots come from a pool its session's links share, which holds none, and every slot of which
    /// another link holds for a frame its stream has not finished. Then no wait on this link's own
    /// stack gives it room; the session's other links' steps do. The default is a link whose slots
    /// are its own.
    fn tx_slot_claimable(&self) -> bool {
        true
    }

    /// Let the frames handed over from now on take the slot the link keeps for the frames its
    /// peer waits on, or stop letting them, and answer whether they were let before: what the
    /// session's owner sets around such a frame (a query's `Final`) and restores after it. A
    /// link whose slots are its own keeps none, and the default answers `false` and keeps
    /// nothing; a frame of the control priority may take it whatever this says.
    fn tx_reserve(&self, on: bool) -> bool {
        let _ = on;
        false
    }

    /// Reserve the link's next record for a batch of up to `want` bytes on `priority`, its room
    /// waited for as `wait` says: the answer to the room, and the record where that is
    /// [`LinkRoom::Free`] and the link has one to lend. With no `wait` the room is not asked (the
    /// sender holds it, or asked it already) and the answer is free. The record is the send place's until it is
    /// passed to exactly one of [`Self::ring_commit`] or [`Self::ring_abort`], until the link takes it
    /// where it is offered (`Self::ring_offer`), or until the link
    /// goes, which takes a record still out with it, and the place writes
    /// its bytes where they lie ([`RingRecord::bytes_mut`]; `docs/design/link-tx-ring.md`
    /// section 4.2).
    ///
    /// The default is [`Self::wait_for_room_lent`] and then [`Self::tx_lend`], a slot lent with
    /// an answer other than `Free` handed back: a driver that lends slots, or forwards them to
    /// one it wraps, reserves through this unchanged.
    fn ring_reserve(
        &self,
        want: usize,
        reliability: Reliability,
        priority: crate::qos::Priority,
        wait: Option<RoomWait>,
    ) -> (RoomAnswer, Option<RingRecord>) {
        let (answer, lent) = match wait {
            Some(wait) => self.wait_for_room_lent(reliability, priority, wait),
            None => (RoomAnswer::at_once(LinkRoom::Free), None),
        };
        if answer.room != LinkRoom::Free {
            if let Some(lent) = lent {
                self.tx_slot_abort(lent.grant.slot);
            }
            return (answer, None);
        }
        let lent = lent.or_else(|| self.tx_lend(want, priority));
        // SAFETY: this driver lent the slot with its room or just now, and it is neither sent nor
        // aborted; a driver's lend names memory its headroom lies in (`BoxedLinkDriver::tx_lend`).
        (answer, lent.map(|lent| unsafe { RingRecord::of(lent) }))
    }

    /// Hand the link the first `len` bytes written in `record` ([`RingRecord::bytes_mut`]), the
    /// record the link's from this call on. The outcome is [`Self::tx_slot_send`]'s.
    ///
    /// The default sends the slot the record was lent as, from its headroom.
    fn ring_commit(
        &self,
        record: RingRecord,
        len: usize,
        reliability: Reliability,
        priority: crate::qos::Priority,
    ) -> LinkSendOutcome {
        let grant = record.lent.grant;
        self.tx_slot_send_carrying(
            grant.slot,
            grant.headroom,
            len,
            reliability,
            priority,
            record.carried,
        )
    }

    /// [`Self::ring_commit`] in a build whose places may keep a batch: one its place `keeps` is handed
    /// over as [`Self::tx_offer`] of a slot is, `None` where the link has no room for it, the record
    /// still the place's.
    ///
    /// One a window filled (`parks`) may wait in the link's ring for the batches behind it: a link
    /// whose ring holds several batches leaves it there unwritten while it has room for another, and
    /// writes what it holds in one write once it has not, or once a frame that may not wait is
    /// committed behind it. The default hands over the slot the record was lent as, whichever it is.
    #[cfg(wz_ring_offers)]
    fn ring_offer(
        &self,
        record: &RingRecord,
        len: usize,
        reliability: Reliability,
        priority: crate::qos::Priority,
        parks: bool,
        keeps: bool,
    ) -> Option<LinkSendOutcome> {
        let _ = parks;
        let (slot, start, carried) = (
            record.lent.grant.slot,
            record.lent.grant.headroom,
            record.carried,
        );
        if keeps {
            return self.tx_offer(slot, start, len, reliability, priority, carried);
        }
        Some(self.tx_slot_send_carrying(slot, start, len, reliability, priority, carried))
    }

    /// Let the frames a send place hands over next wait `wait_us` at most between them for the room
    /// the link refuses them, in the hand-over, as the ask of a frame's own room lets that frame
    /// ([`Self::wait_for_room`]): what the last ones left of what they were let, or `None` of a link
    /// whose hand-over waits for no room, the default.
    #[cfg(wz_batches_wait)]
    fn let_wait(&self, wait_us: u64) -> Option<u64> {
        let _ = wait_us;
        None
    }

    /// Give `record` back unwritten: the batch was let go, or the session is unwinding.
    ///
    /// The default aborts the slot the record was lent as.
    fn ring_abort(&self, record: RingRecord) {
        self.tx_slot_abort(record.lent.grant.slot);
    }
}

/// What a frame handed to its link carries of the session's, for the link to count where it answered
/// the frame sent and drops it unwritten all the same ([`BoxedLinkDriver::take_unwritten`]), and for
/// its session to charge as a drop where the link refused it. Nothing in a build that counts
/// neither (`link-loss-count`, `transport-stats`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Carried {
    /// How many messages, and how many of them are data where the build tells them apart.
    // One array and not a field each: a call takes it in one register, and it is handed down every
    // send to the link.
    #[cfg(wz_place_loss)]
    counts: [u16; Self::COUNTS],
}

impl Carried {
    #[cfg(wz_place_loss)]
    const COUNTS: usize = 1 + cfg!(feature = "link-loss-detail") as usize;

    /// The counts of a frame of `messages`, none of them data.
    #[cfg(wz_place_loss)]
    const fn counted(messages: u16) -> Self {
        let mut counts = [0; Self::COUNTS];
        counts[0] = messages;
        Self { counts }
    }

    /// Nothing of a message: a KeepAlive's, a Close's, a handshake message's, which no count of what
    /// the session lost holds.
    pub const NONE: Self = Self {
        #[cfg(wz_place_loss)]
        counts: [0; Self::COUNTS],
    };

    /// A frame its sender answers for as lost: neither it nor what it carries is the link's to
    /// count.
    #[cfg(feature = "link-loss-count")]
    pub const ANSWERED: Self = Self::counted(u16::MAX);

    /// No message the link counts, in a frame that is one of the session's all the same: the stop of a
    /// chain's.
    #[cfg(wz_place_loss)]
    const NO_MESSAGE: u16 = u16::MAX - 1;

    /// The first count that says a place in a chain and its priority ([`Self::of_chain`]) and not a
    /// number of messages.
    #[cfg(wz_place_loss)]
    const CHAIN: u16 = Self::NO_MESSAGE - 3 * Self::PRIORITIES;

    #[cfg(wz_place_loss)]
    const PRIORITIES: u16 = crate::qos::Priority::NUM as u16;

    /// `messages` network messages whole: no batch holds as many as bound the count.
    #[cfg(wz_place_loss)]
    pub const fn messages(messages: u32) -> Self {
        const MOST: u32 = Carried::CHAIN as u32 - 1;
        Self::counted(match messages {
            0 => Self::NO_MESSAGE,
            1..MOST => messages as u16,
            _ => MOST as u16,
        })
    }

    /// Whether the frame is the stop of a chain: one that carries no message, whose refusal by its
    /// link is no message dropped.
    #[cfg(all(feature = "transport-stats", any(wz_emits_bytes, wz_ring_place)))]
    pub(crate) const fn is_stop(self) -> bool {
        self.counts[0] == Self::NO_MESSAGE
    }

    /// The fragment at `place` of a chain sent at `priority`, which a send place cuts.
    #[cfg(all(
        wz_place_loss,
        any(
            test,
            all(
                feature = "storage-profile",
                any(feature = "session-multicast", feature = "session-unicast")
            )
        )
    ))]
    pub(crate) const fn fragment(place: ChainPlace, priority: crate::qos::Priority) -> Self {
        let places = (place as u16).wrapping_mul(Self::PRIORITIES);
        let at = places.wrapping_add(priority.wire_byte() as u16);
        Self::counted(Self::CHAIN.wrapping_add(at))
    }

    /// Of a fragment, its place in its chain and the priority of it, which no two chains leave by at
    /// once: a send place writes one chain to its end, or cuts it, before the next.
    #[cfg(feature = "link-loss-count")]
    fn of_chain(self) -> Option<(ChainPlace, u16)> {
        let at = (self.counts[0].checked_sub(Self::CHAIN))
            .filter(|_| self.counts[0] < Self::NO_MESSAGE)?;
        let place = match at / Self::PRIORITIES {
            0 => ChainPlace::First,
            1 => ChainPlace::Later,
            _ => ChainPlace::Last,
        };
        Some((place, at % Self::PRIORITIES))
    }

    /// Whether the bytes left of a frame that carries this are a message's the link counts, `behind`
    /// being what the frames behind it carry, oldest first. A fragment's are its message's, which its
    /// chain's last counts: of a chain whose last is not there, cut or never written, the message is
    /// its sender's to count, and with it what is left of its fragments.
    #[cfg(feature = "link-loss-count")]
    fn is_counted(self, behind: impl IntoIterator<Item = Self>) -> bool {
        match self.of_chain() {
            None => self.counts[0] != Self::NO_MESSAGE,
            Some((ChainPlace::Last, _)) => true,
            Some((_, priority)) => behind
                .into_iter()
                .filter_map(Self::of_chain)
                .find(|&(place, of)| of == priority && place != ChainPlace::Later)
                .is_some_and(|(place, _)| place == ChainPlace::Last),
        }
    }

    /// The same, `framed_data` of its messages data ([`LostFrames::framed_data`]).
    #[cfg(feature = "link-loss-detail")]
    pub const fn of_data(mut self, framed_data: u32) -> Self {
        const MOST: u32 = u16::MAX as u32;
        self.counts[1] = if framed_data < MOST {
            framed_data
        } else {
            MOST
        } as u16;
        self
    }
}

/// Where a fragment stands in its chain ([`Carried::fragment`]).
#[cfg(wz_place_loss)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ChainPlace {
    /// It begins the chain, and more follow it.
    First,
    /// It follows another and ends no message: more follow it, or its chain lost one before it, whose
    /// message is counted as this one leaves.
    Later,
    /// It ends the chain, and with it its message.
    Last,
}

/// What a link answered sent and dropped unwritten ([`BoxedLinkDriver::take_unwritten`]).
#[cfg(feature = "link-loss-count")]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LostFrames {
    /// The frames that carried messages or a part of one, one the wire took part of among them.
    pub frames: u32,
    /// The network messages they carried.
    pub messages: u32,
    /// The bytes of those messages the wire never took, their framing among them: none of a part of a
    /// message that is not counted here.
    pub bytes: u64,
    /// How many of them are data, not a declaration or an interest.
    #[cfg(feature = "link-loss-detail")]
    pub framed_data: u32,
}

#[cfg(feature = "link-loss-count")]
impl LostFrames {
    /// Nothing.
    pub const NONE: Self = Self {
        frames: 0,
        messages: 0,
        bytes: 0,
        #[cfg(feature = "link-loss-detail")]
        framed_data: 0,
    };

    /// One frame more, which carried `carried` and of which `left` bytes were not written, unless its
    /// sender answers for it or it carried nothing of a message. `behind` is what the frames still held
    /// behind it carry, oldest first ([`Carried::is_counted`]).
    pub(crate) fn add(
        &mut self,
        carried: Carried,
        left: usize,
        behind: impl IntoIterator<Item = Carried>,
    ) {
        if carried == Carried::ANSWERED || carried == Carried::NONE {
            return;
        }
        let messages = match carried.of_chain() {
            Some((place, _)) => u32::from(place == ChainPlace::Last),
            None if carried.counts[0] == Carried::NO_MESSAGE => 0,
            None => u32::from(carried.counts[0]),
        };
        self.frames = self.frames.saturating_add(1);
        self.messages = self.messages.saturating_add(messages);
        if carried.is_counted(behind) {
            self.bytes = self.bytes.saturating_add(left as u64);
        }
        #[cfg(feature = "link-loss-detail")]
        {
            self.framed_data = self
                .framed_data
                .saturating_add(u32::from(carried.counts[1]));
        }
    }
}

/// The messages a session answered as sent that never left it, a declaration and a query's Final each
/// one of them, and their bytes: what the log says of a link as it ends
/// ([`crate::transport_tx::LinkTx::take_never_left`]).
#[cfg(feature = "link-loss-count")]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct NeverLeft {
    /// How many messages, counted for each link one was for.
    pub messages: u32,
    /// Their bytes on the wire: with their frames where they were framed, else the messages' own.
    pub bytes: u64,
    /// What did leave, of the links that closed before their peers' hosts acknowledged it
    /// ([`BoxedLinkDriver::take_unacknowledged`]).
    pub unacknowledged: Unacknowledged,
}

#[cfg(feature = "link-loss-count")]
impl NeverLeft {
    /// `more` beside it.
    pub fn add(&mut self, more: Self) {
        self.messages = self.messages.saturating_add(more.messages);
        self.bytes = self.bytes.saturating_add(more.bytes);
        self.unacknowledged.add(more.unacknowledged);
    }
}

/// What the streams of closed links took and their peers' hosts had not acknowledged as each link closed:
/// at the close's limit, where the peer lived then, or as the peer ended the stream or fell silent first,
/// which is told of where the stack counts it. An acknowledgement is the host's: what its program read of it only
/// the end of its stream tells, and what it did not acknowledge may reach it yet. One word: the bytes, and
/// two marks above them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Unacknowledged(u32);

impl Unacknowledged {
    /// Each peer's host has every byte it was sent.
    pub const NONE: Self = Self(0);

    /// A link's stack holds some, or may, and counts none.
    pub const UNCOUNTED: Self = Self(1 << 30);

    /// [`Self::UNCOUNTED`] of a link whose peer lived as it closed, of which alone it is said that nothing
    /// tells: a stack that counts none would have it said of every link.
    pub const UNTOLD: Self = Self(3 << 30);

    /// The most bytes it says: any more are said as these.
    const MOST: u32 = Self::UNCOUNTED.0 - 1;

    /// `bytes` a link's stack counts.
    pub const fn of(bytes: u32) -> Self {
        Self(if bytes > Self::MOST {
            Self::MOST
        } else {
            bytes
        })
    }

    /// How many bytes, of the links whose stack counts them.
    pub const fn bytes(self) -> u32 {
        self.0 & Self::MOST
    }

    /// Whether the stack of one of the links counts none ([`Self::UNCOUNTED`]).
    pub const fn uncounted(self) -> bool {
        self.0 & Self::UNCOUNTED.0 != 0
    }

    /// Whether the stack of a link whose peer lived counts none ([`Self::UNTOLD`]).
    pub const fn untold(self) -> bool {
        self.0 >= Self::UNTOLD.0
    }

    /// Whether there is nothing of it to say: no byte counted, and no peer that lived of which nothing tells.
    pub const fn is_unsaid(self) -> bool {
        self.bytes() == 0 && !self.untold()
    }

    /// The word of it, which [`Self::from_word`] reads back.
    pub const fn to_word(self) -> u32 {
        self.0
    }

    /// What `word` keeps of it ([`Self::to_word`]).
    pub const fn from_word(word: u32) -> Self {
        Self(word)
    }

    /// `more` beside it.
    pub fn add(&mut self, more: Self) {
        let bytes = Self::of(self.bytes().saturating_add(more.bytes()));
        *self = Self(bytes.0 | (self.0 | more.0) & Self::UNTOLD.0);
    }
}

/// The one line the log has of what the close of links left: what never left this end, what left it and
/// the peer's host did not acknowledge, and, of a peer such a thing is said of, that its program may not
/// have read the rest. Lost it calls none of it, which this end cannot tell of what left.
#[derive(Debug, Clone, Copy)]
pub struct CloseLeft {
    /// How many messages or frames, answered as sent, never left.
    pub never_left: u64,
    /// Which of the two they are, by the word for them.
    pub of: &'static str,
    /// Their bytes, those that were counted: none of a declaration no one could write.
    pub bytes: u64,
    /// Whether they stayed behind in the close of their session, whatever ended its wait for them, and not
    /// at the end of a link under a session that stands.
    pub session_closed: bool,
    /// What did leave.
    pub unacknowledged: Unacknowledged,
}

impl CloseLeft {
    /// Whether there is nothing to say: all that was sent left, and no peer's host is known to lack any of
    /// it.
    pub fn is_none(&self) -> bool {
        self.never_left == 0 && self.unacknowledged.is_unsaid()
    }
}

impl core::fmt::Display for CloseLeft {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        let Self {
            never_left,
            of,
            bytes,
            session_closed,
            unacknowledged,
        } = *self;
        if never_left != 0 {
            write!(f, "{never_left} {of}")?;
            // No message is of no byte, so none counted says that none could be.
            if bytes != 0 {
                write!(f, " of {bytes} bytes")?;
            }
            write!(
                f,
                ", taken to be sent, never left: {} ended first",
                if session_closed {
                    "the close of their session"
                } else {
                    "their link"
                }
            )?;
        }
        if unacknowledged.is_unsaid() {
            return Ok(());
        }
        if never_left != 0 {
            f.write_str("; ")?;
        }
        if unacknowledged.bytes() != 0 {
            write!(
                f,
                "{} bytes the stream took were not acknowledged by the peer's host before the link \
                 closed: whether they reach it is not known; ",
                unacknowledged.bytes()
            )?;
        }
        if unacknowledged.untold() {
            f.write_str(
                "nothing tells what the peer's host had acknowledged before the link closed; ",
            )?;
        }
        f.write_str("what it did acknowledge, its program may not have read")
    }
}

/// The name of one outbound slot a link lent: the `slot_id` of ARCHITECTURE
/// section 9.1. An index the link understands and nobody else interprets.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TxSlot(pub u32);

/// What [`BoxedLinkDriver::tx_slot_acquire`] grants: the slot, and how many
/// bytes at its front belong to the link (its stream framing). The frame the
/// session encodes starts at `headroom`; the link writes into the front part
/// itself when it takes the slot.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TxSlotGrant {
    /// The lent slot.
    pub slot: TxSlot,
    /// Bytes reserved at the front of the slot for the link's own framing.
    pub headroom: usize,
}

/// A slot a link lent with its memory ([`BoxedLinkDriver::tx_lend`]): the grant, the slot's first
/// byte and its whole length, the headroom included. A raw pointer, for the reason
/// [`BoxedLinkDriver::tx_slot_storage`] answers one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TxLent {
    /// The slot, and the headroom in front of the frame.
    pub grant: TxSlotGrant,
    /// The slot's first byte: the headroom's.
    pub base: *mut u8,
    /// The slot's length, the headroom included.
    pub len: usize,
}

impl TxLent {
    /// `grant`'s memory, as `driver` names it ([`BoxedLinkDriver::tx_slot_storage`]): `None`,
    /// the slot handed back, where it names none a frame can be written in (a null pointer, or a
    /// headroom past the slot), so a driver that misbehaves costs a frame and never leaks a slot.
    pub fn of<D: BoxedLinkDriver + ?Sized>(driver: &D, grant: TxSlotGrant) -> Option<Self> {
        let (base, len) = driver.tx_slot_storage(grant.slot);
        if base.is_null() || grant.headroom > len {
            driver.tx_slot_abort(grant.slot);
            return None;
        }
        Some(Self { grant, base, len })
    }
}

/// The record a link reserved for its session's send place with its room
/// ([`BoxedLinkDriver::ring_reserve`]): its bytes, which the place writes where they lie, and
/// what the place hands back to commit it or give it back. It names the slot the link lent the
/// record as; a driver that keeps its one record itself reads nothing else of it. Neither copied
/// nor cloned: the one value is the one writer of the bytes, and the commit or the abort takes it.
#[derive(Debug, PartialEq, Eq)]
pub struct RingRecord {
    lent: TxLent,
    /// What the frame written in it carries.
    carried: Carried,
}

// SAFETY: a record's memory is the session's alone from its reservation until it is committed or
// given back (both take it by value), as a lent slot's is (`crate::tx_lease::OpenSlot`), and is
// reached only through its link by the one sender that holds the record, so moving the record to
// another thread moves no access anyone else holds.
unsafe impl Send for RingRecord {}

impl RingRecord {
    /// The record `lent` is, as a driver that lends slots reserves it.
    ///
    /// # Safety
    ///
    /// The driver the record goes back to lent `lent` ([`BoxedLinkDriver::tx_lend`] or
    /// [`BoxedLinkDriver::wait_for_room_lent`]), and the slot has been neither sent nor aborted
    /// since: its `len` bytes from `base` are then the session's alone until the record is
    /// committed or given back, as a lent slot's are (`crate::tx_lease::TxLease::lent`), and its
    /// headroom lies within them.
    pub const unsafe fn of(lent: TxLent) -> Self {
        Self {
            lent,
            carried: Carried::NONE,
        }
    }

    /// The frame written in the record carries `carried`.
    #[cfg(wz_place_loss)]
    pub const fn carry(&mut self, carried: Carried) {
        self.carried = carried;
    }

    /// What the frame written in the record carries.
    pub const fn carried(&self) -> Carried {
        self.carried
    }

    /// The slot the record was lent as.
    pub const fn lent(&self) -> TxLent {
        self.lent
    }

    /// The bytes a batch may take in the record: its length past the link's headroom.
    pub const fn room(&self) -> usize {
        self.lent.len.saturating_sub(self.lent.grant.headroom)
    }

    /// The slot the record names on its link.
    pub const fn slot(&self) -> TxSlot {
        self.lent.grant.slot
    }

    /// The bytes a batch may take in the record, past the link's headroom: [`Self::room`] of them.
    pub fn bytes_mut(&mut self) -> &mut [u8] {
        let lent = self.lent;
        // SAFETY: the slot's `len` bytes from `base` are the record's alone until it is committed
        // or given back, both of which take it by value, and the borrow of the one value ends
        // first; the headroom and the room past it lie within them (`Self::of`).
        unsafe { core::slice::from_raw_parts_mut(lent.base.add(lent.grant.headroom), self.room()) }
    }

    /// The bytes of [`Self::bytes_mut`], read.
    pub fn bytes(&self) -> &[u8] {
        let lent = self.lent;
        // SAFETY: as `Self::bytes_mut`.
        unsafe { core::slice::from_raw_parts(lent.base.add(lent.grant.headroom), self.room()) }
    }

    /// The record held to `room` bytes past the headroom, where it is longer: a batch asked of
    /// that many writes no further.
    #[must_use]
    pub const fn held_to(mut self, room: usize) -> Self {
        if room < self.room() {
            self.lent.len = self.lent.grant.headroom.saturating_add(room);
        }
        self
    }
}

/// The TX conduits a session holds a batch open on at once: one for each priority where the build
/// carries QoS conduits (`transport-qos`), one otherwise.
#[cfg(feature = "transport-qos")]
pub const SESSION_TX_CONDUITS: usize = crate::qos::Priority::NUM;
/// The TX conduits a session holds a batch open on at once: one for each priority where the build
/// carries QoS conduits (`transport-qos`), one otherwise.
#[cfg(not(feature = "transport-qos"))]
pub const SESSION_TX_CONDUITS: usize = 1;

/// The slots a link lends a session so that no send of the session finds every one out: one for
/// the batch each conduit may hold open across the calls of a window ([`SESSION_TX_CONDUITS`]),
/// and one for the frame that leaves while every conduit holds one (a frame handed over as bytes,
/// a transport message). A link that lends this many from storage of its own always has a slot
/// for the session's next frame, so a frame whose sequence number is minted is never refused for
/// want of one.
///
/// The extra one is for a link whose writer keeps a slot after [`BoxedLinkDriver::tx_slot_send`]
/// returns (a stream that took the frame in part, a queue a writer task drains). A link whose
/// send copies the frame out and frees the slot before it returns needs one slot per conduit,
/// since a session drains its windows before a transport message: a datagram link over lwIP
/// lends one (`wz-session-lwip`'s `LWIP_LINK_TX_SLOTS`, `limits.tx_lend_slots` in the deploy
/// tables).
pub const SESSION_TX_SLOTS: usize = SESSION_TX_CONDUITS + 1;

/// Whether a session of this build can carry more than one link to its peer: the
/// `transport-multilink` build, in which a second link is joined to the session it
/// names and the session's `link_endpoints_all` lists every one of them. Without it
/// a session is one link, and that list has one entry.
///
/// A constant of the build rather than a fact a host supplies, because the admin
/// space declares it: a `sessions[]` row lists every link of its session, and a
/// consumer reading one link cannot otherwise tell "this session holds one" from
/// "this build holds no more".
pub const SESSION_LINKS_AGGREGATE: bool = cfg!(feature = "transport-multilink");

/// R311y473 — one link's locator pair, the wz counterpart of the `{src,dst}`
/// object zenoh's `link_to_json` emits per link of a transport
/// (`net/runtime/adminspace.rs:608-613`). Populated into the wz-admin crate's
/// `adminspace::AdminLink` by the admin host, so a foreign admin client
/// sees the same shape against wz as against zenohd.
///
/// Both fields are LOCATORS (`<scheme>/<address>`), not bare addresses — see the
/// dialability contract on [`BoxedLinkDriver::link_ends`].
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct LinkEndpoints {
    /// This end of the link — zenoh's `Link::src`.
    pub src: LocatorText,
    /// The peer end of the link — zenoh's `Link::dst`.
    pub dst: LocatorText,
}

/// A locator's text as a link holds it: a `String`, or under `session-slot`
/// (fixed-memory step S5) text of at most [`crate::caps::MAX_LOCATOR_LEN`] bytes
/// held in the link itself, so a driver names its two ends without allocating; a
/// link whose end is longer is refused where it is admitted ([`LocatorTooLong`]).
#[cfg(not(feature = "session-slot"))]
pub type LocatorText = String;
/// See the `String` form of this alias.
#[cfg(feature = "session-slot")]
pub type LocatorText = crate::locator_directory::LocatorText;

/// A locator longer than a link of this build holds one, [`crate::caps::MAX_LOCATOR_LEN`]
/// bytes under `session-slot`: the link whose end it is cannot name that end, so it is
/// refused where it is admitted, never kept with a blank or cut end.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LocatorTooLong {
    /// The locator's length in bytes.
    pub len: usize,
}

impl core::fmt::Display for LocatorTooLong {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(
            f,
            "a locator of {} bytes is longer than MAX_LOCATOR_LEN ({}): raise the build's \
             MAX_LOCATOR_LEN limit",
            self.len,
            crate::locator_directory::LOCATOR_TEXT_BYTES
        )
    }
}

impl LinkEndpoints {
    /// The longest locator a pair holds, which a pair held in the link itself states and a pair
    /// of `String`s, holding any, does not: what a link's admission asks of its IP ends where it
    /// is made, so that no link of the build stands with an end its pair would refuse. A face's
    /// row holds an IP end as its address and bounds none.
    #[cfg(not(feature = "session-slot"))]
    pub const BOUND: Option<usize> = None;

    /// See the `String` form of this constant.
    #[cfg(feature = "session-slot")]
    pub const BOUND: Option<usize> = Some(crate::locator_directory::LOCATOR_TEXT_BYTES);

    /// Build a pair from two already-rendered locator strings.
    #[cfg(not(feature = "session-slot"))]
    pub fn new(src: impl Into<String>, dst: impl Into<String>) -> Self {
        Self {
            src: src.into(),
            dst: dst.into(),
        }
    }

    /// Build a pair from two already-rendered locator strings, for a driver compiled under
    /// either form of [`LocatorText`]: a `String` holds any locator, so this form never
    /// refuses.
    #[cfg(not(feature = "session-slot"))]
    pub fn try_new(src: &str, dst: &str) -> Result<Self, LocatorTooLong> {
        Ok(Self::new(src, dst))
    }

    /// Build a pair from two already-rendered locator strings, each held in the link itself:
    /// a locator longer than [`crate::caps::MAX_LOCATOR_LEN`] is refused, and the driver that
    /// builds the pair refuses its link.
    #[cfg(feature = "session-slot")]
    pub fn try_new(src: &str, dst: &str) -> Result<Self, LocatorTooLong> {
        let held = |text: &str| {
            LocatorText::try_from(text).map_err(|_| LocatorTooLong { len: text.len() })
        };
        Ok(Self {
            src: held(src)?,
            dst: held(dst)?,
        })
    }

    /// The two ends as owned `String`s, for a consumer that renders them (the
    /// admin space's link list): moved out as they are where they already are
    /// `String`s, copied where they are fixed text.
    #[cfg(feature = "alloc")]
    pub fn into_strings(self) -> (String, String) {
        #[cfg(not(feature = "session-slot"))]
        {
            (self.src, self.dst)
        }
        #[cfg(feature = "session-slot")]
        {
            (self.src.as_str().into(), self.dst.as_str().into())
        }
    }
}

/// One end of a link, as its driver knows it: the fact its locator is written from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkEnd<'a> {
    /// The address of an IP socket, written as `SocketAddr`'s `Display` writes it.
    Ip(SocketAddr),
    /// The address of a link of another family, as its kind writes it after the scheme: a
    /// socket path, a vsock `cid:port`, a pipe or a device.
    #[cfg(feature = "link-end-names")]
    Named(&'a str),
    /// No value: it holds the lifetime of the names a build whose links' ends are addresses alone
    /// lends none of.
    #[cfg(not(feature = "link-end-names"))]
    #[doc(hidden)]
    Never(core::convert::Infallible, core::marker::PhantomData<&'a ()>),
}

/// The two ends of a link and its kind, lent by its driver ([`BoxedLinkDriver::link_ends`]):
/// what a reader writes the link's locator pair from, when it reports one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LinkEnds<'a> {
    /// What kind of link it is, which names the locators' scheme.
    pub kind: LinkKind,
    /// This end of the link: zenoh's `Link::src`.
    pub src: LinkEnd<'a>,
    /// The peer's end: zenoh's `Link::dst`.
    pub dst: LinkEnd<'a>,
}

impl<'a> LinkEnds<'a> {
    /// The ends of an IP link of `kind` from `local` to `peer`.
    pub const fn ip(kind: LinkKind, local: SocketAddr, peer: SocketAddr) -> Self {
        Self {
            kind,
            src: LinkEnd::Ip(local),
            dst: LinkEnd::Ip(peer),
        }
    }

    /// The ends of a link of `kind` whose ends are named by `local` and `peer`.
    #[cfg(feature = "link-end-names")]
    pub const fn named(kind: LinkKind, local: &'a str, peer: &'a str) -> Self {
        Self {
            kind,
            src: LinkEnd::Named(local),
            dst: LinkEnd::Named(peer),
        }
    }

    /// Write the locator of this end, `<scheme>/<address>`, into `out`.
    pub fn write_src<W: TextOut + ?Sized>(&self, out: &mut W) {
        write_locator(self.kind, self.src, out);
    }

    /// Write the locator of the peer's end into `out`.
    pub fn write_dst<W: TextOut + ?Sized>(&self, out: &mut W) {
        write_locator(self.kind, self.dst, out);
    }

    /// Whether what reads the link holds both ends' locators whole (`crate::face`): each named
    /// end's is at most [`crate::caps::MAX_LOCATOR_LEN`] bytes, and an IP end's always fits
    /// ([`LONGEST_IP_LOCATOR_LEN`]). What an engine asks of a link before a session stands on it,
    /// refusing the link otherwise, so that no reader is told an end that is not the link's.
    pub fn held_whole(&self) -> Result<(), LocatorTooLong> {
        for end in [self.src, self.dst] {
            if matches!(end, LinkEnd::Ip(_)) {
                continue;
            }
            // Counted and not kept.
            let mut counted: crate::text_out::FixedText<0> = crate::text_out::FixedText::new();
            write_locator(self.kind, end, &mut counted);
            let len = counted.demanded();
            if len > crate::locator_directory::LOCATOR_TEXT_BYTES {
                return Err(LocatorTooLong { len });
            }
        }
        Ok(())
    }

    /// Both locators, as a pair a reader keeps.
    #[cfg(not(feature = "session-slot"))]
    pub fn endpoints(&self) -> Result<LinkEndpoints, LocatorTooLong> {
        let (mut src, mut dst) = (String::new(), String::new());
        self.write_src(&mut src);
        self.write_dst(&mut dst);
        Ok(LinkEndpoints { src, dst })
    }

    /// Both locators, as a pair a reader keeps, each held within
    /// [`crate::caps::MAX_LOCATOR_LEN`] bytes: a longer one is refused, as a link with such an
    /// end is refused where it is admitted.
    #[cfg(feature = "session-slot")]
    pub fn endpoints(&self) -> Result<LinkEndpoints, LocatorTooLong> {
        let mut src: FixedText<{ crate::caps::MAX_LOCATOR_LEN }> = FixedText::new();
        self.write_src(&mut src);
        let mut dst: FixedText<{ crate::caps::MAX_LOCATOR_LEN }> = FixedText::new();
        self.write_dst(&mut dst);
        let len = src.demanded().max(dst.demanded());
        match (src.finish(), dst.finish()) {
            (Ok(src), Ok(dst)) => LinkEndpoints::try_new(src, dst),
            _ => Err(LocatorTooLong { len }),
        }
    }
}

/// `<scheme>/<address>[?<metadata>]` of one end of a link of `kind` ([`LinkKind::locator_text`]),
/// for the ends a driver lends and for the ends a face's row keeps of them: a shell that hands
/// `out` to the endpoint's one writer ([`EndpointText::write`]) as a sink of pieces.
pub fn write_locator<W: TextOut + ?Sized>(kind: LinkKind, end: LinkEnd<'_>, mut out: &mut W) {
    kind.locator_text(end).write(&mut out);
}

/// The longest locator an IP end of a link is written as ([`write_locator`]): an IPv6 end with
/// every group written out and the widest scope, after the longest scheme of an IP link and with
/// the metadata a link of that scheme writes. A text that holds this many bytes holds every IP end,
/// so what holds a link's ends in place sizes itself past it and never meets an IP end it cannot
/// hold.
pub const LONGEST_IP_LOCATOR_LEN: usize =
    "quic/[ffff:ffff:ffff:ffff:ffff:ffff:ffff:ffff%4294967295]:65535?rel=0".len();

/// The ends a heap-profile driver keeps, opened once and lent as [`LinkEnds`]: two socket
/// addresses, or the two names of an addressless link.
#[cfg(feature = "alloc")]
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum KeptLinkEnds {
    /// An IP link's kind and its two addresses.
    Ip {
        /// The link's kind.
        kind: LinkKind,
        /// The socket's own address.
        local: SocketAddr,
        /// The peer's address.
        peer: SocketAddr,
    },
    /// An addressless link's kind and the names of its two ends.
    #[cfg(feature = "link-end-names")]
    Named {
        /// The link's kind.
        kind: LinkKind,
        /// This end's name.
        local: String,
        /// The peer end's name.
        peer: String,
    },
}

#[cfg(feature = "alloc")]
impl KeptLinkEnds {
    /// The ends, lent.
    pub fn ends(&self) -> LinkEnds<'_> {
        match self {
            KeptLinkEnds::Ip { kind, local, peer } => LinkEnds::ip(*kind, *local, *peer),
            #[cfg(feature = "link-end-names")]
            KeptLinkEnds::Named { kind, local, peer } => LinkEnds::named(*kind, local, peer),
        }
    }
}

/// A link's locator pair written now from the ends its driver lends ([`LinkEnds::endpoints`]),
/// for a reader that keeps the text: `None` for a driver that lends none, or whose ends this
/// build's rows cannot hold. Implemented for every driver; it is code of the reader that calls
/// it, so a build where nothing does carries none of it.
pub trait LinkEndsText {
    /// The locator pair of the link, written now.
    fn link_endpoints(&self) -> Option<LinkEndpoints>;

    /// Whether a session may stand on the link: what reads it holds the locators of the ends its
    /// driver lends whole ([`LinkEnds::held_whole`]), or it lends none.
    fn ends_held_whole(&self) -> Result<(), LocatorTooLong>;
}

impl<T: BoxedLinkDriver + ?Sized> LinkEndsText for T {
    fn ends_held_whole(&self) -> Result<(), LocatorTooLong> {
        self.link_ends().map_or(Ok(()), |ends| ends.held_whole())
    }

    fn link_endpoints(&self) -> Option<LinkEndpoints> {
        self.link_ends()?.endpoints().ok()
    }
}

/// R311y453 — the subject a §5.16 rule can narrow itself to, as derived from the
/// LINK a message arrived on: the wz counterpart of the `interfaces` +
/// `link_protocols` pair zenoh checks in every interceptor factory
/// (`net/routing/interceptor/downsampling.rs:90-116`, and the identical block in
/// `access_control.rs` / `low_pass.rs`).
///
/// One value type rather than one accessor per axis, because the axis set GROWS:
/// zenoh's ACL subject also has cert-CN and username
/// (`interceptor/authorization.rs:39-46`). The cert-CN is a LINK fact and lands
/// as a field here, not as a fourth trait method and a fourth constructor
/// parameter on six pipelines.
///
/// R2631 — the username did NOT land here, and that corrects this note rather
/// than contradicting it: a username is a SESSION fact. A link driver cannot know
/// who authenticated over it; the accept handshake does, so the name lives on the
/// session and reaches the ACL through the interceptor context's `username`,
/// beside the zid it resembles.
///
/// Every field is an [`Option`], and the distinction is load-bearing — see
/// [`interfaces`](Self::interfaces).
///
/// Every storage profile keeps one: the interface names are held as the profile
/// holds a bounded list ([`InterfaceNames`]). The certificate's common name is
/// held in place ([`crate::credential_identity::CommonName`]) and read by the §5.16
/// rule engine, which is the heap profile's, so it is the heap profile's alone.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LinkSubject {
    /// What KIND of link the transport is, or `None` when the driver cannot say
    /// (a test double). A rule narrowed by `link_protocols` treats `None` as
    /// MATCHING — see the fail-closed note below.
    ///
    /// R2794 (open-debt item 814) — this used to be `protocol:
    /// Option<InterceptorLink>`, one value read by two consumers who needed
    /// different things from it: a rule wanted the protocol, zenoh-c's
    /// `z_link_is_streamed` / `z_link_reliability` wanted the link's own
    /// answers. The kind is the fact; [`Self::protocol`] derives what a rule
    /// sees, so the datagram link is `quic` to a rule while still reporting
    /// itself as unstreamed and best-effort.
    pub kind: Option<LinkKind>,
    /// The names of the NICs this link's local address sits on:
    ///
    /// - `Some(names)` — resolved. An EMPTY set is a DEFINITE answer, "this link
    ///   is on no NIC", which is the honest report for a unix-socket, pipe,
    ///   serial or vsock link. A rule narrowed by `interfaces` does NOT match it.
    /// - `None` — could not be determined (the resolver failed, or the platform
    ///   has no implementation). A rule narrowed by `interfaces` DOES match it.
    ///
    /// zenoh cannot express that difference: it maps a failed lookup to the same
    /// `vec![]` it uses for "no NICs"
    /// (`io/zenoh-link-commons/src/unicast.rs:112-118`), so upstream silently
    /// reads a broken syscall as a definite negative. A set past the bounds the
    /// runtime lends ([`InterfaceBounds`]) is not determined either.
    pub interfaces: Option<InterfaceNames>,
    /// R2698 — the COMMON NAME on the peer's leaf certificate, for a link that
    /// presents one:
    ///
    /// - `Some(name)` — the peer authenticated and its leaf certificate's
    ///   subject carries that common name;
    /// - `None` — there is no such name to report. That covers a link with no
    ///   certificate at all (tcp, unixsock, serial), a TLS link whose peer sent
    ///   no chain, and a certificate whose subject has no common name.
    ///
    /// ⚠ THE THREE CASES ARE ONE ANSWER HERE, deliberately, where `interfaces`
    /// above splits "resolved to nothing" from "could not resolve". Upstream
    /// makes the same collapse and it is not an oversight on either side: its
    /// extraction answers `auth_value: None` both when `peer_certificates()` is
    /// absent and when the subject has no common name
    /// (`io/zenoh-links/zenoh-link-tls/src/unicast.rs` @
    /// `fn get_client_cert_common_name`), so a rule narrowed by this axis has
    /// only ever been able to ask "is this peer named X". Splitting it here
    /// would invent a distinction no rule can express and no upstream document
    /// can request.
    #[cfg(feature = "alloc")]
    pub cert_common_name: Option<crate::credential_identity::CommonName>,
    /// The zid the public key of the peer's LEAF certificate names
    /// ([`crate::credential_identity::zid_from_spki_der`] over its
    /// `SubjectPublicKeyInfo`), or `None` for a link with no peer certificate.
    ///
    /// A credential, not a label: the TLS handshake made the peer sign with
    /// that certificate's private key (TLS 1.3's `CertificateVerify`), so the
    /// zid it names is one the peer proved. That is what lets
    /// `crate::session_actions::SessionLinkActions::peer_identity_verified`
    /// read it beside the key the auth extension proves (decision D1 of
    /// `docs/session-lifecycle-intent.md`). Whether the chain also reaches a
    /// trusted root is a separate question, the link's, and this field does not
    /// answer it.
    pub cert_credential_zid: Option<[u8; crate::credential_identity::CREDENTIAL_ZID_BYTES]>,
}

impl LinkSubject {
    /// A subject nothing is known about — every axis indeterminate. What a
    /// driver with no transport identity reports, and the value a
    /// [`BoxedLinkDriver::link_subject`] of `None` is equivalent to.
    pub const UNKNOWN: Self = Self {
        kind: None,
        interfaces: None,
        #[cfg(feature = "alloc")]
        cert_common_name: None,
        cert_credential_zid: None,
    };

    /// The subject of a link over IP of `kind`, on the NICs `interfaces` names: what its local
    /// address resolved to when the link was made, `None` where that address could not be read
    /// or resolved, which leaves the set indeterminate rather than empty. A link that presents a
    /// certificate adds it afterwards (`Self::with_cert_common_name`).
    pub fn ip(kind: LinkKind, interfaces: Option<InterfaceNames>) -> Self {
        Self {
            kind: Some(kind),
            interfaces,
            ..Self::UNKNOWN
        }
    }

    /// The subject of a group link of `kind` joined on `iface`, its locator's `#iface=`. A group
    /// socket is bound to the group's address, which no NIC holds, so the NIC is the one the
    /// membership was installed on: a name is that NIC as written, held to `bounds`, an
    /// address the NICs `resolve` finds holding it, and no `#iface=` leaves the choice to the
    /// kernel's default route, which nothing here reads, so the set is indeterminate.
    pub fn group(
        kind: LinkKind,
        iface: Option<&str>,
        bounds: InterfaceBounds,
        resolve: impl FnOnce(core::net::IpAddr) -> Option<InterfaceNames>,
    ) -> Self {
        let interfaces = match iface {
            None => None,
            Some(selector) => match selector.parse::<core::net::IpAddr>() {
                Ok(address) => resolve(address),
                Err(_) => InterfaceNames::one(bounds, selector),
            },
        };
        Self::ip(kind, interfaces)
    }

    /// The subject of a link of `kind` that has no IP address (a unix socket, a pipe, a serial
    /// line, a vsock channel), on the NICs its family states: a definite set, never
    /// indeterminate, so a rule narrowed by `interfaces` is answered rather than applied blind.
    /// Each family states upstream's answer for its link, which differs between them.
    pub fn addressless(kind: LinkKind, interfaces: InterfaceNames) -> Self {
        Self::ip(kind, Some(interfaces))
    }

    /// The NICs a serial link on the device at `path` states: the device's name, its path's
    /// last component, as a NIC names its link; none for a link on pins, which has no device,
    /// or a path that names nothing. `None` for a name longer than `bounds` hold.
    pub fn serial_device_names(
        bounds: InterfaceBounds,
        path: Option<&str>,
    ) -> Option<InterfaceNames> {
        match path.and_then(|path| path.rsplit('/').next()) {
            Some(name) if !name.is_empty() => InterfaceNames::one(bounds, name),
            _ => Some(InterfaceNames::NONE),
        }
    }

    /// This subject with its interfaces held to `bounds`: a set past them is no longer told, as
    /// one a stack named past them is not (`InterfaceNames::collect`). What a stack does to the
    /// link it makes when the runtime lends less than the build holds.
    pub fn hold_interfaces_to(&mut self, bounds: InterfaceBounds) {
        if self
            .interfaces
            .as_ref()
            .is_some_and(|names| !names.within(bounds))
        {
            self.interfaces = None;
        }
    }

    /// R2794 — the protocol a RULE sees this link as, derived from its
    /// [`kind`](Self::kind) and never stored beside it.
    pub fn protocol(&self) -> Option<InterceptorLink> {
        self.kind.map(LinkKind::interceptor_protocol)
    }

    /// R2698 — this subject with its peer's leaf-certificate common name filled
    /// in, consuming and returning so a link's `wire_*` can add it to the
    /// subject a shared constructor already built.
    ///
    /// Separate from construction because of WHEN the value exists: the peer
    /// chain is readable for one window inside the link's own wiring — before
    /// the stream is split, after which the rustls connection is gone — while
    /// the subject itself is built by a helper shared with every transport that
    /// never sees a certificate. Threading a name through that helper would put a
    /// TLS-only parameter on the tcp, vsock, serial and unixsock paths, where the
    /// only honest argument is `None`. The name is one the link already held to its
    /// bound where it read the certificate
    /// ([`crate::credential_identity::link_common_name`]).
    #[cfg(feature = "alloc")]
    #[must_use]
    pub fn with_cert_common_name(
        mut self,
        cert_common_name: Option<crate::credential_identity::CommonName>,
    ) -> Self {
        self.cert_common_name = cert_common_name;
        self
    }

    /// This subject with the zid its peer certificate's key names filled in,
    /// for the reason and at the moment `Self::with_cert_common_name` is:
    /// the chain is readable only inside the link's own wiring.
    #[must_use]
    pub fn with_cert_credential_zid(
        mut self,
        zid: Option<[u8; crate::credential_identity::CREDENTIAL_ZID_BYTES]>,
    ) -> Self {
        self.cert_credential_zid = zid;
        self
    }

    /// Whether this subject is governed by a rule narrowed to `protocols`.
    ///
    /// An indeterminate protocol MATCHES, so a rule still applies to a link that
    /// cannot identify itself. That is the conservative direction for a rule that
    /// RESTRICTS when it applies — a deny, a rate limit, a size cap — and the open
    /// one for a rule that grants, so an access rule asks
    /// [`protocol_listed`](Self::protocol_listed) and answers the unknown by its
    /// own permission.
    ///
    /// This is a DELIBERATE divergence, and it fixes an upstream inconsistency
    /// rather than inventing a policy: zenoh's two subject axes disagree with
    /// each other on the error path. Its `interfaces` arm SKIPS the whole check
    /// when `transport.get_links()` fails, leaving the interceptor installed
    /// (restrictive); its `link_protocols` arm returns `(None, None)` when
    /// `transport.get_auth_ids()` fails, installing NOTHING (permissive)
    /// — `downsampling.rs:90-116`. wz applies one policy to both.
    pub fn matches_protocols(&self, protocols: &[InterceptorLink]) -> bool {
        self.protocol().is_none_or(|p| protocols.contains(&p))
    }

    /// Whether this subject is governed by a rule narrowed to `interfaces`.
    ///
    /// An indeterminate set matches, exactly as in
    /// [`matches_protocols`](Self::matches_protocols); a RESOLVED-but-empty set
    /// is a definite negative and does not match.
    ///
    /// The quantifier is ANY — the link matches if any of its NIC names is
    /// listed. zenoh uses ANY on its `link_protocols` axis but ALL-links on its
    /// `interfaces` axis (`downsampling.rs:92-96` returns early unless EVERY link
    /// of the transport has a listed interface), a second inconsistency between
    /// the two axes that wz does not reproduce.
    #[cfg(feature = "alloc")]
    pub fn matches_interfaces(&self, interfaces: &[String]) -> bool {
        match &self.interfaces {
            Some(names) => names.iter().any(|n| interfaces.iter().any(|i| i == n)),
            None => true,
        }
    }

    /// [`matches_protocols`](Self::matches_protocols) over an OPTIONAL subject: an
    /// ABSENT subject is indeterminate, exactly as an absent protocol is, and so
    /// matches. The two "unknown" spellings — `None` subject and `UNKNOWN`
    /// subject — must not diverge, which is why the fold lives here rather than
    /// at each of the three call sites.
    ///
    /// An EMPTY `protocols` list means the rule does not narrow by protocol at
    /// all, so it matches everything; the same holds for
    /// `opt_matches_interfaces`. That is what
    /// makes both axes OPT-IN, as zenoh's `Option<NEVec<_>>` config fields are.
    pub fn opt_matches_protocols(subject: Option<&Self>, protocols: &[InterceptorLink]) -> bool {
        Self::protocol_listed(subject, protocols).unwrap_or(true)
    }

    /// Whether `protocols` lists the protocol `subject` is known to speak; `None`
    /// where it is not known, which the caller answers. An empty list narrows
    /// nothing and lists every link.
    pub fn protocol_listed(subject: Option<&Self>, protocols: &[InterceptorLink]) -> Option<bool> {
        if protocols.is_empty() {
            return Some(true);
        }
        Some(protocols.contains(&subject?.protocol()?))
    }

    /// [`protocol_listed`](Self::protocol_listed) of the NICs `subject` sits on:
    /// whether `interfaces` lists any of them, `None` where the set is
    /// indeterminate.
    #[cfg(feature = "alloc")]
    pub fn interface_listed(subject: Option<&Self>, interfaces: &[String]) -> Option<bool> {
        if interfaces.is_empty() {
            return Some(true);
        }
        let names = subject?.interfaces.as_ref()?;
        Some(names.iter().any(|n| interfaces.iter().any(|i| i == n)))
    }

    /// [`matches_interfaces`](Self::matches_interfaces) over an OPTIONAL subject.
    /// See [`opt_matches_protocols`](Self::opt_matches_protocols).
    #[cfg(feature = "alloc")]
    pub fn opt_matches_interfaces(subject: Option<&Self>, interfaces: &[String]) -> bool {
        Self::interface_listed(subject, interfaces).unwrap_or(true)
    }
}

/// A [`SessionRuntime`] that holds a value behind its [`Shared`](SessionRuntime::Shared)
/// pointer (tokio `Arc::new`, the cooperative heap profile's `Rc::new`). Generic-`R` code
/// (the `SessionLinkActions` constructor) shares a `SessionCore` / `LinkState` through
/// this without naming the concrete pointer type.
///
/// A trait of its own because the fixed-memory profile has no pointer to share behind: its
/// bundle holds its kernel and its link as its own fields, so it does not implement this, and a
/// constructor that would ask it to share does not compile for it.
///
/// Its kernels own the settings of their session, as such a kernel may outlive every other part of
/// it.
pub trait ShareValues: SessionRuntime<Settings: crate::session_settings::SettingsOwned> {
    /// Wrap `value` in the profile's [`Shared`](SessionRuntime::Shared) pointer, or
    /// [`HeapRefused`] with `value` let go of when the heap has no room for the pointer's cell.
    fn share<U>(value: U) -> Result<Self::Shared<U>, HeapRefused>;
}

/// Why [`SessionRuntime::with_local`] did not run its closure: the value was reached again from
/// inside its own access.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LocalHeld;

/// The values of a session that keep a lock of their own ([`SessionRuntime::OwnLock`]), whatever
/// holds the rest of the session: each is reached by several of its holders on paths of their own
/// (a send, the read, the session's calls) with no lock in common. A transmit conduit is none of
/// them: every write to it, the read's own, is made under the link's one lock of its writers. The
/// values:
/// - the session's facts (`SessionFacts`), by which the read's step judges a handshake and a
///   frame, a publish's leg names its key, and the session's calls write;
/// - the shape of a transport's queues (`TxQueueShape`), settled where the link is established
///   and read by a send of any thread before it begins a fragment chain;
/// - with `transport-stats`, a transport's partition of the stats registry
///   (`TransportMetrics`), which a send counts into where it hands a frame to its link, the read
///   where it reads one, and the session's calls read;
/// - with `transport-stats`, a group's partitions of the stats registry (`GroupPartitions`),
///   which the group's senders and its receive count into and the registry's read copies;
/// - with `session-reconnect`, the declarations kept for a reopen (`DeclarationCache`), which a
///   declaration records and a retraction prunes from the thread that sends it, the keep-alives'
///   turn reads for the retractions owed, and the session's calls read; and the interests
///   awaiting their finals (`DeclarationSync`), noted by the thread that sends one and answered
///   by the read.
///
/// - with `link-pipeline`, the block-first messages that wait for a link's room (`FirstWaits`),
///   left there by the thread that sends one and offered the link again by the read and by every
///   other send.
///
/// Each is reached under the locks of its own path alone. The list is the impls of this trait and
/// no other: it is sealed, so no other value takes a lock of its own by naming the family.
///
/// ```compile_fail
/// fn own_locked<T: wz_session_core::link::OwnLocked>() {}
/// own_locked::<u32>();
/// ```
pub trait OwnLocked: own_locked::Listed + Send + 'static {}

mod own_locked {
    /// What [`super::OwnLocked`] is implemented for, and nothing else.
    pub trait Listed {}

    #[cfg(feature = "session-unicast")]
    impl Listed for crate::session_actions::SessionFacts {}

    impl Listed for Option<super::TxQueueShape> {}

    #[cfg(feature = "transport-stats")]
    impl Listed for crate::stats_registry::TransportMetrics {}

    #[cfg(all(
        feature = "transport-stats",
        feature = "session-multicast",
        feature = "codec-join",
        feature = "codec-frame",
        feature = "codec-close",
        feature = "storage-profile"
    ))]
    impl Listed for Option<crate::multicast_stats::GroupPartitions> {}

    #[cfg(feature = "session-extshm")]
    impl Listed for crate::transport_tx::ShmTxSlot {}

    #[cfg(feature = "session-extshm")]
    impl Listed for crate::extshm::ShmAuthDispatch {}

    #[cfg(all(feature = "session-reconnect", feature = "session-unicast"))]
    impl Listed for crate::reconnect::DeclarationCache {}

    #[cfg(all(feature = "session-reconnect", feature = "session-unicast"))]
    impl Listed for crate::declaration_sync::DeclarationSync {}

    #[cfg(wz_first_waits)]
    impl Listed for crate::session_actions::FirstWaits {}
}

#[cfg(feature = "session-unicast")]
impl OwnLocked for crate::session_actions::SessionFacts {}

impl OwnLocked for Option<TxQueueShape> {}

#[cfg(feature = "transport-stats")]
impl OwnLocked for crate::stats_registry::TransportMetrics {}

#[cfg(all(
    feature = "transport-stats",
    feature = "session-multicast",
    feature = "codec-join",
    feature = "codec-frame",
    feature = "codec-close",
    feature = "storage-profile"
))]
impl OwnLocked for Option<crate::multicast_stats::GroupPartitions> {}

#[cfg(feature = "session-extshm")]
impl OwnLocked for crate::transport_tx::ShmTxSlot {}

#[cfg(feature = "session-extshm")]
impl OwnLocked for crate::extshm::ShmAuthDispatch {}

#[cfg(all(feature = "session-reconnect", feature = "session-unicast"))]
impl OwnLocked for crate::reconnect::DeclarationCache {}

#[cfg(all(feature = "session-reconnect", feature = "session-unicast"))]
impl OwnLocked for crate::declaration_sync::DeclarationSync {}

#[cfg(wz_first_waits)]
impl OwnLocked for crate::session_actions::FirstWaits {}

/// The heap had no room for a value a runtime keeps behind its pointer
/// ([`ShareValues::share`], `WrapsActions::wrap_actions` with `alloc` and no `session-slot`).
/// The same answer from every runtime: what asked for the value refuses what it was making (an
/// open refuses the session), and the program goes on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HeapRefused;

/// Runtime-tier extension that owns the per-profile *storage* of a
/// [`BoxedLinkDriver`]. A session-tier trait (rather than a method on
/// `wz_runtime_core::Runtime`) because `BoxedLinkDriver` lives in
/// `wz-session-core` — putting `LinkSink` on the lower `Runtime` trait
/// would invert the dependency direction (runtime-core would have to
/// know the session link seam). The split mirrors `Runtime::Mutex`:
/// the runtime owns the concrete type of a concurrency-model-dependent
/// piece of storage, exposing only the operations generic-`R` code
/// needs.
///
/// `SessionLinkActions<R: SessionRuntime, T>` is made over one `R::LinkSink`,
/// which its transmit half places ([`Self::place_link`]) and every send
/// resolves ([`Self::hold_link`]); no third generic `D: BoxedLinkDriver` is
/// introduced, so the `<R, T>` arity the rest of the session API uses
/// stays stable. The `LinkSink: Clone` bound lets a profile share the
/// driver it hands a session by refcount clone (tokio `Arc`, MCU `Rc`).
// `Sized` supertrait: the `ActionsHandle` GAT names `SessionLinkActions<Self,
// T>`, whose `R` parameter is `Sized` by the struct's implicit bound, so
// `Self` must be `Sized` here. Every runtime is a concrete `Send + Sync +
// 'static` value (no `dyn SessionRuntime` exists), so this is a no-op on the
// impls while letting generic-`R` session code embed `Self` in the bundle type.
pub trait SessionRuntime: Runtime + Sized {
    /// Per-profile owning handle to the link write seam. Tokio binds
    /// `Arc<dyn BoxedLinkDriver + Send + Sync>` (shared across worker
    /// threads); the lwIP MCU profile binds `Rc<dyn BoxedLinkDriver>`
    /// (`!Send`, single-task drive loop). `Clone` is the shared-by-
    /// refcount contract both profiles satisfy.
    type LinkSink: Clone;

    /// R311y205 (transport-multilink IMPL-2b-i) — a per-profile shareable
    /// pointer to an arbitrary owned value `U`: `Arc<U>` on the tokio AP
    /// profile (atomic refcount, `Send + Sync` when `U` is), `Rc<U>` on the
    /// single-task lwIP MCU profile (plain loads / stores, ARMv6-M-safe). The
    /// multilink aggregation core holds its shared session kernel behind this
    /// (`SessionLinkActions::core: R::Shared<SessionCore>`) so N physical links
    /// can share ONE `SessionCore` (the SN / rx-SN / identity kernel) while
    /// each keeps its own `LinkState` — the wz mirror of zenoh's
    /// `TransportUnicastUniversal` (one shared `priority_tx`/`rx` Arc + a
    /// per-link `links` collection). The same per-profile pointer split as
    /// `ActionsHandle` and [`LinkSink`](Self::LinkSink):
    /// each profile carries exactly the auto-traits + refcount discipline its
    /// concurrency model needs — no atomics the MCU never uses. At N=1 (every
    /// build today) it is a refcount-1 pointer, behavior-identical to embedding
    /// `U` by value.
    ///
    /// The `Deref` bound lets generic-`R` code reach `&U` through the opaque
    /// pointer without naming `Arc` / `Rc`; `Clone` is the share-by-refcount
    /// contract the aggregation join (`add_link`) uses to place one link's
    /// `LinkState` both in its own binding and in the shared core's link set.
    type Shared<U>: Clone + core::ops::Deref<Target = U>;

    /// R2708 (open-debt item 785) — WORK THIS SESSION OWES ITS DRIVE LOOP EVERY
    /// ITERATION, as a per-profile opaque value this kernel never looks inside.
    ///
    /// # The defect this closes, and why it lands HERE
    ///
    /// A buffered subscription applies backpressure by making the loop WAIT,
    /// because waiting is what stops the loop reading the link, which is what
    /// closes the peer's window. Until this existed, the only way to reach that
    /// await was `LoopStages::after_dispatch`, supplied by the HOST — and
    /// `drive_session_until_terminal`, the entry 289 of 308 call sites use,
    /// defaults it to a no-op. So delivery under backpressure depended on
    /// whether an embedder had wired something, and a hosted lane went red over
    /// exactly that (R2705).
    ///
    /// The repair had to put the knowledge where the DECISION is. The loop
    /// decides whether to read; the only thing it holds that means "this
    /// session" is `SessionLinkActions`, whose `core` is this kernel. So the
    /// session's per-iteration work hangs here, and the loop reaches it without
    /// the host's help.
    ///
    /// # Why an ASSOCIATED TYPE and not a field this crate can name
    ///
    /// Because this crate must not learn what a future is. The work the tokio
    /// profile owes its loop is an `async` drain; `wz-session-core` is `no_std`
    /// and carries ZERO boxed futures today, and the lwIP MCU profile — which
    /// has no executor at all — links it. An associated type keeps the shape
    /// exactly where it belongs: each profile names its own, this crate names
    /// none, and the MCU binds `()` and pays nothing (a zero-sized field).
    ///
    /// That is not a new idea here; it is the idiom [`LinkSink`](Self::LinkSink)
    /// and [`Shared`](Self::Shared) already are. `Default` is the only bound
    /// because the kernel's one interaction with the value is CREATING an empty
    /// one; everything else is the owning profile's business.
    type IterationWork: Default;

    /// How a link's kernel holds the policies and the limits of its session
    /// ([`crate::session_settings`]): the values of its own where a link may outlive the rest of its
    /// session, the session's one place where each link lies in its session's memory.
    type Settings: crate::session_settings::SettingsHold;

    /// What the session's kernel keeps of its peer where nothing else of the runtime's does
    /// ([`crate::peer_row::KernelPeer`]): a runtime whose peers' rows keep each peer's gates
    /// ([`crate::peer_row::PeerRow`]) binds `()` and keeps them there alone; one that keeps no
    /// rows binds [`crate::peer_row::PeerCommon`] and lends it to each call that judges the peer.
    type KernelPeer: crate::peer_row::KernelPeer<Self::Word>;

    /// A flag the session's holders write without a lock (a sender inside its conduit, the
    /// batching window, a close ordered for congestion), in the form the profile's concurrency
    /// needs, as [`Self::Shared`] is: `AtomicBool` where the holders are threads, `Cell<bool>`
    /// where they are one task (the cooperative profile, whose handles are not `Send`), which
    /// pays no atomic instruction and needs none of the target.
    type Flag: crate::runtime_cell::FlagCell + Send;

    /// A word the session's holders write without a lock (a conduit's sequence numbers, the slot
    /// a link lent for a conduit's frame), in the form [`Self::Flag`] is: `AtomicU64` or
    /// `Cell<u64>`. A target without 64-bit atomics has a profile of one task, which binds the
    /// cell.
    type Word: crate::runtime_cell::WordCell + Send;

    /// A count the session's holders write without a lock and others read (a group's drops), in
    /// the form [`Self::Flag`] is and at the count's own width: `AtomicU32` or `Cell<u32>`.
    type Count: crate::runtime_cell::CountCell + Send;

    /// A value the session's holders reach one at a time, by [`Self::with_local`]: the
    /// profile's [`Runtime::Mutex`] where the holders are threads, a `RefCell` where they are
    /// one task and a lock would keep out no one.
    type Local<T>
    where
        T: Send + 'static;

    /// `value` in a new [`Self::Local`].
    fn new_local<T>(value: T) -> Self::Local<T>
    where
        T: Send + 'static;

    /// Run `f` on the value of `local`, which no other holder reaches meanwhile. Refused, `f` not
    /// run, when the access is made from inside another of the same value: a profile whose local
    /// is a cell finds it held and answers so, as no access can wait for its own end.
    fn with_local<T, U>(
        local: &Self::Local<T>,
        f: impl FnOnce(&mut T) -> U,
    ) -> Result<U, LocalHeld>
    where
        T: Send + 'static;

    /// A value with a lock of its own ([`OwnLocked`]): a lock where the session's holders are
    /// threads; where one lock of the session's owner keeps every value to one thread at a time, the
    /// value as that owner holds the rest, as a lock there would keep out no one.
    type OwnLock<T>: Send + Sync
    where
        T: OwnLocked;

    /// `value` in a new [`Self::OwnLock`].
    fn own_lock<T: OwnLocked>(value: T) -> Self::OwnLock<T>;

    /// Run `f` on the value of `lock`, waiting for its holder.
    fn with_own_lock<T: OwnLocked, U>(lock: &Self::OwnLock<T>, f: impl FnOnce(&mut T) -> U) -> U;

    /// The session's one entropy source, as each of its links' handshake bindings holds it
    /// ([`SessionActionsBinding`](crate::session_actions::SessionActionsBinding)): what every
    /// InitAck the session sends draws its cookie nonce and its challenges from. A link's bundle
    /// holds none, so there is one source per session however many links it has.
    ///
    /// The profile names the form, as it names [`LinkSink`](Self::LinkSink): a value that
    /// stands for the one source (the AP's `getrandom`, a zero-sized type), a counted handle on
    /// it (the cooperative profile, one per link), or the exclusive reference to it that a
    /// session's own slot hands out once (the fixed-memory profile). Present where the
    /// session's handshake is, as [`ActionsHandle`](Self::ActionsHandle) is.
    ///
    /// An implementor in another crate binds it where this crate's build-script metadata key
    /// `unicast_runtime_items` is `1` (`DEP_WZ_SESSION_CORE_UNICAST_RUNTIME_ITEMS`), not under
    /// a feature of its own: Cargo unifies this crate's features across the graph, so a crate
    /// that does not enable the implementor's feature can still turn this item on.
    #[cfg(wz_unicast_runtime_items)]
    type EntropyDraw: crate::entropy::EntropySource;

    /// Per-profile shared handle to the [`SessionLinkActions`] bundle one
    /// logical FSM instance drives. The tokio AP profile binds
    /// `Arc<SessionLinkActions<Self, T>>` because the handle is cloned into
    /// spawned query / reply tasks the multi-thread runtime may move across
    /// worker threads (`Send + Sync` required); the single-task lwIP MCU
    /// profile binds `Rc<SessionLinkActions<Self, T>>` — its sync drive loop
    /// shares the bundle only with the FSM action binding within that one
    /// task, so an atomic refcount is pure waste *and* a hard portability
    /// wall: `alloc::sync::Arc` needs `target_has_atomic = "ptr"`, absent on
    /// ARMv6-M (Cortex-M0/M0+), whereas `Rc` lowers to plain loads / stores
    /// and composes on every MCU target. Mirrors the [`LinkSink`] per-
    /// profile-pointer split: each profile carries exactly the auto-traits +
    /// refcount discipline its concurrency model needs — no `unsafe`, no
    /// atomics the model never uses.
    ///
    /// A generic associated type over `T: TimeSource` because the bundle is
    /// parameterised by the monotonic clock the handle cannot itself fix.
    /// The `Deref` bound lets generic-`R` code (the
    /// [`SessionActionsBinding`](crate::session_actions::SessionActionsBinding)
    /// action methods, [`new_session_engine`](crate::drive::new_session_engine))
    /// reach the bundle through the opaque handle without naming `Arc` / `Rc`.
    ///
    /// An implementor in another crate binds it where the metadata key `unicast_runtime_items`
    /// is `1` (`DEP_WZ_SESSION_CORE_UNICAST_RUNTIME_ITEMS`), as it binds
    /// [`EntropyDraw`](Self::EntropyDraw).
    ///
    /// [`LinkSink`]: SessionRuntime::LinkSink
    #[cfg(wz_unicast_runtime_items)]
    type ActionsHandle<T: TimeSource>: Clone + Deref<Target = SessionLinkActions<Self, T>>;

    /// The type of the link driver the action methods send through. A profile that picks its
    /// driver at build time (the fixed-memory MCU profile: Kconfig names the link) says the
    /// concrete type, so every call is a direct call the compiler can inline and the stack
    /// analysis can follow; a profile that picks it at run time says a trait object.
    type Driver: BoxedLinkDriver + ?Sized;

    /// The transmit half's handle on the link it sends by (`LinkTx`): what each send resolves,
    /// under the hold the profile's place is reached by, to the link it writes on. A profile that
    /// keeps its link in a row binds the row's handle ([`crate::row_link::LinkRef`]), which
    /// resolves to nothing once the row's link was retired; one whose link lives as long as any
    /// handle on it binds that handle, which always resolves.
    type LinkPlace;

    /// What a resolve of a [`Self::LinkPlace`] lends a sender: the link, for as long as the hold
    /// the resolve took is kept, which is let go of when this is dropped.
    type LinkHold<'a>: core::ops::Deref<Target = Self::Driver>
    where
        Self: 'a;

    /// `sink`, the link a session's half is made over, placed: the handle that half keeps on it.
    /// A link just placed resolves until it is retired.
    fn place_link(sink: Self::LinkSink) -> Self::LinkPlace;

    /// Take the hold of `place` and resolve the link it names; `None` once that link was retired,
    /// which a send answers as a link whose writer is gone ([`LinkDropCause::WriterGone`]).
    fn hold_link(place: &Self::LinkPlace) -> Option<Self::LinkHold<'_>>;

    /// Whether this profile's links wait for room when a send asks them to
    /// ([`BoxedLinkDriver::wait_for_room`] with a wait), as a queue that blocks its sender up to
    /// the message's deadline does. A profile whose links answer at once, the wait being made by
    /// the session's owner with nothing of the session held, says `false`: its links are asked
    /// with no wait (`RoomWait::for_links`), a send that names no
    /// way of its own is then asked once, as `RoomAsk::Tries` asks (`crate::session_actions`,
    /// a heap profile's alone, so named and not linked), and a message that finds no room is
    /// handed back to its caller unsent, for the owner to keep or to wait for. A congestion is
    /// settled only as the expiry of a wait some sender made: the link's own, or the owner's,
    /// which it names by `RoomAsk::Spent`.
    const LINKS_WAIT_FOR_ROOM: bool = true;

    /// Whether every send of this profile ends in the call that makes it, its wait for room made
    /// there by its link: no sender asks for room once and comes back, so a session names no way
    /// to ask but [`Self::LINKS_WAIT_FOR_ROOM`]'s wait and keeps a message for no sender, and
    /// compiles neither (`RoomAsk`, a heap profile's alone, so named and not linked).
    const SENDS_END_IN_CALL: bool = false;

    /// Whether a link of this profile has a writer of its own to tell of a frame a send left in the
    /// link's window ([`BoxedLinkDriver::tx_staged`]): a profile whose links are written by the
    /// session's own calls alone says `false`, and its sends read no window to tell no one.
    const LINKS_HEAR_STAGED: bool = true;

    /// Whether a sender of this profile's hands a key expression's message to go in the frame of
    /// the one made on it ([`KeyBeside`](crate::session_tables::told::KeyBeside)): a profile whose
    /// owner tells each change by itself says `false`, and its senders compile no pair.
    const KEYS_GO_BESIDE: bool = true;
}

/// A runtime that makes its shared handle out of an owned [`SessionLinkActions`] bundle (tokio
/// `Arc::new`), or answers [`HeapRefused`] with the bundle let go of when the heap has no room
/// for the handle's cell. The construction seam
/// [`SessionLinkActions::new_generic`](crate::session_actions::SessionLinkActions::new_generic)
/// and [`SessionLinkActions::joined`](crate::session_actions::SessionLinkActions::joined) route
/// through, so generic-`R` code never names the concrete pointer type.
///
/// A capability of its own rather than a method of [`SessionRuntime`]: a runtime whose handle
/// reads a bundle somebody else holds (the cooperative runtime's handle names a row its session's
/// holder keeps, and counts nothing) has no handle to make of a bundle by value, so it implements
/// none of this and the constructors that need it do not compile over it.
///
/// Absent under `session-slot` (fixed-memory step S5), where the bundle is placed in a slot of
/// storage somebody owns (`crate::session_slot::SessionSlots`) and the slot hands the handle out.
/// An implementor in another crate binds it where this crate's build-script metadata key
/// `wrap_actions` is `1` (`DEP_WZ_SESSION_CORE_WRAP_ACTIONS`), not under a feature of its own.
#[cfg(wz_wrap_actions)]
pub trait WrapsActions: SessionRuntime {
    /// `actions` in this runtime's shared handle.
    fn wrap_actions<T: TimeSource>(
        actions: SessionLinkActions<Self, T>,
    ) -> Result<Self::ActionsHandle<T>, HeapRefused>;
}

/// Outbound payload to send over a link. The R51 baseline carries
/// raw bytes; future rounds extend to typed frames (carrying codec
/// metadata for re-encoding on the link side without copy).
pub struct TxFrame<'a> {
    pub bytes: &'a [u8],
}

/// The storage an inbound frame's bytes live in when a link LENDS it instead
/// of copying out of it.
///
/// Upstream's `ZSliceBuffer`
/// (`commons/zenoh-buffers/src/zslice.rs` @ `pub trait ZSliceBuffer: Any + Send + Sync + fmt::Debug {`)
/// without the general downcasting: a buffer a link read into — a recycled one, a
/// slot of the node's receive pool, a datagram the transport already refcounts —
/// handed up whole, with the frame a range of it. The one thing a caller can ask
/// of a storage beyond its bytes is whether it is a chunk of SHARED MEMORY
/// ([`Self::shm_chunk`], R3052), which is what a host's buffer plane reads to tell a
/// payload that is the page from one that is a copy of it. `as_slice` must answer
/// the same bytes every time it is asked; nothing writes into a storage once it has
/// been lent.
///
/// `Send + Sync` because the frame is shared by `Arc`, as upstream's is, and
/// that is also why this exists only under `rx-shared-bytes`: `Arc` needs
/// pointer-width atomics, which ARMv6-M does not have, and the MCU profiles
/// hand their frames up owned.
#[cfg(feature = "rx-shared-bytes")]
pub trait RxStorage: Send + Sync {
    /// The whole of the storage. A frame is a range of it.
    fn as_slice(&self) -> &[u8];

    /// The storage as a chunk of shared memory, when it is one. Every storage that is
    /// not answers `None`, which is why this is provided and not required.
    fn shm_chunk(&self) -> Option<&dyn ShmChunkView> {
        None
    }

    /// The storage as the value its host made it from, when the host wants to get that value
    /// back out of the bytes it handed up: a host whose application holds its own type for a
    /// chunk of shared memory reads it back from a received payload through this, and no other
    /// storage answers.
    fn as_any(&self) -> Option<&dyn core::any::Any> {
        None
    }

    /// R3124 -- the slices of a storage that is a LIST of them, kept apart: upstream's `ZBuf`
    /// (`commons/zenoh-buffers/src/zbuf.rs` @ `pub struct ZBuf {`), whose slices a reader can
    /// walk without joining them. `None` for every storage that is one contiguous run, which
    /// is why this is provided and not required. [`Self::as_slice`] of a list is the slices
    /// joined, made once when first asked for, so a reader that walks the slices never pays
    /// for the join.
    fn parts(&self) -> Option<&[RxBytes]> {
        None
    }
}

/// R3124 -- the storage of a payload of several slices that stay apart.
///
/// Upstream keeps the slices of a payload in a `ZBuf` and joins them only when a reader asks for
/// contiguous bytes (`zenoh/src/api/bytes.rs` @ `pub fn to_bytes(&self) -> Cow<'_, [u8]> {`,
/// which borrows when there is one slice and joins when there are more). A payload of several
/// shared-memory slices was joined here when it arrived, a copy of every page it named, which
/// the application that reads each slice on its own never needed. The slices are kept as they
/// came, each a range of the storage it lies in, and the joined run is made the first time
/// something reads the payload as one.
#[cfg(feature = "rx-shared-bytes")]
struct SlicedStorage {
    parts: Vec<RxBytes>,
    joined: std::sync::OnceLock<Vec<u8>>,
}

#[cfg(feature = "rx-shared-bytes")]
impl RxStorage for SlicedStorage {
    fn as_slice(&self) -> &[u8] {
        self.joined.get_or_init(|| {
            let mut run = Vec::with_capacity(self.parts.iter().map(|part| part.len()).sum());
            for part in &self.parts {
                run.extend_from_slice(part.as_slice());
            }
            run
        })
    }

    fn parts(&self) -> Option<&[RxBytes]> {
        Some(&self.parts)
    }
}

/// What a host's buffer plane needs to know of a payload that is a chunk of shared
/// memory a peer sent (R3052): upstream's `ZShm` / `ZShmMut` pair on the receiving
/// side. Read-only on purpose: the view exposes no way to change what the storage
/// holds, whose host writes it through a hold of its own type ([`RxStorage::as_any`]).
#[cfg(feature = "rx-shared-bytes")]
pub trait ShmChunkView: Send + Sync {
    /// Whether this receiver holds the ONLY reference to the chunk: the sender has
    /// let go of its own and no other receiver was sent one. Upstream converts a
    /// received buffer to a mutable one only when this is so
    /// (`commons/zenoh-shm/src/api/buffer/zshmmut.rs` @
    /// `impl TryFrom<&mut zshm> for &mut zshmmut {`, which matches on
    /// `value.inner.is_unique() && value.inner.is_valid()`), because a write to a
    /// chunk another party reads is a write to its data.
    fn is_unique(&self) -> bool;
}

#[cfg(feature = "rx-shared-bytes")]
impl RxStorage for Vec<u8> {
    fn as_slice(&self) -> &[u8] {
        self
    }
}

/// R3255 -- a pool that lends its slots to inbound frames and COUNTS the
/// references to each slot itself, so a frame handed up costs no allocation.
///
/// [`RxStorage`] shares a storage through an `Arc` of its own, which is one
/// allocation per frame: the price upstream's `ZSlice` pays too, and the right
/// one for a buffer that was allocated for the frame anyway. A slot of a fixed
/// pool was not: it exists before the frame and outlives it, and what the frame
/// needs is a count of the ranges that still read it, so that the last one
/// sends the slot home. That count lives in the pool, beside the slot, and the
/// pool's handle is an `Arc` that already exists, so cloning a range is two
/// atomic increments and dropping one is two decrements.
///
/// The contract an implementer keeps:
/// - [`Self::slot_bytes`] answers the same bytes for a slot for as long as its
///   count is above zero, and nothing writes them in that time;
/// - [`Self::retain`] adds one to a slot's count, [`Self::release`] takes one
///   away, and the release that brings it to zero gives the slot back to the
///   pool. A release of a slot whose count is already zero is a defect of the
///   caller, which the implementer refuses rather than wraps.
#[cfg(feature = "rx-shared-bytes")]
pub trait RxSlotHome: Send + Sync {
    /// The whole of slot `slot`'s storage. A frame is a range of it.
    fn slot_bytes(&self, slot: usize) -> &[u8];
    /// One more range of `slot` exists.
    fn retain(&self, slot: usize);
    /// One range of `slot` is gone.
    fn release(&self, slot: usize);
}

/// One counted reference to a slot of an [`RxSlotHome`]: cloning it counts one
/// more, dropping it counts one less.
#[cfg(feature = "rx-shared-bytes")]
struct SlotLease {
    home: alloc::sync::Arc<dyn RxSlotHome>,
    slot: usize,
}

#[cfg(feature = "rx-shared-bytes")]
impl SlotLease {
    fn bytes(&self) -> &[u8] {
        self.home.slot_bytes(self.slot)
    }
}

#[cfg(feature = "rx-shared-bytes")]
impl Clone for SlotLease {
    fn clone(&self) -> Self {
        self.home.retain(self.slot);
        Self {
            home: self.home.clone(),
            slot: self.slot,
        }
    }
}

#[cfg(feature = "rx-shared-bytes")]
impl Drop for SlotLease {
    fn drop(&mut self) {
        self.home.release(self.slot);
    }
}

/// The frame a datagram lies in, where its link hands it up as shareable storage
/// (`rx-shared-bytes`): the walk carries it to every record it lends
/// ([`crate::driver_loop::InPlaceRecord::frame`]), so a dispatch hands a value or an attachment
/// on as a range of the frame rather than a copy. `None` for a datagram a link lends as bare
/// bytes and for a batch inflated into a buffer of its own.
#[cfg(feature = "rx-shared-bytes")]
pub type UnitFrame<'u> = Option<&'u RxBytes>;
/// The frame a datagram lies in: nothing, in a build that shares no frame.
#[cfg(not(feature = "rx-shared-bytes"))]
pub type UnitFrame<'u> = core::marker::PhantomData<&'u ()>;

/// An inbound frame's bytes: owned, or a range of storage the link lent.
///
/// R2971 — the lent arm is upstream's `ZSlice`
/// (`commons/zenoh-buffers/src/zslice.rs` @ `pub struct ZSlice {`): an `Arc`
/// on the storage plus a range, so cloning one shares the storage rather than
/// copying it and the storage goes home when the last range of it drops. Until
/// R2971 an inbound frame could only be an owned `Vec`, so every link that read
/// into a buffer of its own copied the frame out of it before handing it up —
/// including the node's receive pool, whose slot therefore never outlived the
/// read. This type is what lets a frame be the storage it arrived in.
///
/// Reads are through [`core::ops::Deref`] to `[u8]`, whichever arm it
/// is.
///
/// Heap profile only: the owned arm is a `Vec`. The per-session slot profile reads a
/// frame where its pool slot holds it and hands nothing up that outlives the read.
#[cfg(feature = "alloc")]
pub struct RxBytes(RxRepr);

#[cfg(feature = "alloc")]
enum RxRepr {
    Owned(Vec<u8>),
    #[cfg(feature = "rx-shared-bytes")]
    Shared {
        storage: alloc::sync::Arc<dyn RxStorage>,
        start: usize,
        end: usize,
    },
    /// R3255 -- a range of a pool slot whose references the pool counts.
    #[cfg(feature = "rx-shared-bytes")]
    Leased {
        lease: SlotLease,
        start: usize,
        end: usize,
    },
}

#[cfg(feature = "alloc")]
impl RxBytes {
    /// R3255 -- the `range` of slot `slot` of `home`, ADOPTING one reference the
    /// home has already counted for the caller: the count the pool set when it
    /// handed the slot over is this value's, and dropping it is what releases it.
    /// `None` when the slot does not hold that range, and the adopted reference
    /// is released then, so a refused range never strands its slot.
    ///
    /// The no-allocation counterpart of [`Self::shared`] (see [`RxSlotHome`]).
    #[cfg(feature = "rx-shared-bytes")]
    pub fn leased(
        home: alloc::sync::Arc<dyn RxSlotHome>,
        slot: usize,
        range: core::ops::Range<usize>,
    ) -> Option<Self> {
        let lease = SlotLease { home, slot };
        let fits = range.start <= range.end && range.end <= lease.bytes().len();
        fits.then(|| {
            Self(RxRepr::Leased {
                lease,
                start: range.start,
                end: range.end,
            })
        })
    }

    /// The `range` of `storage`, sharing it. `None` when the storage does not
    /// hold that range — upstream's `ZSlice::subslice` answers the same.
    #[cfg(feature = "rx-shared-bytes")]
    pub fn shared(
        storage: alloc::sync::Arc<dyn RxStorage>,
        range: core::ops::Range<usize>,
    ) -> Option<Self> {
        let fits = range.start <= range.end && range.end <= storage.as_slice().len();
        fits.then(|| {
            Self(RxRepr::Shared {
                storage,
                start: range.start,
                end: range.end,
            })
        })
    }

    /// The frame's bytes.
    pub fn as_slice(&self) -> &[u8] {
        match &self.0 {
            RxRepr::Owned(bytes) => bytes,
            #[cfg(feature = "rx-shared-bytes")]
            RxRepr::Shared {
                storage,
                start,
                end,
            } => storage.as_slice().get(*start..*end).unwrap_or_default(),
            #[cfg(feature = "rx-shared-bytes")]
            RxRepr::Leased { lease, start, end } => {
                lease.bytes().get(*start..*end).unwrap_or_default()
            }
        }
    }

    /// Whether the bytes are a range of lent storage rather than owned.
    #[cfg(feature = "rx-shared-bytes")]
    pub fn is_shared(&self) -> bool {
        matches!(self.0, RxRepr::Shared { .. } | RxRepr::Leased { .. })
    }

    /// R3255 -- whether the bytes are a range of a pool slot whose references the
    /// pool counts ([`Self::leased`]).
    #[cfg(feature = "rx-shared-bytes")]
    pub fn is_leased(&self) -> bool {
        matches!(self.0, RxRepr::Leased { .. })
    }

    /// Whether the bytes are a range of a chunk of SHARED MEMORY a peer sent
    /// (R3052): the payload is the page and not a copy of it.
    #[cfg(feature = "rx-shared-bytes")]
    pub fn is_shared_memory(&self) -> bool {
        self.shm_chunk().is_some()
    }

    /// The chunk of shared memory these bytes lie in, when they do.
    #[cfg(feature = "rx-shared-bytes")]
    pub fn shm_chunk(&self) -> Option<&dyn ShmChunkView> {
        match &self.0 {
            RxRepr::Owned(_) | RxRepr::Leased { .. } => None,
            RxRepr::Shared { storage, .. } => storage.shm_chunk(),
        }
    }

    /// Whether no other bytes share the storage these are a range of: what lets their holder have the
    /// storage let go of what it holds, as nothing else would read it after.
    #[cfg(all(feature = "transport-shm", feature = "rx-shared-bytes"))]
    pub fn is_sole(&self) -> bool {
        match &self.0 {
            RxRepr::Shared { storage, .. } => alloc::sync::Arc::strong_count(storage) == 1,
            RxRepr::Owned(_) | RxRepr::Leased { .. } => false,
        }
    }

    /// The host's own value behind these bytes, when they are a range of a storage that kept
    /// one ([`RxStorage::as_any`]): the range, and the value. `None` for every other storage.
    #[cfg(feature = "rx-shared-bytes")]
    pub fn host_storage(&self) -> Option<(&dyn core::any::Any, core::ops::Range<usize>)> {
        match &self.0 {
            RxRepr::Shared {
                storage,
                start,
                end,
            } => storage.as_any().map(|any| (any, *start..*end)),
            _ => None,
        }
    }

    /// `bytes` as storage that can be shared: lent behind an `Arc` where there
    /// is one, owned where there is not.
    ///
    /// The conversion a caller makes when it HAS a buffer it built itself (a
    /// decompressed batch, a reassembled message, a parked remainder) and wants
    /// the messages decoded from it to share it rather than copy out of it.
    /// `From<Vec<u8>>` is the owned arm and its sub-ranges copy; this is the
    /// arm whose sub-ranges do not. The cost is one allocation for the `Arc`,
    /// paid once per buffer and not once per message.
    pub fn lend(bytes: Vec<u8>) -> Self {
        #[cfg(feature = "rx-shared-bytes")]
        {
            let end = bytes.len();
            let storage: alloc::sync::Arc<dyn RxStorage> = alloc::sync::Arc::new(bytes);
            Self(RxRepr::Shared {
                storage,
                start: 0,
                end,
            })
        }
        #[cfg(not(feature = "rx-shared-bytes"))]
        {
            Self(RxRepr::Owned(bytes))
        }
    }

    /// These bytes as a frame that can be shared: itself when it already is, and
    /// the buffer moved (not copied) behind an `Arc` when it is owned.
    ///
    /// What a receive loop does once, to the unit it was handed, before it
    /// decodes: every range taken of the result afterwards is a reference to the
    /// one storage and not a copy out of it. The cost is the one allocation
    /// [`Self::lend`] pays. Without `rx-shared-bytes` there is nothing to share
    /// and the bytes come back as they were.
    pub fn into_lent(self) -> Self {
        match self.0 {
            RxRepr::Owned(bytes) => Self::lend(bytes),
            #[cfg(feature = "rx-shared-bytes")]
            RxRepr::Shared { .. } | RxRepr::Leased { .. } => self,
        }
    }

    /// The `range` of THESE bytes (positions in `self`, not in the storage
    /// behind it), sharing the storage when there is one. `None` when `range`
    /// does not lie inside the bytes -- upstream's `ZSlice::subslice` answers the
    /// same.
    ///
    /// A lent frame's sub-range is a second reference to the same storage, so
    /// the storage goes home when the last of them drops. An OWNED frame has no
    /// storage to share, and its sub-range is a copy: that is what a `Vec`
    /// allows, and it is what the owned arm already cost before this existed.
    /// A caller that needs the sharing makes the frame lent first.
    pub fn subslice(&self, range: core::ops::Range<usize>) -> Option<Self> {
        let len = self.as_slice().len();
        if range.start > range.end || range.end > len {
            return None;
        }
        Some(match &self.0 {
            RxRepr::Owned(bytes) => Self(RxRepr::Owned(bytes.get(range)?.to_vec())),
            #[cfg(feature = "rx-shared-bytes")]
            RxRepr::Shared { storage, start, .. } => Self(RxRepr::Shared {
                storage: storage.clone(),
                start: start.checked_add(range.start)?,
                end: start.checked_add(range.end)?,
            }),
            #[cfg(feature = "rx-shared-bytes")]
            RxRepr::Leased { lease, start, .. } => Self(RxRepr::Leased {
                lease: lease.clone(),
                start: start.checked_add(range.start)?,
                end: start.checked_add(range.end)?,
            }),
        })
    }

    /// R3124 -- a payload of `parts`, kept apart: upstream's `ZBuf` of several `ZSlice`s. Each
    /// part stays what it is, a range of the storage it lies in, so a payload of several
    /// shared-memory slices is the pages and not a copy of them; reading the payload as one run
    /// ([`Self::as_slice`]) joins the parts the first time, once.
    ///
    /// One part is that part, and none is the empty payload: a list of fewer than two is not a
    /// list. A part that is itself a list is spread into this one, so a list is flat. Off
    /// `rx-shared-bytes` there is no storage to keep apart and the parts are joined.
    pub fn sliced(parts: Vec<RxBytes>) -> Self {
        #[cfg(feature = "rx-shared-bytes")]
        {
            let mut flat = Vec::with_capacity(parts.len());
            for part in parts {
                if let Some(inner) = part.whole_parts() {
                    flat.extend(inner.iter().cloned());
                } else if !part.is_empty() {
                    flat.push(part);
                }
            }
            match flat.len() {
                0 => Self(RxRepr::Owned(Vec::new())),
                1 => flat.remove(0),
                _ => {
                    let end = flat.iter().map(|part| part.len()).sum();
                    Self(RxRepr::Shared {
                        storage: alloc::sync::Arc::new(SlicedStorage {
                            parts: flat,
                            joined: std::sync::OnceLock::new(),
                        }),
                        start: 0,
                        end,
                    })
                }
            }
        }
        #[cfg(not(feature = "rx-shared-bytes"))]
        {
            let mut run = Vec::new();
            for part in &parts {
                run.extend_from_slice(part.as_slice());
            }
            Self(RxRepr::Owned(run))
        }
    }

    /// The length of the payload when it is ONE run, which is nearly every payload a peer sends:
    /// what [`Self::slices`] would hand out as its only slice, without building the iterator and
    /// walking it. `None` for a payload built by [`Self::sliced`] from several slices, which the
    /// caller reads through [`Self::slices`].
    pub fn single_run_len(&self) -> Option<usize> {
        match &self.0 {
            RxRepr::Owned(bytes) => Some(bytes.len()),
            #[cfg(feature = "rx-shared-bytes")]
            RxRepr::Leased { start, end, .. } => Some(end.saturating_sub(*start)),
            #[cfg(feature = "rx-shared-bytes")]
            RxRepr::Shared { start, end, .. } => {
                if *start == 0 && self.whole_parts().is_some() {
                    None
                } else {
                    Some(end.saturating_sub(*start))
                }
            }
        }
    }

    /// R3124 -- how many slices the payload is: more than one only for a payload built by
    /// [`Self::sliced`] from several, and only while it is whole (a range taken of it is one
    /// run); none for an empty payload.
    pub fn slice_count(&self) -> usize {
        self.slices().count()
    }

    /// R3124 -- the slices of the payload, in order: upstream's `ZBytes::slices`
    /// (`zenoh/src/api/bytes.rs` @ `pub fn slices(&self) -> ZBytesSliceIterator<'_> {`). One slice,
    /// the whole payload, unless it was built from several, whose pages are read where they are.
    pub fn slices(&self) -> RxSlices<'_> {
        #[cfg(feature = "rx-shared-bytes")]
        if let Some(parts) = self.whole_parts() {
            return RxSlices(RxSlicesRepr::Parts(parts.iter()));
        }
        // An empty payload has no slices, as upstream's `ZBuf` holds none for it
        // (`zbuf.rs` @ `pub fn push_zslice(&mut self, zslice: ZSlice) {` drops an empty one).
        RxSlices(RxSlicesRepr::One(
            Some(self.as_slice()).filter(|run| !run.is_empty()),
        ))
    }

    /// The parts of a payload built by [`Self::sliced`], while the payload is the whole of them:
    /// a range taken of it (`subslice`) is a run of the joined bytes and has none.
    #[cfg(feature = "rx-shared-bytes")]
    fn whole_parts(&self) -> Option<&[RxBytes]> {
        let RxRepr::Shared {
            storage,
            start: 0,
            end,
        } = &self.0
        else {
            return None;
        };
        let parts = storage.parts()?;
        (parts.iter().map(|part| part.len()).sum::<usize>() == *end).then_some(parts)
    }

    /// The bytes as an owned `Vec`: moved out when owned, copied when lent.
    pub fn into_vec(self) -> Vec<u8> {
        match self.0 {
            RxRepr::Owned(bytes) => bytes,
            #[cfg(feature = "rx-shared-bytes")]
            RxRepr::Shared { .. } | RxRepr::Leased { .. } => self.as_slice().to_vec(),
        }
    }
}

#[cfg(feature = "alloc")]
impl From<Vec<u8>> for RxBytes {
    fn from(bytes: Vec<u8>) -> Self {
        Self(RxRepr::Owned(bytes))
    }
}

/// R3124 -- the slices of a payload in order ([`RxBytes::slices`]): a view of each, where it lies.
#[cfg(feature = "alloc")]
pub struct RxSlices<'a>(RxSlicesRepr<'a>);

#[cfg(feature = "alloc")]
enum RxSlicesRepr<'a> {
    /// The payload was built from several slices.
    #[cfg(feature = "rx-shared-bytes")]
    Parts(core::slice::Iter<'a, RxBytes>),
    /// The payload is one run, handed out once.
    One(Option<&'a [u8]>),
}

#[cfg(feature = "alloc")]
impl<'a> Iterator for RxSlices<'a> {
    type Item = &'a [u8];

    fn next(&mut self) -> Option<&'a [u8]> {
        match &mut self.0 {
            #[cfg(feature = "rx-shared-bytes")]
            RxSlicesRepr::Parts(parts) => parts.next().map(RxBytes::as_slice),
            RxSlicesRepr::One(one) => one.take(),
        }
    }
}

#[cfg(feature = "alloc")]
impl core::ops::Deref for RxBytes {
    type Target = [u8];

    fn deref(&self) -> &[u8] {
        self.as_slice()
    }
}

#[cfg(feature = "alloc")]
impl AsRef<[u8]> for RxBytes {
    fn as_ref(&self) -> &[u8] {
        self.as_slice()
    }
}

/// A lent frame's clone shares its storage, as upstream's `ZSlice` clone does;
/// an owned one's copies, as the `Vec` it is.
#[cfg(feature = "alloc")]
impl Clone for RxBytes {
    fn clone(&self) -> Self {
        match &self.0 {
            RxRepr::Owned(bytes) => Self(RxRepr::Owned(bytes.clone())),
            #[cfg(feature = "rx-shared-bytes")]
            RxRepr::Shared {
                storage,
                start,
                end,
            } => Self(RxRepr::Shared {
                storage: storage.clone(),
                start: *start,
                end: *end,
            }),
            #[cfg(feature = "rx-shared-bytes")]
            RxRepr::Leased { lease, start, end } => Self(RxRepr::Leased {
                lease: lease.clone(),
                start: *start,
                end: *end,
            }),
        }
    }
}

/// The bytes, as a `Vec` of them prints: which arm holds them is not part of
/// what a frame says.
#[cfg(feature = "alloc")]
impl core::fmt::Debug for RxBytes {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        core::fmt::Debug::fmt(self.as_slice(), f)
    }
}

#[cfg(feature = "alloc")]
impl PartialEq for RxBytes {
    fn eq(&self, other: &Self) -> bool {
        self.as_slice() == other.as_slice()
    }
}

#[cfg(feature = "alloc")]
impl Eq for RxBytes {}

#[cfg(feature = "alloc")]
impl PartialEq<[u8]> for RxBytes {
    fn eq(&self, other: &[u8]) -> bool {
        self.as_slice() == other
    }
}

#[cfg(feature = "alloc")]
impl PartialEq<&[u8]> for RxBytes {
    fn eq(&self, other: &&[u8]) -> bool {
        self.as_slice() == *other
    }
}

#[cfg(feature = "alloc")]
impl<const N: usize> PartialEq<[u8; N]> for RxBytes {
    fn eq(&self, other: &[u8; N]) -> bool {
        self.as_slice() == other.as_slice()
    }
}

#[cfg(feature = "alloc")]
impl<const N: usize> PartialEq<&[u8; N]> for RxBytes {
    fn eq(&self, other: &&[u8; N]) -> bool {
        self.as_slice() == other.as_slice()
    }
}

#[cfg(feature = "alloc")]
impl PartialEq<Vec<u8>> for RxBytes {
    fn eq(&self, other: &Vec<u8>) -> bool {
        self.as_slice() == other.as_slice()
    }
}

#[cfg(feature = "alloc")]
impl PartialEq<RxBytes> for Vec<u8> {
    fn eq(&self, other: &RxBytes) -> bool {
        self.as_slice() == other.as_slice()
    }
}

/// Inbound frame received from a link: its bytes, owned or lent (see
/// [`RxBytes`]), and where a shared medium says they came from.
#[cfg(feature = "alloc")]
#[derive(Debug)]
pub struct RxFrame {
    pub bytes: RxBytes,
    /// The datagram SOURCE address, when the link is a shared medium that
    /// needs per-message attribution. `None` on point-to-point links
    /// (unicast TCP/UDP — one peer per socket, so the source is implicit);
    /// `Some` on a MULTICAST link, where the group carries traffic from
    /// many peers and inbound Frame / KeepAlive / Close (which do NOT carry
    /// the sender zid on the wire) are attributed to a peer by their source
    /// address — the zenoh-pico multicast model (`_z_find_peer_entry(addr)`,
    /// the peer found by `_remote_addr`). Round C/H.
    pub src: Option<core::net::SocketAddr>,
}

#[cfg(feature = "alloc")]
impl RxFrame {
    /// A point-to-point inbound frame (no source attribution needed — the
    /// link has one implicit peer). The common case for unicast links.
    pub fn new(bytes: impl Into<RxBytes>) -> Self {
        Self {
            bytes: bytes.into(),
            src: None,
        }
    }

    /// A shared-medium (multicast) inbound frame carrying its datagram
    /// source address for per-peer attribution.
    pub fn with_src(bytes: impl Into<RxBytes>, src: core::net::SocketAddr) -> Self {
        Self {
            bytes: bytes.into(),
            src: Some(src),
        }
    }
}

/// Single event source surfaced by a link driver. R51 baseline
/// emits only Ready / Rx / Lost; backpressure + framing_error +
/// tx_drained land when their consumers (codec-level decoder +
/// session FSM) are wired.
#[cfg(feature = "alloc")]
#[derive(Debug)]
pub enum LinkEvent {
    Ready,
    Rx(RxFrame),
    Lost { cause: LostCause },
}

pub use wz_link_cause::{kind_of_socket_error, LinkCause, LinkCauseKind};

/// What a link's close waits for ([`BoxedLinkDriver::close`]) once it has written what its stream
/// takes at once. A link whose peer is gone waits for neither ([`BoxedLinkDriver::peer_gone`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CloseWait {
    /// The stream's room for what the link holds, no longer than the close's wait
    /// ([`TxPipeline::close_wait_us`]), and not the peer's end.
    Room,
    /// The room as [`Self::Room`], then the peer's end of its stream, or its silence for the lease it
    /// said with every byte in its stack, within the link's linger.
    PeerEnd,
}

/// Why a link's session lost its link, as its driver saw it. What a face's departure tells a
/// program of it is [`Self::link_cause`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LostCause {
    PeerClosed,
    Timeout,
    /// The stack failed the link, with the host's own number for it (`errno`, a Winsock code);
    /// `0` when the stack gave none.
    OsError(i32),
    /// R2608 — `close_link_on_expiration` tore this link down because the
    /// PEER'S CERTIFICATE CHAIN reached its earliest `not_after`, not because
    /// anything went wrong on the wire.
    ///
    /// A variant rather than a reuse of [`Self::Timeout`]: that one already
    /// means "the peer went quiet for too long", and a certificate deadline is
    /// a different fact about a healthy link. Folding the two together is the
    /// one-word-two-meanings shape this workspace keeps paying for, and it
    /// would make a log unreadable exactly where an operator is asking WHY a
    /// working session dropped.
    ///
    /// DERIVED as cheap before it was added: nothing in this workspace BRANCHES
    /// on a `LostCause`. The session FSM's only cause-match is over
    /// `LinkDropCause`, a different enum, so this variant is diagnostic and
    /// costs no arm anywhere.
    ///
    /// ⚠ The quic link does NOT report this yet: it closes the `quinn::Connection`
    /// and quinn maps that to `NotConnected`, which surfaces as
    /// [`Self::OsError`] — the divergence R2600 named and this round does not
    /// retire.
    CertificateExpired,
    /// R2927 — THIS side tore the link down because the peer sent a Frame or
    /// Fragment at a non-DEFAULT priority over a session that negotiated no
    /// QoS. Upstream refuses such a frame as a link error: its rx task fails
    /// (`io/zenoh-transport/src/unicast/universal/rx.rs` @
    /// `} else if priority == Priority::DEFAULT {`) and the transport deletes
    /// the link, closing it without a Close message and deleting the
    /// transport when it was the last link
    /// (`io/zenoh-transport/src/unicast/universal/transport.rs` @
    /// `let Some((is_last, stl, associated_link)) = zwrite!(self.links).remove_link(&link) else {`).
    /// The session's `link.lost` path is that teardown here.
    UnknownPriority,
    /// THIS side tore the link down because a Frame or Fragment on the
    /// reliable channel carried a sequence number that jumped forward, so
    /// frames the peer sent never arrived. Upstream accepts the jump; the
    /// `reliable-gap-reconnect` policy ends the link instead, so a supervisor
    /// that reopens the session also redoes the declaration sync the lost
    /// frames may have carried.
    ReliableGap,
    /// THIS side's close let go of the link at its due with its peer not yet holding every byte,
    /// or, over a stack that cannot tell, not yet at the end of its stream: what the stack still held for the peer may be thrown
    /// away when the peer sends again. The close bounds each wait, one keep-alive interval for a
    /// stream that takes nothing and the build's linger for the peer's end
    /// ([`crate::caps::LINK_CLOSE_LINGER_US`]), so this is how a close that gave up is told apart
    /// from one its peer ended.
    CloseExpired,
    /// THIS side's close ended the link in order: it wrote what it held, ended its stream's
    /// sending half, and its peer had it all or ended its own, or the close waits for neither.
    /// Not [`Self::PeerClosed`], the end of a link this side did not close: a link that ends on
    /// both sides tells which end's close began it.
    ClosedHere,
    /// THIS side ended the link on a unit of its framing it cannot read: a length past its receive
    /// buffer, as zenoh-pico's stream read refuses one
    /// (`vendor/zenoh-pico/src/transport/common/rx.c` @ `return _Z_ERR_TRANSPORT_NO_SPACE;`), a
    /// frame its framing refuses, or one its buffer's count leaves no room for the rest of. Not
    /// [`Self::PeerClosed`]: the peer ended nothing, and its link still takes bytes, so the
    /// session's `loss-close` policy decides whether a Close tells it, as for a read that failed.
    Unreadable,
    /// The stack that carries the link said why it went: a transport the program supplies, which
    /// names the kind and its own number (`zext_transport_closed`), or which says the link closed
    /// or a send on it failed, told with the kind of the event. The statement ends the link on that
    /// stack, which takes no more bytes over it.
    Stated(LinkCause),
    /// The secure channel over the link's stream failed, with its own number
    /// ([`Self::of_channel`]): a certificate one end does not take, an alert, a record that does not
    /// open. The stream below still takes bytes, as it does past any read that failed.
    #[cfg(feature = "call-cause")]
    Channel(i32),
    /// What THIS side found of the link's end that no other cause here says, by its kind: a stream
    /// that ended inside a unit ([`Self::inside`]), or what [`Self::found`] is told of. The link
    /// still takes bytes, as one that ended for the cause this one stands in place of does.
    #[cfg(feature = "call-cause")]
    Found(LinkCauseKind),
}

/// How much of a unit of its framing a link held as it ended: what tells an end inside a unit from
/// one between two. It holds nothing in a build that tells the two alike (no `call-cause`).
#[derive(Debug, Clone, Copy)]
pub struct UnitPart {
    #[cfg(feature = "call-cause")]
    held: bool,
}

impl UnitPart {
    /// None of one: the link ended between two units, or not at its stream's end.
    pub const NONE: Self = Self::held(0);

    /// `bytes` of one, not all.
    #[inline(always)]
    pub const fn held(bytes: usize) -> Self {
        #[cfg(not(feature = "call-cause"))]
        let _ = bytes;
        Self {
            #[cfg(feature = "call-cause")]
            held: bytes > 0,
        }
    }
}

impl LostCause {
    /// A failure of the secure channel over the link's stream, `code` being the channel's own
    /// number: [`Self::OsError`] with no number, as it is of no host's, in a build that tells no
    /// program why (`call-cause` off).
    pub const fn of_channel(code: i32) -> Self {
        #[cfg(feature = "call-cause")]
        {
            Self::Channel(code)
        }
        #[cfg(not(feature = "call-cause"))]
        {
            let _ = code;
            Self::OsError(0)
        }
    }

    /// This side found `kind` of the link's end, told as `otherwise` in a build that names no such
    /// kind (no `call-cause`).
    #[inline(always)]
    pub const fn found(kind: LinkCauseKind, otherwise: Self) -> Self {
        #[cfg(feature = "call-cause")]
        {
            let _ = otherwise;
            Self::Found(kind)
        }
        #[cfg(not(feature = "call-cause"))]
        {
            let _ = kind;
            otherwise
        }
    }

    /// This cause as that of a link that held `part` of a unit as it ended: the peer's end of its
    /// stream, read here or told by the stack that carries the link, is an end inside the unit where
    /// the link held some of one. Any other cause says itself why the rest never came.
    #[inline(always)]
    pub fn inside(self, part: UnitPart) -> Self {
        #[cfg(feature = "call-cause")]
        if part.held {
            return match self {
                Self::PeerClosed => Self::Found(LinkCauseKind::MidFrame),
                Self::Stated(LinkCause {
                    kind: LinkCauseKind::ClosedByPeer,
                    native,
                }) => Self::Stated(LinkCause::new(LinkCauseKind::MidFrame, native)),
                other => other,
            };
        }
        let _ = part;
        self
    }

    /// Whether the secure channel over the link's stream said it ([`Self::of_channel`]): what the
    /// peer said of the end, or a record that does not open. Never in a build that tells no program
    /// why.
    #[inline(always)]
    pub const fn said_by_channel(self) -> bool {
        #[cfg(feature = "call-cause")]
        {
            matches!(self, Self::Channel(_))
        }
        #[cfg(not(feature = "call-cause"))]
        {
            false
        }
    }

    /// Whether a link that ended for this cause takes its session's Close still: it ended by what it
    /// read, a unit it could not or the end of what its peer sends, and the peer may read on.
    #[inline(always)]
    pub const fn ended_by_reading(self) -> bool {
        #[cfg(feature = "call-cause")]
        if matches!(self, Self::Found(_)) {
            return true;
        }
        matches!(self, Self::Unreadable | Self::PeerClosed)
    }

    /// Whether this end let go of the link while it could still write to it, so the session's
    /// `loss-close` policy may have a Close written first: a link the peer ended, whose read or
    /// send failed, or whose read met a unit it cannot read, and not one the network reset, nor one
    /// its stack said went (`Self::Stated`), neither of which takes more bytes, nor one this side
    /// tore down for a cause of its own (a certificate's deadline, a frame it refused, a close that
    /// gave up), which upstream ends with nothing written.
    pub fn may_tell_peer(self) -> bool {
        match self {
            Self::PeerClosed | Self::Timeout | Self::OsError(_) => {
                self.link_cause().kind != LinkCauseKind::Reset
            }
            // The stack ended the link as it said so, whatever the kind: a Close staged for it has
            // no link to go over, and the session would stand closing on it.
            Self::Stated(_) => false,
            // zenoh-pico's read task fails on such a unit as on any read that fails, so the
            // policy decides for it as it decides for those.
            Self::Unreadable => true,
            #[cfg(feature = "call-cause")]
            Self::Channel(_) => true,
            // As the cause each stands in place of (`Self::found`).
            #[cfg(feature = "call-cause")]
            Self::Found(_) => true,
            Self::CertificateExpired
            | Self::UnknownPriority
            | Self::ReliableGap
            | Self::CloseExpired
            | Self::ClosedHere => false,
        }
    }

    /// What a face's departure tells a program of the loss: the peer's close, a timeout, the
    /// host's number read by its kind ([`LinkCause::of_os_error`]), what the stack stated, and a
    /// teardown of this side's own (a certificate's deadline, a frame the session refused, a unit
    /// the link could not read, a close that gave up on its peer or one that ended in order) as
    /// `Other`, there being no number of a stack for it. A build with `call-cause` names what this
    /// side found, what the peer sent that it could not take, a certificate that ran out, and its own
    /// close however it ended, by their own kinds.
    // Out of line: a link's end is read by it twice in one body and again behind that body.
    #[cfg_attr(feature = "call-cause", inline(never))]
    pub fn link_cause(self) -> LinkCause {
        match self {
            Self::PeerClosed => LinkCause::new(LinkCauseKind::ClosedByPeer, 0),
            Self::Timeout => LinkCause::new(LinkCauseKind::Timeout, 0),
            Self::OsError(0) => LinkCause::new(LinkCauseKind::Other, 0),
            Self::OsError(code) => LinkCause::of_os_error(code),
            #[cfg(feature = "call-cause")]
            Self::CloseExpired | Self::ClosedHere => LinkCause::new(LinkCauseKind::ClosedHere, 0),
            #[cfg(feature = "call-cause")]
            Self::UnknownPriority | Self::ReliableGap | Self::Unreadable => {
                LinkCause::new(LinkCauseKind::Protocol, 0)
            }
            #[cfg(not(feature = "call-cause"))]
            Self::CloseExpired
            | Self::ClosedHere
            | Self::UnknownPriority
            | Self::ReliableGap
            | Self::Unreadable
            | Self::CertificateExpired => LinkCause::new(LinkCauseKind::Other, 0),
            #[cfg(feature = "call-cause")]
            Self::CertificateExpired => LinkCause::new(LinkCauseKind::Secure, 0),
            Self::Stated(cause) => cause,
            #[cfg(feature = "call-cause")]
            Self::Channel(code) => LinkCause::new(LinkCauseKind::Secure, code),
            #[cfg(feature = "call-cause")]
            Self::Found(kind) => LinkCause::new(kind, 0),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The line of a close names apart what never left, what left and the peer's host did not
    /// acknowledge, and that nothing tells; what the peer's program read it names wherever it says
    /// either of the last two, and it calls none of it lost. A close that left none of them has no
    /// line. Turned red by one of the three left out of the line, or said where there is none of it.
    #[cfg(feature = "alloc")]
    #[test]
    fn the_line_of_a_close_names_apart_what_this_end_can_tell() {
        let left = |never_left, bytes, untold| {
            let mut unacknowledged = Unacknowledged::of(bytes);
            // Of a link whose peer ended it first nothing is said, whatever the others' line says.
            unacknowledged.add(Unacknowledged::UNCOUNTED);
            if untold {
                unacknowledged.add(Unacknowledged::UNTOLD);
            }
            CloseLeft {
                never_left,
                of: "messages",
                bytes: 40,
                session_closed: false,
                unacknowledged,
            }
        };
        assert!(left(0, 0, false).is_none());
        let never = "2 messages of 40 bytes, taken to be sent, never left: their link ended first";
        let held = "7 bytes the stream took were not acknowledged by the peer's host before the \
                    link closed: whether they reach it is not known";
        let untold = "nothing tells what the peer's host had acknowledged before the link closed";
        let read = "what it did acknowledge, its program may not have read";
        for (left, parts) in [
            (left(2, 0, false), &[never][..]),
            (left(0, 7, false), &[held, read][..]),
            (left(0, 0, true), &[untold, read][..]),
            (left(2, 7, false), &[never, held, read][..]),
            (left(2, 7, true), &[never, held, untold, read][..]),
        ] {
            assert!(!left.is_none(), "{left:?}");
            assert_eq!(alloc::format!("{left}"), parts.join("; "));
        }
    }

    /// The bytes of several links are one sum, which stays at the most it says rather than read as a mark,
    /// and a link whose stack counts none keeps that told whatever comes beside it, apart from whether its
    /// peer lived. Its word reads back as it was. Turned red by a sum that reaches the marks, or by a mark
    /// taken for a byte or for the other.
    #[test]
    fn unacknowledged_bytes_add_up_apart_from_what_no_stack_counts() {
        use Unacknowledged as Held;
        let read = |parts: &[Held]| {
            let mut sum = Held::NONE;
            parts.iter().for_each(|&part| sum.add(part));
            assert_eq!(Held::from_word(sum.to_word()), sum);
            (sum.bytes(), sum.uncounted(), sum.untold())
        };
        let of = Held::of;
        let most = u32::MAX >> 2;
        assert_eq!(read(&[of(3), of(4)]), (7, false, false));
        assert_eq!(read(&[of(3), Held::UNCOUNTED, of(4)]), (7, true, false));
        assert_eq!(read(&[Held::UNTOLD, of(4)]), (4, true, true));
        assert_eq!(read(&[Held::UNTOLD, Held::UNCOUNTED]), (0, true, true));
        assert_eq!(read(&[of(u32::MAX)]), (most, false, false));
        assert_eq!(read(&[of(most), of(most)]), (most, false, false));
        let whole = [of(most), Held::UNTOLD, of(1)];
        assert_eq!(read(&whole), (most, true, true));
    }

    /// What stayed behind in its session's close is not said to have lost its link, and messages whose
    /// bytes nothing counted are not said to have none. Turned red by a line that names one reason for
    /// both ends, or that says a number no one counted.
    #[cfg(feature = "alloc")]
    #[test]
    fn the_line_of_a_close_names_its_own_reason_and_no_byte_it_did_not_count() {
        let left = |bytes, session_closed| CloseLeft {
            never_left: 1,
            of: "messages",
            bytes,
            session_closed,
            unacknowledged: Unacknowledged::NONE,
        };
        for (left, line) in [
            (
                left(7, true),
                "1 messages of 7 bytes, taken to be sent, never left: \
                 the close of their session ended first",
            ),
            (
                left(0, true),
                "1 messages, taken to be sent, never left: the close of their session ended first",
            ),
            (
                left(7, false),
                "1 messages of 7 bytes, taken to be sent, never left: their link ended first",
            ),
        ] {
            assert_eq!(alloc::format!("{left}"), line);
        }
    }

    /// A secure channel's failure is told as such, with the channel's number, and lets the peer be
    /// told a Close as a failed read does. Turned red by one told as another failure of the host's.
    #[cfg(feature = "call-cause")]
    #[test]
    fn a_channels_failure_is_told_with_its_own_number() {
        let lost = LostCause::of_channel(-7);
        assert_eq!(lost.link_cause(), LinkCause::new(LinkCauseKind::Secure, -7));
        assert!(lost.may_tell_peer());
    }

    /// A wait is asked whole of links that wait for room, and as none of links that answer at
    /// once, the message's kind kept either way: a droppable message is still asked as one.
    /// Turned red by links that answer at once asked to wait, by links that wait asked for less
    /// than the wait, or by a wait whose kind is lost.
    #[cfg(all(
        wz_data_send,
        feature = "storage-profile",
        any(feature = "session-unicast", feature = "session-multicast")
    ))]
    #[test]
    fn a_wait_is_asked_whole_of_links_that_wait_and_as_none_of_the_others() {
        let drop = RoomWait::Drop { wait_us: 7 };
        let block = RoomWait::Block { wait_us: 9 };
        assert_eq!(
            [drop.for_links(true), block.for_links(true)],
            [drop, block],
            "links that wait"
        );
        assert_eq!(
            [drop.for_links(false), block.for_links(false)],
            [
                RoomWait::Drop { wait_us: 0 },
                RoomWait::Block { wait_us: 0 }
            ],
            "links that answer at once"
        );
    }

    /// The subject's shapes keep "could not determine" apart from "on no NIC": an IP link whose
    /// address resolved to nothing is `None`, an addressless link's stated empty set is
    /// `Some([])`, and a group's NIC is its `#iface=` name as written, the NICs holding its
    /// address, or none where no `#iface=` names one. Turned red by a constructor that folds
    /// `None` into an empty set, which would make a rule narrowed by `interfaces` skip a link
    /// it cannot read.
    #[cfg(feature = "alloc")]
    #[test]
    fn a_link_subjects_shapes_keep_an_unread_set_apart_from_an_empty_one() {
        let bounds = InterfaceBounds::BUILD;
        let lo = || InterfaceNames::one(bounds, "lo");
        let ip = LinkSubject::ip(LinkKind::Tcp, lo());
        assert_eq!((ip.kind, ip.interfaces), (Some(LinkKind::Tcp), lo()));
        assert_eq!(LinkSubject::ip(LinkKind::Udp, None).interfaces, None);
        assert!(LinkSubject::ip(LinkKind::Udp, None).matches_interfaces(&[String::from("x")]));
        assert!(LinkSubject::ip(LinkKind::Tcp, lo()).matches_interfaces(&[String::from("lo")]));

        let piped = LinkSubject::addressless(LinkKind::Unixpipe, InterfaceNames::NONE);
        assert_eq!(piped.interfaces, Some(InterfaceNames::NONE));
        assert!(!piped.matches_interfaces(&[String::from("lo")]));

        let named = LinkSubject::group(LinkKind::Udp, Some("eth7"), bounds, |_| unreachable!());
        assert_eq!(named.interfaces, InterfaceNames::one(bounds, "eth7"));
        let by_address = LinkSubject::group(LinkKind::Udp, Some("127.0.0.1"), bounds, |address| {
            assert_eq!(address, core::net::IpAddr::from([127, 0, 0, 1]));
            lo()
        });
        assert_eq!(by_address.interfaces, lo());
        let unpinned = LinkSubject::group(LinkKind::Udp, None, bounds, |_| unreachable!());
        assert_eq!(
            (unpinned.kind, unpinned.interfaces),
            (Some(LinkKind::Udp), None)
        );
    }

    /// A serial link states its device's name, the last component of its path, and nothing for
    /// a link on pins or a path that ends in a separator. Turned red by a name that keeps the
    /// directory, which no NIC list carries.
    #[test]
    fn a_serial_link_states_its_devices_name() {
        let bounds = InterfaceBounds::BUILD;
        let named = |path| LinkSubject::serial_device_names(bounds, Some(path));
        assert!(named("/dev/ttyUSB0").is_some_and(|names| names.iter().eq(["ttyUSB0"])));
        assert!(named("COM3").is_some_and(|names| names.iter().eq(["COM3"])));
        assert_eq!(named("/dev/"), Some(InterfaceNames::NONE));
        assert_eq!(
            LinkSubject::serial_device_names(bounds, None),
            Some(InterfaceNames::NONE)
        );
        let short = InterfaceBounds {
            name_bytes: 3,
            ..bounds
        };
        assert_eq!(
            LinkSubject::serial_device_names(short, Some("/dev/ttyUSB0")),
            None,
            "a device name past the bytes is not told"
        );
    }

    /// A transport's partition of the stats registry keeps a lock of its own (`OwnLocked`): a
    /// send, the read and the session's calls each count into it under the locks of their own
    /// paths, which hold none in common where several threads drive the faces. Turned red, at
    /// build, by the partition taken off the list.
    #[cfg(feature = "transport-stats")]
    #[test]
    fn a_transports_stats_partition_keeps_a_lock_of_its_own() {
        fn own_locked<T: OwnLocked>() -> &'static str {
            core::any::type_name::<T>()
        }
        assert!(
            own_locked::<crate::stats_registry::TransportMetrics>().contains("TransportMetrics")
        );
    }

    /// The declarations a session keeps for a reopen and the interests awaiting their finals keep
    /// a lock of their own (`OwnLocked`): a declaration records them from the thread that sends
    /// it under that send's locks, the keep-alives' turn takes the retractions owed and the read
    /// notes a final under theirs, with no lock in common where several threads drive the faces.
    /// Turned red, at build, by either taken off the list.
    #[cfg(all(feature = "session-reconnect", feature = "session-unicast"))]
    #[test]
    fn the_declarations_kept_for_a_reopen_keep_a_lock_of_their_own() {
        fn own_locked<T: OwnLocked>() -> &'static str {
            core::any::type_name::<T>()
        }
        assert!(own_locked::<crate::reconnect::DeclarationCache>().ends_with("DeclarationCache"));
        assert!(
            own_locked::<crate::declaration_sync::DeclarationSync>().ends_with("DeclarationSync")
        );
    }

    /// The session's facts and a transport's queue shape keep a lock of their own (`OwnLocked`):
    /// the read's step, a publish's leg and the session's calls reach them with no lock in common
    /// where several threads drive the faces. Turned red, at build, by either taken off the list.
    #[cfg(feature = "session-unicast")]
    #[test]
    fn the_sessions_facts_and_queue_shape_keep_a_lock_of_their_own() {
        fn own_locked<T: OwnLocked>() -> &'static str {
            core::any::type_name::<T>()
        }
        assert!(own_locked::<crate::session_actions::SessionFacts>().ends_with("SessionFacts"));
        assert!(own_locked::<Option<TxQueueShape>>().contains("TxQueueShape"));
    }

    /// Each loss is told as its kind: the peer's close and a timeout as theirs, a host's number by
    /// its kind with the number kept, a failure with no number and this side's own teardowns as
    /// `Other`, and what a stack stated as it stated it. Turned red by a loss told as another
    /// kind, or a number dropped.
    #[test]
    fn a_loss_is_told_as_its_kind() {
        assert_eq!(
            LostCause::PeerClosed.link_cause(),
            LinkCause::new(LinkCauseKind::ClosedByPeer, 0)
        );
        assert_eq!(
            LostCause::Timeout.link_cause(),
            LinkCause::new(LinkCauseKind::Timeout, 0)
        );
        assert_eq!(
            LostCause::OsError(0).link_cause(),
            LinkCause::new(LinkCauseKind::Other, 0)
        );
        assert_eq!(
            LostCause::OsError(42).link_cause(),
            LinkCause::of_os_error(42)
        );
        assert_eq!(LostCause::OsError(42).link_cause().native, 42);
        // What the peer sent that this side could not take, this side's own close, in order or given
        // up on, and a certificate that ran out are told as such where the kinds that fit are told.
        let (against, closed, secure) = if cfg!(feature = "call-cause") {
            (
                LinkCauseKind::Protocol,
                LinkCauseKind::ClosedHere,
                LinkCauseKind::Secure,
            )
        } else {
            (
                LinkCauseKind::Other,
                LinkCauseKind::Other,
                LinkCauseKind::Other,
            )
        };
        assert_eq!(
            LostCause::CertificateExpired.link_cause(),
            LinkCause::new(secure, 0)
        );
        for own in [
            LostCause::UnknownPriority,
            LostCause::ReliableGap,
            LostCause::Unreadable,
        ] {
            assert_eq!(own.link_cause(), LinkCause::new(against, 0), "{own:?}");
        }
        for own in [LostCause::CloseExpired, LostCause::ClosedHere] {
            assert_eq!(own.link_cause(), LinkCause::new(closed, 0), "{own:?}");
        }
        let stated = LinkCause::new(LinkCauseKind::Refused, -7);
        assert_eq!(LostCause::Stated(stated).link_cause(), stated);
    }

    /// A link this side ended on a unit it cannot read still takes bytes, so the session's
    /// `loss-close` policy may have a Close tell the peer, as for a read that failed; a frame the
    /// session refused, and a reset link, end quiet. Turned red by `LostCause::may_tell_peer`
    /// answering `false` for `Unreadable`, which ends every such link with nothing written.
    #[test]
    fn a_link_ended_on_a_unit_it_cannot_read_may_tell_its_peer() {
        assert!(LostCause::Unreadable.may_tell_peer());
        assert!(
            LostCause::OsError(0).may_tell_peer(),
            "CONTROL: a failed read"
        );
        assert!(
            !LostCause::UnknownPriority.may_tell_peer(),
            "CONTROL: a frame the session refused"
        );
        assert!(
            !LostCause::Stated(LinkCause::new(LinkCauseKind::Reset, 0)).may_tell_peer(),
            "CONTROL: a reset link takes no bytes"
        );
    }

    /// The peer's end of its stream is told as an end inside a frame where the link held part of a
    /// unit, whether it was read here or stated by the link's stack, the stack's number kept; between
    /// two units, and for any other cause, it is told as it was. What this side found itself is told by
    /// its kind, and either may still tell the peer as the cause in whose place it stands; a stated
    /// end may not. Turned red by `LostCause::inside` answering the cause it was given for a part
    /// held, or another for none, and by `Found` left out of `LostCause::ended_by_reading`.
    #[cfg(feature = "call-cause")]
    #[test]
    fn an_end_inside_a_unit_is_told_apart_from_one_between_two() {
        let kind = |cause: LostCause| cause.link_cause().kind;
        let part = UnitPart::held(3);
        let stated = |kind, native| LostCause::Stated(LinkCause::new(kind, native));
        let inside = LostCause::PeerClosed.inside(part);
        assert_eq!(kind(inside), LinkCauseKind::MidFrame);
        assert!(inside.may_tell_peer() && inside.ended_by_reading());
        assert_eq!(
            stated(LinkCauseKind::ClosedByPeer, 7).inside(part),
            stated(LinkCauseKind::MidFrame, 7)
        );
        for cause in [
            LostCause::PeerClosed,
            stated(LinkCauseKind::ClosedByPeer, 7),
        ] {
            for none in [UnitPart::NONE, UnitPart::held(0)] {
                assert_eq!(cause.inside(none), cause, "between two units");
            }
        }
        for other in [
            LostCause::OsError(104),
            LostCause::Timeout,
            LostCause::Unreadable,
            LostCause::ClosedHere,
            stated(LinkCauseKind::Reset, 104),
        ] {
            assert_eq!(other.inside(part), other);
        }
        let broken = LostCause::found(LinkCauseKind::BrokenState, LostCause::Unreadable);
        assert_eq!(kind(broken), LinkCauseKind::BrokenState);
        assert!(broken.may_tell_peer() && broken.ended_by_reading());
    }

    /// A build that names none of the kinds tells each such end as it always did, and holds nothing
    /// for it. Turned red by a cause changed without `call-cause`.
    #[cfg(not(feature = "call-cause"))]
    #[test]
    fn a_build_without_the_kinds_tells_each_end_as_before() {
        let part = UnitPart::held(3);
        assert_eq!(size_of_val(&part), 0);
        assert_eq!(LostCause::PeerClosed.inside(part), LostCause::PeerClosed);
        assert_eq!(
            LostCause::found(LinkCauseKind::BrokenState, LostCause::Unreadable),
            LostCause::Unreadable
        );
        assert!(
            LostCause::Unreadable.ended_by_reading() && LostCause::PeerClosed.ended_by_reading()
        );
        assert!(!LostCause::OsError(0).ended_by_reading());
    }

    /// A link its stack said went is ended on that stack, so no Close is owed over it whatever
    /// kind the stack named, while the same kind read off a link this end still holds may tell.
    /// Turned red by `LostCause::may_tell_peer` judging a stated end by its kind, which stages a
    /// Close on a link the program already ended and keeps its session closing past the step.
    #[test]
    fn a_link_its_stack_said_went_tells_its_peer_nothing() {
        for kind in LinkCauseKind::ALL {
            assert!(
                !LostCause::Stated(LinkCause::new(kind, 5)).may_tell_peer(),
                "{kind:?}"
            );
        }
        assert!(
            LostCause::Timeout.may_tell_peer(),
            "CONTROL: a timeout read here"
        );
        assert!(
            LostCause::PeerClosed.may_tell_peer(),
            "CONTROL: a peer's end read here"
        );
    }

    /// A link this side's close ended in order owes its peer nothing more, as its close wrote
    /// what it held, and its departure is not told as its peer's end. Turned red by
    /// `LostCause::ClosedHere` read as `ClosedByPeer`, which names the wrong end of a link lost
    /// on both, or by `LostCause::may_tell_peer` answering `true` for it.
    #[test]
    fn a_link_this_side_closed_is_not_told_as_its_peers_end() {
        assert!(!LostCause::ClosedHere.may_tell_peer());
        assert_ne!(
            LostCause::ClosedHere.link_cause(),
            LostCause::PeerClosed.link_cause()
        );
        assert_eq!(
            LostCause::PeerClosed.link_cause().kind,
            LinkCauseKind::ClosedByPeer,
            "CONTROL: a peer's end"
        );
    }

    /// The locator a reader writes from a link's ends is the one the kind's table gives for the
    /// address's `Display` text, for every kind and both address families, scope included, and
    /// for a named end. Turned red by a scheme or suffix the two tables disagree on, or by an
    /// address written otherwise than `Display` writes it.
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    #[test]
    fn a_locator_written_from_the_ends_is_the_kinds_locator_of_the_address() {
        use core::net::{Ipv6Addr, SocketAddrV6};
        let local = SocketAddr::from(([192, 168, 1, 50], 7447));
        let peer = SocketAddr::V6(SocketAddrV6::new(
            Ipv6Addr::new(0xfe80, 0, 0, 0, 0, 0, 0, 1),
            7446,
            0,
            3,
        ));
        for &kind in LinkKind::ALL {
            let ends = LinkEnds::ip(kind, local, peer)
                .endpoints()
                .expect("a String holds any");
            assert_eq!(
                ends.src,
                kind.locator_for(&std::format!("{local}")),
                "{kind:?}"
            );
            assert_eq!(
                ends.dst,
                kind.locator_for(&std::format!("{peer}")),
                "{kind:?}"
            );
            let named = LinkEnds::named(kind, "/tmp/a.sock", "2:7447")
                .endpoints()
                .expect("a String holds any");
            assert_eq!(named.src, kind.locator_for("/tmp/a.sock"), "{kind:?}");
            assert_eq!(named.dst, kind.locator_for("2:7447"), "{kind:?}");
        }
    }

    /// Every kind's locator is its scheme, a `/`, the address as `Display` writes it, and the
    /// kind's metadata after a `?` where it has one, from a socket's address and from a name alike.
    /// Turned red by a metadata written without its `?` or a `?` written with none
    /// (`EndpointText::write`'s `out.put("?")`), or by `LinkKind::locator_metadata` naming another
    /// marker than the one written here.
    #[test]
    fn a_kinds_locator_carries_its_metadata_after_a_question_mark() {
        use crate::text_out::FixedText;
        let at = SocketAddr::from(([127, 0, 0, 1], 7447));
        for &kind in LinkKind::ALL {
            let suffix = match kind {
                LinkKind::UdpReliable => "?rel=1",
                LinkKind::QuicDatagram => "?rel=0",
                _ => "",
            };
            let expected = std::format!("{}/127.0.0.1:7447{suffix}", kind.scheme());
            let mut ip: FixedText<64> = FixedText::new();
            write_locator(kind, LinkEnd::Ip(at), &mut ip);
            assert_eq!(ip.finish(), Ok(expected.as_str()), "{kind:?}");
            let mut named: FixedText<64> = FixedText::new();
            write_locator(kind, LinkEnd::Named("127.0.0.1:7447"), &mut named);
            assert_eq!(named.finish(), Ok(expected.as_str()), "{kind:?}");
        }
    }

    /// The ends a heap driver keeps are lent as they were kept, so its locators are written from
    /// the addresses or the names it opened with. Turned red by a kept form that lends the two
    /// ends crossed, or another kind.
    #[cfg(feature = "alloc")]
    #[test]
    fn kept_ends_lend_what_they_keep() {
        let local = SocketAddr::from(([10, 0, 0, 1], 1));
        let peer = SocketAddr::from(([10, 0, 0, 2], 7447));
        let ip = KeptLinkEnds::Ip {
            kind: LinkKind::Tcp,
            local,
            peer,
        };
        assert_eq!(ip.ends(), LinkEnds::ip(LinkKind::Tcp, local, peer));
        let named = KeptLinkEnds::Named {
            kind: LinkKind::Vsock,
            local: String::from("3:1"),
            peer: String::from("2:7447"),
        };
        assert_eq!(
            named.ends(),
            LinkEnds::named(LinkKind::Vsock, "3:1", "2:7447")
        );
    }

    /// The widest IP end of every kind of IP link is written in at most
    /// `LONGEST_IP_LOCATOR_LEN` bytes, and the widest of them in exactly that many. Turned red by
    /// a scheme or a metadata longer than the constant counts, which would leave an IP end a
    /// snapshot of a link could not hold.
    #[cfg(feature = "alloc")]
    #[test]
    fn the_widest_ip_end_of_every_kind_fits_the_longest_ip_locator() {
        let widest = SocketAddr::V6(core::net::SocketAddrV6::new(
            core::net::Ipv6Addr::new(
                0xffff, 0xffff, 0xffff, 0xffff, 0xffff, 0xffff, 0xffff, 0xffff,
            ),
            u16::MAX,
            0,
            u32::MAX,
        ));
        let mut longest = 0;
        for kind in [
            LinkKind::Tcp,
            LinkKind::Udp,
            LinkKind::UdpReliable,
            LinkKind::Tls,
            LinkKind::Quic,
            LinkKind::QuicDatagram,
            LinkKind::Ws,
        ] {
            let mut text = String::new();
            write_locator(kind, LinkEnd::Ip(widest), &mut text);
            assert!(text.len() <= LONGEST_IP_LOCATOR_LEN, "{kind:?}: {text}");
            longest = longest.max(text.len());
        }
        assert_eq!(longest, LONGEST_IP_LOCATOR_LEN);
    }

    /// A link whose named ends write locators of the bound is one its readers hold whole, and one
    /// byte more at either end is not, the refusal naming the locator's length; an IP end is held
    /// whatever it is, and a link that lends no ends is. Turned red by a judgement that measures the
    /// name without its scheme (`held_whole`'s `write_locator`), that reads one end alone, or that
    /// refuses the bound itself.
    #[cfg(feature = "alloc")]
    #[test]
    fn a_links_named_ends_are_held_whole_up_to_the_bound() {
        struct Lends(Option<(String, String)>);
        impl BoxedLinkDriver for Lends {
            fn send_blocking(&self, _bytes: &[u8], _reliability: Reliability) -> LinkSendOutcome {
                LinkSendOutcome::Sent
            }
            fn open_blocking(&self) {}
            fn close(&self, _: crate::link::CloseWait) {}
            fn link_ends(&self) -> Option<LinkEnds<'_>> {
                let (src, dst) = self.0.as_ref()?;
                Some(LinkEnds::named(LinkKind::Unixpipe, src, dst))
            }
        }
        let name = |locator: usize| "p".repeat(locator - "unixpipe/".len());
        let bound = crate::caps::MAX_LOCATOR_LEN;
        let held = |src: usize, dst: usize| Lends(Some((name(src), name(dst)))).ends_held_whole();
        assert_eq!(held(bound, bound), Ok(()));
        let past = Err(LocatorTooLong { len: bound + 1 });
        assert_eq!(held(bound + 1, bound), past, "this end");
        assert_eq!(held(bound, bound + 1), past, "the peer's end");
        assert_eq!(Lends(None).ends_held_whole(), Ok(()), "no ends lent");
        let at = SocketAddr::from(([10, 0, 0, 2], 7447));
        assert_eq!(LinkEnds::ip(LinkKind::Tcp, at, at).held_whole(), Ok(()));
    }

    /// A row held in the link takes a locator within the bound and refuses the pair when either
    /// end is past it, naming the longer length, as a pair built from text does. Turned red by a
    /// writer that keeps a cut end.
    #[cfg(feature = "session-slot")]
    #[test]
    fn ends_written_into_a_held_row_refuse_an_end_past_the_bound() {
        let peer = SocketAddr::from(([10, 0, 0, 2], 7447));
        let ends = LinkEnds::ip(LinkKind::Udp, peer, peer)
            .endpoints()
            .expect("an IPv4 end is within every bound");
        assert_eq!(ends.dst.as_str(), "udp/10.0.0.2:7447");
        let past = "n".repeat(crate::caps::MAX_LOCATOR_LEN);
        let refused = LinkEnds::named(LinkKind::Serial, "tty", &past).endpoints();
        assert_eq!(
            refused,
            Err(LocatorTooLong {
                len: "serial/".len() + past.len()
            })
        );
    }

    /// A pair of ends held in the link itself keeps a locator of the bound whole and refuses
    /// one byte more, naming its length, so no link of the build stands with a blank or cut end.
    /// Turned red by a constructor that keeps a blank end (the form before refusal).
    #[cfg(feature = "session-slot")]
    #[test]
    fn a_pair_held_in_the_link_refuses_an_end_past_the_bound() {
        let at_bound = "t".repeat(crate::caps::MAX_LOCATOR_LEN);
        let past = "t".repeat(crate::caps::MAX_LOCATOR_LEN + 1);
        let kept = LinkEndpoints::try_new(&at_bound, "udp/10.0.0.1:7447").expect("at the bound");
        assert_eq!(kept.src.as_str(), at_bound);
        assert_eq!(
            LinkEndpoints::try_new("udp/10.0.0.1:7447", &past),
            Err(LocatorTooLong { len: past.len() })
        );
        assert_eq!(
            LinkEndpoints::try_new(&past, "udp/10.0.0.1:7447"),
            Err(LocatorTooLong { len: past.len() })
        );
    }

    /// The refusal of a locator past the bound names the build's limit to raise by the limit's
    /// own name: it is text of the packaged library, which holds no name of the core. Turned red
    /// by a text that names the core's configuration symbol for the limit.
    #[cfg(feature = "alloc")]
    #[test]
    fn a_locator_past_the_bound_names_the_limit_to_raise() {
        let text = alloc::format!("{}", LocatorTooLong { len: 300 });
        assert!(
            text.starts_with("a locator of 300 bytes is longer than MAX_LOCATOR_LEN ("),
            "{text}"
        );
        assert!(
            text.ends_with("raise the build's MAX_LOCATOR_LEN limit"),
            "{text}"
        );
        assert!(!text.contains("WZ"), "{text}");
    }

    /// A pair of `String`s holds any locator, so the constructor every driver shares refuses
    /// none: the heap engines keep a unix socket path of upstream's length whole.
    #[cfg(not(feature = "session-slot"))]
    #[test]
    fn a_pair_of_strings_holds_a_locator_past_the_row_bound() {
        let past = "t".repeat(crate::caps::MAX_LOCATOR_LEN + 1);
        let kept = LinkEndpoints::try_new(&past, "udp/10.0.0.1:7447").expect("never refused");
        assert_eq!(kept.src, past);
    }

    /// A pair states the bound it holds a locator to exactly when it holds one: the build's
    /// `MAX_LOCATOR_LEN` under `session-slot`, none for a pair of `String`s, which keeps a
    /// locator past that bound. Turned red by a bound stated for a pair that holds any locator,
    /// which would have a link refused that no reader of its ends refuses.
    #[test]
    fn a_pair_states_its_bound_exactly_when_it_holds_one() {
        let past = "t".repeat(crate::caps::MAX_LOCATOR_LEN + 1);
        assert_eq!(
            LinkEndpoints::try_new(&past, "udp/10.0.0.1:7447").is_ok(),
            LinkEndpoints::BOUND.is_none()
        );
        assert_eq!(
            LinkEndpoints::BOUND,
            cfg!(feature = "session-slot").then_some(crate::caps::MAX_LOCATOR_LEN)
        );
    }

    /// A droppable ask meets the mark before anything else and lowers nothing; a lane with room
    /// answers any ask and lowers the mark; a full lane raises it for an ask that may not wait,
    /// and leaves an ask that may wait to the writer, with the mark as it was.
    #[test]
    fn a_lane_answers_at_once_by_its_mark_and_its_room() {
        let drop = RoomWait::Drop { wait_us: 1_000 };
        let block = RoomWait::Block { wait_us: 1_000 };
        let mut mark = true;
        assert_eq!(
            lane_room_at_once(&mut mark, true, drop),
            Some(LinkRoom::Congested)
        );
        assert!(mark, "a droppable ask lowers nothing");
        assert_eq!(
            lane_room_at_once(&mut mark, true, block),
            Some(LinkRoom::Free)
        );
        assert!(!mark, "room lowers the mark");
        assert_eq!(lane_room_at_once(&mut mark, false, drop), None);
        assert!(!mark, "a wait left to the writer raises nothing");
        assert_eq!(
            lane_room_at_once(&mut mark, false, RoomWait::Block { wait_us: 0 }),
            Some(LinkRoom::Congested)
        );
        assert!(mark, "an ask that may not wait raises it");
    }

    /// A session aggregates links in a `transport-multilink` build and in no other, so the
    /// admin space's declaration of it moves with that feature and with nothing else.
    #[test]
    fn a_session_aggregates_links_in_a_multilink_build_and_no_other() {
        fn built_with_multilink() -> bool {
            cfg!(feature = "transport-multilink")
        }
        assert_eq!(SESSION_LINKS_AGGREGATE, built_with_multilink());
    }

    /// Each allocation mode reads back from zenoh's spelling of it, and nothing else names one.
    #[test]
    fn each_allocation_mode_reads_back_from_zenohs_spelling_and_nothing_else_does() {
        for mode in [QueueAllocation::Init, QueueAllocation::Lazy] {
            assert_eq!(
                QueueAllocation::from_zenoh_name(mode.zenoh_name()),
                Some(mode)
            );
        }
        assert_eq!(QueueAllocation::Lazy.zenoh_name(), "lazy");
        for refused in ["Init", "eager", ""] {
            assert_eq!(
                QueueAllocation::from_zenoh_name(refused),
                None,
                "{refused:?}"
            );
        }
        assert_eq!(TxPipeline::default().allocation, QueueAllocation::Lazy);
    }

    /// A lane's bound is its size in units, and a session that negotiated no QoS has the one
    /// queue its DEFAULT priority is sized by, whatever priority a frame has.
    #[test]
    fn a_lane_is_bounded_in_units_and_a_session_without_qos_has_one() {
        use crate::qos::Priority;
        let mut sizes = [2; Priority::NUM];
        sizes[Priority::DEFAULT.wire_byte() as usize] = 3;
        sizes[Priority::DataHigh.wire_byte() as usize] = 5;
        let qos = TxQueueShape {
            sizes,
            qos: true,
            batch_bytes: 1_000,
            queue_unit_bytes: 4_000,
            pipeline: TxPipeline::DEFAULT,
        };
        assert_eq!(qos.lane_bytes(Priority::DEFAULT), 12_000);
        assert_eq!(qos.lane_bytes(Priority::DataHigh), 20_000);
        assert_eq!(qos.lane_bytes(Priority::Background), 8_000);
        let shared = TxQueueShape { qos: false, ..qos };
        assert_eq!(
            shared.lane_bytes(Priority::DataHigh),
            12_000,
            "every priority shares the DEFAULT queue"
        );
    }

    /// A storage standing for a page a payload lies in.
    #[cfg(feature = "rx-shared-bytes")]
    struct Page(alloc::vec::Vec<u8>);

    #[cfg(feature = "rx-shared-bytes")]
    impl RxStorage for Page {
        fn as_slice(&self) -> &[u8] {
            &self.0
        }
    }

    /// A payload of the pages `a` and `b`, kept apart, and the pages themselves.
    #[cfg(feature = "rx-shared-bytes")]
    fn two_pages() -> (
        RxBytes,
        alloc::sync::Arc<dyn RxStorage>,
        alloc::sync::Arc<dyn RxStorage>,
    ) {
        use alloc::sync::Arc;
        let first: Arc<dyn RxStorage> = Arc::new(Page(alloc::vec![1, 2, 3]));
        let second: Arc<dyn RxStorage> = Arc::new(Page(alloc::vec![4, 5]));
        let payload = RxBytes::sliced(alloc::vec![
            RxBytes::shared(first.clone(), 0..3).expect("the whole page"),
            RxBytes::shared(second.clone(), 0..2).expect("the whole page"),
        ]);
        (payload, first, second)
    }

    /// Bytes are their storage's one holder until another range of it is made, and again once that
    /// one is gone; bytes of no shared storage never are. Turned red by an answer that reads neither.
    #[cfg(all(feature = "transport-shm", feature = "rx-shared-bytes"))]
    #[test]
    fn bytes_are_sole_while_no_other_shares_their_storage() {
        let page: alloc::sync::Arc<dyn RxStorage> = alloc::sync::Arc::new(Page(alloc::vec![1, 2]));
        let bytes = RxBytes::shared(page, 0..2).expect("the whole page");
        assert!(bytes.is_sole());
        let other = bytes.clone();
        assert!(!bytes.is_sole());
        drop(other);
        assert!(bytes.is_sole());
        assert!(!RxBytes::from(alloc::vec![1, 2]).is_sole());
    }

    /// R3124 -- THE POINT. A payload of two slices is the two slices: each is read where it
    /// lies, at the address of the page it is a range of, and nothing was copied to make the
    /// payload. Upstream's `ZBytes::slices` walks a `ZBuf` the same way.
    #[cfg(feature = "rx-shared-bytes")]
    #[test]
    fn a_payload_of_two_slices_reads_each_where_it_lies() {
        let (payload, first, second) = two_pages();
        assert_eq!(payload.slice_count(), 2);
        let slices: alloc::vec::Vec<&[u8]> = payload.slices().collect();
        assert_eq!(slices[0], &[1, 2, 3]);
        assert_eq!(slices[1], &[4, 5]);
        assert_eq!(
            slices[0].as_ptr(),
            first.as_slice().as_ptr(),
            "the first slice IS its page"
        );
        assert_eq!(
            slices[1].as_ptr(),
            second.as_slice().as_ptr(),
            "and so is the second"
        );
    }

    /// R3124 -- read as one run the payload is the slices joined, in order, and the join is
    /// made once: every later read is the same bytes at the same address, as the storage
    /// contract asks, and the slices are still the pages after it.
    #[cfg(feature = "rx-shared-bytes")]
    #[test]
    fn a_payload_of_two_slices_joins_once_when_read_as_one_run() {
        let (payload, first, _second) = two_pages();
        assert_eq!(payload.len(), 5);
        assert_eq!(payload.as_slice(), &[1, 2, 3, 4, 5]);
        assert_eq!(
            payload.as_slice().as_ptr(),
            payload.as_slice().as_ptr(),
            "asked twice, the same run"
        );
        assert_ne!(
            payload.as_slice().as_ptr(),
            first.as_slice().as_ptr(),
            "the run is a join and not the first page"
        );
        assert_eq!(
            payload.slices().next().expect("a slice").as_ptr(),
            first.as_slice().as_ptr(),
            "while the slices are still the pages"
        );
    }

    /// R3124 -- a clone shares the slices as a clone of one slice shares its storage, and a range
    /// taken of the payload is a run of the joined bytes, which has no slices of its own.
    #[cfg(feature = "rx-shared-bytes")]
    #[test]
    fn a_clone_shares_the_slices_and_a_range_of_it_is_one_run() {
        let (payload, first, _second) = two_pages();
        let copy = payload.clone();
        assert_eq!(copy.slice_count(), 2);
        assert_eq!(
            copy.slices().next().expect("a slice").as_ptr(),
            first.as_slice().as_ptr(),
            "the clone's slice is the same page"
        );
        let middle = payload.subslice(2..4).expect("inside the payload");
        assert_eq!(middle.as_slice(), &[3, 4]);
        assert_eq!(middle.slice_count(), 1, "a range is one run");
    }

    /// R3124 -- fewer than two parts is not a list: one part is that part, none is the empty
    /// payload, an empty part is not a slice (upstream's `ZBuf::push_zslice` ignores one), and a
    /// part that is a list is spread into the list it joins.
    #[cfg(feature = "rx-shared-bytes")]
    #[test]
    fn fewer_than_two_parts_is_not_a_list_and_a_list_is_flat() {
        let (payload, first, _second) = two_pages();
        assert_eq!(RxBytes::sliced(alloc::vec![]).slice_count(), 0);
        assert!(RxBytes::sliced(alloc::vec![]).is_empty());
        let one = RxBytes::sliced(alloc::vec![
            RxBytes::from(alloc::vec::Vec::new()),
            RxBytes::shared(first.clone(), 0..3).expect("the whole page"),
        ]);
        assert_eq!(one.slice_count(), 1, "the empty part is not a slice");
        assert_eq!(
            one.as_slice().as_ptr(),
            first.as_slice().as_ptr(),
            "and the one left is the page itself"
        );
        let nested = RxBytes::sliced(alloc::vec![payload, RxBytes::from(alloc::vec![6])]);
        assert_eq!(nested.slice_count(), 3, "the list inside is spread");
        assert_eq!(nested.as_slice(), &[1, 2, 3, 4, 5, 6]);
    }

    /// The one-run shortcut answers what walking [`RxBytes::slices`] would, for every shape a
    /// payload takes: owned (empty or not), a range of a page, a payload of several slices, a
    /// range taken of that (one run again), and a clone of it.
    #[cfg(feature = "rx-shared-bytes")]
    #[test]
    fn the_one_run_shortcut_agrees_with_the_slices_for_every_shape() {
        let (several, first, _second) = two_pages();
        let range_of_several = several.subslice(2..4).expect("inside the payload");
        let from_the_start = several.subslice(0..3).expect("inside the payload");
        let shapes = [
            RxBytes::from(alloc::vec::Vec::new()),
            RxBytes::from(alloc::vec![9, 9, 9, 9]),
            RxBytes::shared(first.clone(), 1..3).expect("inside the page"),
            RxBytes::shared(first.clone(), 0..3).expect("the whole page"),
            several.clone(),
            range_of_several,
            from_the_start,
            RxBytes::sliced(alloc::vec![]),
        ];
        for (index, shape) in shapes.iter().enumerate() {
            let walked: alloc::vec::Vec<usize> = shape.slices().map(<[u8]>::len).collect();
            match shape.single_run_len() {
                Some(len) => assert_eq!(
                    walked.iter().copied().sum::<usize>(),
                    len,
                    "shape {index}: the run is what the slices add up to"
                ),
                None => assert!(
                    walked.len() > 1,
                    "shape {index}: no shortcut means several slices"
                ),
            }
            if walked.len() <= 1 {
                assert!(
                    shape.single_run_len().is_some(),
                    "shape {index}: one slice or none always has the shortcut"
                );
            }
        }
        assert_eq!(several.single_run_len(), None, "two slices kept apart");
    }

    /// R2971 — a shared range is refused when the storage does not hold it,
    /// as upstream's `ZSlice::subslice` answers `None`, and otherwise reads
    /// exactly that range.
    #[cfg(feature = "rx-shared-bytes")]
    #[test]
    fn a_shared_range_is_exactly_the_range_the_storage_holds() {
        use alloc::sync::Arc;
        let storage: Arc<dyn RxStorage> = Arc::new(alloc::vec![1u8, 2, 3, 4]);
        assert!(
            RxBytes::shared(storage.clone(), 2..5).is_none(),
            "past the end"
        );
        #[allow(clippy::reversed_empty_ranges)]
        let reversed = 3..2;
        assert!(
            RxBytes::shared(storage.clone(), reversed).is_none(),
            "reversed"
        );
        let middle = RxBytes::shared(storage, 1..3).expect("inside the storage");
        assert_eq!(middle, [2u8, 3]);
        assert!(middle.is_shared());
    }

    /// R2971 — a clone of a shared range SHARES the storage (upstream's
    /// `ZSlice` clone), and the storage goes when the last range does; turning
    /// one into a `Vec` copies, leaving the storage to the ranges still alive.
    #[cfg(feature = "rx-shared-bytes")]
    #[test]
    fn a_clone_shares_the_storage_and_the_last_range_frees_it() {
        use alloc::sync::Arc;
        let storage: Arc<dyn RxStorage> = Arc::new(alloc::vec![7u8; 8]);
        let weak = Arc::downgrade(&storage);
        let first = RxBytes::shared(storage, 0..8).expect("whole storage");
        let second = first.clone();
        assert_eq!(first.as_ptr(), second.as_ptr(), "a clone is the same bytes");
        let copied = first.into_vec();
        assert_eq!(copied, alloc::vec![7u8; 8]);
        assert!(
            weak.upgrade().is_some(),
            "the clone still holds the storage"
        );
        drop(second);
        assert!(
            weak.upgrade().is_none(),
            "the last range is gone, and the storage with it"
        );
    }

    /// R2650 — [`InterceptorLink::ALL`] is COMPLETE, and the compiler is what
    /// says so rather than this test's own reading.
    ///
    /// The match below is exhaustive by construction, so adding a variant stops
    /// this test COMPILING. That is the whole mechanism: a hand-written list is
    /// trustworthy only when something forces a look at it, and a test that
    /// merely counted would go stale silently the moment the count was updated
    /// without the list.
    #[test]
    fn every_link_variant_is_listed_in_all() {
        fn _adding_a_variant_must_not_compile_until_all_is_updated(link: InterceptorLink) {
            match link {
                InterceptorLink::Tcp
                | InterceptorLink::Udp
                | InterceptorLink::Tls
                | InterceptorLink::Quic
                | InterceptorLink::Serial
                | InterceptorLink::Unixpipe
                | InterceptorLink::UnixsockStream
                | InterceptorLink::Vsock
                | InterceptorLink::Ws => {}
                #[cfg(feature = "link-dtls")]
                InterceptorLink::Dtls => {}
            }
        }
        // R2794 — 10 -> 9: exactly upstream's set, which has no `QuicDatagram`.
        assert_eq!(
            InterceptorLink::ALL.len(),
            9 + usize::from(cfg!(feature = "link-dtls")),
            "a variant was added: list it in ALL and move this count"
        );

        // The inverse is an inverse over the WHOLE list, not over a sample.
        for link in InterceptorLink::ALL {
            assert_eq!(
                InterceptorLink::from_upstream_str(link.as_str()),
                Some(*link),
                "`{}` must round-trip through the one table",
                link.as_str()
            );
        }
        // And it REFUSES what upstream refuses: this axis deserializes into an
        // enum there, so an unknown protocol is a parse error, not a shrug.
        assert_eq!(InterceptorLink::from_upstream_str("carrier-pigeon"), None);
        // The kebab-case spellings are upstream's, not wz's locator grammar.
        assert_eq!(
            InterceptorLink::from_upstream_str("unixsock-stream"),
            Some(InterceptorLink::UnixsockStream)
        );
        // R2794 — and `quic-datagram` is one of the things upstream refuses: its
        // enum has no such value, so a rule naming it does not parse there. wz
        // accepted it while it carried the value, which let a config through
        // that zenohd rejects. `from_config_str` is the same search, so it must
        // refuse it too.
        assert_eq!(InterceptorLink::from_upstream_str("quic-datagram"), None);
        assert_eq!(InterceptorLink::from_config_str("quic-datagram"), None);
    }

    /// R2794 (open-debt item 814) — [`LinkKind::ALL`] is complete, every kind
    /// names a protocol a rule can write, and the one kind that differs from its
    /// protocol keeps its OWN answers.
    ///
    /// The last property is the one the split exists for. The datagram kind is
    /// `quic` to a rule, so a `quic` rule governs it, and yet it must still
    /// report itself unstreamed and best-effort to zenoh-c. A single value
    /// could not hold both, which is why a one-line fix that set the datagram
    /// link's protocol to `Quic` would have closed the ACL bypass and opened a
    /// C-ABI regression in the same stroke.
    #[test]
    fn every_link_kind_is_listed_in_all_and_maps_to_a_rule_protocol() {
        fn _adding_a_kind_must_not_compile_until_all_is_updated(kind: LinkKind) {
            match kind {
                LinkKind::Tcp
                | LinkKind::Udp
                | LinkKind::UdpReliable
                | LinkKind::Tls
                | LinkKind::Quic
                | LinkKind::QuicDatagram
                | LinkKind::Serial
                | LinkKind::Unixpipe
                | LinkKind::UnixsockStream
                | LinkKind::Vsock
                | LinkKind::Ws => {}
                #[cfg(feature = "link-dtls")]
                LinkKind::Dtls => {}
            }
        }
        assert_eq!(
            LinkKind::ALL.len(),
            11 + usize::from(cfg!(feature = "link-dtls")),
            "a kind was added: list it in ALL and move this count"
        );

        // Every kind's protocol is a value a rule can actually name.
        for kind in LinkKind::ALL {
            assert!(
                InterceptorLink::ALL.contains(&kind.interceptor_protocol()),
                "{kind:?} maps to a protocol outside the rule vocabulary"
            );
        }
        // And every protocol a rule can name reaches at least one kind -- a
        // protocol no link could ever present would be a rule that can only
        // ever match a subject that names nothing.
        for protocol in InterceptorLink::ALL {
            assert!(
                LinkKind::ALL
                    .iter()
                    .any(|k| k.interceptor_protocol() == *protocol),
                "no link kind presents `{}` to a rule",
                protocol.as_str()
            );
        }

        // THE PAIR: `quic` to a rule, datagram to itself.
        assert_eq!(
            LinkKind::QuicDatagram.interceptor_protocol(),
            InterceptorLink::Quic,
            "upstream files its QUIC datagram link under `quic`"
        );
        assert!(!LinkKind::QuicDatagram.is_streamed());
        assert!(!LinkKind::QuicDatagram.is_reliable());
        #[cfg(feature = "alloc")]
        assert_eq!(
            LinkKind::QuicDatagram.locator_for("127.0.0.1:7447"),
            "quic/127.0.0.1:7447?rel=0",
            "the datagram kind advertises the `rel=0` marker a foreign peer dials"
        );
        // Its sibling shares the protocol and NOT the kind answers, which is
        // exactly what one enum could not say.
        assert_eq!(LinkKind::Quic.interceptor_protocol(), InterceptorLink::Quic);
        assert!(LinkKind::Quic.is_streamed());
        assert!(LinkKind::Quic.is_reliable());

        // R2810 — THE SECOND PAIR, the mirror image of the first: `udp` to a
        // rule, and streamed AND reliable to itself -- the one upstream link
        // whose streamed answer depends on its variant. A `udp` deny rule must
        // govern it, and zenoh-c must still be told it is a reliable stream.
        assert_eq!(
            LinkKind::UdpReliable.interceptor_protocol(),
            InterceptorLink::Udp,
            "upstream files every variant of its udp link under `udp`"
        );
        assert!(LinkKind::UdpReliable.is_streamed());
        assert!(LinkKind::UdpReliable.is_reliable());
        #[cfg(feature = "alloc")]
        assert_eq!(
            LinkKind::UdpReliable.locator_for("127.0.0.1:7447"),
            "udp/127.0.0.1:7447?rel=1",
            "without `rel=1` a foreign peer dials the datagram link"
        );
        assert!(!LinkKind::Udp.is_streamed());
        assert!(!LinkKind::Udp.is_reliable());

        // A rule reads a link through its subject, which the heap profile alone
        // builds: it matches by the kind's protocol, and it derives that protocol
        // from its kind, never alongside it.
        #[cfg(feature = "alloc")]
        {
            let reliable_udp = LinkSubject {
                kind: Some(LinkKind::UdpReliable),
                ..LinkSubject::UNKNOWN
            };
            assert!(reliable_udp.matches_protocols(&[InterceptorLink::Udp]));
            assert!(!reliable_udp.matches_protocols(&[InterceptorLink::Quic]));

            let subject = LinkSubject {
                kind: Some(LinkKind::QuicDatagram),
                ..LinkSubject::UNKNOWN
            };
            assert_eq!(subject.protocol(), Some(InterceptorLink::Quic));
            assert!(subject.matches_protocols(&[InterceptorLink::Quic]));
            assert!(!subject.matches_protocols(&[InterceptorLink::Udp]));
        }
    }

    /// Each kind's answer is its own row's, whatever place it holds in the enum. Turned red by a
    /// set that leaves a kind out, reads another column, or puts a kind's bit at another's place.
    #[test]
    fn each_kind_answers_its_own_row() {
        for &kind in LinkKind::ALL {
            let row = kind.facts();
            assert_eq!(kind.is_streamed(), row.streamed, "{kind:?}");
            assert_eq!(kind.is_reliable(), row.reliable, "{kind:?}");
            assert_eq!(kind.names_peer_by_certificate(), row.certified, "{kind:?}");
        }
    }

    /// A DTLS link is a datagram link to itself, unstreamed and unreliable, which names no
    /// certificate, writes `dtls/` locators with no metadata, and is `dtls` to a rule, a name a
    /// build without the link refuses. Turned red by any field of the kind's row of
    /// `LinkKind::facts` changed, or by `InterceptorLink::Dtls` left out of `ALL`.
    #[test]
    fn a_dtls_link_is_an_unreliable_datagram_link_and_its_own_protocol_to_a_rule() {
        #[cfg(feature = "link-dtls")]
        {
            let kind = LinkKind::Dtls;
            assert_eq!(kind.scheme(), "dtls");
            assert_eq!(kind.locator_metadata(), "");
            assert!(!kind.is_streamed());
            assert!(!kind.is_reliable());
            assert!(!kind.names_peer_by_certificate());
            assert_eq!(kind.interceptor_protocol(), InterceptorLink::Dtls);
            assert_eq!(
                InterceptorLink::from_config_str("dtls"),
                Some(InterceptorLink::Dtls)
            );
            #[cfg(feature = "alloc")]
            assert_eq!(kind.locator_for("127.0.0.1:7447"), "dtls/127.0.0.1:7447");
        }
        #[cfg(not(feature = "link-dtls"))]
        assert_eq!(InterceptorLink::from_config_str("dtls"), None);
    }

    /// A home of two slots that counts their references and records which slot
    /// went home, standing for a receive pool.
    #[cfg(feature = "rx-shared-bytes")]
    struct CountingHome {
        slots: [[u8; 8]; 2],
        refs: [core::sync::atomic::AtomicUsize; 2],
        homes: core::sync::atomic::AtomicUsize,
    }

    #[cfg(feature = "rx-shared-bytes")]
    impl RxSlotHome for CountingHome {
        fn slot_bytes(&self, slot: usize) -> &[u8] {
            &self.slots[slot]
        }
        fn retain(&self, slot: usize) {
            self.refs[slot].fetch_add(1, core::sync::atomic::Ordering::SeqCst);
        }
        fn release(&self, slot: usize) {
            if self.refs[slot].fetch_sub(1, core::sync::atomic::Ordering::SeqCst) == 1 {
                self.homes
                    .fetch_add(1, core::sync::atomic::Ordering::SeqCst);
            }
        }
    }

    /// R3255 -- A LEASED RANGE IS COUNTED BY ITS HOME: the adopted reference,
    /// each clone and each sub-range is one, the bytes are read where the slot
    /// is, and the slot goes home once, when the last of them drops.
    #[cfg(feature = "rx-shared-bytes")]
    #[test]
    fn a_leased_range_reads_its_slot_and_the_last_range_sends_it_home() {
        use alloc::sync::Arc;
        use core::sync::atomic::{AtomicUsize, Ordering};
        let home = Arc::new(CountingHome {
            slots: [[0; 8], [1, 2, 3, 4, 5, 6, 7, 8]],
            refs: [AtomicUsize::new(0), AtomicUsize::new(1)],
            homes: AtomicUsize::new(0),
        });
        let dyn_home: Arc<dyn RxSlotHome> = home.clone();
        let frame = RxBytes::leased(dyn_home, 1, 2..6).expect("the slot holds the range");
        assert!(frame.is_shared() && frame.is_leased());
        assert_eq!(frame, [3u8, 4, 5, 6]);
        assert_eq!(frame.as_ptr(), home.slots[1][2..].as_ptr(), "read in place");
        let clone = frame.clone();
        let sub = frame.subslice(1..3).expect("inside");
        assert_eq!(sub, [4u8, 5]);
        assert_eq!(home.refs[1].load(Ordering::SeqCst), 3);
        drop(frame);
        drop(clone);
        assert_eq!(
            home.homes.load(Ordering::SeqCst),
            0,
            "a range still reads it"
        );
        assert!(sub.shm_chunk().is_none());
        assert_eq!(sub.clone().into_vec(), alloc::vec![4u8, 5]);
        drop(sub);
        assert_eq!(home.refs[1].load(Ordering::SeqCst), 0);
        assert_eq!(
            home.homes.load(Ordering::SeqCst),
            1,
            "home once, at the last drop"
        );
    }

    /// R3255 -- a range the slot does not hold is refused, and the reference it
    /// adopted is released then rather than stranded.
    #[cfg(feature = "rx-shared-bytes")]
    #[test]
    fn a_leased_range_past_its_slot_is_refused_and_released() {
        use alloc::sync::Arc;
        use core::sync::atomic::{AtomicUsize, Ordering};
        let home = Arc::new(CountingHome {
            slots: [[0; 8]; 2],
            refs: [AtomicUsize::new(1), AtomicUsize::new(0)],
            homes: AtomicUsize::new(0),
        });
        let dyn_home: Arc<dyn RxSlotHome> = home.clone();
        assert!(RxBytes::leased(dyn_home, 0, 4..9).is_none());
        assert_eq!(home.refs[0].load(Ordering::SeqCst), 0);
        assert_eq!(home.homes.load(Ordering::SeqCst), 1);
    }

    /// A driver that writes inline has no queue to fill, so it asks nothing of a reservation:
    /// the default grants the trivial permit, for every priority, and that permit holds nothing.
    #[test]
    fn a_driver_with_no_queue_grants_a_permit_that_holds_nothing() {
        struct Inline;
        impl BoxedLinkDriver for Inline {
            fn send_blocking(&self, _bytes: &[u8], _reliability: Reliability) -> LinkSendOutcome {
                LinkSendOutcome::Sent
            }
            fn open_blocking(&self) {}
            fn close(&self, _: crate::link::CloseWait) {}
        }
        for priority in [crate::qos::Priority::DEFAULT, crate::qos::Priority::Control] {
            let permit = Inline
                .try_reserve_room(priority)
                .expect("a driver with no queue always has room");
            assert!(!permit.is_held());
        }
        assert!(!RoomPermit::trivial().is_held());
    }

    /// A permit that holds room gives it back exactly when it drops, and says it holds some.
    #[cfg(feature = "alloc")]
    #[test]
    fn a_held_permit_gives_its_room_back_when_it_drops() {
        use alloc::sync::Arc;
        use core::sync::atomic::{AtomicUsize, Ordering};

        struct Room(Arc<AtomicUsize>);
        impl Drop for Room {
            fn drop(&mut self) {
                self.0.fetch_add(1, Ordering::SeqCst);
            }
        }
        let released = Arc::new(AtomicUsize::new(0));
        let permit = RoomPermit::held(Room(Arc::clone(&released)));
        assert!(permit.is_held());
        assert_eq!(released.load(Ordering::SeqCst), 0, "held while it lives");
        drop(permit);
        assert_eq!(
            released.load(Ordering::SeqCst),
            1,
            "given back once, on drop"
        );
    }

    /// A link that lends one slot of sixteen bytes, two of them its headroom, and answers its
    /// room as it is told: what the ring contract's defaults are read against.
    struct OneSlot {
        memory: core::cell::UnsafeCell<[u8; 16]>,
        room: core::cell::Cell<LinkRoom>,
        /// Lend the slot with the room's answer, as a pool's link does.
        lends_with_room: bool,
        sent: core::cell::Cell<Option<(u32, usize, usize)>>,
        aborted: core::cell::Cell<u32>,
    }

    impl OneSlot {
        fn new(room: LinkRoom, lends_with_room: bool) -> Self {
            Self {
                memory: core::cell::UnsafeCell::new([0; 16]),
                room: core::cell::Cell::new(room),
                lends_with_room,
                sent: core::cell::Cell::new(None),
                aborted: core::cell::Cell::new(0),
            }
        }

        fn slot(&self) -> TxLent {
            TxLent {
                grant: TxSlotGrant {
                    slot: TxSlot(7),
                    headroom: 2,
                },
                base: self.memory.get().cast(),
                len: 16,
            }
        }

        fn bytes(&self) -> [u8; 16] {
            // SAFETY: read after every write the test made through the record has returned.
            unsafe { *self.memory.get() }
        }
    }

    impl BoxedLinkDriver for OneSlot {
        fn send_blocking(&self, _bytes: &[u8], _reliability: Reliability) -> LinkSendOutcome {
            LinkSendOutcome::Sent
        }
        fn open_blocking(&self) {}
        fn close(&self, _: crate::link::CloseWait) {}
        fn wait_for_room_lent(
            &self,
            _class: Reliability,
            _priority: crate::qos::Priority,
            _wait: RoomWait,
        ) -> (RoomAnswer, Option<TxLent>) {
            let lent = self.lends_with_room.then(|| self.slot());
            (RoomAnswer::at_once(self.room.get()), lent)
        }
        fn tx_lend(&self, _want: usize, _priority: crate::qos::Priority) -> Option<TxLent> {
            Some(self.slot())
        }
        fn tx_slot_send(
            &self,
            slot: TxSlot,
            start: usize,
            len: usize,
            _reliability: Reliability,
            _priority: crate::qos::Priority,
        ) -> LinkSendOutcome {
            self.sent.set(Some((slot.0, start, len)));
            LinkSendOutcome::Sent
        }
        fn tx_slot_abort(&self, slot: TxSlot) {
            assert_eq!(slot, TxSlot(7));
            self.aborted.set(self.aborted.get() + 1);
        }
    }

    const NO_WAIT: RoomWait = RoomWait::Block { wait_us: 0 };

    /// A link with room reserves its record, whose bytes lie past the link's headroom, and hands
    /// over from that headroom the bytes written. Turned red by a record whose bytes take in the
    /// headroom or run past the slot, and by a `ring_commit` that sends from the slot's first
    /// byte.
    #[test]
    fn a_ring_record_is_written_past_the_links_headroom_and_handed_over_from_it() {
        let link = OneSlot::new(LinkRoom::Free, false);
        let (answer, record) = link.ring_reserve(
            14,
            Reliability::Reliable,
            crate::qos::Priority::DEFAULT,
            Some(NO_WAIT),
        );
        assert_eq!(answer.room, LinkRoom::Free);
        let mut record = record.expect("a link with room lends its record");
        assert_eq!(record.room(), 14);
        assert_eq!(record.bytes_mut().len(), 14, "the slot past its headroom");
        record.bytes_mut()[..4].copy_from_slice(&[1, 2, 3, 4]);
        assert_eq!(record.bytes()[..4], [1, 2, 3, 4]);
        assert_eq!(link.bytes()[..7], [0, 0, 1, 2, 3, 4, 0]);
        let outcome = link.ring_commit(
            record,
            4,
            Reliability::Reliable,
            crate::qos::Priority::DEFAULT,
        );
        assert_eq!(outcome, LinkSendOutcome::Sent);
        assert_eq!(link.sent.get(), Some((7, 2, 4)));
        assert_eq!(link.aborted.get(), 0);
    }

    /// A link with no room reserves nothing, and a slot it lent with that answer goes back to it;
    /// a record given back is aborted once. Turned red by a `ring_reserve` that keeps the slot a
    /// congested answer came with, or lends one where the link has no room.
    #[test]
    fn a_link_with_no_room_reserves_nothing_and_keeps_no_slot() {
        for lends_with_room in [false, true] {
            let link = OneSlot::new(LinkRoom::Congested, lends_with_room);
            let (answer, record) = link.ring_reserve(
                14,
                Reliability::Reliable,
                crate::qos::Priority::DEFAULT,
                Some(NO_WAIT),
            );
            assert_eq!((answer.room, record), (LinkRoom::Congested, None));
            assert_eq!(link.aborted.get(), u32::from(lends_with_room));
        }
        let link = OneSlot::new(LinkRoom::Free, true);
        let (_, record) = link.ring_reserve(
            14,
            Reliability::Reliable,
            crate::qos::Priority::DEFAULT,
            Some(NO_WAIT),
        );
        let record = record.expect("lent with the room");
        assert_eq!(
            record.lent(),
            link.slot(),
            "the slot lent with the room, none other"
        );
        link.ring_abort(record);
        assert_eq!(link.aborted.get(), 1);
        assert_eq!(link.sent.get(), None);
    }

    /// A reservation with no wait asks nothing of the link's room, whose room the sender holds,
    /// and lends its record whatever the room would answer; a record held to fewer bytes than it
    /// has is written no further, and one held to more keeps its own length. Turned red by a
    /// `ring_reserve` that asks the room with no wait, or a `held_to` that lengthens a record.
    #[test]
    fn a_reservation_with_no_wait_lends_without_asking_the_room() {
        let link = OneSlot::new(LinkRoom::Congested, false);
        let (answer, record) = link.ring_reserve(
            14,
            Reliability::Reliable,
            crate::qos::Priority::DEFAULT,
            None,
        );
        assert_eq!(answer.room, LinkRoom::Free);
        let record = record.expect("lent with no room asked").held_to(20);
        assert_eq!(record.room(), 14, "a hold past its length keeps it");
        let mut held = record.held_to(3);
        assert_eq!(held.room(), 3);
        assert_eq!(held.bytes_mut().len(), 3, "written no further than held");
    }
}
