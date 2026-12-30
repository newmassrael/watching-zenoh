// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a session reports of the peers it holds: one `FaceSnapshot` for each established
//! transport and a `LinkSnapshot` for each physical link under it, and the `FaceEventKind`
//! a watcher is told when a face comes up or goes down.
//!
//! The model is the session's, not an engine's: it is read off a session's own
//! `SessionLinkActions`, so an engine that holds a session builds its snapshots the same way
//! and an ABI that reports them (a connectivity plane, an admin space) names none.
//!
//! Every field is READ off the face, never defaulted into a plausible-looking value:
//! `interfaces` keeps the three-state answer of a link's subject (resolved, resolved-empty,
//! undetermined) rather than flattening a failed lookup to an empty set the way upstream does,
//! and `kind` is `None` for a driver that cannot name itself. An ABI decides how to spell
//! "unknown", and can only do that honestly if the unknown survives to it.
//!
//! The names are plain code and not links on purpose: rustdoc reads a module's first paragraph
//! in its parent's scope as well, where these items are not named.

use alloc::sync::Arc;
use core::ffi::c_void;
use core::ptr::NonNull;

use crate::bounded::PlacedText;
use crate::credential_identity::CommonName;
use crate::kept::Shared;
use crate::link::{InterfaceNames, LinkEnd, LinkEnds, LinkKind, LinkSubject};
use crate::text_out::TextOut;
#[cfg(feature = "session-unicast")]
use {
    crate::link::SessionRuntime,
    crate::session_actions::{PeerFacts, SessionLinkActions},
    wz_runtime_core::TimeSource,
};

/// The bytes a locator of a link's snapshot or row holds in place ([`LinkLocator`]): the most of
/// the longest locator a program may state ([`crate::caps::MAX_LOCATOR_LEN`]), the longest
/// endpoint a group is joined by ([`GROUP_ROW_LEN`]), whose locator a group member's link names
/// as its own end, and the longest IP end ([`crate::link::LONGEST_IP_LOCATOR_LEN`]). Each end a
/// link reports is one of those, held to its bound by the door it came in by, so a snapshot holds
/// every end whole.
pub const LINK_LOCATOR_BYTES: usize = larger(
    crate::caps::MAX_LOCATOR_LEN,
    larger(GROUP_ROW_LEN, crate::link::LONGEST_IP_LOCATOR_LEN),
);

/// The larger of `a` and `b`.
const fn larger(a: usize, b: usize) -> usize {
    if a > b {
        a
    } else {
        b
    }
}

/// A locator of a link as its snapshot and its row hold it: in place, whole.
pub type LinkLocator = PlacedText<LINK_LOCATOR_BYTES>;

/// A group's endpoint or locator as a snapshot and a row hold it: in place, whole, up to the
/// longest endpoint the build joins a group by.
pub type GroupText = PlacedText<GROUP_ROW_LEN>;

/// The place of a link's end holds each text that reaches it: the longest locator of a link a
/// session stands on, whose named ends its engine held to [`crate::caps::MAX_LOCATOR_LEN`] as it
/// admitted it ([`LinkEnds::held_whole`]), the widest IP end, and a group's endpoint.
const _: () = assert!(
    LINK_LOCATOR_BYTES >= crate::locator_directory::LOCATOR_TEXT_BYTES
        && LINK_LOCATOR_BYTES >= crate::link::LONGEST_IP_LOCATOR_LEN
        && LINK_LOCATOR_BYTES >= GROUP_ROW_LEN,
    "a link's end is held whole"
);

/// `text` held in a place of its own, as [`hold_in`] holds it.
fn held<const N: usize>(text: &str) -> PlacedText<N> {
    let mut held = PlacedText::new();
    hold_in(&mut held, text);
    held
}

/// `text` held in `place`, whole, in place of what it held: every text a snapshot or a row is
/// handed was held to the bound of its place before it, by the engine that admitted the link
/// (`LinkEnds::held_whole`) or by the join of the group, each of which refuses a longer one.
fn hold_in<const N: usize>(place: &mut PlacedText<N>, text: &str) {
    place.clear();
    let whole = place.push_str(text).is_ok();
    debug_assert!(whole, "a text past the bound its door held it to: {text}");
}

/// One PHYSICAL link of an established face, held in place: a snapshot takes nothing of the heap
/// and is copied with nothing allocated.
#[derive(Debug, Clone)]
pub struct LinkSnapshot {
    /// This end's locator.
    pub src: LinkLocator,
    /// The peer end's locator.
    pub dst: LinkLocator,
    /// The KIND of link, or `None` when the driver cannot say.
    pub kind: Option<LinkKind>,
    /// The NICs this link's local address sits on, with `None` meaning "could not be
    /// determined" — see [`crate::link::LinkSubject`].
    pub interfaces: Option<InterfaceNames>,
    /// The negotiated outbound frame budget, clamped into the `u16` both upstreams report.
    pub mtu: u16,
    /// The group a member of a joined group is reached through, `None` on a unicast link.
    pub group: Option<GroupLink>,
    /// The common name on the peer's leaf certificate, `None` for a link that presents no
    /// certificate or whose certificate names none ([`crate::link::LinkSubject::cert_common_name`]
    /// states the collapse). Read it through [`Self::auth_identifier`], which says for which
    /// links a name is the identifier of the link.
    pub cert_common_name: Option<CommonName>,
    /// The inclusive priority band the transport negotiated for the link, as the wire's bytes,
    /// the highest priority (the lowest number) first: what the QoS extension of the handshake
    /// carried (`prio=` of the endpoint). `None` when none was named, or when the transport did
    /// not negotiate QoS.
    pub priorities: Option<(u8, u8)>,
    /// Whether the link was negotiated as a reliable one (`rel=` of the endpoint), `None` when it
    /// named none.
    pub reliable: Option<bool>,
    /// Why the link went, in the snapshot of a face's departure; unstated for a link that stands.
    pub cause: crate::link::LinkCause,
}

impl LinkSnapshot {
    /// A link of a unicast face from `src` to `dst`, as the `subject` of its transport and the
    /// `mtu` negotiated on it describe it. A link whose driver gives no subject has no kind, no
    /// interfaces and no certificate.
    pub fn unicast(src: &str, dst: &str, subject: Option<&LinkSubject>, mtu: u16) -> Self {
        Self {
            src: held(src),
            dst: held(dst),
            kind: subject.and_then(|s| s.kind),
            interfaces: subject.and_then(interface_list),
            mtu,
            group: None,
            cert_common_name: subject.and_then(|s| s.cert_common_name.clone()),
            priorities: None,
            reliable: None,
            cause: crate::link::LinkCause::UNSTATED,
        }
    }

    /// The link of `row` as [`Self::of_row`] reads it, with what its snapshot says beyond the row
    /// (`facts`), its texts read from `texts`: the same link `FaceSnapshot::of_actions` reads,
    /// where `facts` were read off the same session (`SnapshotFacts::of_actions`).
    pub fn of_row_with<T: RowTexts + ?Sized>(
        row: &FaceLinkRow,
        texts: &T,
        facts: &SnapshotFacts,
    ) -> Option<Self> {
        let mut link = Self::of_row(row, texts)?;
        link.interfaces.clone_from(&facts.interfaces);
        link.cert_common_name = facts.cert_common_name.clone();
        link.priorities = facts.priorities;
        link.reliable = facts.reliable;
        Some(link)
    }

    /// The link of `row`, `None` for the row of a face alone: what a watcher of snapshots told
    /// through rows builds a face's links from. What a row does not hold reads as not known (a
    /// unicast link's NICs, the name on the peer's certificate, the band and the class the
    /// handshake negotiated), a group member's link is on no NIC (`group_member_interfaces`), and a group's locator is the endpoint it was joined by without its metadata
    /// and config, as the group is labelled where it is joined. Its texts are read from `texts`.
    pub fn of_row<T: RowTexts + ?Sized>(row: &FaceLinkRow, texts: &T) -> Option<Self> {
        if row.links == 0 {
            return None;
        }
        let group = row.group_endpoint(texts).map(GroupLink::of_endpoint);
        Some(Self {
            src: row.src_text(texts),
            dst: row.dst_text(texts),
            kind: row.kind,
            interfaces: group.as_ref().and_then(|_| group_member_interfaces()),
            mtu: row.mtu,
            group,
            cert_common_name: None,
            priorities: None,
            reliable: None,
            cause: row.cause,
        })
    }

    /// Whether the link carries a byte stream rather than framed datagrams, as the Rust API's
    /// `Link::is_streamed` reports it. A link whose driver cannot name its kind is not streamed:
    /// nothing is known of it to say otherwise.
    pub fn is_streamed(&self) -> bool {
        self.kind.is_some_and(|kind| kind.is_streamed())
    }

    /// Whether the link delivers reliably, as the Rust API's `Link::reliability` reports it, and
    /// `None` for a link whose driver cannot name its kind.
    pub fn is_reliable(&self) -> Option<bool> {
        self.kind.map(|kind| kind.is_reliable())
    }

    /// The identifier the link authenticated the peer by, as the Rust API's
    /// `Link::auth_identifier` reports it: the common name of the leaf certificate of a TLS or a
    /// QUIC link, and nothing for the others, the reliable UDP link among them, which upstream
    /// gives the UDP auth id although it runs over QUIC
    /// (`io/zenoh-links/zenoh-link-udp/src/unicast.rs` @ `&LinkAuthId::Udp`).
    pub fn auth_identifier(&self) -> Option<&str> {
        if self.kind?.names_peer_by_certificate() {
            self.cert_common_name.as_deref()
        } else {
            None
        }
    }

    /// The priorities the link serves as upstream's link reports them, on a transport that
    /// negotiated QoS where `is_qos` holds ([`crate::qos::reported_priorities`]).
    pub fn reported_priorities(&self, is_qos: bool) -> Option<(u8, u8)> {
        crate::qos::reported_priorities(is_qos, self.priorities)
    }

    /// Whether the link delivers reliably, as upstream's link reports it
    /// (`zenoh/src/api/info.rs` @ `let reliability = if is_qos {`): on a transport that
    /// negotiated QoS (`is_qos`), the class its handshake settled (`rel=`), else what its kind
    /// delivers, a link of no known kind best effort; none on a transport that negotiated no QoS.
    pub fn reported_reliable(&self, is_qos: bool) -> Option<bool> {
        is_qos.then(|| {
            self.reliable
                .or_else(|| self.is_reliable())
                .unwrap_or(false)
        })
    }
}

/// The group under a group member's link, in the two spellings the two upstreams report it
/// by: each ABI picks its own.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GroupLink {
    /// The group's locator, which zenoh reports as the link's `group`
    /// (`io/zenoh-link-commons/src/lib.rs` @ `group: Some(link.get_dst().to_owned()),`).
    pub locator: GroupText,
    /// The endpoint the session joined it by, its socket keys included, which zenoh-pico
    /// reports as the link's `src` (`vendor/zenoh-pico/src/transport/multicast/rx.c` @
    /// `entry->common._link_src = _z_endpoint_to_string(&ztm->_common._link->_endpoint);`).
    pub endpoint: GroupText,
}

impl GroupLink {
    /// The group joined by `endpoint`: the endpoint as it was joined by, and its locator, the
    /// endpoint without its metadata and config ([`group_locator`]).
    pub fn of_endpoint(endpoint: &str) -> Self {
        Self {
            locator: held(group_locator(endpoint)),
            endpoint: held(endpoint),
        }
    }
}

/// What a link's snapshot says beyond its row ([`FaceLinkRow`]), none of which changes while the
/// link lives: what a session that keeps its faces' rows reads off a link as it makes a snapshot
/// of it ([`LinkSnapshot::of_row_with`]). The names it holds are held in place, as a snapshot's
/// are.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SnapshotFacts {
    /// As [`LinkSnapshot::interfaces`].
    pub interfaces: Option<InterfaceNames>,
    /// As [`LinkSnapshot::cert_common_name`].
    pub cert_common_name: Option<CommonName>,
    /// As [`LinkSnapshot::priorities`].
    pub priorities: Option<(u8, u8)>,
    /// As [`LinkSnapshot::reliable`].
    pub reliable: Option<bool>,
}

#[cfg(feature = "session-unicast")]
impl SnapshotFacts {
    /// What the link of the session `actions` are the end of says beyond its row: what its
    /// transport's subject names, and the band and the class the handshake's QoS extension
    /// carried.
    pub fn of_actions<R: SessionRuntime, T: TimeSource>(
        actions: &SessionLinkActions<R, T>,
    ) -> Self {
        let (interfaces, cert_common_name) = actions.with_link_subject(|subject| {
            (
                subject.and_then(interface_list),
                subject.and_then(|s| s.cert_common_name.clone()),
            )
        });
        let (priorities, reliable) = negotiated_band(actions);
        Self {
            interfaces,
            cert_common_name,
            priorities,
            reliable,
        }
    }
}

/// The band and the class the QoS extension of the handshake of the session `actions` carried
/// for its links, as a link's snapshot states them (`LinkSnapshot::priorities`,
/// `LinkSnapshot::reliable`).
#[cfg(feature = "session-unicast")]
fn negotiated_band<R: SessionRuntime, T: TimeSource>(
    actions: &SessionLinkActions<R, T>,
) -> (Option<(u8, u8)>, Option<bool>) {
    #[cfg(feature = "session-extqos")]
    {
        let negotiated = actions.qos_link_metadata();
        (
            negotiated
                .priorities
                .map(|band| (band.start() as u8, band.end() as u8)),
            negotiated
                .reliability
                .map(|class| matches!(class, crate::reliability::Reliability::Reliable)),
        )
    }
    #[cfg(not(feature = "session-extqos"))]
    {
        let _ = actions;
        (None, None)
    }
}

/// One ESTABLISHED face, plus the links under it.
///
/// The transport half is the identity and the negotiated booleans a transport value carries;
/// the links are carried alongside rather than inside because a transport outlives any one of
/// its links.
#[derive(Debug, Clone)]
pub struct FaceSnapshot {
    /// The peer's zid.
    pub zid: [u8; 16],
    /// The peer's role as the raw 2-bit INIT wire form.
    pub whatami: u8,
    /// Whether QoS was negotiated on this transport.
    pub is_qos: bool,
    /// Whether this is a multicast transport: `false` for a unicast face, `true` for a member
    /// of a group the session joined, which both upstreams report as a transport of its own.
    pub is_multicast: bool,
    /// Whether SHM was negotiated on this transport. Reported on every build: the FACT is one
    /// a session can state either way, and gating the field would make an ABI's shape decide
    /// what the session is allowed to know.
    pub is_shm: bool,
    /// This face's physical links, one entry each, held in place.
    pub links: FaceLinks,
    /// In the snapshot of a face's departure, whether its transport was closed whole (by this
    /// side, by the peer's Close of the session, by a sender that found no room) rather than lost
    /// with its last link: upstream deletes no link of a transport it closes
    /// (`io/zenoh-transport/src/unicast/universal/transport.rs` @
    /// `pub(super) async fn delete(&self) -> ZResult<()> {`) and deletes a lost last
    /// link before the transport it ends (`:185-219`). `false` for a face that stands.
    pub closed_whole: bool,
}

/// The links a face holds at most, and so the links its snapshot holds in place: the build's
/// [`crate::caps::MAX_FACE_LINKS`] where a face may aggregate links (`transport-multilink`), past
/// which an open that states `transport/unicast/max_links` is refused, and one link otherwise.
#[cfg(feature = "transport-multilink")]
pub const FACE_LINKS: usize = larger(crate::caps::MAX_FACE_LINKS, 1);
/// See the form of a build whose faces aggregate links: a face of this build holds one.
#[cfg(not(feature = "transport-multilink"))]
pub const FACE_LINKS: usize = 1;

/// The links of a face's snapshot, held in place, at most [`FACE_LINKS`] of them: a snapshot is
/// copied with nothing allocated. Read as a slice of links.
#[derive(Debug, Clone, Default)]
pub struct FaceLinks {
    links: heapless::Vec<LinkSnapshot, FACE_LINKS>,
}

impl FaceLinks {
    /// No link.
    pub const fn new() -> Self {
        Self {
            links: heapless::Vec::new(),
        }
    }

    /// The one link `link`.
    pub fn one(link: LinkSnapshot) -> Self {
        let mut links = Self::new();
        links.push(link);
        links
    }

    /// Add `link` after the others, and say whether there was room. A face holds no more links
    /// than its open admits, at most [`FACE_LINKS`], so a snapshot of one always has room.
    pub fn push(&mut self, link: LinkSnapshot) -> bool {
        self.links.push(link).is_ok()
    }
}

impl core::ops::Deref for FaceLinks {
    type Target = [LinkSnapshot];

    fn deref(&self) -> &[LinkSnapshot] {
        &self.links
    }
}

impl core::ops::DerefMut for FaceLinks {
    fn deref_mut(&mut self) -> &mut [LinkSnapshot] {
        &mut self.links
    }
}

impl<'a> IntoIterator for &'a FaceLinks {
    type Item = &'a LinkSnapshot;
    type IntoIter = core::slice::Iter<'a, LinkSnapshot>;

    fn into_iter(self) -> Self::IntoIter {
        self.links.iter()
    }
}

impl FaceSnapshot {
    /// The face of `row`, with no link yet: what a watcher of snapshots told through rows starts
    /// a face from, at its first row, and adds each row's link to ([`LinkSnapshot::of_row`]).
    pub fn of_face_row(row: &FaceLinkRow) -> Self {
        Self {
            zid: row.zid,
            whatami: row.whatami,
            is_qos: row.is_qos,
            is_multicast: row.is_multicast,
            is_shm: row.is_shm,
            links: FaceLinks::new(),
            closed_whole: row.closed_whole,
        }
    }

    /// The face a row of one link that joined it or left it is told by
    /// ([`FaceEventKind::LinkUp`], [`FaceEventKind::LinkDown`]): its facts with that link alone,
    /// the other links of the face no part of the change.
    #[cfg(any(feature = "transport-multilink", feature = "session-multicast"))]
    pub fn of_link_row(told: &NumberedRow) -> Self {
        let mut face = Self::of_face_row(&told.row);
        if let Some(link) = told.link() {
            face.links.push(link);
        }
        face
    }
}

#[cfg(feature = "session-unicast")]
impl FaceSnapshot {
    /// Snapshot the face a session's `actions` are the end of, or `None` when its INIT has not
    /// populated the identity slots yet.
    ///
    /// The `None` is the half-open case, and it is a REFUSAL rather than a default: a transport
    /// reported with a zero zid is a peer an application can neither match nor dial.
    pub fn of_actions<R: SessionRuntime, T: TimeSource>(
        actions: &SessionLinkActions<R, T>,
    ) -> Option<Self> {
        // Read in its fixed form: a copy of the heap would be made each time a face comes up or
        // goes while something watches the faces. Every fact of the peer in one hold.
        let facts = actions.peer_facts();
        let peer = facts.zid?;
        let whatami = facts.whatami?;
        let mut zid = [0u8; 16];
        // The first sixteen bytes at most, as many as the peer's zid has.
        for (into, byte) in zid.iter_mut().zip(peer.as_slice()) {
            *into = *byte;
        }
        let subject = actions.with_link_subject(|subject| subject.cloned());
        let mtu = u16::try_from(actions.batch_mtu_of(&facts)).unwrap_or(u16::MAX);
        // What the handshake negotiated for the links of the transport: the band and the class the
        // QoS extension carried, which the links of the face share.
        let (priorities, reliable) = negotiated_band(actions);
        let cause = actions.end_cause();
        let mut links = FaceLinks::new();
        // The ends each link lends, written into the snapshot's own texts with nothing copied
        // between; a link whose driver lends none has empty ends.
        actions.visit_link_ends(|ends| {
            let mut link = LinkSnapshot::unicast("", "", subject.as_ref(), mtu);
            if let Some(ends) = ends {
                ends.write_src(&mut link.src);
                ends.write_dst(&mut link.dst);
            }
            link.priorities = priorities;
            link.reliable = reliable;
            // Why the link went, in the snapshot of a face's departure: what the session was
            // told its link ended for; unstated while it stands.
            link.cause = cause;
            links.push(link)
        });
        // A build without `transport-qos` never negotiates the ext, so `false` is the MEASURED
        // answer there rather than a stand-in: there is no conduit split to report. `is_qos`
        // itself is gated, so this is also the only spelling that compiles in both
        // configurations.
        #[cfg(feature = "transport-qos")]
        let is_qos = actions.is_qos();
        #[cfg(not(feature = "transport-qos"))]
        let is_qos = false;
        // Same shape, same reason, for the SHM ext.
        #[cfg(feature = "transport-shm")]
        let is_shm = actions.is_shm();
        #[cfg(not(feature = "transport-shm"))]
        let is_shm = false;
        Some(Self {
            zid,
            whatami,
            is_qos,
            is_multicast: false,
            is_shm,
            links,
            closed_whole: actions.closed_whole(),
        })
    }
}

/// A locator, or the name of a link's end, as a reader is handed it with a row
/// ([`LinkTexts`]): in place, whole.
pub type RowText = LinkLocator;

/// A text a row names and does not hold ([`LentEnd::Named`], [`RowEnds::Written`]): an entry of
/// the table of texts of whoever made the row, read through it ([`RowTexts`]). A row holds no text
/// of its own, so it is a plain value in every build: copied by its bytes and dropped with nothing
/// to free.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TextId(u16);

impl TextId {
    /// The entry `index` of a table of texts.
    pub const fn new(index: u16) -> Self {
        Self(index)
    }

    /// The entry of the table it names.
    pub const fn index(self) -> usize {
        self.0 as usize
    }
}

/// The endpoint a group was joined by, as a row of one of the group's members names it: the
/// group's row in the session's list of the groups it joins, configured once, which every member's
/// row names by its index.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EndpointId(u16);

impl EndpointId {
    /// The row `index` of the session's list of groups.
    pub const fn new(index: u16) -> Self {
        Self(index)
    }

    /// The row of the list it names.
    pub const fn index(self) -> usize {
        self.0 as usize
    }
}

/// The texts the handles of a row name, as whoever made the row holds them: what a row is read
/// through, under the lock that holds the table, or as the texts written out with it
/// ([`LinkTexts`]). A handle the table holds no text for reads as the empty text.
pub trait RowTexts {
    /// The text `id` names.
    fn text(&self, id: TextId) -> &str;

    /// The endpoint the group `id` names was joined by.
    fn endpoint(&self, id: EndpointId) -> &str;
}

/// The group's locator of the endpoint it was joined by: the endpoint without its metadata and
/// config, as the group is labelled where it is joined.
pub fn group_locator(endpoint: &str) -> &str {
    endpoint.split(['#', '?']).next().unwrap_or(endpoint)
}

/// One end of a link its driver lent ([`LinkEnd`]), as a [`FaceLinkRow`] holds it: the fact the
/// end's locator is written from, which outlives the link. A name is an entry of the table of
/// texts of the row's maker.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LentEnd {
    /// The address of an IP socket.
    Ip(core::net::SocketAddr),
    /// The name of an end of another family, as its kind writes it after the scheme.
    #[cfg(feature = "link-end-names")]
    Named(TextId),
}

impl LentEnd {
    /// The end, as its driver lent it, its name read from `texts`.
    pub fn lent<T: RowTexts + ?Sized>(self, texts: &T) -> LinkEnd<'_> {
        #[cfg(not(feature = "link-end-names"))]
        let _ = texts;
        match self {
            Self::Ip(at) => LinkEnd::Ip(at),
            #[cfg(feature = "link-end-names")]
            Self::Named(name) => LinkEnd::Named(texts.text(name)),
        }
    }
}

/// The two ends of a link as a [`FaceLinkRow`] holds them: the facts their locators are written
/// from ([`FaceLinkRow::write_src`], [`FaceLinkRow::write_dst`]), so an engine that holds a row
/// keeps no locator, and each is written once, as the row is read out for a reader that holds no
/// lock of its maker's ([`LinkTexts::read`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RowEnds {
    /// No ends: the row of a face alone, or of a link whose driver lends none.
    None,
    /// The ends a link's driver lent, on a link of `kind`, which names both locators' scheme.
    Lent {
        /// The kind of link the driver named with its ends.
        kind: LinkKind,
        /// This end.
        src: LentEnd,
        /// The peer's end.
        dst: LentEnd,
    },
    /// The link to a member of a group: the address the member's datagrams come from, whose
    /// locator the kind of the group's members names.
    Member {
        /// The address the member's datagrams come from.
        at: core::net::SocketAddr,
        /// The address this node's datagrams to the group leave from, as upstream's multicast link
        /// names its source (`io/zenoh-links/zenoh-link-udp/src/multicast.rs` @
        /// `fn get_src(&self) -> &Locator {`); `None` for a transport that sends from no address it
        /// can name, whose end is the group's locator ([`FaceLinkRow::group`]).
        from: Option<core::net::SocketAddr>,
    },
    /// Two locators written whole, as an engine that reports its faces by their snapshots keeps
    /// them and as a row is handed to a reader ([`LinkTexts::read`]), each an entry of the table
    /// of texts.
    Written {
        /// This end's locator.
        src: TextId,
        /// The peer end's locator.
        dst: TextId,
    },
}

/// The texts of a link's two ends held in place, entry `0` the source's and `1` the peer's, each
/// the empty text until one is held. Plain bytes, so it is dropped with nothing to free; of no
/// size in a build whose links' ends are addresses alone, which names none (`link-end-names`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct EndTexts {
    #[cfg(feature = "link-end-names")]
    texts: [RowText; 2],
}

crate::zero_empty!(EndTexts {
    #[cfg(feature = "link-end-names")]
    texts,
});

impl EndTexts {
    /// The text in entry `at`, the empty text for none.
    fn text(&self, at: usize) -> &str {
        #[cfg(feature = "link-end-names")]
        {
            self.texts.get(at).map_or("", RowText::as_str)
        }
        #[cfg(not(feature = "link-end-names"))]
        {
            let _ = at;
            ""
        }
    }

    /// `text` held in entry `at`, in place of what was held there; nothing past the two.
    // Out of line: the text's copy into its place is one body for every holder's call, twice in a
    // walk that keeps a link's two ends.
    #[cfg(feature = "link-end-names")]
    #[inline(never)]
    fn hold(&mut self, at: usize, text: &str) {
        if let Some(entry) = self.texts.get_mut(at) {
            hold_in(entry, text);
        }
    }
}

/// The names of the two ends of one link that a row names ([`LentEnd::Named`]), kept by an engine
/// whose face holds one link, beside the face's row: that face's table of texts. Each name lies
/// in place up to the locator's bound; an end of an IP socket keeps none.
#[derive(Debug, Default, Clone)]
pub struct EndNames {
    names: EndTexts,
}

crate::zero_empty!(EndNames { names });

impl EndNames {
    /// The ends `link` lends, their names kept here in place of what was kept before, as a row
    /// names them; [`RowEnds::None`] for a link whose driver lends none.
    pub fn keep(&mut self, link: Option<LinkEnds<'_>>) -> RowEnds {
        self.names = EndTexts::default();
        match link {
            Some(link) => RowEnds::Lent {
                kind: link.kind,
                src: self.keep_end(0, link.src),
                dst: self.keep_end(1, link.dst),
            },
            None => RowEnds::None,
        }
    }

    /// `end` as a row names it, its name, if it has one, kept in entry `at`.
    fn keep_end(&mut self, at: u16, end: LinkEnd<'_>) -> LentEnd {
        #[cfg(not(feature = "link-end-names"))]
        let _ = at;
        match end {
            LinkEnd::Ip(addr) => LentEnd::Ip(addr),
            #[cfg(feature = "link-end-names")]
            LinkEnd::Named(name) => {
                self.names.hold(usize::from(at), name);
                LentEnd::Named(TextId(at))
            }
            #[cfg(not(feature = "link-end-names"))]
            LinkEnd::Never(never, _) => match never {},
        }
    }

    /// The name `id` names, the empty text for none kept.
    pub fn name(&self, id: TextId) -> &str {
        self.names.text(id.index())
    }
}

/// A link's names as a table of texts that names no group: what a row of a unicast link is read
/// through where its maker keeps nothing else.
impl RowTexts for EndNames {
    fn text(&self, id: TextId) -> &str {
        self.name(id)
    }

    fn endpoint(&self, _id: EndpointId) -> &str {
        ""
    }
}

/// The entries of a reader's texts ([`LinkTexts`]) that the two ends of a row read out name.
const WRITTEN_ENDS_SRC: TextId = TextId(0);
const WRITTEN_ENDS_DST: TextId = TextId(1);

/// The ends of a row read out ([`LinkTexts::read`]): each the text of its entry.
const WRITTEN_ENDS: RowEnds = RowEnds::Written {
    src: WRITTEN_ENDS_SRC,
    dst: WRITTEN_ENDS_DST,
};

/// The texts a row is handed with to a reader that holds no lock of its maker's (a watcher told
/// the row, a caller that walks the faces): the locators of the row's two ends, written once where
/// the row was read ([`Self::read`]), and its group's endpoint, each in place up to its bound. The
/// row handed with them names these ([`RowEnds::Written`]), so a reader copies each end's text and
/// writes no locator.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LinkTexts {
    ends: [RowText; 2],
    group: Option<GroupRowText>,
}

impl RowTexts for LinkTexts {
    fn text(&self, id: TextId) -> &str {
        self.ends.get(id.index()).map_or("", RowText::as_str)
    }

    fn endpoint(&self, _id: EndpointId) -> &str {
        self.group.as_ref().map_or("", GroupRowText::as_str)
    }
}

impl LinkTexts {
    /// No text: what a row that names none is handed with.
    pub fn none() -> Self {
        Self::default()
    }

    /// `row`, read through `from`, the table of texts of its maker, as a reader is handed it: the
    /// locators of its two ends written here, once, from what the row holds of them, its group's
    /// endpoint held beside them, and the row naming them here. The row of a face alone, which has
    /// no ends, names none. Out of line: each reader handed a row takes it through this one body.
    #[inline(never)]
    pub fn read<T: RowTexts + ?Sized>(row: &FaceLinkRow, from: &T) -> (FaceLinkRow, Self) {
        let mut read = (*row, Self::none());
        let (copy, texts) = &mut read;
        if row.ends != RowEnds::None {
            // Written from `row`, whose handles name `from`'s texts, by one body for both ends,
            // so the locator's writer is linked into this reader once.
            let [src, dst] = &mut texts.ends;
            write_end(row, false, from, src);
            write_end(row, true, from, dst);
            copy.ends = WRITTEN_ENDS;
        }
        if let Some(group) = &mut copy.group {
            *group = texts.hold_endpoint(from.endpoint(*group));
        }
        read
    }

    /// Two locators written whole and the endpoint of the group under their link, as a snapshot
    /// keeps them: the ends and the group a row names them by, and the texts.
    pub fn written(
        src: &str,
        dst: &str,
        group: Option<&str>,
    ) -> (RowEnds, Option<EndpointId>, Self) {
        let mut texts = Self::none();
        let [held_src, held_dst] = &mut texts.ends;
        hold_in(held_src, src);
        hold_in(held_dst, dst);
        let group = group.map(|endpoint| texts.hold_endpoint(endpoint));
        (WRITTEN_ENDS, group, texts)
    }

    /// The locator of the row's end, as it was written; the empty text for a row with no ends.
    pub fn src(&self) -> &str {
        self.text(WRITTEN_ENDS_SRC)
    }

    /// The locator of the peer's end, as it was written; the empty text for a row with no ends.
    pub fn dst(&self) -> &str {
        self.text(WRITTEN_ENDS_DST)
    }

    /// `endpoint`, held as the group's, by the handle that names it.
    fn hold_endpoint(&mut self, endpoint: &str) -> EndpointId {
        hold_in(self.group.insert(GroupRowText::new()), endpoint);
        EndpointId(0)
    }
}

/// The locator of `row`'s peer's end (`peer`) or of its own, written into `out` from `from`'s
/// texts: the one body [`LinkTexts::read`] writes both ends by. Out of line, so the end is asked
/// at run time here, where the row's own writers, inlined, ask it at their call.
#[inline(never)]
fn write_end<T: RowTexts + ?Sized>(row: &FaceLinkRow, peer: bool, from: &T, out: &mut RowText) {
    row.write_end(peer, from, out);
}

/// A group's endpoint held in place, its socket keys included, as a reader is handed it: up to
/// [`GROUP_ROW_LEN`] bytes, whole.
pub type GroupRowText = GroupText;

/// The bytes a group's endpoint held in place holds ([`GroupRowText`]): the longest endpoint the
/// build joins a group by, [`crate::caps::MAX_GROUP_ENDPOINT_LEN`], or a raw Ethernet group's
/// bound where the build has that transport and its bound is the longer.
#[cfg(feature = "transport-link-raweth")]
pub const GROUP_ROW_LEN: usize =
    if crate::caps::MAX_RAWETH_ENDPOINT_LEN > crate::caps::MAX_GROUP_ENDPOINT_LEN {
        crate::caps::MAX_RAWETH_ENDPOINT_LEN
    } else {
        crate::caps::MAX_GROUP_ENDPOINT_LEN
    };

/// The bytes a group's endpoint held in place holds ([`GroupRowText`]): the longest endpoint the
/// build joins a group by.
#[cfg(not(feature = "transport-link-raweth"))]
pub const GROUP_ROW_LEN: usize = crate::caps::MAX_GROUP_ENDPOINT_LEN;

/// Where the engine that made a row keeps what the row's link said as it came up: the place of the
/// link's face and the generation the engine gave the link there, which a reader that holds the
/// row with no lock of the engine's hands back to the engine, and which names nothing once the link
/// went or another link took the place. A generation of zero ([`Self::NONE`]) names no link: a row
/// of a link the engine keeps nothing of.
#[cfg(feature = "row-said-at")]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SaidAt {
    /// The place of the link's face in the engine's table of faces.
    pub place: usize,
    /// The generation the engine gave the link as it came up, never zero.
    pub generation: usize,
}

/// See the form of a build whose rows name where their engine keeps what each link said: a build
/// without it keeps nothing of it, and the row is no larger for it.
#[cfg(not(feature = "row-said-at"))]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SaidAt {}

impl SaidAt {
    /// No link the engine keeps anything of.
    #[cfg(feature = "row-said-at")]
    pub const NONE: Self = Self {
        place: 0,
        generation: 0,
    };
    /// See the form of a build whose rows name it.
    #[cfg(not(feature = "row-said-at"))]
    pub const NONE: Self = Self {};
}

/// One link of an established face, with the face it is under: a plain value of facts and of
/// handles, copied by its bytes, which names its texts in the table of its maker ([`RowTexts`])
/// and holds none. A reader holding no lock of the maker's is handed it with its ends' locators
/// written out ([`LinkTexts::read`]). What a connectivity plane reports of a transport and of its link; the
/// fields an ABI that keeps a face's snapshot reads beyond them stay on [`FaceSnapshot`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FaceLinkRow {
    /// The peer's zid.
    pub zid: [u8; 16],
    /// The peer's role as the raw 2-bit INIT wire form.
    pub whatami: u8,
    /// Whether QoS was negotiated on the transport.
    pub is_qos: bool,
    /// Whether the transport is a member of a group the session joined.
    pub is_multicast: bool,
    /// Whether SHM was negotiated on the transport.
    pub is_shm: bool,
    /// Which link of its face this is, `0` for the first: a reader that reports transports reads
    /// the rows whose link is `0`, one for each face.
    pub link: usize,
    /// How many links its face has: a reader told a face's departure a row at a time tells the
    /// transport after the last ([`Self::is_last_of_face`]). `0` for the one row a face with no
    /// link is told by, which names the face alone: its ends are empty, with no kind and no MTU.
    pub links: usize,
    /// The link's two ends, from which its locators are written as the row is read.
    pub ends: RowEnds,
    /// The kind of link, `None` when the driver cannot say.
    pub kind: Option<LinkKind>,
    /// The negotiated outbound frame budget, clamped into a `u16`.
    pub mtu: u16,
    /// The endpoint the session joined the group by, for a member of a joined group: named by
    /// its row of the session's list of groups, which every row of the group's members names.
    pub group: Option<EndpointId>,
    /// Why the link went, in a row of a face's departure; unstated in a row of a link that stands,
    /// and where nothing said why.
    pub cause: crate::link::LinkCause,
    /// In a row of a face's departure, whether its transport was closed whole rather than lost
    /// with its last link ([`FaceSnapshot::closed_whole`]); `false` in a row of a face that
    /// stands.
    pub closed_whole: bool,
    /// Where the engine that made the row keeps what its link said as it came up, which a reader
    /// that holds the row past the engine's lock asks it back by; of no size in a build that keeps
    /// none (`row-said-at`).
    pub said: SaidAt,
}

impl FaceLinkRow {
    /// The `at`-th link of `face`, its locators and its group's endpoint written into the texts
    /// handed with it; `None` past its last link.
    #[cfg(feature = "link-end-names")]
    pub fn of_snapshot(face: &FaceSnapshot, at: usize) -> Option<(Self, LinkTexts)> {
        let link = face.links.get(at)?;
        let (ends, group, texts) = LinkTexts::written(
            &link.src,
            &link.dst,
            link.group.as_ref().map(|group| group.endpoint.as_str()),
        );
        let row = Self {
            zid: face.zid,
            whatami: face.whatami,
            is_qos: face.is_qos,
            is_multicast: face.is_multicast,
            is_shm: face.is_shm,
            link: at,
            links: face.links.len(),
            ends,
            kind: link.kind,
            mtu: link.mtu,
            group,
            cause: link.cause,
            closed_whole: face.closed_whole,
            said: SaidAt::NONE,
        };
        Some((row, texts))
    }

    /// The one row a face with no link is told by: the facts of `face` alone, no link
    /// ([`Self::links`] `0`) and empty ends, which name no text.
    pub fn of_face_alone(face: &FaceSnapshot) -> Self {
        Self {
            cause: crate::link::LinkCause::UNSTATED,
            zid: face.zid,
            whatami: face.whatami,
            is_qos: face.is_qos,
            is_multicast: face.is_multicast,
            is_shm: face.is_shm,
            link: 0,
            links: 0,
            ends: RowEnds::None,
            kind: None,
            mtu: 0,
            group: None,
            closed_whole: face.closed_whole,
            said: SaidAt::NONE,
        }
    }

    /// Hand `tell` each row of `face` with its texts, its links in order, or the one row of the
    /// face alone when it has none: what a watcher of the faces' rows is told of a face an engine
    /// reports by its snapshot.
    #[cfg(feature = "link-end-names")]
    pub fn each_of_snapshot(face: &FaceSnapshot, mut tell: impl FnMut(Self, LinkTexts)) {
        if face.links.is_empty() {
            tell(Self::of_face_alone(face), LinkTexts::none());
            return;
        }
        for at in 0..face.links.len() {
            if let Some((row, texts)) = Self::of_snapshot(face, at) {
                tell(row, texts);
            }
        }
    }

    /// Whether this is the last row of its face, the row of a face alone among them: where a
    /// reader told a face's departure a row at a time tells the transport, after its last link.
    pub fn is_last_of_face(&self) -> bool {
        self.link.saturating_add(1) >= self.links
    }

    /// The endpoint the group of a member's row was joined by, read from `texts`.
    pub fn group_endpoint<'t, T: RowTexts + ?Sized>(&self, texts: &'t T) -> Option<&'t str> {
        self.group.map(|group| texts.endpoint(group))
    }

    /// Write the locator of this end of the row's link into `out`, its texts read from `texts`:
    /// nothing for a row with no ends ([`RowEnds::None`]).
    #[inline]
    pub fn write_src<T: RowTexts + ?Sized, W: TextOut + ?Sized>(&self, texts: &T, out: &mut W) {
        self.write_end(false, texts, out);
    }

    /// Write the locator of the peer's end of the row's link into `out`, its texts read from
    /// `texts`: a group member's as the kind of the group's members names it (a raweth group's by
    /// its MAC); nothing for a row with no ends.
    #[inline]
    pub fn write_dst<T: RowTexts + ?Sized, W: TextOut + ?Sized>(&self, texts: &T, out: &mut W) {
        self.write_end(true, texts, out);
    }

    /// Write the locator of the peer's end (`peer`) or of this one into `out`, its texts read
    /// from `texts`: this end of a group member's row is the address the group is sent to from, or
    /// the group's locator where none is known, the peer's the member's as the kind of the group's
    /// members names it.
    #[inline]
    fn write_end<T: RowTexts + ?Sized, W: TextOut + ?Sized>(
        &self,
        peer: bool,
        texts: &T,
        out: &mut W,
    ) {
        match self.ends {
            RowEnds::None => {}
            RowEnds::Lent { kind, src, dst } => {
                let end = if peer { dst } else { src };
                crate::link::write_locator(kind, end.lent(texts), out);
            }
            RowEnds::Member { at, from } => {
                let endpoint = self.group_endpoint(texts);
                if peer {
                    member_end(at, endpoint, out);
                } else if let Some(from) = from {
                    member_end(from, endpoint, out);
                } else if let Some(endpoint) = endpoint {
                    out.push_str(group_locator(endpoint));
                }
            }
            RowEnds::Written { src, dst } => out.push_str(texts.text(if peer { dst } else { src })),
        }
    }

    /// The locator of this end, written now ([`Self::write_src`]) into a text of its own.
    pub fn src_text<T: RowTexts + ?Sized>(&self, texts: &T) -> LinkLocator {
        let mut text = LinkLocator::new();
        self.write_src(texts, &mut text);
        text
    }

    /// The locator of the peer's end, written now ([`Self::write_dst`]) into a text of its own.
    pub fn dst_text<T: RowTexts + ?Sized>(&self, texts: &T) -> LinkLocator {
        let mut text = LinkLocator::new();
        self.write_dst(texts, &mut text);
        text
    }

    /// The locator of the peer's end, written where it is formatted ([`Self::write_dst`]): how a
    /// record of the library's log names the link, its text written only into a record that is
    /// kept, and into no buffer of its own.
    pub fn dst_locator<'a, T: RowTexts + ?Sized>(&'a self, texts: &'a T) -> DstLocator<'a, T> {
        DstLocator { row: self, texts }
    }
}

/// The locator of the peer's end of a row's link, written where it is formatted
/// ([`FaceLinkRow::dst_locator`]).
pub struct DstLocator<'a, T: ?Sized> {
    row: &'a FaceLinkRow,
    texts: &'a T,
}

impl<T: RowTexts + ?Sized> core::fmt::Display for DstLocator<'_, T> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        let mut out = Formatted { f, failed: false };
        self.row.write_dst(self.texts, &mut out);
        if out.failed {
            Err(core::fmt::Error)
        } else {
            Ok(())
        }
    }
}

/// A formatter as a [`TextOut`]: a write it refuses is remembered, since `TextOut::push_str`
/// answers nothing.
struct Formatted<'a, 'b> {
    f: &'a mut core::fmt::Formatter<'b>,
    failed: bool,
}

impl core::fmt::Write for Formatted<'_, '_> {
    fn write_str(&mut self, s: &str) -> core::fmt::Result {
        let written = self.f.write_str(s);
        self.failed |= written.is_err();
        written
    }
}

impl TextOut for Formatted<'_, '_> {}

#[cfg(feature = "session-unicast")]
impl FaceLinkRow {
    /// The first row of the face `actions` is the end of: its first link's, counting every link,
    /// the names of its ends kept in `names`, or the one row of the face alone when it has none;
    /// `None` for a half-open face. The links are walked once and no row is built for a link past
    /// the first, so an engine whose face keeps one row reads it with nothing cloned. What the
    /// handshake told of the peer is `peer`, read by the caller ([`SessionLinkActions::peer_facts`])
    /// in the one hold it reads the rest of the peer's facts in.
    pub fn first_of_actions<R: SessionRuntime, T: TimeSource>(
        actions: &SessionLinkActions<R, T>,
        peer: &PeerFacts,
        names: &mut EndNames,
    ) -> Option<Self> {
        let face = Self::face_of_actions(actions, peer)?;
        let mut first = FirstLink::default();
        actions.visit_link_ends(|link| {
            first.see(link, names);
            true
        });
        Some(first.row_of(face))
    }

    /// The row of link `at` of the face `actions` is the end of, counting every link, the names of
    /// its ends kept in `names`: `Ok` with it, or `Err` with how many links the face has when it
    /// has no link `at`, which a walk of the faces' rows moves past; `None` for a half-open face.
    /// The links are walked once and no row is built for any other, so an engine reads one row of
    /// its faces where the face keeps it, with nothing cloned.
    pub fn at_of_actions<R: SessionRuntime, T: TimeSource>(
        actions: &SessionLinkActions<R, T>,
        at: usize,
        names: &mut EndNames,
    ) -> Option<Result<Self, usize>> {
        let face = Self::face_of_actions(actions, &actions.peer_facts())?;
        let mut ends = None;
        let mut links = 0usize;
        actions.visit_link_ends(|link| {
            if links == at {
                ends = Some(names.keep(link));
            }
            // As `FirstLink::see` counts: a saturated count would still be a bound.
            links = links.saturating_add(1);
            true
        });
        Some(match ends {
            Some(ends) => Ok(Self {
                link: at,
                links,
                ends,
                ..face
            }),
            None => Err(links),
        })
    }

    /// The facts of the face `actions` is the end of, with its transport's kind of link and MTU,
    /// in a row of no link yet (`links` `0`, empty ends), what the handshake told of the peer
    /// read as `peer`; `None` for a half-open face, whose INIT has not populated the identity
    /// slots.
    fn face_of_actions<R: SessionRuntime, T: TimeSource>(
        actions: &SessionLinkActions<R, T>,
        peer: &PeerFacts,
    ) -> Option<Self> {
        let peer_zid = peer.zid?;
        let whatami = peer.whatami?;
        let mut zid = [0u8; 16];
        // The first sixteen bytes at most, as many as the peer's zid has.
        for (into, byte) in zid.iter_mut().zip(peer_zid.as_slice()) {
            *into = *byte;
        }
        let kind = actions.link_kind();
        let mtu = u16::try_from(actions.batch_mtu_of(peer)).unwrap_or(u16::MAX);
        #[cfg(feature = "transport-qos")]
        let is_qos = actions.is_qos();
        #[cfg(not(feature = "transport-qos"))]
        let is_qos = false;
        #[cfg(feature = "transport-shm")]
        let is_shm = actions.is_shm();
        #[cfg(not(feature = "transport-shm"))]
        let is_shm = false;
        Some(Self {
            zid,
            whatami,
            is_qos,
            is_multicast: false,
            is_shm,
            link: 0,
            links: 0,
            ends: RowEnds::None,
            kind,
            mtu,
            group: None,
            cause: crate::link::LinkCause::UNSTATED,
            closed_whole: false,
            said: SaidAt::NONE,
        })
    }
}

/// What the first row of a face keeps as its links are walked: the first link's ends, and how
/// many links the face has.
#[cfg(feature = "session-unicast")]
#[derive(Default)]
struct FirstLink {
    ends: Option<RowEnds>,
    links: usize,
}

#[cfg(feature = "session-unicast")]
impl FirstLink {
    /// The next link of the walk, whose driver lent `link`: the first one's ends kept, the names of
    /// its ends in `names`.
    fn see(&mut self, link: Option<LinkEnds<'_>>, names: &mut EndNames) {
        if self.ends.is_none() {
            self.ends = Some(names.keep(link));
        }
        // A count of the links a face holds, each a link the session admitted: it cannot reach
        // the width of the count, and a saturated one would still be a bound.
        self.links = self.links.saturating_add(1);
    }

    /// The first row of the face whose facts `face` holds, a row of no link: the first link's,
    /// or, with none seen, the face alone, with no kind and no MTU.
    fn row_of(self, face: FaceLinkRow) -> FaceLinkRow {
        match self.ends {
            Some(ends) => FaceLinkRow {
                links: self.links,
                ends,
                ..face
            },
            None => FaceLinkRow {
                kind: None,
                mtu: 0,
                ..face
            },
        }
    }
}

#[cfg(feature = "session-multicast")]
impl FaceLinkRow {
    /// `peer`, a member of a group as the group's face holds it among its peers, as its row: the
    /// transport [`FaceSnapshot::of_group_member`] reports and its one link, from the address the
    /// group is sent to from (`from`) to the one the member's datagrams come from, on a link of
    /// `kind`, the kind the group's members are reached on ([`member_link_kind`]). The row names
    /// the group's endpoint by `group`, its row of the session's list of groups, and copies no
    /// text of it, so an engine reads its members with nothing allocated.
    // Out of line: each reader of a group member's row inlined the row's making.
    #[inline(never)]
    pub fn of_group_peer(
        peer: &crate::face_table::PeerFacts,
        group: EndpointId,
        kind: Option<LinkKind>,
        is_shm: bool,
        from: Option<core::net::SocketAddr>,
    ) -> Self {
        let mut zid = [0u8; 16];
        for (into, byte) in zid.iter_mut().zip(peer.zid.as_slice()) {
            *into = *byte;
        }
        Self {
            zid,
            whatami: peer.whatami.to_wire(),
            is_qos: false,
            is_multicast: true,
            is_shm,
            link: 0,
            links: 1,
            ends: RowEnds::Member {
                at: peer.addr,
                from,
            },
            kind,
            mtu: 0,
            group: Some(group),
            cause: crate::link::LinkCause::UNSTATED,
            closed_whole: false,
            said: SaidAt::NONE,
        }
    }
}

/// The NICs a link to a member of a group is on: none, whatever interface the group was joined
/// on, as upstream reports a multicast link
/// (`io/zenoh-link-commons/src/lib.rs` @ `pub fn new_multicast(link: &LinkMulticast) -> Self {`).
/// A definite answer, so a rule narrowed by `interfaces` is not applied to it blind.
fn group_member_interfaces() -> Option<InterfaceNames> {
    Some(InterfaceNames::NONE)
}

/// The NICs `subject` names, as a snapshot lists them: `None` where it could not say.
fn interface_list(subject: &LinkSubject) -> Option<InterfaceNames> {
    subject.interfaces.clone()
}

/// The locator of the end of a member of the group joined by `endpoint` whose datagrams come
/// from `at`, written into `out`: a raweth group's member is the `reth/` locator of its MAC
/// (`raweth_member_text`), any other group's its address on UDP, as upstream records a member's
/// locator. The one writer of a member's end, for its row and its snapshot alike.
fn member_end<W: TextOut + ?Sized>(at: core::net::SocketAddr, endpoint: Option<&str>, out: &mut W) {
    #[cfg(feature = "transport-link-raweth")]
    if endpoint.is_some_and(|endpoint| endpoint.starts_with("reth/")) {
        out.push_str(&raweth_member_text(at));
        return;
    }
    #[cfg(not(feature = "transport-link-raweth"))]
    let _ = endpoint;
    out.push_str("udp/");
    out.push_socket_addr(at);
}

/// The kind of a link to a member of the group joined by `endpoint`: none [`LinkKind`] names for
/// a raweth group's, UDP for any other group's.
#[cfg(feature = "session-multicast")]
pub fn member_link_kind(endpoint: &str) -> Option<LinkKind> {
    #[cfg(feature = "transport-link-raweth")]
    if endpoint.starts_with("reth/") {
        return None;
    }
    #[cfg(not(feature = "transport-link-raweth"))]
    let _ = endpoint;
    Some(LinkKind::Udp)
}

/// The `reth/` locator of the MAC a raweth group keyed its member by `at` for
/// ([`crate::raweth_link::member_locator`]), or `reth/<at>` for an address no raweth member is
/// keyed by, which still names it.
#[cfg(feature = "transport-link-raweth")]
fn raweth_member_text(at: core::net::SocketAddr) -> alloc::string::String {
    crate::raweth_link::member_locator(&at).unwrap_or_else(|| alloc::format!("reth/{at}"))
}

/// Which way a face moved, or one link of a face that stands: the input to the kind an event of a
/// transport or a link carries.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FaceEventKind {
    /// The face reached Established.
    Up,
    /// The face left the live set.
    Down,
    /// A link joined a face that stands, or a node of a group was met at one more address: the face
    /// is no change of a transport, and its link the one row told with it.
    #[cfg(any(feature = "transport-multilink", feature = "session-multicast"))]
    LinkUp,
    /// A link of a face that goes on over its other links left it, or a node of a group ended at one
    /// of its addresses.
    #[cfg(any(feature = "transport-multilink", feature = "session-multicast"))]
    LinkDown,
}

impl FaceEventKind {
    /// Whether the change is an arrival, of a face or of one link of it: what a watcher reports
    /// as a put, the rest as a delete.
    pub const fn is_arrival(self) -> bool {
        match self {
            Self::Up => true,
            Self::Down => false,
            #[cfg(any(feature = "transport-multilink", feature = "session-multicast"))]
            Self::LinkUp => true,
            #[cfg(any(feature = "transport-multilink", feature = "session-multicast"))]
            Self::LinkDown => false,
        }
    }

    /// Whether the change is of the face, its transport with its links, rather than of one link
    /// of a face that stands: what a watcher of transports reads, and passes over the rest.
    pub const fn of_face(self) -> bool {
        match self {
            Self::Up | Self::Down => true,
            #[cfg(any(feature = "transport-multilink", feature = "session-multicast"))]
            Self::LinkUp | Self::LinkDown => false,
        }
    }
}

/// A face-lifecycle observer told the whole face, a snapshot of it and of its links
/// ([`FaceSnapshot`]), each time one comes up or goes, and the face with the one link alone each
/// time a link joins a face that stands or leaves it (`FaceEventKind::LinkUp`): a count of the
/// watcher, as a [`FaceRowSink`] is, and copied out of a registry's lock before it is told, so a
/// sink may reach code that re-enters the registry.
pub type FaceEventSink = FaceWatcher<FaceSnapshot>;

/// A face-lifecycle observer told a row at a time ([`FaceLinkRow`]): each link of a face that
/// came up or went, its links in order, or the one row of a face with none, the face's facts in
/// each, numbered by the change it tells ([`NumberedRow`]), and the row of one link alone that
/// joined a face that stands or left it. The rows of one face are told one after another. A row is a plain value and its texts are copied in place, so an engine that
/// reserves its memory tells them with nothing allocated.
pub type FaceRowSink = FaceWatcher<NumberedRow>;

/// A row of a face that came up or went, with the number of its change in the session's sequence
/// of its faces' changes: the changes are numbered from 0 in the order they are told, and every
/// row of one change carries its number. A watcher that starts after the first `n` changes were
/// taken out to be told (a history read at that point) is owed exactly the rows numbered `n` and
/// past. The row is handed with its ends' locators written where it was read out of its maker's
/// table ([`LinkTexts::read`]), so the watcher, which holds no lock of the maker's, reads them.
#[derive(Debug, Clone)]
pub struct NumberedRow {
    /// The number of the change the row tells.
    pub at: u64,
    /// The row.
    pub row: FaceLinkRow,
    /// The texts the row names.
    pub texts: LinkTexts,
    /// What the row's link said beyond the row, where its maker says it ([`Self::saying`]).
    #[cfg(feature = "told-link-facts")]
    pub said: Option<SnapshotFacts>,
}

impl NumberedRow {
    /// `row`, the texts it names in `texts`, told as the change numbered `at`.
    pub fn new(at: u64, row: FaceLinkRow, texts: LinkTexts) -> Self {
        Self {
            at,
            row,
            texts,
            #[cfg(feature = "told-link-facts")]
            said: None,
        }
    }

    /// This row, with what its link said beyond it.
    #[cfg(feature = "told-link-facts")]
    pub fn saying(self, said: SnapshotFacts) -> Self {
        Self {
            said: Some(said),
            ..self
        }
    }

    /// The link the row tells of, with what it said beyond the row where that is told.
    fn link(&self) -> Option<LinkSnapshot> {
        #[cfg(feature = "told-link-facts")]
        if let Some(said) = &self.said {
            return LinkSnapshot::of_row_with(&self.row, &self.texts, said);
        }
        LinkSnapshot::of_row(&self.row, &self.texts)
    }
}

/// What a watcher of snapshots told through a watch of rows holds between rows: the face whose
/// rows are being gathered, from its first row on, handed on whole at its last ([`Self::row`]).
/// What an engine that tells rows answers a watch of snapshots with; its holder keeps it under a
/// lock of its own, since a watcher is told from any thread.
#[derive(Debug, Default)]
pub struct RowGathering {
    face: Option<FaceSnapshot>,
}

impl RowGathering {
    /// Gather `told` into the face it is a row of: the face whole at its last row, `None` before
    /// it. What a row does not hold, and its maker does not say beside it, reads as not known in
    /// the snapshot ([`LinkSnapshot::of_row`]).
    /// A row met with no face begun, whose face's first row was not seen, is let go of, and so is
    /// its face.
    pub fn row(&mut self, told: &NumberedRow) -> Option<FaceSnapshot> {
        let row = &told.row;
        if row.link == 0 {
            self.face = Some(FaceSnapshot::of_face_row(row));
        }
        if let (Some(face), Some(link)) = (self.face.as_mut(), told.link()) {
            // A face's rows are its links, no more than a snapshot of it holds.
            face.links.push(link);
        }
        if row.is_last_of_face() {
            self.face.take()
        } else {
            None
        }
    }
}

/// A count of a watcher of the faces told a `T` of each face that came up or went
/// ([`FaceEventSink`], [`FaceRowSink`]), copied out of a registry's lock before it is told. The
/// watcher lies where its maker put it and is counted by its maker's functions
/// ([`Self::counted`]), so one in a place its session lent takes nothing of the heap; one in an
/// `Arc` is counted by the `Arc`'s counts ([`Self::of_arc`]).
pub struct FaceWatcher<T> {
    raw: NonNull<c_void>,
    tell: unsafe fn(*const c_void, FaceEventKind, &T),
    retain: unsafe fn(*const c_void),
    release: unsafe fn(*mut c_void),
}

// SAFETY: made only by `FaceWatcher::counted`, whose caller vouches that the watcher and its
// counts are reached from any thread; the sink holds no `T`, only functions that are handed one.
unsafe impl<T> Send for FaceWatcher<T> {}
// SAFETY: as `Send`.
unsafe impl<T> Sync for FaceWatcher<T> {}

impl<T> Clone for FaceWatcher<T> {
    fn clone(&self) -> Self {
        // SAFETY: this count holds the watcher, so another may be taken from it (`counted`).
        unsafe { (self.retain)(self.raw.as_ptr().cast_const()) };
        Self {
            raw: self.raw,
            tell: self.tell,
            retain: self.retain,
            release: self.release,
        }
    }
}

impl<T> Drop for FaceWatcher<T> {
    fn drop(&mut self) {
        // SAFETY: this count was given to the sink (`counted`) and is let go of once, here.
        unsafe { (self.release)(self.raw.as_ptr()) };
    }
}

impl<T> FaceWatcher<T> {
    /// The watcher `sink` counts, in its `Arc`: each copy one more count of the `Arc`.
    pub fn of_arc<F>(sink: Arc<F>) -> Self
    where
        F: Fn(FaceEventKind, &T) + Send + Sync + 'static,
    {
        // SAFETY: `into_raw` gives up the `Arc`'s count, never null, to the sink; `F` is `Send +
        // Sync`, stands while a count of its `Arc` is held, and the three functions tell, take
        // and let go of a count of that `Arc<F>`.
        unsafe {
            Self::counted(
                NonNull::new_unchecked(Arc::into_raw(sink).cast_mut().cast::<c_void>()),
                tell_held::<T, F>,
                retain_arc::<F>,
                release_arc::<F>,
            )
        }
    }

    /// The watcher `sink` holds, in the block it was given: each copy one more holder of it. The
    /// block was asked for before this, so a watch whose maker found the heap full is refused there.
    pub fn of_shared<F>(sink: Shared<F>) -> Self
    where
        F: Fn(FaceEventKind, &T) + Send + Sync + 'static,
    {
        // SAFETY: `into_raw` gives up the holder's count to the sink; `F` is `Send + Sync`, stands
        // while a count of its block is held, and the three functions tell, take and let go of a
        // count of that `Shared<F>`.
        unsafe {
            Self::counted(
                Shared::into_raw(sink).cast::<c_void>(),
                tell_held::<T, F>,
                retain_shared::<F>,
                release_shared::<F>,
            )
        }
    }

    /// The watcher at `raw`, of which this sink is one count: `tell` tells it what came or went,
    /// `retain` takes one more count of it, and `release` lets one go, the last letting the
    /// watcher go as its maker said.
    ///
    /// # Safety
    /// `raw` is a count of a watcher that may be reached from any thread, given up to the sink;
    /// the watcher stands while a count of it is held; each function may be called with `raw`
    /// from any thread while a count is held, `release` once for each count.
    pub unsafe fn counted(
        raw: NonNull<c_void>,
        tell: unsafe fn(*const c_void, FaceEventKind, &T),
        retain: unsafe fn(*const c_void),
        release: unsafe fn(*mut c_void),
    ) -> Self {
        Self {
            raw,
            tell,
            retain,
            release,
        }
    }

    /// Tell the watcher of a face that came up or went.
    pub fn tell(&self, kind: FaceEventKind, what: &T) {
        // SAFETY: this sink is a count of the watcher, which stands while it is held (`counted`).
        unsafe { (self.tell)(self.raw.as_ptr().cast_const(), kind, what) }
    }
}

/// Tell the watcher at `raw` what came or went.
///
/// # Safety
/// `raw` is the pointer of an `Arc<F>` or a `Shared<F>`, of which the caller holds a count for the
/// call.
unsafe fn tell_held<T, F: Fn(FaceEventKind, &T)>(
    raw: *const c_void,
    kind: FaceEventKind,
    what: &T,
) {
    // SAFETY: the caller's count holds the value.
    (unsafe { &*raw.cast::<F>() })(kind, what);
}

/// Take one more holder of the `Shared` at `raw`.
///
/// # Safety
/// `raw` is a `Shared<F>`'s pointer, of which the caller holds a count for the call.
unsafe fn retain_shared<F>(raw: *const c_void) {
    if let Some(held) = NonNull::new(raw.cast_mut().cast::<F>()) {
        // SAFETY: the caller's. The count taken is the sink's, let go of by `release_shared`.
        Shared::into_raw(unsafe { Shared::another_of(held) });
    }
}

/// Let go of one holder of the `Shared` at `raw`.
///
/// # Safety
/// `raw` is a count of a `Shared<F>` the caller gives up, once.
unsafe fn release_shared<F>(raw: *mut c_void) {
    if let Some(held) = NonNull::new(raw.cast::<F>()) {
        // SAFETY: the caller's.
        drop(unsafe { Shared::from_raw(held) });
    }
}

/// Take one more count of the `Arc` at `raw`.
///
/// # Safety
/// As [`tell_held`].
unsafe fn retain_arc<F>(raw: *const c_void) {
    // SAFETY: the caller's.
    unsafe { Arc::increment_strong_count(raw.cast::<F>()) };
}

/// Let go of one count of the `Arc` at `raw`.
///
/// # Safety
/// `raw` is a count of an `Arc<F>` the caller gives up, once.
unsafe fn release_arc<F>(raw: *mut c_void) {
    // SAFETY: the caller's.
    drop(unsafe { Arc::from_raw(raw.cast_const().cast::<F>()) });
}

/// The one link of a group member's transport, as the host that joined the group labels it:
/// this node's end on the group (`src`), the member's end and the kind of link the group is
/// (`dst`, `kind`), and the group under it, by its locator and by the endpoint the session
/// joined it by (see [`GroupLink`]).
#[cfg(feature = "session-multicast")]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GroupMemberLink<'a> {
    /// This node's end on the group.
    pub src: &'a str,
    /// The member's end.
    pub dst: LinkLocator,
    /// The kind of link the group is, `None` for one no [`LinkKind`] names.
    pub kind: Option<LinkKind>,
    /// The group's locator.
    pub group: &'a str,
    /// The endpoint the session joined the group by.
    pub endpoint: &'a str,
}

#[cfg(feature = "session-multicast")]
impl<'a> GroupMemberLink<'a> {
    /// The link to `member` of the group joined by `endpoint`, of the kind the endpoint names: a
    /// raweth group's member's end is the `reth/` locator of its MAC, which the member table keys
    /// by an address of the MAC's own, on a link of no kind [`LinkKind`] names; any other group's
    /// is [`Self::udp`]. Every engine labels its members by it.
    pub fn of_group(
        src: &'a str,
        member: &crate::face_table::PeerFacts,
        group: &'a str,
        endpoint: &'a str,
    ) -> Self {
        let mut dst = LinkLocator::new();
        member_end(member.addr, Some(endpoint), &mut dst);
        Self {
            src,
            dst,
            kind: member_link_kind(endpoint),
            group,
            endpoint,
        }
    }

    /// The link to `member` of a UDP group: its end is the address its datagrams come from, as
    /// upstream records a member's locator, and the link a UDP one.
    pub fn udp(
        src: &'a str,
        member: &crate::face_table::PeerFacts,
        group: &'a str,
        endpoint: &'a str,
    ) -> Self {
        let mut dst = LinkLocator::new();
        member_end(member.addr, None, &mut dst);
        Self {
            src,
            dst,
            kind: Some(LinkKind::Udp),
            group,
            endpoint,
        }
    }
}

#[cfg(feature = "session-multicast")]
impl FaceSnapshot {
    /// One member of a group as the transport both upstreams report it as: its zid and role,
    /// shared memory as the calling ABI says (`is_shm`), and the one link `link` labels.
    ///
    /// Not QoS: zenoh reports a member's QoS as its JOIN advertised it, and the member table
    /// does not keep that, so a member whose JOIN carries the QoS extension is reported without
    /// it. A group with QoS is off by default on both upstreams. The link's MTU is each ABI's to
    /// report by its own table, so it is 0 here.
    pub fn of_group_member(
        member: &crate::face_table::PeerFacts,
        link: GroupMemberLink<'_>,
        is_shm: bool,
    ) -> Self {
        let whatami = member.whatami.to_wire();
        let zid = member.zid.to_padded();
        let GroupMemberLink {
            src,
            dst,
            kind,
            group,
            endpoint,
        } = link;
        Self {
            zid,
            whatami,
            is_qos: false,
            is_multicast: true,
            is_shm,
            links: FaceLinks::one(LinkSnapshot {
                src: held(src),
                dst,
                kind,
                interfaces: group_member_interfaces(),
                mtu: 0,
                group: Some(GroupLink {
                    locator: held(group),
                    endpoint: held(endpoint),
                }),
                cert_common_name: None,
                priorities: None,
                reliable: None,
                cause: crate::link::LinkCause::UNSTATED,
            }),
            closed_whole: false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A watcher in a block of its own is told through each copy and let go of with the last.
    #[test]
    fn a_shared_watcher_is_told_by_each_copy_and_let_go_of_by_the_last() {
        let told = Arc::new(core::sync::atomic::AtomicUsize::new(0));
        let count = Arc::clone(&told);
        let sink = Shared::try_boxed(move |_: FaceEventKind, by: &usize| {
            count.fetch_add(*by, core::sync::atomic::Ordering::Relaxed);
        });
        let Ok(sink) = sink else {
            panic!("the heap has room for a watcher");
        };
        let first = FaceWatcher::of_shared(sink);
        let second = first.clone();
        first.tell(FaceEventKind::Up, &1);
        drop(first);
        second.tell(FaceEventKind::Down, &2);
        assert_eq!(told.load(core::sync::atomic::Ordering::Relaxed), 3);
        assert_eq!(Arc::strong_count(&told), 2);
        drop(second);
        assert_eq!(Arc::strong_count(&told), 1);
    }
    use alloc::string::String;
    use alloc::vec::Vec;

    /// A link reports its reliability only on a transport of QoS: the class its handshake settled,
    /// else what its kind delivers, and best effort for a link of no known kind; on a transport of
    /// no QoS none, whatever it settled. Turned red by a reliability reported without QoS, or by a
    /// settled class read under its kind's.
    #[test]
    fn a_link_reports_its_reliability_only_on_a_transport_of_qos() {
        let mut udp = LinkSnapshot::unicast("udp/a:1", "udp/b:2", None, 1024);
        assert_eq!(
            udp.kind, None,
            "CONTROL: a link with no subject has no kind"
        );
        assert_eq!(
            udp.reported_reliable(true),
            Some(false),
            "no kind, best effort"
        );
        udp.kind = Some(LinkKind::Udp);
        assert_eq!(udp.reported_reliable(true), Some(false));
        assert_eq!(udp.reported_reliable(false), None);
        udp.reliable = Some(true);
        assert_eq!(udp.reported_reliable(true), Some(true), "the settled class");
        assert_eq!(udp.reported_reliable(false), None);
        let mut tcp = LinkSnapshot::unicast("tcp/a:1", "tcp/b:2", None, 1024);
        tcp.kind = Some(LinkKind::Tcp);
        assert_eq!(tcp.reported_reliable(true), Some(true));
        tcp.reliable = Some(false);
        assert_eq!(
            tcp.reported_reliable(true),
            Some(false),
            "the settled class"
        );
        tcp.priorities = Some((6, 7));
        assert_eq!(tcp.reported_priorities(true), Some((6, 7)));
        assert_eq!(tcp.reported_priorities(false), None);
    }

    /// A face of `links` TCP links, each from `tcp/a<n>`, as many as a face of the build holds.
    fn tcp_face(first: u8, links: usize) -> FaceSnapshot {
        let mut held = FaceLinks::new();
        for at in 0..links {
            let mut link = LinkSnapshot::unicast(&alloc::format!("tcp/a{at}"), "tcp/b", None, 1500);
            link.kind = Some(crate::link::LinkKind::Tcp);
            assert!(held.push(link), "a face of the build holds {links} links");
        }
        FaceSnapshot {
            zid: [first; 16],
            whatami: 1,
            is_qos: false,
            is_multicast: false,
            is_shm: false,
            links: held,
            closed_whole: false,
        }
    }

    /// The most links a test's face holds: two where a face of the build holds two.
    const TWO_OR_ONE: usize = if FACE_LINKS < 2 { FACE_LINKS } else { 2 };

    /// The rows of a face gather into the face they were made of, handed on once at its last row,
    /// a face with no link by its one row. Turned red by a snapshot handed on before its last
    /// link, or by a face with no link handed on as none.
    #[test]
    fn rows_gather_into_the_faces_they_were_made_of() {
        let mut gathering = RowGathering::default();
        for (first, links) in [(3, TWO_OR_ONE), (4, 0)] {
            let made = tcp_face(first, links);
            let mut whole = alloc::vec::Vec::new();
            FaceLinkRow::each_of_snapshot(&made, |row, texts| {
                whole.push(gathering.row(&NumberedRow::new(0, row, texts)));
            });
            let last = whole
                .pop()
                .flatten()
                .expect("the last row hands the face on");
            assert!(
                whole.iter().all(Option::is_none),
                "nothing before the last row"
            );
            assert_eq!(last.zid[0], first);
            let srcs: alloc::vec::Vec<_> = last.links.iter().map(|link| link.src.clone()).collect();
            let made_srcs: alloc::vec::Vec<_> =
                made.links.iter().map(|link| link.src.clone()).collect();
            assert_eq!(srcs, made_srcs);
        }
    }

    /// A face gathered from a row told with what its link said beyond it says the same, and so
    /// does the face one link's row is told by. CONTROL: the same row told with nothing beside it
    /// says none of it. Turned red by a gathering that reads the row alone.
    #[cfg(all(feature = "told-link-facts", feature = "transport-multilink"))]
    #[test]
    fn a_gathered_face_says_what_its_link_said_beyond_its_row() {
        let said = SnapshotFacts {
            interfaces: InterfaceNames::one(crate::link::InterfaceBounds::BUILD, "eth0"),
            cert_common_name: None,
            priorities: Some((1, 7)),
            reliable: Some(true),
        };
        let mut rows = alloc::vec::Vec::new();
        FaceLinkRow::each_of_snapshot(&tcp_face(3, 1), |row, texts| {
            rows.push(NumberedRow::new(0, row, texts));
        });
        let bare = rows.swap_remove(0);
        let telling = bare.clone().saying(said.clone());
        let facts_of = |face: FaceSnapshot| {
            let link = &face.links[0];
            SnapshotFacts {
                interfaces: link.interfaces.clone(),
                cert_common_name: link.cert_common_name.clone(),
                priorities: link.priorities,
                reliable: link.reliable,
            }
        };
        let gathered = |told: &NumberedRow| {
            facts_of(
                RowGathering::default()
                    .row(told)
                    .expect("a face of one link"),
            )
        };
        assert_eq!(gathered(&bare), SnapshotFacts::default(), "CONTROL");
        assert_eq!(gathered(&telling), said);
        assert_eq!(facts_of(FaceSnapshot::of_link_row(&telling)), said);
    }

    /// The kinds of one link of a face that stands are of no face, a join an arrival and a loss
    /// none, and the face a link's row is told by holds that link alone. Turned red by a link's
    /// kind read as the face's, which a watcher of transports would report, or by a link's row
    /// told with the face's other links.
    #[cfg(feature = "transport-multilink")]
    #[test]
    fn a_link_kind_is_of_no_face_and_tells_its_link_alone() {
        use FaceEventKind::{Down, LinkDown, LinkUp, Up};
        let kinds = [Up, Down, LinkUp, LinkDown];
        assert_eq!(
            kinds.map(FaceEventKind::of_face),
            [true, true, false, false]
        );
        assert_eq!(
            kinds.map(FaceEventKind::is_arrival),
            [true, false, true, false]
        );
        let mut rows = alloc::vec::Vec::new();
        FaceLinkRow::each_of_snapshot(&tcp_face(5, 2), |row, texts| {
            rows.push(NumberedRow::new(0, row, texts));
        });
        let face = FaceSnapshot::of_link_row(&rows[1]);
        assert_eq!(face.zid[0], 5);
        let srcs: alloc::vec::Vec<_> = face.links.iter().map(|link| link.src.clone()).collect();
        assert_eq!(srcs, ["tcp/a1"], "the second link alone");
    }

    /// A group member's row makes a link of the group it was joined by; a row whose face's first
    /// row was not seen hands nothing on. Turned red by a gathering that starts a face at a row
    /// past its first.
    #[cfg(feature = "session-multicast")]
    #[test]
    fn a_gathering_keeps_the_group_and_drops_a_face_begun_unseen() {
        let mut member = tcp_face(5, 1);
        member.links[0].group = Some(GroupLink::of_endpoint("udp/224.0.0.224:7447#iface=lo"));
        let mut rows = alloc::vec::Vec::new();
        FaceLinkRow::each_of_snapshot(&member, |row, texts| rows.push((row, texts)));
        let (row, texts) = rows.swap_remove(0);
        let first = NumberedRow::new(0, row, texts);
        let mut gathering = RowGathering::default();
        let told = gathering
            .row(&first)
            .expect("a face of one link is whole at its row");
        assert_eq!(told.links[0].group, member.links[0].group);
        let mut second = first;
        second.row.link = 1;
        second.row.links = 2;
        assert!(
            RowGathering::default().row(&second).is_none(),
            "the row with no face begun hands nothing on"
        );
    }

    /// A table of texts that holds the endpoints of the groups a session joins, as a session's
    /// list of groups names them, and no name of an end.
    #[cfg(feature = "session-multicast")]
    struct Groups<'a>(&'a [&'a str]);

    #[cfg(feature = "session-multicast")]
    impl RowTexts for Groups<'_> {
        fn text(&self, _id: TextId) -> &str {
            ""
        }

        fn endpoint(&self, id: EndpointId) -> &str {
            self.0.get(id.index()).copied().unwrap_or("")
        }
    }

    /// The texts of a link's ends are held, replaced and copied whole and in place, a locator of
    /// the longest a row holds among them, and an entry past the two holds nothing. Turned red by
    /// a text cut short or blanked, which would name another peer.
    #[test]
    fn the_texts_of_a_links_ends_are_held_replaced_and_copied_whole() {
        let long = "h".repeat(LINK_LOCATOR_BYTES);
        let mut ends = EndTexts::default();
        assert_eq!((ends.text(0), ends.text(1)), ("", ""));
        ends.hold(0, "tcp/a:1");
        ends.hold(1, &long);
        ends.hold(2, "past the two");
        assert_eq!(
            (ends.text(0), ends.text(1), ends.text(2)),
            ("tcp/a:1", long.as_str(), "")
        );
        let copy = ends.clone();
        assert_eq!(copy, ends);
        ends.hold(1, "tcp/b:2");
        ends.hold(0, &long);
        assert_eq!((ends.text(0), ends.text(1)), (long.as_str(), "tcp/b:2"));
        assert_eq!(copy.text(1), long);

        let mut names = EndNames::default();
        let link = LinkEnds {
            kind: LinkKind::Tcp,
            src: LinkEnd::Named(&long),
            dst: LinkEnd::Named("tcp/b:2"),
        };
        for _ in 0..2 {
            let ends = names.keep(Some(link));
            assert!(matches!(ends, RowEnds::Lent { .. }), "{ends:?}");
            assert_eq!(
                (names.name(TextId(0)), names.name(TextId(1))),
                (long.as_str(), "tcp/b:2")
            );
        }
        assert_eq!(names.keep(None), RowEnds::None);
        assert_eq!(
            names.name(TextId(0)),
            "",
            "a keep forgets what was kept before"
        );
    }

    /// A row is a plain value in every build: what holds it copies it by its bytes.
    #[test]
    fn a_row_is_a_plain_value() {
        fn plain<T: Copy>() {}
        plain::<FaceLinkRow>();
        plain::<RowEnds>();
        plain::<LentEnd>();
    }

    /// A link read from its row with the facts kept beside it carries every fact the row does not
    /// hold, and the row's own. Turned red by a fact of [`SnapshotFacts`] left out of
    /// `LinkSnapshot::of_row_with`, which reads as not known.
    #[test]
    fn a_link_read_from_its_row_keeps_the_facts_kept_beside_it() {
        let face = FaceSnapshot {
            zid: [9; 16],
            whatami: 1,
            is_qos: true,
            is_multicast: false,
            is_shm: false,
            links: FaceLinks::one(LinkSnapshot::unicast("tcp/a:1", "tcp/b:2", None, 1024)),
            closed_whole: false,
        };
        let (row, texts) = FaceLinkRow::of_snapshot(&face, 0).expect("the face's one link");
        let facts = SnapshotFacts {
            interfaces: InterfaceNames::one(crate::link::InterfaceBounds::BUILD, "eth0"),
            cert_common_name: crate::credential_identity::held_common_name("peer").ok(),
            priorities: Some((1, 6)),
            reliable: Some(true),
        };
        let link = LinkSnapshot::of_row_with(&row, &texts, &facts).expect("a row of a link");
        assert_eq!(link.interfaces, facts.interfaces);
        assert_eq!(link.cert_common_name, facts.cert_common_name);
        assert_eq!(link.priorities, Some((1, 6)));
        assert_eq!(link.reliable, Some(true));
        assert_eq!(
            (link.src.as_str(), link.dst.as_str()),
            ("tcp/a:1", "tcp/b:2")
        );
        assert_eq!(link.mtu, 1024);
    }

    /// A face of one TCP link from `src` to `dst`.
    fn face_of(src: &str, dst: &str) -> FaceSnapshot {
        let mut tcp = LinkSnapshot::unicast(src, dst, None, 2048);
        tcp.kind = Some(LinkKind::Tcp);
        FaceSnapshot {
            zid: [7; 16],
            whatami: 1,
            is_qos: false,
            is_multicast: false,
            is_shm: false,
            links: FaceLinks::one(tcp),
            closed_whole: false,
        }
    }

    /// The face of a member of the group joined by `endpoint`, with its one link.
    fn member_face(endpoint: &str) -> FaceSnapshot {
        let mut member = LinkSnapshot::unicast("udp/a", "udp/b", None, 0);
        member.group = Some(GroupLink::of_endpoint(endpoint));
        FaceSnapshot {
            is_multicast: true,
            links: FaceLinks::one(member),
            ..face_of("", "")
        }
    }

    /// A row is the face's transport and one of its links, and none past the last; its locators
    /// and its group's endpoint are the texts handed with it. Turned red by a row that reads
    /// another link than the one asked, or that drops the group's endpoint.
    #[test]
    fn a_row_holds_the_face_and_the_link_asked() {
        let face = face_of("tcp/127.0.0.1:1", "tcp/127.0.0.1:2");
        let (first, texts) = FaceLinkRow::of_snapshot(&face, 0).expect("the first link");
        assert_eq!(
            (first.zid, first.whatami, first.link, first.links),
            ([7; 16], 1, 0, 1)
        );
        assert_eq!(first.src_text(&texts), "tcp/127.0.0.1:1");
        assert_eq!(first.dst_text(&texts), "tcp/127.0.0.1:2");
        assert_eq!((first.kind, first.mtu), (Some(LinkKind::Tcp), 2048));
        assert!(first.group.is_none());
        assert!(
            FaceLinkRow::of_snapshot(&face, 1).is_none(),
            "past the last link"
        );
        let member = member_face("udp/224.0.0.224:7447#iface=lo");
        let (row, texts) = FaceLinkRow::of_snapshot(&member, 0).expect("the member's link");
        assert_eq!(
            row.group_endpoint(&texts),
            Some("udp/224.0.0.224:7447#iface=lo")
        );
    }

    /// A face is told as each of its links in order, the last named so, and a face with no link as
    /// one row of the face alone, which is its last. Turned red by a face with no link told by no
    /// row, which would hide its transport, or by a row that miscounts its face's links, which
    /// would tell a departure's transport early or never.
    #[test]
    fn a_face_is_its_links_rows_in_order_or_one_row_of_the_face_alone() {
        let face = tcp_face(7, TWO_OR_ONE);
        let mut rows = Vec::new();
        FaceLinkRow::each_of_snapshot(&face, |row, texts| rows.push((row, texts)));
        let read: Vec<_> = rows
            .iter()
            .map(|(row, _)| (row.link, row.links, row.is_last_of_face()))
            .collect();
        let told: Vec<_> = (0..TWO_OR_ONE)
            .map(|at| (at, TWO_OR_ONE, at + 1 == TWO_OR_ONE))
            .collect();
        assert_eq!(read, told);
        let last = TWO_OR_ONE - 1;
        assert_eq!(
            rows[last].0.src_text(&rows[last].1),
            alloc::format!("tcp/a{last}").as_str(),
            "the last link's row"
        );

        let alone = FaceSnapshot {
            links: FaceLinks::new(),
            ..face
        };
        let mut rows = Vec::new();
        FaceLinkRow::each_of_snapshot(&alone, |row, texts| rows.push((row, texts)));
        assert_eq!(rows.len(), 1, "one row for a face with no link");
        let (row, texts) = &rows[0];
        assert_eq!((row.zid, row.link, row.links), ([7; 16], 0, 0));
        assert!(row.is_last_of_face());
        assert_eq!(row.ends, RowEnds::None);
        assert_eq!(*texts, LinkTexts::none(), "a face alone names no text");
        assert_eq!(
            (row.src_text(texts).as_str(), row.dst_text(texts).as_str()),
            ("", "")
        );
        assert_eq!((row.kind, row.mtu), (None, 0));
        assert!(
            LinkSnapshot::of_row(row, texts).is_none(),
            "a face alone has no link"
        );
    }

    /// A snapshot made again from a face's rows holds the face and every link the rows hold, a
    /// group's locator read off the endpoint it was joined by, and what no row holds as not known.
    /// Turned red by a link dropped or reordered between the rows and the snapshot, or by a
    /// group's locator that keeps the endpoint's config.
    #[test]
    fn a_snapshot_made_from_its_rows_holds_what_the_rows_hold() {
        for face in [
            tcp_face(7, TWO_OR_ONE),
            member_face("udp/224.0.0.224:7447#iface=lo"),
        ] {
            let mut rows = Vec::new();
            FaceLinkRow::each_of_snapshot(&face, |row, texts| rows.push((row, texts)));
            let mut again = FaceSnapshot::of_face_row(&rows[0].0);
            for (row, texts) in &rows {
                if let Some(link) = LinkSnapshot::of_row(row, texts) {
                    assert!(
                        again.links.push(link),
                        "a face of the build holds its links"
                    );
                }
            }
            assert_eq!(
                (
                    again.zid,
                    again.whatami,
                    again.is_multicast,
                    again.links.len()
                ),
                (face.zid, face.whatami, face.is_multicast, face.links.len())
            );
            for (made, held) in again.links.iter().zip(&face.links) {
                assert_eq!((&made.src, &made.dst), (&held.src, &held.dst));
                assert_eq!((made.kind, made.mtu), (held.kind, held.mtu));
                assert_eq!(made.group, held.group);
                let interfaces = made.group.as_ref().map(|_| InterfaceNames::NONE);
                assert_eq!(
                    made.interfaces, interfaces,
                    "a unicast link's NICs are not in a row; a group member's link is on no NIC"
                );
            }
        }
        let member = member_face("udp/224.0.0.224:7447#iface=lo");
        let mut rows = Vec::new();
        FaceLinkRow::each_of_snapshot(&member, |row, texts| rows.push((row, texts)));
        let link = LinkSnapshot::of_row(&rows[0].0, &rows[0].1).expect("the member's link");
        assert_eq!(
            link.group.map(|group| (group.locator, group.endpoint)),
            Some((
                held("udp/224.0.0.224:7447"),
                held("udp/224.0.0.224:7447#iface=lo")
            )),
            "the group's locator is its endpoint without the config"
        );
    }

    /// In a build with the raweth transport the texts of a group's row hold a raw Ethernet
    /// group's endpoint of that bound whole and in place, as they hold a UDP group's. Turned red by
    /// texts sized from the UDP bound alone.
    #[test]
    #[cfg(feature = "transport-link-raweth")]
    fn a_group_row_holds_a_raweth_endpoint_of_its_bound() {
        let endpoint = "e".repeat(crate::caps::MAX_RAWETH_ENDPOINT_LEN);
        let row: GroupRowText = held(&endpoint);
        assert_eq!(row.as_str(), endpoint);
    }

    /// A locator of the longest a row holds and the longest group endpoint read whole from the
    /// texts handed with a row, held in place. Turned red by texts that cut a text short or blank
    /// it, which would name another peer.
    #[test]
    fn every_text_reads_whole_from_a_row() {
        let fits = "t".repeat(LINK_LOCATOR_BYTES);
        let (row, texts) =
            FaceLinkRow::of_snapshot(&face_of(&fits, "tcp/127.0.0.1:2"), 0).expect("the link");
        assert_eq!(row.src_text(&texts), fits.as_str());
        let endpoint = "e".repeat(GROUP_ROW_LEN);
        let (member, texts) =
            FaceLinkRow::of_snapshot(&member_face(&endpoint), 0).expect("the member's link");
        assert_eq!(
            member.group_endpoint(&texts),
            Some(endpoint.as_str()),
            "the group's endpoint reads whole"
        );
    }

    /// A text held in place is a copy of its bytes: a copy of it reads the same text and is equal
    /// to it, for every length up to the bound, the empty text included, and two texts are equal
    /// exactly when they read the same. Turned red by a text that reads or compares by bytes past
    /// its length.
    #[test]
    fn a_text_held_in_place_is_copied_and_compared_by_its_text() {
        for len in [0, 1, LINK_LOCATOR_BYTES] {
            let text = "x".repeat(len);
            let kept: RowText = held(&text);
            let copy = kept.clone();
            assert_eq!(copy.as_str(), text);
            assert_eq!(copy, kept);
        }
        assert_ne!(
            held::<LINK_LOCATOR_BYTES>("udp/10.0.0.1:1"),
            held::<LINK_LOCATOR_BYTES>("udp/10.0.0.1:10")
        );
        assert_eq!(
            alloc::format!("{:?}", held::<8>("ab")),
            alloc::format!("{:?}", "ab")
        );
    }

    /// A link's snapshot holds its fields in place and nothing besides, and a face's holds its
    /// links in place: the bytes each copy of a snapshot carries, which the design states for the
    /// default and an MCU build (`docs/c-abi-engine-and-memory.md`, section 8). Turned red by a field added
    /// to either, or by a link list that holds its links anywhere but in place.
    #[test]
    fn a_snapshot_holds_its_fields_in_place_and_nothing_besides() {
        use core::mem::{align_of, size_of};
        let rounded = |bytes: usize, align: usize| bytes.div_ceil(align) * align;
        let link = 2 * size_of::<LinkLocator>()
            + size_of::<Option<LinkKind>>()
            + size_of::<Option<InterfaceNames>>()
            + size_of::<u16>()
            + size_of::<Option<GroupLink>>()
            + size_of::<Option<CommonName>>()
            + size_of::<Option<(u8, u8)>>()
            + size_of::<Option<bool>>()
            + size_of::<crate::link::LinkCause>();
        assert_eq!(
            size_of::<LinkSnapshot>(),
            rounded(link, align_of::<LinkSnapshot>())
        );
        assert!(size_of::<LinkLocator>() >= LINK_LOCATOR_BYTES);
        assert_eq!(
            size_of::<FaceLinks>(),
            rounded(
                FACE_LINKS * size_of::<LinkSnapshot>() + size_of::<usize>(),
                align_of::<FaceLinks>()
            )
        );
        let face = size_of::<FaceLinks>() + 16 + 1 + 4 * size_of::<bool>();
        assert_eq!(
            size_of::<FaceSnapshot>(),
            rounded(face, align_of::<FaceSnapshot>())
        );
        // The bytes the design's table states for a 64-bit host built at the defaults.
        let defaults = (
            crate::caps::MAX_LOCATOR_LEN,
            GROUP_ROW_LEN,
            crate::caps::LINK_COMMON_NAME_BYTES,
            crate::caps::LINK_INTERFACES,
            crate::caps::LINK_INTERFACE_NAME_BYTES,
        ) == (270, 96, 256, 4, 40);
        if defaults && size_of::<usize>() == 8 {
            assert_eq!(size_of::<LinkSnapshot>(), 1272);
            match FACE_LINKS {
                1 => assert_eq!(size_of::<FaceSnapshot>(), 1304),
                8 => assert_eq!(size_of::<FaceSnapshot>(), 10208),
                _ => {}
            }
        }
    }

    fn named_subject(kind: Option<LinkKind>) -> LinkSubject {
        LinkSubject {
            kind,
            interfaces: crate::link::InterfaceNames::one(crate::link::InterfaceBounds::BUILD, "lo"),
            ..LinkSubject::default()
        }
        .with_cert_common_name(crate::credential_identity::held_common_name("alice").ok())
    }

    #[test]
    fn a_unicast_link_reads_what_its_subject_says() {
        let subject = named_subject(Some(LinkKind::Tls));
        let link = LinkSnapshot::unicast(
            "tls/10.0.0.1:7447",
            "tls/10.0.0.2:5000",
            Some(&subject),
            1200,
        );
        assert_eq!(link.src, "tls/10.0.0.1:7447");
        assert_eq!(link.dst, "tls/10.0.0.2:5000");
        assert_eq!(link.kind, Some(LinkKind::Tls));
        assert_eq!(
            link.interfaces,
            InterfaceNames::one(crate::link::InterfaceBounds::BUILD, "lo")
        );
        assert_eq!(link.mtu, 1200);
        assert!(link.group.is_none());
        assert_eq!(link.cert_common_name.as_deref(), Some("alice"));
    }

    #[test]
    fn a_link_with_no_subject_says_nothing_of_itself() {
        let link = LinkSnapshot::unicast("tcp/a", "tcp/b", None, 1);
        assert_eq!(link.kind, None);
        assert_eq!(link.interfaces, None);
        assert_eq!(link.cert_common_name, None);
        assert!(
            !link.is_streamed(),
            "nothing is known of it to say it streams"
        );
        assert_eq!(link.is_reliable(), None);
        assert_eq!(link.auth_identifier(), None);
    }

    #[test]
    fn a_link_answers_streamed_and_reliable_as_its_kind_does() {
        for kind in LinkKind::ALL {
            let subject = named_subject(Some(*kind));
            let link = LinkSnapshot::unicast("a", "b", Some(&subject), 1);
            assert_eq!(link.is_streamed(), kind.is_streamed(), "{kind:?}");
            assert_eq!(link.is_reliable(), Some(kind.is_reliable()), "{kind:?}");
        }
    }

    #[test]
    fn only_a_tls_or_quic_link_names_its_peer_by_the_name_on_its_certificate() {
        for kind in LinkKind::ALL {
            let subject = named_subject(Some(*kind));
            let link = LinkSnapshot::unicast("a", "b", Some(&subject), 1);
            let names = matches!(
                kind,
                LinkKind::Tls | LinkKind::Quic | LinkKind::QuicDatagram
            );
            assert_eq!(
                link.auth_identifier(),
                names.then_some("alice"),
                "{kind:?}: the reliable UDP link, which runs over QUIC, has the UDP auth id"
            );
        }
        // A TLS link whose peer presented no certificate has no name to give.
        let mut subject = named_subject(Some(LinkKind::Tls));
        subject.cert_common_name = None;
        let link = LinkSnapshot::unicast("a", "b", Some(&subject), 1);
        assert_eq!(link.auth_identifier(), None);
    }

    /// A group member's row is the row of its snapshot: it holds the address the member's datagrams
    /// come from, not its locator, and names the group's endpoint by its row of the session's list
    /// of groups, reading as the snapshot's text through that list, its group the snapshot's by its
    /// locator and its endpoint. Turned red by a row that reports another end, kind or label than
    /// the snapshot.
    #[cfg(feature = "session-multicast")]
    #[test]
    fn a_group_members_row_is_the_row_of_its_snapshot() {
        use crate::face_table::PeerFacts;
        use crate::session_zid::SessionZid;
        let member = PeerFacts {
            zid: SessionZid::from_array([0x0a, 0x0b]),
            addr: core::net::SocketAddr::from(([192, 0, 2, 9], 7447)),
            whatami: crate::WhatAmI::Peer,
        };
        let group = "udp/239.1.2.3:7447";
        let endpoint = "udp/239.1.2.3:7447#iface=lo";
        let face = FaceSnapshot::of_group_member(
            &member,
            GroupMemberLink::udp(group, &member, group, endpoint),
            true,
        );
        let (snapshot, held) = FaceLinkRow::of_snapshot(&face, 0).expect("its link");
        let endpoints = ["udp/224.0.0.224:7447", endpoint];
        let list = Groups(&endpoints);
        let kind = member_link_kind(endpoint);
        let row = FaceLinkRow::of_group_peer(&member, EndpointId::new(1), kind, true, None);
        assert_eq!(
            (row.zid, row.whatami, row.is_multicast, row.is_shm, row.link),
            (
                snapshot.zid,
                snapshot.whatami,
                snapshot.is_multicast,
                snapshot.is_shm,
                0
            )
        );
        assert_eq!((row.kind, row.mtu), (snapshot.kind, snapshot.mtu));
        assert_eq!(row.src_text(&list), snapshot.src_text(&held));
        assert_eq!(row.dst_text(&list), "udp/192.0.2.9:7447");
        assert_eq!(row.dst_text(&list), snapshot.dst_text(&held));
        let RowEnds::Member { at, .. } = row.ends else {
            panic!(
                "a member's row holds its ends as a member's: {:?}",
                row.ends
            );
        };
        assert_eq!(at, member.addr, "the member's address, not its text");
        assert_eq!(row.group, Some(EndpointId::new(1)), "the group's row");
        assert_eq!(row.group_endpoint(&list), Some(endpoint));
        assert_eq!(
            LinkSnapshot::of_row(&row, &list).and_then(|link| link.group),
            face.links.first().and_then(|link| link.group.clone()),
            "the group read off the row is the snapshot's"
        );
    }

    /// Every row of a group's members names the one endpoint the session's list holds by its row,
    /// and reads this node's end as the address the group is sent to from, or, where none is known,
    /// as the group's locator off that endpoint, without its metadata and config. Turned red by a
    /// member's row that names another row of the list, a locator read past a `?` or a `#`, or a
    /// known address passed over for the group's.
    #[cfg(feature = "session-multicast")]
    #[test]
    fn a_members_row_names_the_endpoint_its_group_holds_by_its_row() {
        let member = |byte: u8| crate::face_table::PeerFacts {
            zid: crate::session_zid::SessionZid::new(&[byte]).expect("a zid"),
            addr: core::net::SocketAddr::from(([192, 0, 2, byte], 7447)),
            whatami: crate::WhatAmI::Peer,
        };
        let joined = "udp/239.1.2.3:7447?prio=1-3#iface=lo";
        let endpoints = [joined];
        let list = Groups(&endpoints);
        let group = EndpointId::new(0);
        let kind = member_link_kind(joined);
        let first = FaceLinkRow::of_group_peer(&member(1), group, kind, false, None);
        let second = FaceLinkRow::of_group_peer(&member(2), group, kind, false, None);
        let copy = first;
        for row in [&first, &second, &copy] {
            assert_eq!(row.group, Some(group));
            assert_eq!(row.src_text(&list), "udp/239.1.2.3:7447");
        }
        assert_eq!(second.dst_text(&list), "udp/192.0.2.2:7447");
        let from = Some(core::net::SocketAddr::from(([192, 0, 2, 9], 40_404)));
        let sent = FaceLinkRow::of_group_peer(&member(2), group, kind, false, from);
        assert_eq!(sent.src_text(&list), "udp/192.0.2.9:40404");
        assert_eq!(sent.dst_text(&list), "udp/192.0.2.2:7447");
        for (endpoint, locator) in [
            ("udp/239.1.2.3:7447", "udp/239.1.2.3:7447"),
            ("udp/239.1.2.3:7447#iface=lo", "udp/239.1.2.3:7447"),
            ("udp/[ff02::1]:7447?rel=0", "udp/[ff02::1]:7447"),
        ] {
            assert_eq!(group_locator(endpoint), locator, "{endpoint}");
        }
    }

    /// A row read out of its maker's table is handed with each end's locator written as it read
    /// through the table, a name of the bound whole too and an IP end from its address, and names
    /// the texts written, not the table's: a group's endpoint of any row of the list, a link's
    /// names of any entry. A face alone names none. Turned red by a read that leaves an end
    /// unwritten (an IP link's texts then read empty), that keeps the maker's handles (the copy
    /// then reads another entry, or none), or that cuts a text.
    #[test]
    fn a_row_read_out_with_its_texts_reads_as_it_read_through_its_table() {
        let local = core::net::SocketAddr::from(([10, 0, 0, 2], 40000));
        let long = "p".repeat(crate::caps::MAX_LOCATOR_LEN - "unixpipe/".len());
        let mut names = EndNames::default();
        let row = FaceLinkRow {
            ends: names.keep(Some(LinkEnds::named(LinkKind::Unixpipe, "/tmp/a", &long))),
            links: 1,
            ..FaceLinkRow::of_face_alone(&face_of("a", "b"))
        };
        let (copy, texts) = LinkTexts::read(&row, &names);
        assert_eq!(copy.ends, WRITTEN_ENDS);
        assert_eq!(
            (texts.src(), texts.dst()),
            (row.src_text(&names).as_str(), row.dst_text(&names).as_str())
        );
        assert_eq!(
            (copy.src_text(&texts), copy.dst_text(&texts)),
            (row.src_text(&names), row.dst_text(&names))
        );
        let ip = FaceLinkRow {
            ends: names.keep(Some(LinkEnds::ip(LinkKind::Tcp, local, local))),
            ..row
        };
        let (copy, texts) = LinkTexts::read(&ip, &names);
        assert_eq!(
            (texts.src(), texts.dst()),
            ("tcp/10.0.0.2:40000", "tcp/10.0.0.2:40000"),
            "an IP link's ends are written from its addresses"
        );
        assert_eq!(
            copy,
            FaceLinkRow {
                ends: WRITTEN_ENDS,
                ..ip
            },
            "the rest of the row as it was"
        );
        let mut held = EndTexts::default();
        held.hold(0, "tcp/a:1");
        held.hold(1, "tcp/b:2");
        let table = EndNames { names: held };
        // The ends name the table's entries the other way round, so a copy that kept the handles
        // would read them crossed.
        let written = FaceLinkRow {
            ends: RowEnds::Written {
                src: TextId::new(1),
                dst: TextId::new(0),
            },
            ..row
        };
        let (copy, texts) = LinkTexts::read(&written, &table);
        assert_eq!((texts.src(), texts.dst()), ("tcp/b:2", "tcp/a:1"));
        assert_eq!(copy.src_text(&texts).as_str(), "tcp/b:2");
        assert_eq!(copy.dst_text(&texts).as_str(), "tcp/a:1");
        let alone = FaceLinkRow::of_face_alone(&face_of("a", "b"));
        assert_eq!(
            LinkTexts::read(&alone, &table),
            (alone, LinkTexts::none()),
            "a face alone names no text"
        );
        #[cfg(feature = "session-multicast")]
        {
            let member = crate::face_table::PeerFacts {
                zid: crate::session_zid::SessionZid::new(&[1]).expect("a zid"),
                addr: local,
                whatami: crate::WhatAmI::Peer,
            };
            let list = Groups(&["udp/224.0.0.1:1", "udp/239.1.2.3:7447#iface=lo"]);
            let kind = member_link_kind(list.0[1]);
            let row = FaceLinkRow::of_group_peer(&member, EndpointId::new(1), kind, false, None);
            let (copy, texts) = LinkTexts::read(&row, &list);
            assert_eq!(copy.group_endpoint(&texts), Some(list.0[1]));
            assert_eq!(
                (copy.src_text(&texts), copy.dst_text(&texts)),
                (row.src_text(&list), row.dst_text(&list))
            );
        }
    }

    /// A raweth group's member reads as the `reth/` locator of its MAC on a link of no kind, in its
    /// snapshot and in its row alike, and an address no raweth member is keyed by as `reth/` and the
    /// address. Turned red by a raweth member labelled as a UDP one.
    ///
    /// # Control
    ///
    /// The same member over a UDP group reads as its address on a UDP link.
    #[cfg(all(feature = "session-multicast", feature = "transport-link-raweth"))]
    #[test]
    fn a_raweth_group_member_is_its_mac() {
        use crate::face_table::PeerFacts;
        use crate::session_zid::SessionZid;
        let member = PeerFacts {
            zid: SessionZid::from_array([0x0a, 0x0b]),
            addr: crate::raweth_link::member_address([0x30, 0x03, 0x8c, 0xc8, 0, 0xa1]),
            whatami: crate::WhatAmI::Peer,
        };
        let group = "reth/30:03:8c:c8:00:a2";
        let endpoint = "reth/30:03:8c:c8:00:a2#iface=lo";
        let link = GroupMemberLink::of_group(group, &member, group, endpoint);
        assert_eq!(
            (link.dst.as_str(), link.kind),
            ("reth/30:03:8c:c8:00:a1", None)
        );
        let endpoints = [endpoint];
        let list = Groups(&endpoints);
        let row = FaceLinkRow::of_group_peer(
            &member,
            EndpointId::new(0),
            member_link_kind(endpoint),
            false,
            None,
        );
        assert_eq!(
            (row.dst_text(&list).as_str(), row.kind),
            ("reth/30:03:8c:c8:00:a1", None)
        );

        let stranger = PeerFacts {
            addr: core::net::SocketAddr::from(([192, 0, 2, 9], 7447)),
            ..member
        };
        assert_eq!(
            GroupMemberLink::of_group(group, &stranger, group, endpoint).dst,
            "reth/192.0.2.9:7447"
        );

        let udp = "udp/224.0.0.224:7447#iface=lo";
        let link = GroupMemberLink::of_group(group, &stranger, group, udp);
        assert_eq!(
            (link.dst.as_str(), link.kind),
            ("udp/192.0.2.9:7447", Some(LinkKind::Udp))
        );
    }

    /// A group member's end is `udp/` and the address as `Display` writes it, whole, the widest
    /// address too. Turned red by a text that differs from the formatter's or is cut short.
    #[test]
    fn a_member_end_is_written_whole() {
        let widest = core::net::SocketAddr::V6(core::net::SocketAddrV6::new(
            core::net::Ipv6Addr::new(
                0xffff, 0xffff, 0xffff, 0xffff, 0xffff, 0xffff, 0xffff, 0xffff,
            ),
            65535,
            0,
            u32::MAX,
        ));
        for at in [core::net::SocketAddr::from(([10, 0, 0, 1], 7447)), widest] {
            let mut text = String::new();
            member_end(at, None, &mut text);
            assert_eq!(text, alloc::format!("udp/{at}"));
            let mut joined = String::new();
            member_end(at, Some("udp/224.0.0.224:7447#iface=lo"), &mut joined);
            assert_eq!(joined, text, "a UDP group's member is its address on UDP");
        }
    }

    /// A row holds the ends its link's driver lent as facts, an IP end's address and another
    /// family's name kept in the face's table of names, and reads as the locators the driver's ends
    /// write, a name of the bound whole too. Turned red by a row that writes another scheme,
    /// suffix or address than the driver's ends, or that keeps the text of an end rather than its
    /// address.
    #[test]
    fn a_row_holds_the_ends_its_driver_lent_and_reads_as_their_locators() {
        let local = core::net::SocketAddr::from(([10, 0, 0, 2], 40000));
        let peer = core::net::SocketAddr::from(([10, 0, 0, 1], 7447));
        let long = "p".repeat(crate::caps::MAX_LOCATOR_LEN - "unixpipe/".len());
        let lent = [
            LinkEnds::ip(LinkKind::Tcp, local, peer),
            LinkEnds::ip(LinkKind::UdpReliable, local, peer),
            LinkEnds::named(LinkKind::Unixpipe, "/tmp/a", &long),
        ];
        let mut names = EndNames::default();
        for ends in lent {
            let row = FaceLinkRow {
                ends: names.keep(Some(ends)),
                ..FaceLinkRow::of_face_alone(&face_of("a", "b"))
            };
            let (mut src, mut dst) = (String::new(), String::new());
            ends.write_src(&mut src);
            ends.write_dst(&mut dst);
            assert_eq!(
                (row.src_text(&names).as_str(), row.dst_text(&names).as_str()),
                (src.as_str(), dst.as_str()),
                "{ends:?}"
            );
            assert_eq!(
                alloc::format!("{}", row.dst_locator(&names)),
                dst,
                "formatted where it is written, the locator reads as the text it is written into"
            );
            let RowEnds::Lent {
                kind,
                src: held_src,
                dst: held_dst,
            } = row.ends
            else {
                panic!("a lent link's row holds its ends as lent: {:?}", row.ends);
            };
            assert_eq!(
                (kind, held_src.lent(&names), held_dst.lent(&names)),
                (ends.kind, ends.src, ends.dst)
            );
        }
        assert_eq!(
            names.keep(None),
            RowEnds::None,
            "a driver that lends no ends"
        );
        assert_eq!(names.name(TextId::new(1)), "", "and keeps no name");
    }

    /// The first row of a face is its first link's, counting every link the walk saw, and a face
    /// whose walk saw no link is the face alone, with no kind and no MTU. Turned red by a first row
    /// that keeps a later link's ends, counts only the links up to the one it keeps, or keeps the
    /// face's kind and MTU for a face with no link.
    #[cfg(feature = "session-unicast")]
    #[test]
    fn a_faces_first_row_is_its_first_link_counting_every_link() {
        let local = core::net::SocketAddr::from(([10, 0, 0, 2], 40000));
        let peer = core::net::SocketAddr::from(([10, 0, 0, 1], 7447));
        let other = core::net::SocketAddr::from(([10, 0, 0, 3], 7448));
        let face = FaceLinkRow {
            kind: Some(LinkKind::Tcp),
            mtu: 2048,
            ..FaceLinkRow::of_face_alone(&face_of("a", "b"))
        };
        let mut names = EndNames::default();
        let mut first = FirstLink::default();
        first.see(Some(LinkEnds::ip(LinkKind::Tcp, local, peer)), &mut names);
        first.see(Some(LinkEnds::ip(LinkKind::Tcp, local, other)), &mut names);
        first.see(None, &mut names);
        let row = first.row_of(face);
        assert_eq!((row.link, row.links), (0, 3));
        assert_eq!(
            row.ends,
            EndNames::default().keep(Some(LinkEnds::ip(LinkKind::Tcp, local, peer)))
        );
        assert_eq!(
            (row.kind, row.mtu, row.zid),
            (Some(LinkKind::Tcp), 2048, face.zid)
        );
        let alone = FirstLink::default().row_of(face);
        assert_eq!((alone.link, alone.links), (0, 0));
        assert_eq!(alone.ends, RowEnds::None);
        assert_eq!((alone.kind, alone.mtu, alone.zid), (None, 0, face.zid));
        let mut unlent = FirstLink::default();
        unlent.see(None, &mut names);
        let row = unlent.row_of(face);
        assert_eq!((row.links, row.ends, row.mtu), (1, RowEnds::None, 2048));
    }

    #[cfg(feature = "session-multicast")]
    #[test]
    fn a_group_member_is_a_multicast_transport_with_one_link_over_the_group() {
        use crate::face_table::PeerFacts;
        use crate::session_zid::SessionZid;
        let member = PeerFacts {
            zid: SessionZid::from_array([0x0a, 0x0b]),
            addr: core::net::SocketAddr::from(([192, 0, 2, 9], 7447)),
            whatami: crate::WhatAmI::Peer,
        };
        let group = "udp/239.1.2.3:7447";
        let endpoint = "udp/239.1.2.3:7447#iface=lan7";
        let face = FaceSnapshot::of_group_member(
            &member,
            GroupMemberLink::udp(group, &member, group, endpoint),
            false,
        );
        assert_eq!(&face.zid[..2], &[0x0a, 0x0b]);
        assert!(face.zid[2..].iter().all(|byte| *byte == 0));
        assert_eq!(face.whatami, crate::WhatAmI::Peer.to_wire());
        assert!(face.is_multicast && !face.is_qos && !face.is_shm);
        assert_eq!(face.links.len(), 1);
        let link = &face.links[0];
        assert_eq!(link.src, group);
        assert_eq!(link.dst, "udp/192.0.2.9:7447");
        assert_eq!(link.kind, Some(LinkKind::Udp));
        assert_eq!(
            link.group
                .as_ref()
                .map(|group| (group.locator.as_str(), group.endpoint.as_str())),
            Some((group, endpoint))
        );
    }

    /// A group member's link is on no NIC, whatever interface the group was joined on, read off
    /// the member as off its row, as upstream reports a multicast link
    /// (`io/zenoh-link-commons/src/lib.rs` @ `pub fn new_multicast(link: &LinkMulticast) -> Self {`).
    /// CONTROL: a unicast link's row reads its NICs as not known. Turned red by a member's link
    /// that reads its NICs as not known (`group_member_interfaces` answering `None`), which a
    /// rule narrowed by `interfaces` would apply to.
    #[cfg(feature = "session-multicast")]
    #[test]
    fn a_group_members_link_is_on_no_nic_as_upstream_reports_one() {
        use crate::face_table::PeerFacts;
        use crate::session_zid::SessionZid;
        let member = PeerFacts {
            zid: SessionZid::from_array([0x0a, 0x0b]),
            addr: core::net::SocketAddr::from(([192, 0, 2, 9], 7447)),
            whatami: crate::WhatAmI::Peer,
        };
        let group = "udp/239.1.2.3:7447";
        let endpoint = "udp/239.1.2.3:7447#iface=lo";
        let face = FaceSnapshot::of_group_member(
            &member,
            GroupMemberLink::udp(group, &member, group, endpoint),
            false,
        );
        assert_eq!(face.links[0].interfaces, Some(InterfaceNames::NONE));

        let endpoints = [endpoint];
        let row = FaceLinkRow::of_group_peer(
            &member,
            EndpointId::new(0),
            member_link_kind(endpoint),
            false,
            None,
        );
        let link = LinkSnapshot::of_row(&row, &Groups(&endpoints)).expect("a member's link");
        assert_eq!(
            link.group.map(|group| group.endpoint).as_deref(),
            Some(endpoint)
        );
        assert_eq!(link.interfaces, Some(InterfaceNames::NONE));

        let unicast = face_of("tcp/127.0.0.1:1", "tcp/127.0.0.1:2");
        let (row, texts) = FaceLinkRow::of_snapshot(&unicast, 0).expect("the TCP link");
        assert_eq!(
            LinkSnapshot::of_row(&row, &texts)
                .expect("a link")
                .interfaces,
            None,
            "CONTROL: a unicast link's NICs are not in its row"
        );
    }
}
