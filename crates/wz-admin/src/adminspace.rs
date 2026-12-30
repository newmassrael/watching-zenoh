// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Admin space `local_data` — the `@/<zid>/<whatami>` introspection view the
//! built-in admin queryable replies with. The wz mirror of zenoh
//! `zenoh/src/net/runtime/adminspace.rs` @ `fn local_data` + the
//! `@/<zid>/<whatami>/**` queryable keyexpr (`AdminSpace::start`,
//! `adminspace.rs:159,341`).
//!
//! Scope (`adminspace-core`, §5.23): the built-in queryable keyexpr helpers +
//! the `local_data` JSON body. The per-entity handlers
//! (subscriber/publisher/queryable/queriers, `adminspace.rs:741+`), the
//! `metrics` OpenMetrics export (`:706`), the `permissions.read` GET gate
//! (`:457`), the `config/**` write path (`:392`), and the router
//! `linkstate` / `route/successor` handlers are SEPARATE catalog atoms
//! (`adminspace-read` / `-write` / `-introspection-handlers` / `-metrics`)
//! layered ON this core — NOT part of it.
//!
//! zenoh's `AdminSpace` is owned by the `Runtime` (which holds the transport
//! manager, the listening locators, and every transport), so `local_data` is a
//! runtime-wide view. wz is session-centric: the node context (`version`,
//! listening `locators`) is owned by the runtime / embedder that opens the
//! session — exactly as zenoh's `Runtime` passes `version` into
//! `AdminSpace::start` (`adminspace.rs:155`) — and is supplied here rather than
//! read off the `Session`. The `sessions` array is the connected peer(s) the
//! session knows (`SessionLinkActions::peer_zid`), the session-centric mirror of
//! zenoh's `get_transports_unicast()` enumeration (`adminspace.rs:664`).
//!
//! The serializer is manual (no `serde_json`) so the builder stays `alloc`-only
//! and no_std-feasible (R311xu scoped adminspace-core's data paths as
//! no_std-feasible) while emitting the same key set a zenoh admin client expects.
//!
//! # S9b: written into any text sink, so a fixed node answers with no allocator
//!
//! Every writer here emits through [`wz_session_core::text_out::TextOut`], not into a
//! `String`. The AP's entry points (`answer_admin_query`, `AdminLocalData::to_json`,
//! `admin_surface_json`, the `*_key` helpers, all of them the heap profile's) keep
//! their signatures and write the same bytes into a `String` they own; the
//! allocation-free entry point is [`crate::adminspace::answer_admin_query_in`],
//! which takes the buffers it writes into from its caller
//! ([`crate::admin_reply::AdminBuffer`]:
//! `String`, or [`wz_session_core::text_out::FixedText`] that refuses what does not fit) and
//! reads its node's state as borrowed rows ([`crate::adminspace::AdminSessionRef`],
//! [`crate::adminspace::AdminMulticastPeerRef`]) instead of cloning it into owned ones. One writer,
//! two sinks: the fixed node's reply is the AP's reply byte for byte, because it
//! is the same code.
//!
//! # Three silences one querier cannot tell apart
//!
//! A GET this node's read permission denies is answered with nothing before the
//! query's Final (`ADMIN_READ_DENIED`, the surface document's `read_denied`). A
//! node that did not enable its admin space declares no admin queryable, and a node
//! that does not exist answers nothing at all, so a GET addressed to either also
//! ends in the Final alone. On the wire the three are one observation, and no key of
//! this space can separate them: a node that sends nothing cannot say why. That is a
//! property of every in-band surface, the surface document (`zext/surface`)
//! included, and no key is added to it for this. Whether a node is present is read
//! from discovery instead: scouting, or the admin root of another node, whose
//! `sessions` lists the peers it holds a session with.

#[cfg(feature = "alloc")]
use alloc::string::String;
#[cfg(feature = "alloc")]
use alloc::vec::Vec;

use crate::admin_reply::{AdminBuffer, AdminReplyError};
use wz_session_core::text_out::{Overflow, TextOut};

/// One link of a connected transport — the `{src,dst}` pair zenoh's
/// `link_to_json` emits (`adminspace.rs:608-613`). The owned rows of this module
/// (`AdminLink`, `AdminSession`, `AdminMulticastPeer`, and the node data built of
/// them) are the heap profile's; a node with no allocator answers from the borrowed
/// rows (`AdminSessionRef`, `AdminMulticastPeerRef`).
#[cfg(feature = "alloc")]
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct AdminLink {
    /// Local link endpoint (`Link::src`).
    pub src: String,
    /// Remote link endpoint (`Link::dst`).
    pub dst: String,
}

/// One connected peer — a `sessions[]` entry, the session-centric mirror of
/// zenoh's `transport_unicast_to_json` (`adminspace.rs:607-637`). `whatami` is
/// `None` when the peer's role is not known (rendered as zenoh's `"unknown"`
/// fallback, `:630`). The `weight` zenoh carries (`:632`) is a router-linkstate
/// value; R2637 made it real here — see [`Self::weight`].
#[cfg(feature = "alloc")]
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct AdminSession {
    /// The peer's zid in zenoh `ZenohId` Display form
    /// (`wz_session_core::zid_hex::zid_to_zenoh_hex`).
    pub peer_zid_hex: String,
    /// The peer's role string (`WhatAmI::to_str`), or `None` → `"unknown"`.
    pub whatami: Option<String>,
    /// The transport's links.
    pub links: Vec<AdminLink>,
    /// R2415 (open-debt items 675/678) — whether this transport negotiated SHM,
    /// the pin's `shm` field (`transport.is_shm()` at `transport_unicast_to_json`).
    ///
    /// UNGATED, and for the reason [`AdminAnswerCtx::stats`] records: a
    /// `#[cfg]`-gated pub struct field forces a matching `#[cfg]` at every
    /// construction site, and this tree has already been bitten by that when one
    /// of those sites was a demo crate with no such feature of its own. Upstream
    /// makes the same call from the other direction — it computes `shm` under
    /// `shared-memory` and binds `false` without it, so the FIELD is
    /// unconditional there too and only the VALUE is gated. A build without
    /// `transport-shm` reports `false`, which is what it means.
    pub shm: bool,
    /// R2637 — what this node can report about the LINK to this peer, zenoh's
    /// `"weight"` (`zenoh/src/net/runtime/adminspace.rs` @
    /// `let transport_unicast_to_json = move |transport: &TransportUnicast| {`),
    /// which emits the whole `LinkInfo` object or `null`.
    ///
    /// `None` is a real answer and NOT a silence: it means this node holds no
    /// weighted link to that peer — which is upstream's answer too, since a
    /// transport whose zid is absent from the router's `links_info` map renders
    /// `null`. That is why it left `admin_unspoken_fields`.
    ///
    /// UNGATED, for the reason [`Self::shm`] states: a `#[cfg]` pub field forces
    /// a matching `#[cfg]` at every construction site. Only the VALUE is gated —
    /// a host with no router graph has nothing to fill it from and says `None`.
    pub weight: Option<AdminLinkWeight>,
    /// R2858 — the region this node places the peer in, the pin's `"region"`
    /// (`zenoh/src/net/runtime/adminspace.rs`
    /// @ `"region": transport_unicast_to_region(transport).map_or_else(|| "unknown".to_string(), |r| r.to_string())`).
    /// Hosts fill it from `SessionLinkActions::admin_region`, the one place it
    /// is computed. `None` renders `"unknown"`, which is upstream's word for a
    /// region it could not compute — so a host that has no session state to
    /// compute from says what upstream says.
    pub region: Option<String>,
}

/// R2859 — one member of a multicast group this node is on, a `sessions[]`
/// entry of the second kind: the mirror of upstream's
/// `transport_multicast_peer_to_json`
/// (`zenoh/src/net/runtime/adminspace.rs` @
/// `let transport_multicast_peer_to_json =`).
///
/// A different row from [`AdminSession`], not that row with fields left out.
/// Upstream writes four keys here, `group, links, peer, whatami`, and none of
/// the unicast row's `region`, `shm` or `weight`. Upstream lists every unicast
/// transport first and then each member of each multicast transport, and
/// [`AdminLocalData::to_json`] keeps that order.
#[cfg(feature = "alloc")]
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct AdminMulticastPeer {
    /// The member's zid in zenoh `ZenohId` Display form.
    pub peer_zid_hex: String,
    /// The member's role string. Upstream's peer record always carries a role,
    /// as a Join of no role the protocol defines admits no member.
    pub whatami: String,
    /// The group's locator, upstream's `"group"` (the multicast link's
    /// destination). `None` renders `"unknown"`, upstream's word when the
    /// link has no group.
    pub group: Option<String>,
    /// The member's one link: `src` is this node's own locator on the group,
    /// `dst` the address the member's datagrams come from.
    pub links: Vec<AdminLink>,
}

/// The links of one transport as the `local_data` writer reads them: the
/// `(src, dst)` pairs, by position.
///
/// A trait, not a slice of `AdminLink`, because a node that holds its rows in
/// fixed storage (no `String`) has no `AdminLink` to lend: it implements this on
/// the row it has, and the one writer reads both. `Vec<AdminLink>` is the AP's.
pub trait AdminLinkList {
    /// How many links the transport has.
    fn link_count(&self) -> usize;
    /// The `index`-th link as `(src, dst)`, or `None` past the end.
    fn link(&self, index: usize) -> Option<(&str, &str)>;
}

#[cfg(feature = "alloc")]
impl AdminLinkList for Vec<AdminLink> {
    fn link_count(&self) -> usize {
        self.len()
    }

    fn link(&self, index: usize) -> Option<(&str, &str)> {
        self.get(index)
            .map(|link| (link.src.as_str(), link.dst.as_str()))
    }
}

/// One `sessions[]` row of the unicast kind, BORROWED: what the writer reads of a
/// connected peer, with every text field a `&str` into wherever the node keeps it.
///
/// `AdminSession` is the AP's owned row; a node that holds its peers in fixed
/// storage builds this from the row it has and clones nothing, which is what lets
/// [`answer_admin_query_in`] answer without allocating. Field for field it is
/// `AdminSession` (the heap profile's), see there for what each means.
pub struct AdminSessionRef<'a> {
    /// `AdminSession::peer_zid_hex`.
    pub peer_zid_hex: &'a str,
    /// `AdminSession::whatami`.
    pub whatami: Option<&'a str>,
    /// `AdminSession::links`.
    pub links: &'a dyn AdminLinkList,
    /// `AdminSession::shm`.
    pub shm: bool,
    /// `AdminSession::weight`.
    pub weight: Option<AdminLinkWeight>,
    /// `AdminSession::region`.
    pub region: Option<&'a str>,
}

#[cfg(feature = "alloc")]
impl AdminSession {
    /// This row as the writer reads it, borrowing every field.
    pub fn view(&self) -> AdminSessionRef<'_> {
        AdminSessionRef {
            peer_zid_hex: &self.peer_zid_hex,
            whatami: self.whatami.as_deref(),
            links: &self.links,
            shm: self.shm,
            weight: self.weight,
            region: self.region.as_deref(),
        }
    }
}

/// The `sessions[]` row a unicast session reports about ITSELF: upstream's
/// `transport_unicast_to_json`
/// (`zenoh/src/net/runtime/adminspace.rs` @ `let transport_unicast_to_json = move |transport: &TransportUnicast| {`),
/// read off the session.
///
/// The host supplies what only the host knows: which zid and role it files the
/// peer under (a Session reads the handshake's, a forwarder the routing zid it
/// keyed the face by) and the link weight, which only a router graph holds.
/// Everything upstream reads off the TRANSPORT itself — `links`, `shm`, `region` —
/// is read here, off the session.
///
/// ⚠ WHY THE TRANSPORT HALF IS NOT A HOST'S TO SPELL. Four hosts used to build
/// this row as a struct literal, and `shm` in particular was written four times.
/// Replacing one host's `is_shm()` with a constant `false` compiled and passed that
/// host's tests, because no fixture negotiated SHM through a forwarder — the one
/// witness was the Session host's own. With the value read here, a host cannot
/// report a different `shm` from the session's negotiation, and the witness that
/// pins this trait pins every host that calls it.
///
/// An extension trait on `SessionLinkActions`, not methods of it, so the session
/// engine names nothing of the admin space: the row is built from the session's
/// public accessors (`link_endpoints_all`, `with_link_ends`, `with_peer_zid`,
/// `shm_negotiated`, `admin_region`), and a host brings the trait into scope.
#[cfg(feature = "session-unicast")]
pub trait SessionAdminRow {
    /// R311y473 — this session's links as the row renders them, ONE entry per
    /// PHYSICAL link (the session's `link_endpoints_all`), each with blank ends
    /// where its driver cannot name them: the COUNT is the load-bearing fact for an
    /// admin client asking "is this one session over two links?".
    ///
    /// R311y472 put a real zenohd on the far end of the 0x4 aggregation envelope and
    /// read the verdict off ZENOH'S adminspace, because wz's own reported no links
    /// at all — the admin host hard-coded an empty vector. That was the atom's named
    /// S5 residual, and this is the read side of closing it.
    #[cfg(feature = "adminspace-core")]
    fn admin_links(&self) -> Vec<AdminLink>;

    /// R2860 — this session as one owned unicast `sessions[]` row, the host's
    /// `peer_zid_hex`, `whatami` and `weight` beside what is read off the session.
    #[cfg(feature = "adminspace-core")]
    fn admin_session(
        &self,
        peer_zid_hex: String,
        whatami: Option<String>,
        weight: Option<AdminLinkWeight>,
    ) -> AdminSession;

    /// This session as the row a node that holds it as one of its own transports
    /// reports: filed under the zid and role the peer's handshake named, with no
    /// link weight (a node holds one only in a router graph), or `None` while no
    /// peer has been named, as upstream lists only transports that exist.
    ///
    /// The one place that reading is written, for every host that lists its
    /// sessions this way: a Session-hosted admin space, which holds one, and an API
    /// session over a registry of faces, which holds one per face.
    #[cfg(feature = "adminspace-core")]
    fn admin_session_of_peer(&self) -> Option<AdminSession>;

    /// `admin_session` lent instead of built (fixed-memory step S9c): this session as
    /// one `sessions[]` row, handed to `f` as a BORROWED row ([`AdminSessionRef`]),
    /// with nothing allocated. `None` while the session is not established, as
    /// upstream lists transports and a transport exists only once its handshake has
    /// finished.
    ///
    /// The row is the one `admin_session` builds, field for field: the peer's zid in
    /// zenoh's hex form, its role, the one link this session holds with its two ends
    /// (blank ends where the driver cannot name them, since the COUNT is the
    /// load-bearing answer), `shm`, and the region, all read off the session by the
    /// same derivations ([`write_zenoh_hex`](wz_session_core::zid_hex::write_zenoh_hex),
    /// [`write_admin_region`](wz_session_core::extbound::write_admin_region)). A role that never
    /// arrived stays `None`, which the writer renders as upstream's `"unknown"`. The
    /// link weight is `None`: an MCU session holds no router graph.
    ///
    /// The row's texts live on this call's stack in fixed buffers and are gone when
    /// `f` returns, so what a node keeps it copies (`FixedAdminSession::from_view`).
    fn with_admin_session<X>(&self, f: impl FnOnce(AdminSessionRef<'_>) -> X) -> Option<X>;
}

#[cfg(feature = "session-unicast")]
impl<R, T> SessionAdminRow for wz_session_core::session_actions::SessionLinkActions<R, T>
where
    R: wz_session_core::link::SessionRuntime,
    T: wz_runtime_core::TimeSource,
{
    #[cfg(feature = "adminspace-core")]
    fn admin_links(&self) -> Vec<AdminLink> {
        self.link_endpoints_all()
            .into_iter()
            .map(|e| {
                let (src, dst) = e.into_strings();
                AdminLink { src, dst }
            })
            .collect()
    }

    #[cfg(feature = "adminspace-core")]
    fn admin_session(
        &self,
        peer_zid_hex: String,
        whatami: Option<String>,
        weight: Option<AdminLinkWeight>,
    ) -> AdminSession {
        AdminSession {
            peer_zid_hex,
            whatami,
            links: self.admin_links(),
            shm: self.shm_negotiated(),
            weight,
            region: Some(self.admin_region()),
        }
    }

    #[cfg(feature = "adminspace-core")]
    fn admin_session_of_peer(&self) -> Option<AdminSession> {
        let peer = self.peer_zid()?;
        let whatami = self
            .peer_whatami_wire()
            .and_then(wz_session_core::WhatAmI::from_wire)
            .map(|role| String::from(role.to_str()));
        Some(self.admin_session(
            wz_session_core::zid_hex::zid_to_zenoh_hex(&peer),
            whatami,
            None,
        ))
    }

    fn with_admin_session<X>(&self, f: impl FnOnce(AdminSessionRef<'_>) -> X) -> Option<X> {
        use wz_session_core::text_out::FixedText;

        /// The one link of a session, as the writer reads a list of links.
        struct OneLink(Option<wz_session_core::link::LinkEndpoints>);

        impl AdminLinkList for OneLink {
            fn link_count(&self) -> usize {
                1
            }

            fn link(&self, index: usize) -> Option<(&str, &str)> {
                if index != 0 {
                    return None;
                }
                Some(match &self.0 {
                    Some(ends) => (ends.src.as_str(), ends.dst.as_str()),
                    None => ("", ""),
                })
            }
        }

        if !self.is_established() {
            return None;
        }
        // A zid is at most 16 bytes, 32 hex digits; a region is `north`, `south(..)`,
        // or `unknown`, well inside 32. A refusal of either is recorded by the text and
        // leaves the prefix, never a cut row.
        let mut zid_hex: FixedText<32> = FixedText::new();
        self.with_peer_zid(|zid| {
            if let Some(zid) = zid {
                wz_session_core::zid_hex::write_zenoh_hex(zid, &mut zid_hex);
            }
        });
        let role = self
            .peer_whatami_wire()
            .and_then(wz_session_core::WhatAmI::from_wire);
        let mut region: FixedText<32> = FixedText::new();
        let _ = wz_session_core::extbound::write_admin_region(
            &mut region,
            self.params.whatami,
            role,
            self.peer_remote_bound(),
        );
        // The locators are written here, for the row, from the ends the link lends.
        let links =
            OneLink(self.with_link_ends(|ends| ends.and_then(|ends| ends.endpoints().ok())));
        Some(f(AdminSessionRef {
            peer_zid_hex: zid_hex.prefix(),
            whatami: role.map(|role| role.to_str()),
            links: &links,
            shm: self.shm_negotiated(),
            weight: None,
            region: Some(region.prefix()),
        }))
    }
}

/// One `sessions[]` row of the multicast kind, BORROWED: the twin of
/// [`AdminSessionRef`] for `AdminMulticastPeer` (the heap profile's).
pub struct AdminMulticastPeerRef<'a> {
    /// `AdminMulticastPeer::peer_zid_hex`.
    pub peer_zid_hex: &'a str,
    /// `AdminMulticastPeer::whatami`.
    pub whatami: &'a str,
    /// `AdminMulticastPeer::group`.
    pub group: Option<&'a str>,
    /// `AdminMulticastPeer::links`.
    pub links: &'a dyn AdminLinkList,
}

#[cfg(feature = "alloc")]
impl AdminMulticastPeer {
    /// This row as the writer reads it, borrowing every field.
    pub fn view(&self) -> AdminMulticastPeerRef<'_> {
        AdminMulticastPeerRef {
            peer_zid_hex: &self.peer_zid_hex,
            whatami: &self.whatami,
            group: self.group.as_deref(),
            links: &self.links,
        }
    }
}

/// A transport's links as upstream's `link_to_json` writes each one,
/// `{"dst":…,"src":…}`, in an array. Shared by both kinds of `sessions[]` row.
fn push_admin_links<W: TextOut + ?Sized>(links: &dyn AdminLinkList, out: &mut W) {
    out.push('[');
    for j in 0..links.link_count() {
        let Some((src, dst)) = links.link(j) else {
            break;
        };
        if j > 0 {
            out.push(',');
        }
        out.push_str("{\"dst\":");
        push_json_str(dst, out);
        out.push_str(",\"src\":");
        push_json_str(src, out);
        out.push('}');
    }
    out.push(']');
}

/// R2637 — a `u16` as JSON, and its optional twin. Written out rather than
/// `format!`ed for the reason the whole builder is hand-rolled: it stays
/// `alloc`-only and no_std-feasible, with no `serde_json` in the session kernel.
fn push_u16<W: TextOut + ?Sized>(v: u16, out: &mut W) {
    let _ = write!(out, "{v}");
}

/// `None` renders `null` — the JSON `serde` would emit for an `Option<u16>`,
/// which is what upstream serializes this through.
fn push_opt_u16<W: TextOut + ?Sized>(v: Option<u16>, out: &mut W) {
    match v {
        Some(v) => push_u16(v, out),
        None => out.push_str("null"),
    }
}

/// R2637 — the three weights a link carries, zenoh `LinkInfo`
/// (`zenoh/src/net/protocol/linkstate.rs` @ `pub(crate) struct LinkInfo`).
///
/// Declared HERE rather than reused from `wz-routing-graph` because this crate
/// does not depend on it and must not start: the routing layer computes the
/// triple and hands it over as DATA. The runtime converts.
///
/// Integer-only by obligation, not by taste: `AdminSession` derives `Eq`, so a
/// float could not live here. That costs nothing, because upstream also reports
/// `actual_weight` as a `u16` — it casts its jittered `f64` down before
/// reporting.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AdminLinkWeight {
    /// The weight routing resolved for the edge, after reconciling both ends.
    pub actual_weight: u16,
    /// What the NEIGHBOUR advertises back toward this node; `None` = it
    /// advertised nothing, which is distinct from advertising the default.
    pub dst_weight: Option<u16>,
    /// What THIS node advertises toward the neighbour, same distinction.
    pub src_weight: Option<u16>,
}

/// wz plugin state — the analogue of zenoh's `PluginState`
/// (`plugins/zenoh-plugin-trait/src/plugin.rs` @ `pub enum PluginState`).
///
/// A COMPILED subsystem's presence is its compiled-in-ness: it is at least
/// [`Loaded`](Self::Loaded), and [`Started`](Self::Started) once the node
/// activates it at runtime.
///
/// ⚠ R2673 — THE TWO SENTENCES THAT USED TO CLOSE THIS PARAGRAPH ARE STRUCK,
/// because both had become false and together they read as a scope decision.
/// They said wz has NO dynamic loading and that [`Declared`](Self::Declared)
/// therefore has no wz analogue, retained only for wire fidelity. wz HAS dynamic
/// loading (`plugin-dynamic-loading`, graded COMPLETE), and `Declared` is now a
/// state the registry PRODUCES: a plugin the operator named whose library failed
/// to open stays declared, with its refusal, so an admin client can tell
/// declared-but-failed-to-load from never-asked-for. A doc that calls a live
/// state decorative is worse than silence — it tells the next reader the
/// producer they are looking for was never meant to exist.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AdminPluginState {
    /// Named but not loaded. R2673 — wz EMITS this now: `PluginRegistry`
    /// declares a plugin by name before opening its library, so a failed
    /// `dlopen` leaves the declaration standing instead of taking the record
    /// with it.
    Declared,
    /// Compiled into the binary but not activated at runtime.
    Loaded,
    /// Compiled into the binary AND activated at runtime.
    Started,
}

impl AdminPluginState {
    /// The zenoh serde variant name (capitalized — `serde` serializes the variant
    /// name verbatim, `plugin.rs:35-40`): `"Declared"` / `"Loaded"` / `"Started"`.
    /// Consumed only by [`AdminPlugin::to_status_json`] (gated the same way).
    #[cfg(feature = "adminspace-plugins-handlers")]
    fn as_str(self) -> &'static str {
        match self {
            AdminPluginState::Declared => "Declared",
            AdminPluginState::Loaded => "Loaded",
            AdminPluginState::Started => "Started",
        }
    }
}

/// The path of a plugin linked into the program, as upstream's plugins manager reports a
/// statically linked plugin's (`PluginStatus::path`,
/// `plugins/zenoh-plugin-trait/src/manager/static_plugin.rs` @ `"__static_lib__"`). A plugin
/// loaded from a library reports the library's filesystem path
/// (`plugins/zenoh-plugin-trait/src/manager/dynamic_plugin.rs` @ `"__not_loaded__"` for one not
/// loaded yet). wz's subsystems and the plugins an application starts are linked into the
/// program, so they report this path, as the same plugins of upstream's node do.
pub const WZ_STATIC_PLUGIN_PATH: &str = "__static_lib__";

/// The path of a plugin that is named and not loaded, as upstream's plugins manager reports one
/// (`plugins/zenoh-plugin-trait/src/manager/dynamic_plugin.rs` @ `"__not_loaded__"`).
pub const NOT_LOADED_PLUGIN_PATH: &str = "__not_loaded__";

/// One leaf of a plugin's OWN admin sub-tree, below
/// `@/<zid>/<whatami>/status/plugins/<id>` — the wz analogue of a single
/// `Response` a zenoh plugin returns from `PluginControl::adminspace_getter`,
/// which the adminspace dispatches at
/// `zenoh/src/net/runtime/adminspace.rs` @ `adminspace_getter` and replies
/// as `serde_json::to_vec(&response.value)` with `APPLICATION_JSON` (`:992-996`).
///
/// The wz shape is a SNAPSHOT rather than a callback because wz's plugins are
/// compiled-in subsystems, not `dyn PluginControl` objects: the host already
/// rebuilds its `&[AdminPlugin]` slice inside the admin handler, once per GET, so
/// a snapshot taken there is exactly as live as upstream's pull and cannot be
/// served from a moment other than the one the rest of the reply came from. What
/// upstream gets from the getter's `key_expr` argument — serving only the leaves
/// the GET asks for — wz gets from the same per-leaf intersection test every
/// other admin leg uses.
#[cfg(feature = "alloc")]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AdminPluginStatusLeaf {
    /// The key suffix BELOW the plugin's status root, with no leading `/`
    /// (e.g. `"version"`, `"volumes/mem"`, `"storages/s1"`). The full reply key is
    /// `@/<zid>/<whatami>/status/plugins/<id>/<suffix>`.
    pub suffix: String,
    /// The already-serialized JSON body, replied verbatim as `APPLICATION_JSON`.
    /// Pre-rendered rather than a typed value because the leaf bodies are
    /// subsystem-specific (a volume's capability, a storage's config) and this
    /// core has no business knowing their shapes — the subsystem that owns the
    /// state owns its rendering.
    pub json_body: String,
}

#[cfg(feature = "alloc")]
impl AdminPluginStatusLeaf {
    /// A leaf at `suffix` carrying `json_body`.
    pub fn new(suffix: impl Into<String>, json_body: impl Into<String>) -> Self {
        Self {
            suffix: suffix.into(),
            json_body: json_body.into(),
        }
    }
}

/// One entry in the wz-native plugin registry — the compile-time analogue of a
/// zenoh `PluginStatusRec`
/// (`plugins/zenoh-plugin-trait/src/plugin.rs` @ `pub struct PluginStatusRec<'a> {`). A wz
/// "plugin" is a COMPILED-IN composable subsystem with a zenoh-plugin analogue
/// (`storage_manager` = zenoh-plugin-storage-manager; `rest` = zenoh-plugin-rest),
/// NOT a dlopen shared library — the wz "superset via composition": the same admin
/// wire shape, sourced from the cargo-feature/subsystem registry instead of a
/// `PluginsManager`. ALWAYS compiled (like [`AdminSession`]) so
/// [`answer_admin_query`]'s slice parameter is signature-stable across the
/// `adminspace-plugins-handlers` toggle; only the reply BLOCKS that consume it are
/// `#[cfg]`-gated.
#[cfg(feature = "alloc")]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AdminPlugin {
    /// The plugin id (zenoh `PluginStatus::id`) — the registry key + reply-key leaf.
    pub id: String,
    /// The human plugin name (zenoh `PluginStatus::name`); wz uses the same string.
    pub name: String,
    /// The plugin version (zenoh `PluginStatus::version`, `Option`) — the node's
    /// build version for a static wz subsystem. `None` → the `version` key is
    /// OMITTED from the status body (zenoh's `skip_serializing_if`).
    pub version: Option<String>,
    /// The plugin's long version (zenoh `PluginStatus::long_version`, `Option`): the
    /// description of the build the plugin states, as upstream's static plugins state
    /// theirs. Unlike `version`, `None` is not omitted but written as `null`.
    pub long_version: Option<String>,
    /// The plugin path — [`WZ_STATIC_PLUGIN_PATH`] for a static wz subsystem.
    pub path: String,
    /// Compiled-in / activated state.
    pub state: AdminPluginState,
    /// The plugin's report (zenoh `PluginStatus::report`), already serialized. `None`, of a
    /// plugin that reports nothing, is written as zenoh's default report, `{"level":"Info"}`.
    pub report: Option<String>,
    /// This plugin's OWN admin sub-tree (surface C below `__path__`) — the wz
    /// analogue of what zenoh's `adminspace_getter` returns for this plugin. Empty
    /// for a subsystem that publishes no state of its own, which is the honest
    /// default: a plugin the node cannot introspect must answer nothing rather
    /// than an empty object that a client would read as "introspected, and empty".
    /// Served only when the plugin is [`Started`](AdminPluginState::Started), the
    /// same gate `__path__` is behind.
    pub status_leaves: Vec<AdminPluginStatusLeaf>,
    /// The record of each plugin this one runs in turn, as a storage manager runs its volumes:
    /// replied beside this one's, at the sub-plugin's id (the leaf's suffix) in place of this
    /// plugin's, as zenoh's plugins manager lists them
    /// (`plugins/zenoh-plugin-trait/src/manager.rs` @
    /// `// for running plugins append their subplugins prepended with the running plugin name`).
    /// The node's own document and `status/plugins/**` name no sub-plugin.
    pub subplugins: Vec<AdminPluginStatusLeaf>,
}

/// The plugin registry of a node with no allocator: a type with no values, so the
/// `&[AdminPlugin]` the answerer takes is always the empty slice and every signature
/// that names it is the same on both profiles. A plugin owns its id, name, version and
/// path as strings, which is the heap profile's; the node with no allocator hosts none.
#[cfg(not(feature = "alloc"))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AdminPlugin {}

#[cfg(feature = "alloc")]
impl AdminPlugin {
    /// Build a static wz-subsystem plugin entry: [`path`](Self::path) =
    /// [`WZ_STATIC_PLUGIN_PATH`]. `version` is the node build version (or `None`).
    /// No status sub-tree — add one with
    /// [`with_status_leaves`](Self::with_status_leaves).
    pub fn wz_static(id: &str, name: &str, version: Option<&str>, state: AdminPluginState) -> Self {
        Self {
            id: String::from(id),
            name: String::from(name),
            version: version.map(String::from),
            long_version: None,
            path: String::from(WZ_STATIC_PLUGIN_PATH),
            state,
            report: None,
            status_leaves: Vec::new(),
            subplugins: Vec::new(),
        }
    }

    /// State the plugin's report, already serialized.
    pub fn with_report(mut self, report: String) -> Self {
        self.report = Some(report);
        self
    }

    /// Attach the records of the plugins this one runs.
    pub fn with_subplugins(mut self, subplugins: Vec<AdminPluginStatusLeaf>) -> Self {
        self.subplugins = subplugins;
        self
    }

    /// Attach this plugin's admin sub-tree (surface C). Builder-form rather than a
    /// setter so a host composes the record in one expression at the point it
    /// takes the snapshot, which is the only point where the leaves are known to
    /// match the state the rest of the record reports.
    pub fn with_status_leaves(mut self, leaves: Vec<AdminPluginStatusLeaf>) -> Self {
        self.status_leaves = leaves;
        self
    }

    /// State the plugin's long version, which upstream reports of every statically
    /// linked plugin (`plugins/zenoh-plugin-trait/src/manager/static_plugin.rs` @
    /// `Some(P::PLUGIN_LONG_VERSION)`).
    pub fn with_long_version(mut self, long_version: &str) -> Self {
        self.long_version = Some(String::from(long_version));
        self
    }
}

// The status-body + local_data-object serializers are consumed ONLY by the
// `adminspace-plugins-handlers` reply blocks; gated so a build without the feature
// (where `AdminPlugin` still compiles inside the always-present `answer_admin_query`
// signature) does not carry them as dead code — the same rationale as
// `AdminSources::to_json`.
#[cfg(feature = "adminspace-plugins-handlers")]
impl AdminPlugin {
    /// The zenoh `PluginStatusRec` JSON body (handler B, `@/<zid>/<whatami>/
    /// plugins/<id>`). `serde` serializes the derived struct in FIELD-DECLARATION
    /// order (NOT alphabetical — this is `serde_json::to_vec(&rec)`, not the `json!`
    /// macro): `name, id, version?, long_version, path, state, report`
    /// (`plugin.rs:92-102`). `version` is OMITTED when `None`
    /// (`skip_serializing_if`), while `long_version` is emitted as `null`
    /// (asymmetric — only `version` is skipped). `report` is the one the plugin states, and
    /// zenoh's `PluginReport::default`, `{"level":"Info"}`, of one that states none.
    #[cfg(test)]
    fn to_status_json(&self) -> String {
        let mut out = String::new();
        self.write_status_json(&mut out);
        out
    }

    /// [`Self::to_status_json`] into any sink: the writer, which the answerer
    /// calls with the buffer it was given.
    fn write_status_json<W: TextOut + ?Sized>(&self, out: &mut W) {
        out.push_str("{\"name\":");
        wz_session_core::json::escape_into(&self.name, out);
        out.push_str(",\"id\":");
        wz_session_core::json::escape_into(&self.id, out);
        if let Some(v) = &self.version {
            out.push_str(",\"version\":");
            wz_session_core::json::escape_into(v, out);
        }
        out.push_str(",\"long_version\":");
        match &self.long_version {
            Some(v) => wz_session_core::json::escape_into(v, out),
            None => out.push_str("null"),
        }
        out.push_str(",\"path\":");
        wz_session_core::json::escape_into(&self.path, out);
        out.push_str(",\"state\":");
        wz_session_core::json::escape_into(self.state.as_str(), out);
        out.push_str(",\"report\":");
        out.push_str(self.report.as_deref().unwrap_or("{\"level\":\"Info\"}"));
        out.push('}');
    }
}

/// The `local_data` `plugins` field object (surface A) — zenoh builds it from
/// `started_plugins_iter()` (`adminspace.rs:588-593`) as a JSON object keyed by
/// plugin id, each value `{"name":..,"path":..}`. Only STARTED plugins appear (a
/// `Loaded` subsystem is in handler B but not here — faithful to zenoh). The
/// object keys are id-SORTED (zenoh's `serde_json` `Map` is a `BTreeMap`, no
/// `preserve_order`), and each value's `name`/`path` keys are alphabetical (the
/// `json!` macro form). Emits `{}` when no plugin is started.
///
/// S9b — the id-sorted order is produced by selection, not by collecting the
/// started plugins into a `Vec` and sorting it: each round emits the started plugin
/// that comes next by `(id, position)`, so equal ids keep their given order, which
/// is the order the stable sort this replaced gave. It is quadratic in the number
/// of plugins, which is a handful, and it allocates nothing.
#[cfg(feature = "adminspace-plugins-handlers")]
fn push_plugins_object<W: TextOut + ?Sized>(plugins: &[AdminPlugin], out: &mut W) {
    out.push('{');
    // The `(id, position)` of the plugin emitted last; the next one is the smallest
    // started pair strictly after it.
    let mut last: Option<(&str, usize)> = None;
    loop {
        let mut next: Option<(&str, usize)> = None;
        for (position, p) in plugins.iter().enumerate() {
            if p.state != AdminPluginState::Started {
                continue;
            }
            let candidate = (p.id.as_str(), position);
            if last.is_some_and(|last| candidate <= last) {
                continue;
            }
            if next.is_none_or(|best| candidate < best) {
                next = Some(candidate);
            }
        }
        let Some((_, position)) = next else {
            break;
        };
        let p = &plugins[position];
        if last.is_some() {
            out.push(',');
        }
        // The object KEY is the plugin id as a quoted JSON string.
        wz_session_core::json::escape_into(&p.id, out);
        out.push_str(":{\"name\":");
        wz_session_core::json::escape_into(&p.name, out);
        out.push_str(",\"path\":");
        wz_session_core::json::escape_into(&p.path, out);
        out.push('}');
        last = next;
    }
    out.push('}');
}

/// The `@/<zid>/<whatami>` `local_data` view — zenoh `local_data`'s JSON object
/// (`adminspace.rs:678-685`): `{zid, version, metadata, locators, sessions,
/// plugins}`. `metadata` is the node config's own value, as the host rendered
/// it ([`Self::metadata_json`]). `plugins` is `null` WITHOUT
/// `adminspace-plugins-handlers` (the original byte-behavior) and, WITH the
/// feature, the started-plugins object `push_plugins_object` builds from
/// [`Self::plugins`] (surface A); the key set is preserved so a zenoh admin
/// client parses the same shape either way.
///
/// §5.23 `adminspace-core` — until this round this doc carried a
/// `NOT-THIS-KEY: metadata` disclaimer (R2155, open-debt item 541), because the
/// field landed as a hardcoded `null` and so this type did not honour the
/// config key of that name. It does now, and the disclaimer went with the null.
///
/// The heap profile's owned view; a node with no allocator writes the same object
/// from borrowed rows through [`write_local_data_json`].
#[cfg(feature = "alloc")]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AdminLocalData {
    /// This node's zid in zenoh `ZenohId` Display form.
    pub zid_hex: String,
    /// The embedder-supplied version string (zenoh `AdminContext::version`).
    pub version: String,
    /// The node's listening locators (embedder-supplied; zenoh
    /// `transport_mgr.get_locators()`, `adminspace.rs:599-603`).
    pub locators: Vec<String>,
    /// The connected peer(s).
    pub sessions: Vec<AdminSession>,
    /// R2859 — the members of the multicast groups this node is on, written
    /// into `sessions[]` after [`Self::sessions`], as upstream writes them.
    pub multicast_peers: Vec<AdminMulticastPeer>,
    /// The node's compiled-in plugin registry (surface A, the `plugins` field).
    /// Only STARTED entries appear in the emitted object; ignored (and the field
    /// emits `null`) without `adminspace-plugins-handlers`. Always present so the
    /// struct + [`answer_admin_query`] stay signature-stable across the toggle.
    pub plugins: Vec<AdminPlugin>,
    /// §5.23 `adminspace-core` — the node config's `metadata`, as JSON TEXT
    /// the host has already rendered the way upstream serves it
    /// (`Json5Value::to_upstream_value_json_text`), and `null` when the config
    /// did not set it — which is upstream's value for an unset key.
    ///
    /// TEXT rather than a parsed value because this crate emits by hand and
    /// the one thing it does with the value is write it where upstream writes
    /// it. It is written VERBATIM: it must be a single JSON value, which the
    /// renderer guarantees and nothing here re-checks.
    pub metadata_json: String,
}

#[cfg(feature = "alloc")]
impl Default for AdminLocalData {
    /// Every field empty, and `metadata` `null` — the one field whose empty
    /// text would not be a JSON value, so the derive cannot be used.
    fn default() -> Self {
        Self {
            zid_hex: String::new(),
            version: String::new(),
            locators: Vec::new(),
            sessions: Vec::new(),
            multicast_peers: Vec::new(),
            plugins: Vec::new(),
            metadata_json: String::from("null"),
        }
    }
}

/// Admin-space access permissions — the embedder-supplied gate values for the
/// `@/<zid>/<whatami>` admin queryable + config-WRITE subscriber, the wz mirror
/// of zenoh's `config.adminspace.permissions` (`zenoh-config` `PermissionsConf`).
/// Both fields are always present so the declare signatures stay
/// feature-toggle-independent; the GATES that consult them are separate atoms
/// (`adminspace-read` for `read`, `adminspace-write` for `write`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AdminSpacePermissions {
    /// Allow admin GETs. zenoh `permissions.read` (`adminspace.rs:457`),
    /// default `true` (`zenoh-config` `PermissionsConf::default`, lib.rs:892).
    /// When `false` the admin queryable answers nothing — the querier receives
    /// only the terminating Final (zenoh replies a bare `ResponseFinal`,
    /// `adminspace.rs:462-467`).
    pub read: bool,
    /// Allow admin config WRITEs (a PUT under `@/<zid>/<whatami>/config/**`).
    /// zenoh `permissions.write`, checked at the top of the admin `send_push`
    /// handler (`if !permissions().write { error!; return }`, `adminspace.rs:396`),
    /// default `false` (`PermissionsConf::default`, lib.rs:893) — the asymmetry:
    /// GET is permissive, config-WRITE is denied unless explicitly granted. The
    /// gate that consults this value is the `adminspace-write` atom (a separate
    /// cfg); `parse_admin_config_write` is where the check lives.
    pub write: bool,
}

impl Default for AdminSpacePermissions {
    /// zenoh's `PermissionsConf` default is `read: true, write: false` (lib.rs:892-893)
    /// — permissive GET, default-deny config-WRITE.
    fn default() -> Self {
        Self {
            read: true,
            write: false,
        }
    }
}

/// Everything a hosting node must RE-READ on every admin GET.
///
/// ## Why this type exists
///
/// The pure-Session admin declare takes one live input — a permissions source —
/// and freezes the rest at declare time, which is correct for a session whose
/// handshake params are fixed for its life. A node that HOSTS an adminspace is
/// not that: its config can be rewritten over the wire, and its plugin registry
/// reports live subsystem state. Because the seam admitted only one live input,
/// the demo's storage host could not use it and re-implemented the handler
/// inline instead — and a re-implementation is exactly what the library's own
/// per-GET witness cannot cover.
///
/// Naming the live set as a type is what lets one seam serve both: a caller with
/// fixed inputs returns the same values every call, and a caller whose inputs
/// move returns the current ones. Neither has to re-implement the answerer.
///
/// ⚠ The FIELDS ARE OWNED, not borrowed, and that is forced rather than
/// preferred: this is produced by a `Fn()` the handler calls per GET, and a
/// closure cannot hand out a borrow of state it does not own. A caller whose
/// values are fixed clones them, which is one `String` per admin GET on a path
/// that already allocates its reply. A node with no allocator reads its live inputs
/// as the borrowed rows [`answer_admin_query_in`] takes, so this is the heap
/// profile's.
#[cfg(feature = "alloc")]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AdminLiveInputs {
    /// The read/write gate, resolved per GET — see [`AdminSpacePermissions`].
    pub permissions: AdminSpacePermissions,
    /// The plugin registry as it stands NOW. A compiled-in registry is constant;
    /// a dynamic one reports whether its subsystem is actually live.
    pub plugins: alloc::vec::Vec<AdminPlugin>,
    /// The `config` leg's rendered JSON. A host that can be reconfigured over
    /// the wire must render this per GET, or two answers in one reply could come
    /// from different moments.
    pub config_json: alloc::string::String,
    /// §5.23 `adminspace-core` — the config's `metadata` as JSON text, `"null"`
    /// when unset, read in the SAME call as [`Self::config_json`] for the same
    /// reason: both come off the live config, and upstream reads `metadata`
    /// inside the handler. A host with a `WzConfig` returns its
    /// `admin_metadata_json()`; one with no config document has nothing an
    /// operator could have set, and returns `"null"`.
    pub metadata_json: alloc::string::String,
    /// The node's stats registry to serve the metrics leg from, or `None` to
    /// serve the build-info block alone.
    ///
    /// ⚠ THE CALLER OWNS THIS CHOICE, and that is the whole reason it is here
    /// rather than resolved inside the declare. A pure-Session host holds ONE
    /// session, so a registry holding that one transport IS the node's
    /// (`SessionLinkActions::session_stats_registry`). A node that holds N faces,
    /// or serves sessions in turn, hands in ONE registry across all of them,
    /// recorded by whatever drives those sessions (R2844, the runtime's
    /// `node_stats`) — never one face's numbers as if they were the node's
    /// (R311y810). A seam that picked for the caller would force the
    /// second kind of host to re-implement the answerer, which is exactly the
    /// duplication this type exists to end.
    pub stats: Option<wz_session_core::stats_registry::StatsRegistry>,
}

/// The outcome of an admin-query answer — whether the `read` gate served the GET
/// or denied it.
///
/// This exists because the gate's DIAGNOSTIC and the gate's DECISION live in
/// different layers here. zenoh logs inside the gate itself
/// (`tracing::error!("Received GET on '{}' but adminspace.permissions.read=false
/// in configuration")`,
/// `zenoh/src/net/runtime/adminspace.rs` @ `permissions().read`) because its
/// adminspace
/// is a std, `tracing`-linked component. `answer_admin_query` is `no_std` +
/// `alloc` and links no logger, so it REPORTS the deny to its caller and the host —
/// which owns the log facade — emits the diagnostic. One gate, one decision, and
/// the report is a value rather than a side effect, so a test can assert the deny
/// without capturing log output.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[must_use = "a DeniedRead outcome is the host's cue to emit the deny diagnostic"]
pub enum AdminAnswerOutcome {
    /// `read` was permitted: every intersecting handler ran (which may still be
    /// none, when the GET keyexpr intersects no admin key).
    Served,
    /// `read = false`: nothing was replied. The querier receives only the
    /// terminating Final (zenoh's bare `ResponseFinal`, `adminspace.rs:462-467`).
    DeniedRead,
}

/// The deny diagnostic itself, worded ONCE.
///
/// R2329 (unregistered open-debt item 13). The `#[must_use]` above forces a
/// host to CONSUME the outcome; it cannot force the host to say the right
/// thing, and until this round every host said it by hand. MEASURED: the same
/// sentence was written out at FIVE sites — four in `wz-ap-demo/src/runner.rs`
/// and one in `wz-runtime-tokio/src/session/mod.rs` — with no shared source.
///
/// That is the copies-of-one-needle hazard this workspace has already paid for
/// once (R2230: one predicate inlined four times, two of them fixed, leaving a
/// finder that found and a counter that counted zero). It is worse here than a
/// wording drift, because the sentence is also what any future witness would
/// have to grep for: five spellings mean a witness can match some hosts and
/// silently miss others. One of the five already wraps across a line
/// continuation, so a literal grep for the whole sentence does not even find it
/// today.
///
/// The wording is zenoh's, deliberately — same severity, same cause, same text
/// — so an operator moving between the two implementations reads one sentence.
/// [`AdminAnswerOutcome`]'s own doc above carries the upstream citation; this
/// one deliberately does not repeat it, because a second copy of a citation is
/// a second thing to keep resolving.
///
/// It returns a `String` rather than being a `const` format string because
/// `log::error!` requires a literal at the macro site; hosts call
/// `log::error!("{}", denied_read_diagnostic(k))`, which keeps the wording here
/// and the log facade there. That split is the same one the enum's own doc
/// describes: this crate is `no_std` + `alloc` and links no logger.
#[must_use]
#[cfg(feature = "alloc")]
pub fn denied_read_diagnostic(keyexpr: &str) -> alloc::string::String {
    let mut out = String::new();
    write_denied_read_diagnostic(&mut out, keyexpr);
    out
}

/// `denied_read_diagnostic` written into any sink, for a host that logs from a
/// fixed buffer: the sentence is spelled here once and the `String` form above
/// is this one.
pub fn write_denied_read_diagnostic<W: TextOut + ?Sized>(out: &mut W, keyexpr: &str) {
    out.push_str("Received GET on '");
    out.push_str(keyexpr);
    out.push_str("' but adminspace.permissions.read=false in configuration");
}

#[cfg(feature = "alloc")]
impl AdminLocalData {
    /// Serialize to the zenoh `local_data` JSON object. zenoh builds it with the
    /// `json!` macro then `serde_json::to_vec`, and pins `serde_json` WITHOUT
    /// `preserve_order` — so its `Map` is a `BTreeMap` and the emitted object keys
    /// are ALPHABETICALLY sorted, NOT `json!` source order. Key ORDER here is that
    /// order: top-level `locators, metadata, plugins, sessions, version, zid`; each
    /// unicast `sessions` entry `links, peer, region, shm, weight, whatami`, each
    /// multicast one `group, links, peer, whatami`; each link `dst, src`.
    /// Manual emit (no `serde_json`) keeps the builder `alloc`-only and
    /// no_std-feasible.
    ///
    /// # R2415: this doc used to claim "matches those bytes exactly", and re-measured
    /// # against the PIN (zenoh 1.10.0) that claim was FALSE
    ///
    /// It was written against zenoh 1.5.0 and never re-checked, which is open-debt
    /// item 678 and the shape item 675 exists to close: a stale grade does not merely
    /// age, it asserts something a later reader has no reason to doubt. At the pin a
    /// session entry carries `links, peer, region, shm, weight, whatami`, and the
    /// four fields divide into four DIFFERENT situations rather than one gap:
    ///
    /// * `shm` — CLOSED by this round. wz negotiates it already
    ///   (`SessionActions::is_shm` under `transport-shm`); it simply was not
    ///   reported. The field is now emitted, in its alphabetical position.
    /// * `region` — CLOSED by R2858. The line above was wrong at the pin: upstream
    ///   computes it per unicast session from this node's mode, the peer's, and
    ///   the peer's `open::ext::RemoteBound`, writing `unknown` only where that
    ///   fails. wz now reads that extension and computes it the same way
    ///   ([`wz_session_core::extbound`]); every host fills it from one method.
    /// * `weight` — CLOSED by R2637. A router now fills it from its own
    ///   `links_info`, emitting the same `{actual_weight, dst_weight, src_weight}`
    ///   object the pin does, or `null` where it holds no weighted link to that
    ///   peer — which is the pin's answer for that case too. A host with no router
    ///   graph reports `null` for every session, correctly.
    /// * `metadata` (top level) — CLOSED by §5.23 `adminspace-core`. The config
    ///   reader carries the value and the host renders it as upstream's
    ///   `serde_json` writes it, keys sorted and numbers respelled; see
    ///   [`Self::metadata_json`].
    ///
    /// So the key ORDER is upstream's and, for a unicast session, so is the field
    /// SET. R2859 added the second kind of row, one per member of each multicast
    /// group ([`AdminMulticastPeer`]), after every unicast row, with upstream's
    /// four keys `group, links, peer, whatami`. `admin_unspoken_fields` is where a
    /// consumer learns which fields arrive as `null` because this build does not
    /// speak them.
    pub fn to_json(&self) -> String {
        let mut out = String::new();
        write_local_data_json(
            &mut out,
            &self.zid_hex,
            &self.version,
            &self.metadata_json,
            self.locators.iter().map(String::as_str),
            self.sessions.iter().map(AdminSession::view),
            self.multicast_peers.iter().map(AdminMulticastPeer::view),
            &self.plugins,
        );
        out
    }
}

/// `AdminLocalData::to_json` for a node that does not hold its state as an
/// `AdminLocalData`: the same object, written into any sink, from the rows as
/// borrowed views. `to_json` is this function called over an owned
/// `AdminLocalData`, so the two cannot differ. A free function, not a method, because
/// the owned `AdminLocalData` is the heap profile's and this is not.
///
/// `sessions` and `multicast_peers` are walked once, in order, and a refusal of
/// the sink is the sink's to report ([`wz_session_core::text_out::FixedText::finish`]).
#[allow(clippy::too_many_arguments)]
pub fn write_local_data_json<'a, W, S, M, L>(
    mut out: &mut W,
    zid_hex: &str,
    version: &str,
    metadata_json: &str,
    locators: L,
    sessions: S,
    multicast_peers: M,
    plugins: &[AdminPlugin],
) where
    W: TextOut + ?Sized,
    S: Iterator<Item = AdminSessionRef<'a>>,
    M: Iterator<Item = AdminMulticastPeerRef<'a>>,
    L: Iterator<Item = &'a str>,
{
    // Under a build without the plugin legs `plugins` is read by nobody.
    #[cfg(not(feature = "adminspace-plugins-handlers"))]
    let _ = plugins;
    // R311y60 — the locators string array via the json::push_str_array SSOT.
    out.push_str("{\"locators\":");
    wz_session_core::json::push_str_array(locators, &mut out);
    // `metadata` is the host's rendered config value (`null` when unset);
    // `plugins` is the started-plugins object under
    // `adminspace-plugins-handlers`, else `null` (the original behavior).
    out.push_str(",\"metadata\":");
    out.push_str(metadata_json);
    out.push_str(",\"plugins\":");
    #[cfg(feature = "adminspace-plugins-handlers")]
    push_plugins_object(plugins, &mut out);
    #[cfg(not(feature = "adminspace-plugins-handlers"))]
    out.push_str("null");
    out.push_str(",\"sessions\":[");
    let mut wrote_a_row = false;
    for session in sessions {
        if wrote_a_row {
            out.push(',');
        }
        wrote_a_row = true;
        out.push_str("{\"links\":");
        push_admin_links(session.links, &mut out);
        out.push_str(",\"peer\":");
        push_json_str(session.peer_zid_hex, &mut out);
        // R2858 — `region` between `peer` and `shm`: the same BTreeMap
        // order that places every other key here.
        out.push_str(",\"region\":");
        push_json_str(session.region.unwrap_or("unknown"), &mut out);
        // R2415 — `shm` sits between `peer` and `weight` because upstream's
        // serde_json Map is a BTreeMap and emits keys ALPHABETICALLY; inserting
        // it anywhere else would be a different byte stream for the same facts.
        out.push_str(if session.shm {
            ",\"shm\":true,\"weight\":"
        } else {
            ",\"shm\":false,\"weight\":"
        });
        // R2637 — the whole object or `null`, as upstream emits it. The INNER
        // keys are alphabetical for the same reason the outer ones are:
        // upstream serializes this through the same `serde_json` Map. So
        // `actual_weight` precedes `dst_weight` precedes `src_weight`, which is
        // NOT the declaration order of either struct.
        match &session.weight {
            Some(w) => {
                out.push_str("{\"actual_weight\":");
                push_u16(w.actual_weight, &mut out);
                out.push_str(",\"dst_weight\":");
                push_opt_u16(w.dst_weight, &mut out);
                out.push_str(",\"src_weight\":");
                push_opt_u16(w.src_weight, &mut out);
                out.push('}');
            }
            None => out.push_str("null"),
        }
        out.push_str(",\"whatami\":");
        match session.whatami {
            Some(w) => push_json_str(w, &mut out),
            None => push_json_str("unknown", &mut out),
        }
        out.push('}');
    }
    // R2859 — then each member of each multicast group, after every
    // unicast row: upstream's second loop over
    // `get_transports_multicast()`. Keys alphabetical as above, and only
    // the four upstream writes for this kind of row.
    for member in multicast_peers {
        if wrote_a_row {
            out.push(',');
        }
        wrote_a_row = true;
        out.push_str("{\"group\":");
        push_json_str(member.group.unwrap_or("unknown"), &mut out);
        out.push_str(",\"links\":");
        push_admin_links(member.links, &mut out);
        out.push_str(",\"peer\":");
        push_json_str(member.peer_zid_hex, &mut out);
        out.push_str(",\"whatami\":");
        push_json_str(member.whatami, &mut out);
        out.push('}');
    }
    out.push_str("],\"version\":");
    push_json_str(version, &mut out);
    out.push_str(",\"zid\":");
    push_json_str(zid_hex, &mut out);
    out.push('}');
}

/// The admin root keyexpr `@/<zid>/<whatami>` — the key `local_data` replies
/// under (zenoh `reply_key`, `adminspace.rs:562-567`) and the literal the
/// built-in queryable answers a GET against.
#[cfg(feature = "alloc")]
pub fn admin_root_key(zid_hex: &str, whatami: &str) -> String {
    let mut s = String::with_capacity(2 + zid_hex.len() + 1 + whatami.len());
    write_admin_root_key(&mut s, zid_hex, whatami);
    s
}

/// `admin_root_key` written into any sink. Every admin key in this module is
/// this prefix and a tail, and every `String`-returning key function below is its
/// writer called over a `String`, so the fixed node's reply key and the AP's are
/// the same bytes by construction.
pub fn write_admin_root_key<W: TextOut + ?Sized>(out: &mut W, zid_hex: &str, whatami: &str) {
    out.push_str("@/");
    out.push_str(zid_hex);
    out.push('/');
    out.push_str(whatami);
}

/// The root key, then `/` and `tail`: `@/<zid>/<whatami>/<tail>`.
pub fn write_admin_leg_key<W: TextOut + ?Sized>(
    out: &mut W,
    zid_hex: &str,
    whatami: &str,
    tail: &str,
) {
    write_admin_root_key(out, zid_hex, whatami);
    out.push('/');
    out.push_str(tail);
}

/// The key of one region's graph, `@/<zid>/<whatami>/linkstate/<region>`, with
/// the region as upstream's `Region` displays it (`north`, `south:<id>:<mode>`):
/// upstream replies each region under `prefix / region`
/// (`zenoh/src/net/runtime/adminspace.rs` @
/// `let reply_key = prefix / &KeyExpr::try_from(format!("{region}")).unwrap();`).
pub fn write_admin_linkstate_key<W: TextOut + ?Sized>(
    out: &mut W,
    zid_hex: &str,
    whatami: &str,
    region: &str,
) {
    write_admin_leg_key(out, zid_hex, whatami, "linkstate/");
    out.push_str(region);
}

/// The key of one plane of a node's router tables, `@/<zid>/<whatami>/zext/limits/<plane>`
/// ([`wz_session_core::wz_root::ADMIN_LIMITS_LEG`]).
#[cfg(feature = "adminspace-router-linkstate")]
pub fn write_admin_table_limits_key<W: TextOut + ?Sized>(
    out: &mut W,
    zid_hex: &str,
    whatami: &str,
    plane: &str,
) {
    write_admin_leg_key(
        out,
        zid_hex,
        whatami,
        wz_session_core::wz_root::ADMIN_LIMITS_LEG,
    );
    out.push('/');
    out.push_str(plane);
}

/// The text of a graph that holds a node and the nodes it holds a link to, each a
/// labelled vertex in the order given and no edge between them: what a peer that
/// does not gossip past its neighbours answers for its `north` region, the pin's
/// single-hop `Gossip` graph. Each label is a zid in zenoh's hex form.
///
/// The one renderer of that graph, for a node's tables and for a Session, which
/// holds one link.
#[cfg(feature = "adminspace-router-linkstate")]
pub fn single_hop_graph_text<'a>(labels: impl IntoIterator<Item = &'a str>) -> String {
    use core::fmt::Write as _;
    let mut text = String::from("graph {\n");
    for (index, label) in labels.into_iter().enumerate() {
        // Writing into a `String` cannot fail.
        let _ = writeln!(text, "    {index} [ label = \"{label}\" ]");
    }
    text.push_str("}\n");
    text
}

/// Whether the admin queryable is declared complete: not, in every mode, as
/// upstream declares it with the default queryable info
/// (`zenoh/src/net/runtime/adminspace.rs` @ `ext_info: QueryableInfoType::DEFAULT,`,
/// whose `complete` is `false`). Every host declares it with this value.
pub const ADMIN_QUERYABLE_COMPLETE: bool = false;

/// The built-in admin queryable keyexpr `@/<zid>/<whatami>/**` — zenoh declares
/// its admin queryable on `[root_key, "/**"].concat()` (`adminspace.rs:341`), so
/// any admin GET under the node prefix routes to it.
#[cfg(feature = "alloc")]
pub fn admin_queryable_key(zid_hex: &str, whatami: &str) -> String {
    let mut s = String::new();
    write_admin_queryable_key(&mut s, zid_hex, whatami);
    s
}

/// `admin_queryable_key` written into any sink.
pub fn write_admin_queryable_key<W: TextOut + ?Sized>(out: &mut W, zid_hex: &str, whatami: &str) {
    write_admin_leg_key(out, zid_hex, whatami, "**");
}

/// The admin metrics keyexpr `@/<zid>/<whatami>/metrics` — zenoh's `metrics`
/// handler key (`adminspace.rs:164`).
#[cfg(feature = "adminspace-metrics")]
pub fn admin_metrics_key(zid_hex: &str, whatami: &str) -> String {
    let mut s = String::new();
    write_admin_leg_key(&mut s, zid_hex, whatami, "metrics");
    s
}

/// R311y40 — the admin config keyexpr `@/<zid>/<whatami>/config`, the typed
/// config READ view. BEYOND-ZENOH (R311y42 correction): zenoh declares
/// `@/<zid>/<whatami>/config/**` ONLY as a write-only `DeclareSubscriber` (the
/// PUT path -> `insert_json5`, adminspace.rs:350-353) and has NO admin
/// config-READ GET at all; wz ADDS this typed read surface (a superset, not a
/// mirror of a zenoh read path). Ungated (part of adminspace-core): a config GET
/// is core admin introspection, not a metrics-gated handler.
#[cfg(feature = "alloc")]
pub fn admin_config_key(zid_hex: &str, whatami: &str) -> String {
    let mut s = String::new();
    write_admin_leg_key(&mut s, zid_hex, whatami, "config");
    s
}

/// R2414 (open-debt items 675/677) — the metrics leg's encoding, the pin's own
/// constant (`zenoh/src/net/runtime/adminspace.rs` @ `METRICS_ENCODING`).
///
/// ONE literal for both the reply and the manifest row, so the document and the
/// wire cannot drift: `encoding_from_mime` splits it on the FIRST `;` exactly as
/// upstream's `From<&str>` does, giving predefined id 15
/// (`application/openmetrics-text`, agreed by zenoh, zenoh-pico and this crate's
/// own table) plus the remainder as schema.
#[cfg(feature = "adminspace-metrics")]
pub const METRICS_ENCODING: &str = "application/openmetrics-text; version=1.0.0; charset=utf-8";

/// The metrics leg's encoding when its document is gzipped: [`METRICS_ENCODING`] with
/// [`crate::content_encoding::GZIP_SUFFIX`] after it, as upstream appends it. A literal, because
/// the parts of a leg's encoding are borrowed from constants;
/// `the_gzip_encoding_is_the_metrics_encoding_with_the_suffix` holds it to the two it is made of.
#[cfg(feature = "metrics-gzip")]
pub const METRICS_GZIP_ENCODING: &str =
    "application/openmetrics-text; version=1.0.0; charset=utf-8;content-encoding=gzip";

/// The encoding the metrics leg answers a query of selector parameters `parameters` in: gzipped
/// unless the query states `compression=false` where the build compresses (`metrics-gzip`), and
/// the document as it is written otherwise.
#[cfg(feature = "adminspace-metrics")]
fn metrics_encoding_for(parameters: Option<&[u8]>) -> AdminLegEncoding {
    #[cfg(feature = "metrics-gzip")]
    if crate::content_encoding::compresses(wz_session_core::selector_params::param_value_bytes(
        parameters,
        crate::content_encoding::COMPRESSION_PARAMETER,
    )) {
        return AdminLegEncoding::MetricsGzip;
    }
    #[cfg(not(feature = "metrics-gzip"))]
    let _ = parameters;
    AdminLegEncoding::Metrics
}

/// R2413 (open-debt item 676) — the admin SURFACE keyexpr
/// `@/<zid>/<whatami>/zext/surface`: the key under which this node describes its own
/// adminspace.
///
/// BEYOND-ZENOH, and named so rather than presented as parity: the pin (zenoh
/// 1.10.0 `zenoh/src/net/runtime/adminspace.rs` @ `macro_rules! add_handler`)
/// registers no handler of this kind, so a
/// consumer that finds this key has learned it is talking to wz. Its first chunk is
/// the root of wz's interfaces ([`wz_session_core::wz_root::ADMIN_SURFACE_LEG`])
/// for exactly that reason — every other admin key this module answers carries a
/// name upstream also uses, so a wz-native leg needs a namespace of its own or it
/// becomes a name upstream can later collide with.
#[cfg(feature = "alloc")]
pub fn admin_surface_key(zid_hex: &str, whatami: &str) -> String {
    let mut s = String::new();
    write_admin_leg_key(
        &mut s,
        zid_hex,
        whatami,
        wz_session_core::wz_root::ADMIN_SURFACE_LEG,
    );
    s
}

/// How many replies one admin leg produces for a GET that intersects it.
///
/// R2413 — the axis a key list alone cannot carry. `config` answers once; the
/// per-entity introspection leg answers ONE reply per declared subscriber or
/// queryable, so its manifest row is a PATTERN and a consumer must not read a
/// single reply as the whole leg. Without this, "the key is in the list and I got
/// one reply" and "the key is in the list and I got all of it" are the same
/// observation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AdminLegCardinality {
    /// Exactly one reply, under the literal key in the row.
    Single,
    /// Zero or more replies under keys matching the row's pattern — one per live
    /// item (a declared entity, a compiled-in plugin, a routing successor).
    PerItem,
}

impl AdminLegCardinality {
    /// The manifest word. `per-item` rather than `many` because zero is a normal
    /// count for these legs and "many" reads as a promise of more than one.
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Single => "single",
            Self::PerItem => "per-item",
        }
    }
}

/// One row of the adminspace surface manifest: a key this BUILD answers, the
/// encoding it answers in, and how many replies it produces.
///
/// R2413 — the row is built from the same `#[cfg]` that gates the reply leg, so
/// the manifest and the answerer move together by construction. What keeps that
/// true is not the co-location, though — it is
/// `the_manifest_describes_exactly_the_legs_this_build_answers`, which derives the
/// population by RUNNING [`answer_admin_query`] against a wildcard and comparing
/// what it actually replied with what this table declares.
#[cfg(feature = "alloc")]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AdminLeg {
    /// The concrete key (`Single`) or the key pattern (`PerItem`), with this
    /// node's zid and role already substituted — usable in a GET verbatim.
    pub key: String,
    /// The encoding this leg replies in, as the wire media type
    /// (`application/json`, `text/plain`, …) — an OWNED string because it is
    /// derived from the encoding SSOT rather than chosen from a fixed set, and a
    /// schema-carrying encoding renders as `mime;schema`.
    pub encoding: String,
    /// How many replies a GET intersecting this leg produces.
    pub cardinality: AdminLegCardinality,
}

/// The media type string for an [`EncodingHint`](wz_session_core::sample::EncodingHint) this
/// module replies with — DERIVED from the encoding SSOT, never enumerated here.
///
/// # R2414: this used to be a two-arm `if/else` whose `else` returned JSON
///
/// The first draft answered `text/plain` for the text/plain hint and
/// `application/json` for *everything else*. That was accidentally right while
/// this module replied exactly two encodings, and it was a trap for the moment it
/// replied a third: the manifest gate builds BOTH the declared name and the
/// observed name through this function, so a new encoding would have been given
/// the same wrong name on both sides and the gate would have agreed with itself.
/// A check whose predicate is supplied by its own definition cannot fail — the
/// failure this repository keeps paying for, here planted inside the very gate
/// built to prevent it.
///
/// [`encoding_to_mime`](wz_session_core::encoding::encoding_to_mime) already IS the
/// id↔MIME SSOT (it knows all 53 predefined ids, `application/openmetrics-text`
/// among them, and re-joins a schema with `;`), so deriving from it means a leg
/// that changes encoding cannot change what the document says about it without
/// the two disagreeing.
#[cfg(all(test, feature = "alloc"))]
fn leg_encoding_name(hint: &wz_session_core::sample::EncodingHint) -> String {
    wz_session_core::encoding::encoding_to_mime(hint)
}

/// The media type an admin leg replies in.
///
/// One value for both uses, the reply and the manifest row: the answerer hands its
/// parts to the reply ([`wz_session_core::query_sink::AnswerParts::keyed_encoded_parts`])
/// and the manifest writes the name the encoding SSOT gives the same parts
/// ([`wz_session_core::encoding::write_encoding_mime_parts`]), so a leg cannot say one thing
/// and reply another. The parts are borrowed from constants, so choosing an
/// encoding allocates nothing, which an owned `EncodingHint` of the metrics type
/// (its schema is a `String`) could not promise.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AdminLegEncoding {
    /// `application/json`.
    Json,
    /// `text/plain`.
    Text,
    /// The OpenMetrics type, [`METRICS_ENCODING`].
    #[cfg(feature = "adminspace-metrics")]
    Metrics,
    /// The OpenMetrics type gzipped, [`METRICS_GZIP_ENCODING`]: the document written is
    /// compressed when it is sent.
    #[cfg(feature = "metrics-gzip")]
    MetricsGzip,
}

impl AdminLegEncoding {
    /// The wire `(packed_id, schema)` of this encoding.
    pub fn parts(self) -> (u32, Option<&'static str>) {
        match self {
            // The ids the owned `EncodingHint` constants are made of, so a node with
            // no allocator (which has no `EncodingHint`) says the same thing.
            Self::Json => (
                wz_session_core::encoding::packed_no_schema(
                    wz_session_core::encoding::ID_APPLICATION_JSON,
                ),
                None,
            ),
            Self::Text => (
                wz_session_core::encoding::packed_no_schema(
                    wz_session_core::encoding::ID_TEXT_PLAIN,
                ),
                None,
            ),
            #[cfg(feature = "adminspace-metrics")]
            Self::Metrics => wz_session_core::encoding::encoding_parts_from_mime(METRICS_ENCODING),
            #[cfg(feature = "metrics-gzip")]
            Self::MetricsGzip => {
                wz_session_core::encoding::encoding_parts_from_mime(METRICS_GZIP_ENCODING)
            }
        }
    }

    /// The media type string of this encoding, written into any sink.
    pub fn write_name<W: TextOut + ?Sized>(self, out: &mut W) {
        let (packed_id, schema) = self.parts();
        wz_session_core::encoding::write_encoding_mime_parts(packed_id, schema, out);
    }
}

/// R2413 (open-debt item 676) — every admin leg THIS BUILD answers, in reply
/// order.
///
/// # The question this exists to answer
///
/// A consumer asked (2026-09-07) how to tell, from the wire alone, which admin
/// keys a node answers — because the answer is a property of the node's BUILD and
/// six `#[cfg]`s move it. Measured at the time, live, on a wildcard GET: an
/// `adminspace-core`-only build replies 2 keys, and one with metrics +
/// introspection + plugins replies 3 (the extra being `metrics`; the other two
/// legs fan out per item and a node with no declarations and no plugins produces
/// none). Nothing on the wire said the difference was the build rather than the
/// node's state, and nothing said what the missing keys would have been.
///
/// # Router legs
///
/// The `linkstate` / `route` legs live in [`answer_router_admin_query`], a
/// different function with a different host. They are declared here anyway,
/// because a host that holds a graph calls BOTH answerers for one GET (see the
/// router-hat adminspace integration test) and a consumer sees one surface, not
/// two. The role predicates are upstream's: `linkstate/<region>` for a peer and
/// a router, whose hats hold a graph, and `route/successor/**` for a router
/// alone.
///
/// S9b — the list is produced by [`visit_admin_legs`], which writes each key into
/// a buffer its caller supplies and hands it over; this is that visitor called over
/// `String`s, collected. The manifest document ([`write_admin_surface_json`]) is the
/// same visitor over a fixed buffer, so the owned list and the written document
/// cannot disagree about which legs exist.
#[cfg(feature = "alloc")]
pub fn admin_legs(zid_hex: &str, whatami: &str) -> Vec<AdminLeg> {
    let mut legs = Vec::new();
    let mut key = String::new();
    // A `String` key buffer never refuses, so the visit cannot end early.
    let _ = visit_admin_legs(
        &mut key,
        zid_hex,
        whatami,
        &mut |key, encoding, cardinality| {
            let mut name = String::new();
            encoding.write_name(&mut name);
            legs.push(AdminLeg {
                key: String::from(key),
                // Rendered through the encoding SSOT from the same parts the reply
                // uses, not captured once as a constant.
                encoding: name,
                cardinality,
            });
        },
    );
    legs
}

/// Every admin leg THIS BUILD answers, in reply order, one call of `visit` per leg
/// with the leg's key (written into `key`), its encoding and its cardinality.
///
/// The one place the list of legs is written: `admin_legs` collects it and
/// [`write_admin_surface_json`] writes it as the manifest document. `key` is the
/// caller's buffer, reset before each leg, so a node with no allocator passes a
/// fixed one; a key that does not fit it ends the visit with that buffer's
/// [`Overflow`], having visited the legs before it, because a manifest that
/// silently left a leg out would be the ambiguity it exists to remove.
pub fn visit_admin_legs<K: AdminBuffer>(
    key: &mut K,
    zid_hex: &str,
    whatami: &str,
    visit: &mut dyn FnMut(&str, AdminLegEncoding, AdminLegCardinality),
) -> Result<(), Overflow> {
    /// One leg: build its key in `key`, then visit it.
    fn leg<K: AdminBuffer>(
        key: &mut K,
        visit: &mut dyn FnMut(&str, AdminLegEncoding, AdminLegCardinality),
        encoding: AdminLegEncoding,
        cardinality: AdminLegCardinality,
        build: impl FnOnce(&mut K),
    ) -> Result<(), Overflow> {
        key.reset();
        build(key);
        visit(key.contents()?, encoding, cardinality);
        Ok(())
    }

    use AdminLegCardinality::Single;
    use AdminLegEncoding::Json;
    // `local_data` — ungated, the one leg every adminspace build answers.
    leg(key, visit, Json, Single, |k| {
        write_admin_root_key(k, zid_hex, whatami)
    })?;
    #[cfg(feature = "adminspace-metrics")]
    // The encoding a GET that states no parameter is answered in.
    #[cfg(feature = "adminspace-metrics")]
    leg(key, visit, metrics_encoding_for(None), Single, |k| {
        write_admin_leg_key(k, zid_hex, whatami, "metrics")
    })?;
    leg(key, visit, Json, Single, |k| {
        write_admin_leg_key(k, zid_hex, whatami, "config")
    })?;
    // R2691 — DERIVED from the kind set, not listed. A literal here was a second
    // place the variant set lived, and the gate that compares this manifest to the
    // answerer could not catch an omission: its population is the fixture, so a
    // kind nothing exercises is vacuous in both directions.
    #[cfg(feature = "adminspace-introspection-handlers")]
    for kind in AdminEntityKind::ALL {
        leg(key, visit, Json, AdminLegCardinality::PerItem, |k| {
            write_admin_entity_key(k, zid_hex, whatami, kind.as_str(), "**")
        })?;
    }
    #[cfg(feature = "adminspace-plugins-handlers")]
    {
        leg(key, visit, Json, AdminLegCardinality::PerItem, |k| {
            write_admin_plugin_key(k, zid_hex, whatami, "*")
        })?;
        leg(
            key,
            visit,
            AdminLegEncoding::Text,
            AdminLegCardinality::PerItem,
            |k| write_admin_plugin_status_path_key(k, zid_hex, whatami, "*"),
        )?;
        leg(key, visit, Json, AdminLegCardinality::PerItem, |k| {
            write_admin_plugin_status_root_key(k, zid_hex, whatami, "*");
            k.push_str("/**");
        })?;
    }
    // The surface document itself. Listed because a leg a consumer can GET and
    // cannot find in the manifest is exactly the ambiguity this document exists to
    // remove — including when that leg is this one.
    leg(key, visit, Json, Single, |k| {
        write_admin_leg_key(
            k,
            zid_hex,
            whatami,
            wz_session_core::wz_root::ADMIN_SURFACE_LEG,
        )
    })?;
    // `linkstate/<region>`: one leg per region of a peer or a router hat, so a
    // peer lists it as a router does (`fn linkstate_data`, which filters the hats
    // on `is_peer() || is_router()`). The successor routes are the router hats'
    // alone (`fn route_successor`).
    #[cfg(feature = "adminspace-router-linkstate")]
    if whatami == "router" || whatami == "peer" {
        leg(
            key,
            visit,
            AdminLegEncoding::Text,
            AdminLegCardinality::PerItem,
            |k| write_admin_linkstate_key(k, zid_hex, whatami, "*"),
        )?;
    }
    #[cfg(feature = "adminspace-router-linkstate")]
    if whatami == "router" {
        leg(key, visit, Json, AdminLegCardinality::PerItem, |k| {
            write_admin_leg_key(k, zid_hex, whatami, "route/successor/**")
        })?;
    }
    // `zext/limits/<plane>`: one leg per plane of the router tables, which a peer's node holds as
    // a router's does; a node whose session holds none answers none.
    #[cfg(feature = "adminspace-router-linkstate")]
    if whatami == "router" || whatami == "peer" {
        leg(key, visit, Json, AdminLegCardinality::PerItem, |k| {
            write_admin_table_limits_key(k, zid_hex, whatami, "*")
        })?;
    }
    Ok(())
}

/// R2413 (open-debt item 676) — the root document fields this build emits as
/// `null` BECAUSE IT DOES NOT SPEAK THEM, as dotted paths (`[]` = "every element
/// of this array").
///
/// # The third question, and why the other two cannot answer it
///
/// The consumer's sharpest ask: seeing `"plugins":null` in `local_data`, is that
/// "this node has no plugins" or "this build does not report plugins"? Measured
/// live on 2026-09-07: an `adminspace-core`-only build emits `"plugins":null`, and
/// one with `adminspace-plugins-handlers` and no started plugin emits
/// `"plugins":{}`. So the bytes DO discriminate today — and nothing declared it,
/// nothing gated it, and a consumer could only learn it by reading this tree.
/// `admin_legs` cannot say it either: `plugins` is a FIELD of a leg that is in
/// the list both ways.
///
/// This is the same hole `wz-capture`'s `doc_revision::planes` fills for the
/// census document (R2180, open-debt item 554), and it is filled the same way — by
/// DECLARING, in the document, which `null`s are the library's silence.
///
/// # What is left is a build fact
///
/// `plugins` is `null` only on a build without the handlers, and it is listed
/// then because a consumer cannot otherwise tell that silence from "no plugin
/// started". It means "do not wait for this".
///
/// §5.23 `adminspace-core` — `metadata` used to be named here as a PERMANENT
/// silence, `null` in every build. It left for the reason `weight` did below:
/// the config reader now carries the key and every host serves it, so a `null`
/// there is the answer "this node's config set no metadata", which is upstream's
/// answer for that config too. The surface revision moved 2 -> 3 with it.
///
/// R2637 — `sessions[].weight` used to be named here as a third, permanent
/// silence. It is no longer silent: a router fills it from its own `links_info`,
/// and where it is `null` that is an ANSWER ("no weighted link to this peer"),
/// which is what the pin reports too. A consumer SHOULD wait for it.
///
/// S9b — a static slice, not a `Vec`: the list is a constant of the build, and a
/// node with no allocator writes it into its manifest without making one.
pub fn admin_unspoken_fields() -> &'static [&'static str] {
    // R2637 — SPELLED OUT PER BUILD rather than accumulated with pushes. The
    // accumulator earned its keep while this list had two conditional members;
    // with `sessions[].weight` gone only `plugins` is conditional, so a build
    // that speaks plugins pushed NOTHING and the `mut` became dead — caught by
    // gate 2h on the `adminspace-plugins-handlers` combination, which a default
    // or `adminspace-core`-only build never reaches.
    //
    // ⛔ Deliberately NOT silenced with `allow(unused_mut)`: the warning was
    // correct, and the shape (start from a base, add to it) is simply the wrong
    // one for a list with a single conditional entry. Two literals say the same
    // thing and say it in full.
    //
    // §5.23 `adminspace-core` — `metadata` LEFT both literals, so a build that
    // speaks plugins now declares NO silence at all.
    #[cfg(feature = "adminspace-plugins-handlers")]
    let fields: &'static [&'static str] = &[];
    #[cfg(not(feature = "adminspace-plugins-handlers"))]
    let fields: &'static [&'static str] = &["plugins"];
    // `sessions[].weight` LEFT this list, unconditionally, and the reason
    // is semantic rather than a feature question. Once the field can be filled, a
    // `null` weight means "this node holds no weighted link to that peer" — which
    // is upstream's answer too, since a transport absent from `links_info` renders
    // `null`. That is an ANSWER, and this list names SILENCES.
    //
    // ⚠ NOT gated the way `plugins` above is, and the difference is measured: a
    // feature flag changes whether `plugins` is `null` or `{}`, while no flag
    // changes whether a given session's weight is null. A cfg-gated entry would
    // desynchronise from the emitted document the moment a session reported no
    // weighted link — which is exactly what
    // `unspoken_names_exactly_the_nulls_the_root_document_emits` grades, since it
    // reads the DOCUMENT rather than the cfgs used to write it.
    fields
}

/// What a `null` at one path of the root document (`local_data`) means.
///
/// `unspoken` ([`admin_unspoken_fields`]) answers one question about a `null`:
/// is it the build's silence? A consumer that met a `null` the list does not
/// name could only infer that it was an answer, and could not tell which
/// answer, so every key had to be read in this crate's source again, and a new
/// key could not be read by a rule. This is the rule: every path at which this
/// build can write `null` is declared with one meaning, and the meanings are
/// of two kinds ([`Self::is_silence`]).
///
/// - A SILENCE is the build's: the node never says this value, and asking it
///   again does not change that. Only a different build does.
/// - An ANSWER is the node's: it has nothing to report at this path now, and a
///   change of its config or of its links can change that.
///
/// The words are the document's (`reason`), the kind is written beside them
/// (`null_is`), so a consumer that meets a word it does not know still knows
/// which kind of `null` it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AdminNullMeaning {
    /// `feature_off` — a silence: this build was made without the switch that
    /// writes the value (`plugins` without `adminspace-plugins-handlers`).
    FeatureOff,
    /// `config_unset` — an answer: the node's config sets no value at this key
    /// (`metadata`), which is upstream's value for the same config.
    ConfigUnset,
    /// `no_weighted_link` — an answer: the node holds no weighted link to this
    /// session's peer (`sessions[].weight`).
    NoWeightedLink,
    /// `not_advertised` — an answer: that end of the link advertised no weight,
    /// which is not the same as advertising the default
    /// (`sessions[].weight.dst_weight`, `sessions[].weight.src_weight`).
    NotAdvertised,
}

impl AdminNullMeaning {
    /// Every meaning, in declaration order.
    pub const ALL: [Self; 4] = [
        Self::FeatureOff,
        Self::ConfigUnset,
        Self::NoWeightedLink,
        Self::NotAdvertised,
    ];

    /// The document's `reason` word.
    pub const fn word(self) -> &'static str {
        match self {
            Self::FeatureOff => "feature_off",
            Self::ConfigUnset => "config_unset",
            Self::NoWeightedLink => "no_weighted_link",
            Self::NotAdvertised => "not_advertised",
        }
    }

    /// Whether the `null` is the build's silence rather than the node's answer.
    pub const fn is_silence(self) -> bool {
        matches!(self, Self::FeatureOff)
    }

    /// The document's `null_is` word: `silence` or `answer`.
    pub const fn kind_word(self) -> &'static str {
        if self.is_silence() {
            "silence"
        } else {
            "answer"
        }
    }
}

/// One path of the root document at which this build can write `null`, and
/// what that `null` means. Paths are written as in [`admin_unspoken_fields`]:
/// dotted, `[]` for every element of an array.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AdminNullable {
    /// The dotted path.
    pub path: &'static str,
    /// What a `null` there means.
    pub meaning: AdminNullMeaning,
}

/// Every path of the root document at which THIS build can write `null`, in
/// the order the document writes them, each with its one meaning.
///
/// Complete by test, not by care: `nulls_declares_every_null_the_root_document_can_emit`
/// builds the document with each optional value present and absent and
/// requires the paths it saw `null` to be exactly these, and
/// `unspoken_is_the_silences_of_nulls` requires [`admin_unspoken_fields`] to be
/// the silences here. A key that starts to be written `null` therefore cannot
/// land without a meaning.
///
/// The paths are the document's own; a `null` INSIDE the value of `metadata`
/// is the config's content, not a path of this document.
pub fn admin_nullable_fields() -> &'static [AdminNullable] {
    use AdminNullMeaning::{ConfigUnset, NoWeightedLink, NotAdvertised};
    const fn at(path: &'static str, meaning: AdminNullMeaning) -> AdminNullable {
        AdminNullable { path, meaning }
    }
    // Spelled out per build for the reason `admin_unspoken_fields` is: only
    // `plugins` depends on the build, and two literals say so in full.
    #[cfg(feature = "adminspace-plugins-handlers")]
    const FIELDS: &[AdminNullable] = &[
        at("metadata", ConfigUnset),
        at("sessions[].weight", NoWeightedLink),
        at("sessions[].weight.dst_weight", NotAdvertised),
        at("sessions[].weight.src_weight", NotAdvertised),
    ];
    #[cfg(not(feature = "adminspace-plugins-handlers"))]
    const FIELDS: &[AdminNullable] = &[
        at("metadata", ConfigUnset),
        at("plugins", AdminNullMeaning::FeatureOff),
        at("sessions[].weight", NoWeightedLink),
        at("sessions[].weight.dst_weight", NotAdvertised),
        at("sessions[].weight.src_weight", NotAdvertised),
    ];
    FIELDS
}

/// Where the links of one session are presented in the root document, the surface
/// document's `links_at`, as a path in the notation of `nulls`: one `sessions[]`
/// row per session, and each link of that session one element of the row's `links`
/// array, with its own `src` and `dst`. `links` is the only field of the row that
/// gathers more than one link; every other field is the session's. Whether a row can
/// hold more than one link is `aggregated_links`, a fact of the build.
pub const ADMIN_SESSION_LINKS_AT: &str = "sessions[].links";

/// What a GET this node's read permission refuses is answered with, the surface
/// document's `read_denied`: `final_only`, the terminating Final and nothing before
/// it, neither a reply nor an error reply. It is the answer a GET that reaches no
/// admin key gets too, and the one a GET to a node without an admin space or to no
/// node at all ends with, so a consumer that receives only the Final cannot tell
/// these apart from the wire; the module documentation says where presence is read
/// from instead.
///
/// Both answerers return before their first leg when `read` is false
/// ([`AdminAnswerOutcome::DeniedRead`]), and the dispatch still ends the query, as
/// upstream ends a denied GET with a bare Final (`zenoh/src/net/runtime/adminspace.rs`
/// @ `permissions().read`). No feature of this crate changes that. Whether a node can
/// be told to deny is its host's read gate, which this document cannot see; a
/// consumer reading it was not denied the GET that served it.
pub const ADMIN_READ_DENIED: &str = "final_only";

/// The config paths a write this build decodes may name, the surface document's
/// `config_write.keys`.
///
/// With a heap, `**`: any path, which the host places against the keys it can change
/// at run time and refuses by name when it cannot (`parse_admin_config_write`, a
/// heap build's, decodes the path and leaves the placing to the host). Without one, the write
/// surface is the `admin_connect` module's, which carries `connect/endpoints` alone.
/// Without either, a write decodes to nothing and the list is empty.
pub fn admin_config_write_keys() -> &'static [&'static str] {
    #[cfg(feature = "alloc")]
    const KEYS: &[&str] = &["**"];
    #[cfg(all(not(feature = "alloc"), feature = "adminspace-write"))]
    const KEYS: &[&str] = &[crate::admin_connect::CONNECT_ENDPOINTS_SUBKEY];
    #[cfg(not(any(feature = "alloc", feature = "adminspace-write")))]
    const KEYS: &[&str] = &[];
    KEYS
}

/// wz's own action sub-keys of the config space a write this build decodes, the
/// surface document's `config_write.actions`, in [`ADMIN_CONFIG_WRITE_ACTIONS`]'
/// order.
///
/// Spelled per build for the reason [`admin_unspoken_fields`] is: the storage and
/// volume arms of `parse_admin_config_write` (a heap build's) are compiled under
/// `adminspace-config-hotreload` alone, and a name whose arm is compiled out decodes
/// as an unknown key. A node with no heap decodes no action.
pub fn admin_config_write_actions() -> &'static [&'static str] {
    #[cfg(feature = "adminspace-config-hotreload")]
    const ACTIONS: &[&str] = ADMIN_CONFIG_WRITE_ACTIONS;
    #[cfg(all(feature = "alloc", not(feature = "adminspace-config-hotreload")))]
    const ACTIONS: &[&str] = &["acl-deny", "connect-add", "admin-read"];
    #[cfg(not(feature = "alloc"))]
    const ACTIONS: &[&str] = &[];
    ACTIONS
}

/// What a write to a config path does on this build: the surface document's
/// `config_write.put`, `config_write.del` and `config_write.applies`.
///
/// A PUT is `replace`: the value it carries becomes the whole value of the one key
/// it names and is never merged into the value before it. The heap decoder hands
/// the payload over whole (`AdminConfigWrite::SetKey`), and the `admin_connect`
/// decoder hands over a complete list (`ConnectWriteOutcome::Replace`). A DEL is
/// `default`: the key returns to its default (`AdminConfigWrite::RemoveKey`, which
/// the host applies as the schema default; `ConnectWriteOutcome::Remove`, the empty
/// list). `applies` is `on_arrival`: each write is decided alone when it arrives,
/// into one complete verdict with nothing staged for a later write to finish, and
/// the hosts of this workspace (`apply_admin_config_write`, `ConnectControl::apply`)
/// put it in place within the handling of that write, so the next `config` read
/// serves it. What the node does next with the changed value (a dial, a re-read) is
/// the business of that value's consumer.
///
/// These words describe a write to a config path (`config_write.keys`). A wz action
/// sub-key (`config_write.actions`) performs its action instead of holding a value,
/// and a DEL of one is refused. A build with neither decoder decides no write, and
/// every word is `none`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AdminConfigWriteEffect {
    /// What a PUT does to the key it names.
    pub put: &'static str,
    /// What a DEL does to the key it names.
    pub del: &'static str,
    /// When a decided write is in place.
    pub applies: &'static str,
}

/// The [`AdminConfigWriteEffect`] of this build.
pub fn admin_config_write_effect() -> AdminConfigWriteEffect {
    #[cfg(any(feature = "alloc", feature = "adminspace-write"))]
    const EFFECT: AdminConfigWriteEffect = AdminConfigWriteEffect {
        put: "replace",
        del: "default",
        applies: "on_arrival",
    };
    #[cfg(not(any(feature = "alloc", feature = "adminspace-write")))]
    const EFFECT: AdminConfigWriteEffect = AdminConfigWriteEffect {
        put: "none",
        del: "none",
        applies: "none",
    };
    EFFECT
}

/// R2413 (open-debt item 676) — the adminspace surface document: the body this
/// node replies under [`admin_surface_key`].
///
/// ```json
/// {"revision":3,
///  "legs":[{"key":"@/<zid>/peer","encoding":"application/json","cardinality":"single"}, …],
///  "unspoken":["plugins"],
///  "nulls":[{"path":"metadata","null_is":"answer","reason":"config_unset"},
///           {"path":"plugins","null_is":"silence","reason":"feature_off"}, …],
///  "read_denied":"final_only",
///  "config_write":{"permit_default":false,"reply":"none","keys":["**"],
///                  "actions":["acl-deny","connect-add","admin-read"],
///                  "put":"replace","del":"default","applies":"on_arrival"},
///  "aggregated_links":false,
///  "links_at":"sessions[].links"}
/// ```
///
/// The keys after `nulls` declare what the legs cannot show a consumer that was
/// answered: what a GET the node's read permission refuses gets
/// ([`ADMIN_READ_DENIED`]); what a write to `<root>/config/**` can do on this build,
/// that is, whether it is refused unless the node's config grants writes
/// (`permit_default`, upstream's `permissions.write` default), which config paths
/// ([`admin_config_write_keys`]) and wz action sub-keys
/// ([`admin_config_write_actions`]) it decodes, what a PUT and a DEL do to the key
/// they name and when that is in place ([`admin_config_write_effect`]), and that no
/// reply answers it, applied or refused (`reply`); and how the links of one session
/// are presented: whether a `sessions[]` row's `links` can hold more than one link
/// of one session ([`wz_session_core::link::SESSION_LINKS_AGGREGATE`]) and where in
/// the root document they are ([`ADMIN_SESSION_LINKS_AT`]). The legs list one node's
/// answers, and these are the build's answers to questions no leg is asked.
/// Whether the node's host subscribes to its config space or consults its read
/// permission at all is the host's build, which this document cannot see. They
/// came without moving `revision`, as `nulls` did: a consumer of the shape before
/// them reads every key it knew the same way.
///
/// A refused write is answered the way an applied one is, with no reply: a PUT and
/// a DEL have no reply on the wire. The refusal (the permit, a key outside this
/// node's config space, a value the decoder cannot use, a key the host cannot
/// change) is logged at the node, and the writer learns what was applied by reading
/// the `config` leg back.
///
/// What the document cannot declare is why a GET got no reply at all: a denied
/// read, a node without an admin space and an absent node look the same to the
/// querier, and the module documentation says where presence is read from.
///
/// `nulls` ([`admin_nullable_fields`]) names EVERY path of the root document at
/// which this build can write `null`, with what that `null` means: `null_is` is
/// `silence` (the build never says it) or `answer` (the node has nothing there
/// now), and `reason` is the word for which ([`AdminNullMeaning`]). A path the
/// list does not name is never `null` in this build. `unspoken` is the
/// `silence` entries' paths, kept for a consumer that read it first. `nulls`
/// came after `unspoken` without moving `revision`: a consumer of the shape
/// without it reads every key it knew the same way, and a consumer that finds
/// the key has the whole declaration.
///
/// `revision` is the document's own contract number, the convention
/// `wz-capture`'s `doc_revision` established for the dissect-side self-reports: it
/// moves when a consumer that parsed the previous shape would misread this one,
/// and NOT when a leg appears or disappears — that is what the document is FOR,
/// and a revision that moved with the feature flags would tell a consumer to
/// re-audit on every build.
///
/// # Resolving a key that two rows match — the MOST LITERAL row wins
///
/// Two rows can match one key, and exactly one pair does so today: the reserved
/// `status/plugins/<id>/__path__` leaf is `text/plain` while the plugin's own
/// status leaves beside it are JSON, so the rows are
/// `…/status/plugins/*/__path__` and `…/status/plugins/*/**`. A keyexpr cannot
/// say "every leaf EXCEPT `__path__`", so the overlap is not removable by naming
/// — it is resolved by a stated rule instead: **the matching row with the most
/// non-wildcard chunks describes the reply.** That is the discipline a keyexpr
/// consumer already applies to overlapping subscriptions, and
/// `the_manifest_describes_exactly_the_legs_this_build_answers` enforces both
/// halves of it — that the rule picks a row, and that no two rows tie.
///
/// Merging the two into one row was the alternative and it loses the encoding
/// axis, which is question two of the three this document exists to answer.
#[cfg(feature = "alloc")]
pub fn admin_surface_json(zid_hex: &str, whatami: &str) -> String {
    let mut out = String::new();
    let mut key = String::new();
    // `String` sinks never refuse, so the write cannot end early.
    let _ = write_admin_surface_json(&mut out, &mut key, zid_hex, whatami);
    out
}

/// `admin_surface_json` written into any sink, with the buffer the leg keys are
/// assembled in supplied by the caller: the manifest of a node with no allocator.
///
/// `Err` only when a LEG KEY does not fit `key` ([`visit_admin_legs`]); the
/// document is then not complete and must not be sent. A refusal of `out` itself is
/// `out`'s to report, as for every writer here.
pub fn write_admin_surface_json<W: TextOut + ?Sized, K: AdminBuffer>(
    mut out: &mut W,
    key: &mut K,
    zid_hex: &str,
    whatami: &str,
) -> Result<(), Overflow> {
    // R2637 — revision 1 -> 2. Moved by this document's OWN rule: it moves "when a
    // consumer that parsed the previous shape would misread this one". A consumer
    // of revision 1 read `sessions[].weight` in `unspoken` and therefore knew the
    // value was permanently `null`; at revision 2 it is an object or a meaningful
    // `null`, so that consumer would misread it. A leg appearing or disappearing
    // still does NOT move it — that is what the document is for.
    //
    // §5.23 `adminspace-core` — revision 2 -> 3, by the same rule and for the
    // same kind of reason: a consumer of revision 2 read `metadata` in
    // `unspoken` and knew it was permanently `null`, and it is now the node
    // config's value.
    out.push_str("{\"revision\":3,\"legs\":[");
    let mut first = true;
    visit_admin_legs(
        key,
        zid_hex,
        whatami,
        &mut |leg_key, encoding, cardinality| {
            if !first {
                out.push(',');
            }
            first = false;
            out.push_str("{\"key\":");
            push_json_str(leg_key, &mut out);
            out.push_str(",\"encoding\":\"");
            // The media type is written through the escaper piece by piece, so it
            // needs no buffer of its own: `"` + name + `"`, escaped as one string.
            encoding.write_name(&mut wz_session_core::json::JsonStringBody(&mut out));
            out.push_str("\",\"cardinality\":");
            push_json_str(cardinality.as_str(), &mut out);
            out.push('}');
        },
    )?;
    out.push_str("],\"unspoken\":");
    wz_session_core::json::push_str_array(admin_unspoken_fields(), &mut out);
    out.push_str(",\"nulls\":[");
    for (i, nullable) in admin_nullable_fields().iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        out.push_str("{\"path\":");
        push_json_str(nullable.path, &mut out);
        out.push_str(",\"null_is\":");
        push_json_str(nullable.meaning.kind_word(), &mut out);
        out.push_str(",\"reason\":");
        push_json_str(nullable.meaning.word(), &mut out);
        out.push('}');
    }
    out.push_str("],\"read_denied\":");
    push_json_str(ADMIN_READ_DENIED, &mut out);
    // A write is a Put or a Del, and neither has a reply on the wire, applied or
    // refused: the writer learns what was applied by reading the `config` leg back.
    out.push_str(",\"config_write\":{\"permit_default\":");
    out.push_str(json_bool(AdminSpacePermissions::default().write));
    out.push_str(",\"reply\":\"none\",\"keys\":");
    wz_session_core::json::push_str_array(admin_config_write_keys(), &mut out);
    out.push_str(",\"actions\":");
    wz_session_core::json::push_str_array(admin_config_write_actions(), &mut out);
    let effect = admin_config_write_effect();
    out.push_str(",\"put\":");
    push_json_str(effect.put, &mut out);
    out.push_str(",\"del\":");
    push_json_str(effect.del, &mut out);
    out.push_str(",\"applies\":");
    push_json_str(effect.applies, &mut out);
    out.push_str("},\"aggregated_links\":");
    out.push_str(json_bool(wz_session_core::link::SESSION_LINKS_AGGREGATE));
    out.push_str(",\"links_at\":");
    push_json_str(ADMIN_SESSION_LINKS_AT, &mut out);
    out.push('}');
    Ok(())
}

/// A JSON boolean literal.
fn json_bool(value: bool) -> &'static str {
    if value {
        "true"
    } else {
        "false"
    }
}

/// The declaring-node buckets for an admin introspection entry — the wz analogue of
/// zenoh's `hat::Sources`
/// (`zenoh/src/net/routing/hat/mod.rs` @ `struct Sources`), which is the JSON
/// body BOTH
/// the `subscribers_data` and `queryables_data` handlers serialize
/// (`serde_json::to_string(&sub.1)`, zenoh `adminspace.rs:793,843`). zids are in
/// zenoh `ZenohId` Display (hex) form. Serialized field order matches zenoh's serde
/// derive: `routers`, `peers`, `clients`.
#[cfg(feature = "alloc")]
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct AdminSources {
    /// Router nodes that declared the entity (empty for a plain peer's peer-tier
    /// interest table).
    pub routers: Vec<String>,
    /// Peer nodes that declared the entity (self + mesh peers, for a peer-tier table).
    pub peers: Vec<String>,
    /// Client nodes that declared the entity.
    pub clients: Vec<String>,
}

// Only the introspection reply block consumes `to_json`; gated so a build without the
// feature (where `AdminSources` still compiles inside the always-present
// `AdminDeclaration`) does not carry it as dead code.
#[cfg(feature = "adminspace-introspection-handlers")]
impl AdminSources {
    /// Zenoh's `Sources` JSON: `{"routers":[..],"peers":[..],"clients":[..]}` (serde
    /// field order), each bucket a JSON array of hex-zid strings. Built via the same
    /// `json::push_str_array` SSOT [`AdminLocalData::to_json`] uses (quote + escape).
    fn write_json<W: TextOut + ?Sized>(&self, mut out: &mut W) {
        out.push_str("{\"routers\":");
        wz_session_core::json::push_str_array(&self.routers, &mut out);
        out.push_str(",\"peers\":");
        wz_session_core::json::push_str_array(&self.peers, &mut out);
        out.push_str(",\"clients\":");
        wz_session_core::json::push_str_array(&self.clients, &mut out);
        out.push('}');
    }
}

/// The kind of a per-entity admin introspection [`AdminDeclaration`].
///
/// One variant per handler upstream registers through its shared per-entity
/// helper — `zenoh/src/net/runtime/adminspace.rs` @ `fn resources_data`, reached
/// from `subscriber`, `publisher`, `queryable`, `querier` and `token`. The set is
/// upstream's, not a wz choice, which is why `AdminEntityKind::ALL` (under
/// `adminspace-introspection-handlers`, a plain span so a build without it documents
/// cleanly) can be the population every surface derives from.
/// ⚠ `Ord` IS DERIVED, and an earlier comment on the one consumer that needed it
/// argued against exactly that — "making it `Ord` would widen a `wz-session-core`
/// public type for one consumer's map key". R2691 overturned that on evidence.
/// Avoiding the widening bought a private ordinal table in ANOTHER crate, which
/// is a second copy of this variant set: it went stale the moment three variants
/// landed, broke the build in a feature combination only one gate compiles, and
/// the derivation that replaced it put a runtime panic behind an invariant no
/// compiler enforces. Deriving `Ord` on a fieldless enum is a trait impl, not a
/// representation change, and the order it gives IS this declaration order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum AdminEntityKind {
    /// `@/<zid>/<whatami>/subscriber/<keyexpr>`.
    Subscriber,
    /// `@/<zid>/<whatami>/publisher/<keyexpr>`.
    ///
    /// Upstream does not read a publisher table — there is none. It reads each
    /// face's declared INTERESTS and keeps the ones asking about subscribers
    /// (`zenoh/src/net/routing/hat/peer/pubsub.rs` @ `fn sourced_publishers`):
    /// a face that wants to know
    /// who subscribes is publishing.
    Publisher,
    /// `@/<zid>/<whatami>/queryable/<keyexpr>`.
    Queryable,
    /// `@/<zid>/<whatami>/querier/<keyexpr>`.
    ///
    /// The querier twin of [`Self::Publisher`], from the same interest tables
    /// filtered on the queryable option instead.
    Querier,
    /// `@/<zid>/<whatami>/token/<keyexpr>`.
    ///
    /// The liveliness-token leg. Unlike publisher/querier, EVERY upstream hat
    /// enumerates this one, so no host is excused from it by its role.
    Token,
}

#[cfg(feature = "adminspace-introspection-handlers")]
impl AdminEntityKind {
    /// Every kind, as the population a surface derives from instead of listing.
    ///
    /// ## Why this exists rather than each site spelling its own list
    ///
    /// Two surfaces have to agree with the answerer about which kinds exist: the
    /// [`admin_legs`] manifest, which tells a consumer what this node answers,
    /// and the fixture that feeds the manifest-versus-answerer gate. Both used to
    /// carry their own literal `[Subscriber, Queryable]`.
    ///
    /// That gate RUNS the answerer and compares both directions, which is what
    /// makes it strong — but its input is the fixture, and its own comment says
    /// so: the fixture supplies an item per per-item leg precisely so that
    /// "declared but never observed" means the declaration is wrong rather than
    /// the fixture being thin. So a kind added to this enum and to neither list
    /// produced no reply to compare and no leg to miss: the gate stayed green
    /// while the manifest under-reported, and the manifest is the document a
    /// consumer reads to learn what is answerable (open-debt 676 exists because
    /// one consumer had never received a live reply and was reading this tree's
    /// tests instead).
    ///
    /// Deriving both from here makes that invariant hold by CONSTRUCTION. Adding
    /// a variant now reaches the manifest and the gate's population without
    /// anyone remembering to go there.
    ///
    /// ⚠ WHAT THIS DOES NOT DO, stated rather than implied: this array is itself
    /// written by hand, and stable Rust cannot prove a `const` slice names every
    /// variant. What stands in for that proof is `as_str` directly below
    /// — an EXHAUSTIVE match, so a new variant fails to compile until it is given
    /// an arm, which drags the author into this very block where the array is the
    /// preceding item. That is a prompt at the right moment, and nothing more.
    ///
    /// ⛔ In particular, NO TEST HERE GUARDS THIS ARRAY'S COMPLETENESS, and one
    /// that looked like it would does not: a variant absent from `ALL` is absent
    /// from every population derived from `ALL`, so a check that iterates `ALL`
    /// cannot miss it — it never sees it. A guard would have to enumerate the
    /// variants independently, which is the thing stable Rust will not give.
    /// Left as it is, named, rather than papered over with a check that reads
    /// like cover and is not.
    pub const ALL: &'static [AdminEntityKind] = &[
        AdminEntityKind::Subscriber,
        AdminEntityKind::Publisher,
        AdminEntityKind::Queryable,
        AdminEntityKind::Querier,
        AdminEntityKind::Token,
    ];

    /// The key chunk this kind occupies: `@/<zid>/<whatami>/<HERE>/<keyexpr>`.
    fn as_str(self) -> &'static str {
        match self {
            AdminEntityKind::Subscriber => "subscriber",
            AdminEntityKind::Publisher => "publisher",
            AdminEntityKind::Queryable => "queryable",
            AdminEntityKind::Querier => "querier",
            AdminEntityKind::Token => "token",
        }
    }
}

/// One declared entity the per-entity admin introspection handlers reply for
/// (§5.23 `adminspace-introspection-handlers`) — the wz analogue of a
/// `subscribers_data` / `queryables_data` loop item (zenoh
/// `zenoh/src/net/runtime/adminspace.rs` @ `fn subscribers_data` and
/// @ `fn queryables_data`). Keyed `@/<zid>/<whatami>/<kind>/<keyexpr>`,
/// body the entity's [`AdminSources`] (`{routers,peers,clients}`) — the SAME
/// `Sources` body zenoh serializes for both kinds. ALWAYS compiled (like
/// [`AdminSession`]) so [`answer_admin_query`]'s slice parameter is signature-stable
/// across the feature toggle; only the reply BLOCK that consumes it is `#[cfg]`-gated.
///
/// PUBLISHER / QUERIER are deliberately ABSENT: wz maintains no publisher or querier
/// table (`declare_publisher` / `declare_querier` return pure send/get handles with
/// no wire record — `session/mod.rs:2196`), and zenoh's `publishers_data` /
/// `queriers_data` loop over an empty table emits NOTHING, so omitting these is
/// byte-identical to zenoh running with no declared publishers.
#[cfg(feature = "alloc")]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AdminDeclaration {
    /// Whether this is a subscriber or a queryable entry.
    pub kind: AdminEntityKind,
    /// The entity's declared keyexpr (may itself contain wildcards, e.g. `demo/**`).
    pub keyexpr: String,
    /// The nodes that declared this keyexpr (`{routers,peers,clients}`), the reply body.
    pub sources: AdminSources,
}

/// The introspection entries of a node with no allocator: a type with no values, so the
/// `&[AdminDeclaration]` the answerer takes is always the empty slice. An entry owns
/// its keyexpr and its source lists, which is the heap profile's, and the legs that
/// read them (`adminspace-introspection-handlers`) need the heap.
#[cfg(not(feature = "alloc"))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AdminDeclaration {}

/// The per-entity admin introspection key `@/<zid>/<whatami>/<kind>/<pattern>`
/// (`kind` = `subscriber` / `queryable`), zenoh `adminspace.rs:786`. `pattern` is
/// the entity's declared (canonical) keyexpr; it may itself contain wildcards (a
/// subscriber on `demo/**` → `@/<zid>/<whatami>/subscriber/demo/**`), which the
/// intersection matcher handles symmetrically. A grammar-invalid pattern yields an
/// ill-formed target that [`keyexpr_match::keyexpr_intersects`] treats as
/// no-match (silently skipped) — wz's no-panic posture, NOT zenoh's
/// `.try_into().unwrap()`.
#[cfg(all(test, feature = "adminspace-introspection-handlers"))]
fn admin_entity_key(zid_hex: &str, whatami: &str, kind: &str, pattern: &str) -> String {
    let mut s = String::new();
    write_admin_entity_key(&mut s, zid_hex, whatami, kind, pattern);
    s
}

/// [`admin_entity_key`] written into any sink.
#[cfg(feature = "adminspace-introspection-handlers")]
fn write_admin_entity_key<W: TextOut + ?Sized>(
    out: &mut W,
    zid_hex: &str,
    whatami: &str,
    kind: &str,
    pattern: &str,
) {
    write_admin_root_key(out, zid_hex, whatami);
    out.push('/');
    out.push_str(kind);
    out.push('/');
    out.push_str(pattern);
}

// R2824 — the two constants, and the membership decision below, moved to the
// no-alloc `admin_config_space` so the MCU's config-write surface decides with
// the same code. Their documentation moved with them.
#[cfg(feature = "alloc")]
use crate::admin_config_space::{
    subkey_in_config_space, ConfigSpaceRefusal, ADMIN_CONFIG_WRITE_PATTERN_TAIL,
};

/// R311y48 (§5.23 Phase 3b) — the admin config-WRITE keyexpr PATTERN
/// `@/<zid>/<whatami>/config/**`. The PATTERN is faithful to zenoh, which declares
/// its write-only config `DeclareSubscriber` on exactly this key
/// (`adminspace.rs:350-353`); a routing peer registers a LOCAL subscriber on it so
/// a remote PUT self-dispatches to its config-write handler (the R311y46 Push-plane
/// twin of the y44 self-query dispatch the config GET uses).
///
/// FIDELITY CAVEAT (R311y50) — only the KEY PATTERN matches zenoh; the SUB-KEY +
/// PAYLOAD shape does NOT (yet). zenoh strips the `@/<zid>/<whatami>/config/`
/// prefix and feeds the remaining JSON-POINTER path + a JSON5 body to
/// `insert_json5` (its ACL lives under `config/access_control`). wz's current
/// handler instead recognizes a single bespoke sub-key `acl-deny` with a BARE
/// keyexpr payload — a deliberate MVP affordance, NOT a json-pointer subset, so it
/// is NOT subsumed by the eventual full json5/json-pointer engine (that engine
/// would parse `config/access_control` + json5, and `acl-deny` would retire or
/// become an explicit non-zenoh alias). The read sibling [`admin_config_key`]
/// (`@/<zid>/<whatami>/config`, single key) is itself beyond-zenoh (zenoh has no
/// config READ).
///
/// ⚠ R2644 — THE CAVEAT ABOVE IS NOW PARTLY FALSE, and it is corrected here
/// rather than deleted because what it predicted is exactly what happened. wz
/// DOES now strip this prefix and feed the remaining path plus a JSON5 body to a
/// keyed write: that is [`AdminConfigWrite::SetKey`], produced for any sub-key
/// carrying `/`. So "the SUB-KEY + PAYLOAD shape does NOT (yet)" holds only for
/// the bespoke sub-keys, not for config key paths.
///
/// Its other two sentences STAND and must not be swept up in the correction:
/// `acl-deny` really is a bare keyexpr payload rather than a json-pointer
/// subset, so it is not subsumed by the keyed write; and it has become the
/// "explicit non-zenoh alias" this caveat foresaw — as has `admin-read`, which
/// names a key the generic path now also carries.
///
/// ⭐ R2661 — THE PATTERN ABOVE IS NOW THIS TYPE, and the type is ONE node's
/// admin config-WRITE keyexpr SPACE, built from the `(zid_hex, whatami)` pair
/// that defines it and holding that single string.
///
/// It answers every question a config-write host has about that space, and it
/// is the only thing that answers them: what to SUBSCRIBE to
/// ([`subscription_pattern`](Self::subscription_pattern)), what CONCRETE key a
/// sub-key has here ([`key_for`](Self::key_for)), and whether an arriving
/// keyexpr belongs to this space and with which sub-key
/// ([`subkey`](Self::subkey)).
///
/// # Why a type, where R311y48..R2393 had two strings
///
/// Until this round a host built TWO `String`s side by side from that same
/// pair: the SUBSCRIPTION pattern `…/config/**` and a STRIP prefix
/// `…/config/`, which [`parse_admin_config_write`] took as a `&str`. They are
/// one fact wearing two shapes and nothing in the types related them, so
/// passing the pattern where the prefix belonged type-checked, compiled, and
/// produced a `strip_prefix` that could never match: every arriving PUT decoded
/// [`AdminConfigWriteOutcome::NotAWrite`], whose handler arm is correctly
/// silent. A host wired that way registers its subscriber, logs that it is
/// hosting it, receives every sample, and applies nothing. `82fd09b2` shipped
/// exactly that, and the round's own unit tests all passed because they pass
/// the prefix as a `const` literal — so not one of them had to DERIVE it.
///
/// R2393 answered that with a round-trip test and a doc comment claiming the
/// pair's single origin made the two shapes "impossible to mismatch". THE CLAIM
/// WAS FALSE: one origin prevents a SPELLING slip, not a TRANSPOSITION, because
/// both shapes were still `String` and a host could still hand over the wrong
/// one. Here the strip prefix is not a value at all — it is a private slice of
/// the one stored pattern — so there is no second string to pass and the
/// transposition has stopped being expressible. The four assertions R2393 made
/// survive as assertions about THIS type, minus its control arm, which is the
/// one thing a type is allowed to take away (see
/// `the_space_is_one_origin_and_round_trips`).
#[cfg(feature = "alloc")]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AdminConfigWriteSpace {
    /// `@/<zid>/<whatami>/config/**`. PRIVATE, and the only field: every other
    /// shape this type hands out is derived from it here rather than built by a
    /// caller.
    ///
    /// ⛔ IT ALWAYS ENDS IN [`ADMIN_CONFIG_WRITE_PATTERN_TAIL`], and
    /// [`Self::prefix`] SUBTRACTS that length without checking. The invariant
    /// holds by construction — [`Self::new`] is the only constructor, it always
    /// appends the tail, and nothing outside it builds this struct — which is
    /// why the derive list above must NOT gain `Default`: a default `String` is
    /// empty, the subtraction underflows, and the panic lands on a path the
    /// wire reaches. The absence of that derive is load-bearing, so it is
    /// stated here rather than left to be inferred from its own absence.
    pattern: String,
}

#[cfg(feature = "alloc")]
impl AdminConfigWriteSpace {
    /// THE constructor — the `(zid_hex, whatami)` pair, which is what a node
    /// knows about itself, and nothing else.
    pub fn new(zid_hex: &str, whatami: &str) -> Self {
        let mut pattern = admin_config_key(zid_hex, whatami);
        pattern.push('/');
        pattern.push_str(ADMIN_CONFIG_WRITE_PATTERN_TAIL);
        Self { pattern }
    }

    /// What a host declares a subscriber on: `@/<zid>/<whatami>/config/**`,
    /// which is the key upstream declares its write-only config
    /// `DeclareSubscriber` on (`adminspace.rs:350-353`).
    pub fn subscription_pattern(&self) -> &str {
        &self.pattern
    }

    /// The concrete keyexpr `sub_key` has in this space — what a CLIENT puts to.
    ///
    /// The inverse of [`subkey`](Self::subkey) for every non-empty, non-wild
    /// `sub_key`, which is the round-trip property R2393's test pinned across
    /// two strings and this type pins across one.
    pub fn key_for(&self, sub_key: &str) -> String {
        let mut s = String::from(self.prefix());
        s.push_str(sub_key);
        s
    }

    /// `@/<zid>/<whatami>/config/` — a slice of [`Self::pattern`], never a
    /// second string, and never leaves this type.
    fn prefix(&self) -> &str {
        &self.pattern[..self.pattern.len() - ADMIN_CONFIG_WRITE_PATTERN_TAIL.len()]
    }

    /// The sub-key `keyexpr` names in this space, or the refusal that stands in
    /// its place.
    ///
    /// # Upstream's three gates, in upstream's order
    ///
    /// `zenoh/src/net/runtime/adminspace.rs` @ `fn send_push_consume` decides
    /// membership in THREE steps after the permission check, not one:
    ///
    /// 1. @ `if !local_config_key.intersects(&key_expr)` — keyexpr SET
    ///    semantics against this node's own `@/<zid>/<whatami>/config/**`. Its
    ///    own NOTE says so: "First use keyexpr set semantics to decide whether
    ///    this PUT/DEL targets this runtime's config space".
    /// 2. @ `match config_format.parse(&key_expr)` — the key must present the
    ///    format `@/${zid:*}/${whatami:*}/config/${key:**}`.
    /// 3. @ `.ok().filter(|key| !key.is_empty())` — the sub-key must be
    ///    non-empty.
    ///
    /// Gate 1 is what wz did NOT have. It compared a CONCRETE literal prefix
    /// with `strip_prefix`, so `@/*/peer/config/batch-size` — an ordinary
    /// wildcard write upstream applies to its own config — was silently
    /// dropped. Set semantics is the fix, and it is [`wz_session_core::keyexpr_match`]'s
    /// existing `keyexpr_intersects`, unconditionally available here
    /// because `adminspace-core` implies `keyexpr-wildcard-double`.
    ///
    /// # Gate 2 is read POSITIONALLY, and that is a DELIBERATE divergence
    ///
    /// Upstream's gate 2 is `KeFormat::parse`, a greedy intersection-based
    /// matcher. MEASURED against the pin rather than inferred: it does not
    /// behave like the format it is parsing. `@/**/peer/config/batch-size`
    /// yields `batch-size` while `@/a1b2/**/config/batch-size` yields the
    /// un-placeable `**/config/batch-size`.
    ///
    /// wz reads the format as WRITTEN. `${zid:*}` and `${whatami:*}` are
    /// ONE-CHUNK specs, so the sub-key begins at chunk
    /// `ADMIN_CONFIG_SPACE_PREFIX_CHUNKS`; `${key:**}` is a `**` spec, so a
    /// WILD sub-key is legitimate and passes through.
    ///
    /// A `**` in one of those one-chunk slots answers
    /// [`AdminConfigWriteOutcome::AmbiguousSpaceAddress`], and the reason is
    /// not taste — THE SUB-KEY IS UNDERDETERMINED. The concrete keys in the
    /// intersection of such a keyexpr with this space have DIFFERENT sub-keys:
    /// `@/**/peer/config/batch-size` covers `@/a1b2/peer/config/batch-size`
    /// (sub-key `batch-size`) and `@/a1b2/peer/config/x/peer/config/batch-size`
    /// (sub-key `x/peer/config/batch-size`) and unboundedly many more, so
    /// upstream's answer is one arbitrary member of that set rather than the
    /// set's answer. On a write plane, applying a key the operator did not name
    /// is worse than applying none, so it is refused and REPORTED.
    ///
    /// THE DIVERGENCE IS COUNTED, one-directional, and confined to that
    /// variant. Over a 360-case cross product of zid / whatami / tail shapes
    /// against `@/a1b2/peer/config/**`, 142 keyexprs pass gate 1; of those, 78
    /// get the identical answer, 42 are refused here while upstream extracts a
    /// WILD key (one containing `*`, which names no config path), and 22 are
    /// refused here while upstream extracts a concrete one. All 22 carry a `**`
    /// in the zid or whatami slot and ALL 22 answer `AmbiguousSpaceAddress`.
    /// There is NO case where wz applies a key upstream does not, and NO case
    /// where wz applies a DIFFERENT key than upstream.
    pub fn subkey<'k>(&self, keyexpr: &'k str) -> Result<&'k str, AdminConfigWriteOutcome> {
        // R2824 — the gates above live in `admin_config_space`, unchanged, so
        // the MCU's no-alloc write surface runs the same ones.
        subkey_in_config_space(&self.pattern, keyexpr).map_err(|refusal| match refusal {
            ConfigSpaceRefusal::NotInSpace => AdminConfigWriteOutcome::NotAWrite,
            ConfigSpaceRefusal::AmbiguousSpaceAddress => {
                AdminConfigWriteOutcome::AmbiguousSpaceAddress
            }
        })
    }
}

/// R311y237 (§5.23 `adminspace-plugins-handlers`) — the per-plugin admin key
/// `@/<zid>/<whatami>/plugins/<id>` (surface B). zenoh's `plugins_data` handler
/// replies each `PluginStatusRec` under `root_key.join(status.id())`
/// (`adminspace.rs:934`); the `id` here is the wz subsystem id (`storage_manager`,
/// `rest`).
#[cfg(feature = "adminspace-plugins-handlers")]
fn write_admin_plugin_key<W: TextOut + ?Sized>(
    out: &mut W,
    zid_hex: &str,
    whatami: &str,
    id: &str,
) {
    write_admin_root_key(out, zid_hex, whatami);
    out.push_str("/plugins/");
    out.push_str(id);
}

/// R311y237 (§5.23 `adminspace-plugins-handlers`) — the per-plugin status-path
/// key `@/<zid>/<whatami>/status/plugins/<id>/__path__` (surface C). zenoh's
/// `plugins_status` handler replies each STARTED plugin's `path()` under this
/// `__path__` leaf as `text/plain` (`adminspace.rs:963-969`).
#[cfg(feature = "adminspace-plugins-handlers")]
fn write_admin_plugin_status_path_key<W: TextOut + ?Sized>(
    out: &mut W,
    zid_hex: &str,
    whatami: &str,
    id: &str,
) {
    write_admin_plugin_status_root_key(out, zid_hex, whatami, id);
    out.push_str("/__path__");
}

/// R311y828 (§5.23 `adminspace-plugins-handlers`) — the per-plugin STATUS ROOT
/// `@/<zid>/<whatami>/status/plugins/<id>`, which is both the parent of the
/// `__path__` leg and the prefix every [`AdminPluginStatusLeaf`] hangs off. zenoh
/// builds the same string once as `plugin_key` and passes it to the plugin's
/// `adminspace_getter` as `plugin_status_key` (`adminspace.rs:961, 987`), which is
/// why the getter's own keys are relative to it.
#[cfg(feature = "adminspace-plugins-handlers")]
fn write_admin_plugin_status_root_key<W: TextOut + ?Sized>(
    out: &mut W,
    zid_hex: &str,
    whatami: &str,
    id: &str,
) {
    write_admin_root_key(out, zid_hex, whatami);
    out.push_str("/status/plugins/");
    out.push_str(id);
}

/// R311y45 (§5.23 Phase 2b) — the node-identity + version + locators + GET
/// permission an [`answer_admin_query`] call needs. The caller (a Session, or a
/// routing peer's forwarder-hosted admin) supplies these; `sessions[]` and
/// `config_json` are passed separately because each host reads them differently
/// (a Session from its one peer + its read-at-open snapshot; a routing peer from
/// its faces + its LIVE shared `WzConfig`).
#[cfg(feature = "alloc")]
pub struct AdminAnswerCtx<'a> {
    /// This node's zid in zenoh hex form.
    pub zid_hex: &'a str,
    /// This node's role string (`WhatAmI::to_str`).
    pub whatami: &'a str,
    /// The embedder-supplied version string.
    pub version: &'a str,
    /// The node's listening locators.
    pub locators: &'a [String],
    /// §5.23 `adminspace-core` — the node config's `metadata` as JSON text,
    /// `"null"` when unset; see [`AdminLocalData::metadata_json`].
    ///
    /// Read by the host off its LIVE config in the same per-GET call as the
    /// permit, because upstream takes it off the live config inside the handler
    /// (`zenoh/src/net/runtime/adminspace.rs` @
    /// `"metadata": context.runtime.config().lock().metadata(),`) — so a
    /// runtime write to the key is visible to the very next GET.
    pub metadata_json: &'a str,
    /// The admin GET permission (zenoh `permissions.read`, `adminspace.rs:457`):
    /// the caller passes `permissions.read` under `adminspace-read`, else `true`,
    /// so the answerer stays feature-toggle-independent (the gate is the value,
    /// not a cfg).
    pub read: bool,
    /// R2843 (`transport-stats`) — this node's stats registry, or `None` when it
    /// has none to report.
    ///
    /// With a registry the metrics leg's body IS the registry's document, build
    /// info included, which is what upstream serves under its own `stats`
    /// feature: `zenoh/src/net/runtime/adminspace.rs` @ `.encode_metrics(`, with
    /// the build-info block alone in the `not(feature = "stats")` arm. Before
    /// R2843 this field held a per-session `TransportStatsReport` whose render
    /// was APPENDED after the build info — the flat 1.5.0 counter block, a shape
    /// the pin no longer writes anywhere.
    ///
    /// The registry carries its own `local_id` / `local_whatami` / version, and
    /// the host builds it from the same node identity it puts in this context;
    /// the answerer does not re-label it.
    ///
    /// Carried on the CONTEXT rather than read inside the answerer because the
    /// answerer is session-independent by contract: a Session passes a registry
    /// of its one transport, and a mesh or storage host passes the registry its
    /// session driver recorded across every transport it held (R2844).
    ///
    /// UNGATED, and deliberately: a `#[cfg]` here would be a cfg-gated pub
    /// struct field, so every one of the five construction sites would need a
    /// matching `#[cfg]` — including `wz-ap-demo`, which has no `transport-stats`
    /// feature of its own and would therefore break the moment feature
    /// unification turned the flag on in `wz-session-core`. The field costs one
    /// `Option` in a build that never fills it.
    pub stats: Option<&'a wz_session_core::stats_registry::StatsRegistry>,
    /// R2859 — the members of every multicast group this node is on, the rows
    /// `local_data` writes after the unicast `sessions` the answerer is passed.
    ///
    /// On the CONTEXT, like [`Self::stats`], because only the host knows which
    /// groups it runs: a router's group faces are its own, and a Session or an
    /// MCU node that holds no multicast transport passes `&[]`, which is its
    /// answer and not a gap.
    pub multicast_peers: &'a [AdminMulticastPeer],
}

/// Stage one admin-space reply, logging a refusal the way upstream logs it.
///
/// Every admin reply goes through `AnswerParts::keyed_encoded_parts`, which can
/// refuse a key the query does not cover, and, on the fixed backing, a reply the
/// session's stage has no room for. The handlers below only reply under a key they
/// have already matched against the query, so a key refusal here is a handler
/// defect rather than a caller's choice — and upstream treats it the same way:
/// `zenoh/src/net/runtime/adminspace.rs`
/// @ `tracing::error!("Error sending AdminSpace reply: {:?}", e);`. One helper
/// keeps the replies from each owning a copy of that wording; the refusal is
/// handed back so the answerer counts it.
fn reply_leg(
    out: &mut dyn wz_session_core::query_sink::ReplyOut,
    key: &str,
    body: &str,
    encoding: AdminLegEncoding,
) -> Result<(), wz_session_core::query_sink::ReplyError> {
    // An encoding that carries a content encoding is applied here, where every leg is sent, so
    // the document a leg writes is the same text whether the reply compresses it or not.
    #[cfg(feature = "metrics-gzip")]
    if encoding == AdminLegEncoding::MetricsGzip {
        return send_leg(
            out,
            key,
            &crate::content_encoding::gzip(body.as_bytes()),
            encoding,
        );
    }
    send_leg(out, key, body.as_bytes(), encoding)
}

/// [`reply_leg`] of a payload already in the form it is sent in.
fn send_leg(
    out: &mut dyn wz_session_core::query_sink::ReplyOut,
    key: &str,
    payload: &[u8],
    encoding: AdminLegEncoding,
) -> Result<(), wz_session_core::query_sink::ReplyError> {
    let (packed_id, schema) = encoding.parts();
    let staged = out.send(
        wz_session_core::query_sink::AnswerParts::keyed_encoded_parts(
            key, payload, packed_id, schema,
        ),
    );
    if let Err(e) = &staged {
        log::error!("Error sending AdminSpace reply: {:?}", e);
    }
    staged
}

/// Whether the GET `query` intersects the admin key `key`.
///
/// The key is bounded as every keyexpr scan in this crate is
/// ([`wz_session_core::keyexpr_match::MAX_KEYEXPR_CHUNKS`]): unbounded on the growable backing,
/// so the AP answers exactly as before, and a key deeper than the bound is not a match on a
/// no-heap node.
///
/// A GET names one key far more often than it names a pattern, and every leg of the answer asks
/// this of its own key, so the exact case is answered by comparing the two texts: two keys with
/// no wildcard intersect exactly when they are the same key. Nothing is split, and no chunk view
/// is built for either side.
///
/// Public for the hosts that answer one admin key of their own beside the legs this module
/// writes (the MCU admin node's `status/connect`), so that they ask the same question the same way
/// and do not split the key into a vector of their own for every GET.
pub fn key_intersects_query(query: &str, key: &str) -> bool {
    PreparedQuery::new(query).intersects(key)
}

/// A GET's keyexpr, prepared ONCE for the legs of its answer.
///
/// An admin answer tries the GET against the key of each leg it can serve (the root document,
/// the config, the status, the plugins, the per-entity documents), and a query that was looked at
/// anew for each of them was scanned for wildcards, and for the ones whose keys hold a wildcard
/// split into chunks, once per leg: about a quarter of the instructions of an answered GET, in a
/// profile of the MCU node's `status/connect`. Prepared here, the query is scanned once, and a
/// leg the scan cannot answer is left to the general rule.
pub struct PreparedQuery<'a> {
    text: &'a str,
    /// No wildcard, no empty chunk and no deeper than the scans accept: against a plain key
    /// such a query intersects exactly when the two are the same text.
    plain: bool,
}

impl<'a> PreparedQuery<'a> {
    pub fn new(text: &'a str) -> Self {
        Self {
            text,
            plain: is_plain_key(text),
        }
    }

    /// Whether the GET intersects the admin key `key`: [`key_intersects_query`]'s question,
    /// answered with what was prepared.
    pub fn intersects(&self, key: &str) -> bool {
        if self.plain {
            match scan_key(key) {
                KeyShape::Plain => return self.text == key,
                // A plain query holds no wildcard, so it can only meet a key whose chunks BEFORE
                // its first wildcard chunk are the query's own: a key of the form `a/b/**` needs
                // the query to be `a/b` or to continue it, and one that does not is refused
                // here, by text, without splitting either side. This only refuses what the
                // chunk rule would refuse; a key that passes is decided by the rule below.
                KeyShape::Wild { literal_end }
                    if literal_end > 0 && !starts_with_chunks(self.text, &key[..literal_end]) =>
                {
                    return false;
                }
                _ => {}
            }
        }
        wz_session_core::keyexpr_match::keyexpr_intersects(self.text, key)
    }
}

/// What one scan of a keyexpr's text says about it.
enum KeyShape {
    /// No wildcard, no empty chunk, and no deeper than the chunk scans accept. For two such keys
    /// intersection is equality, which is the one fact [`PreparedQuery::intersects`]'s shortcut
    /// rests on.
    Plain,
    /// It has a wildcard. `literal_end` is where the text of the chunks before the first
    /// wildcard chunk ends (the byte of the `/` that closes them), 0 when there are none.
    Wild { literal_end: usize },
    /// An empty chunk, or deeper than the chunk scans accept: left to the general rule.
    Irregular,
}

/// Read `key` once: [`KeyShape`].
fn scan_key(key: &str) -> KeyShape {
    let mut chunks = 0usize;
    let mut chunk_len = 0usize;
    let mut last_slash = 0usize;
    for (at, b) in key.bytes().enumerate() {
        match b {
            b'*' | b'$' => {
                return KeyShape::Wild {
                    literal_end: last_slash,
                }
            }
            b'/' => {
                if chunk_len == 0 {
                    return KeyShape::Irregular;
                }
                chunks += 1;
                chunk_len = 0;
                last_slash = at;
            }
            _ => chunk_len += 1,
        }
    }
    if chunk_len > 0 && chunks < wz_session_core::keyexpr_match::MAX_KEYEXPR_CHUNKS {
        KeyShape::Plain
    } else {
        KeyShape::Irregular
    }
}

/// Whether `key` is [`KeyShape::Plain`].
fn is_plain_key(key: &str) -> bool {
    matches!(scan_key(key), KeyShape::Plain)
}

/// Whether `query` is `prefix`, or continues it past a chunk boundary: the chunks of `prefix`
/// are the first chunks of `query`.
fn starts_with_chunks(query: &str, prefix: &str) -> bool {
    query.starts_with(prefix)
        && (query.len() == prefix.len() || query.as_bytes()[prefix.len()] == b'/')
}

/// [`key_intersects_query`] by the general rule alone, with none of the preparation: the
/// reference the tests hold [`PreparedQuery`]'s shortcuts to, over every pair they build.
#[cfg(all(test, feature = "alloc"))]
fn key_intersects_query_by_rule(query: &str, key: &str) -> bool {
    wz_session_core::keyexpr_match::keyexpr_intersects(query, key)
}

/// The bytes reserved for the key buffer of one admin answer: `@/<zid>/<whatami>/` is 17 bytes
/// of a 12-hex-digit MCU node and the longest fixed leg tail is `status/connect`; a key past it
/// (a 32-digit zid, a per-entity key) grows the buffer as before.
#[cfg(feature = "alloc")]
const ADMIN_KEY_RESERVE: usize = 64;

/// What a node tells in its admin replies, for [`answer_admin_query_in`]: its
/// identity and the rows it holds, each as a borrowed view or an iterator over
/// them. Nothing here is copied into an owned record, so a node that keeps its
/// peers in fixed storage answers without allocating.
///
/// `sessions`, `multicast_peers` and `locators` are walked once, in order, by the
/// root document, which is the only leg that reads them.
pub struct AdminNodeFacts<'a, S, M, L> {
    /// This node's zid in zenoh hex form.
    pub zid_hex: &'a str,
    /// This node's role string (`WhatAmI::to_str`).
    pub whatami: &'a str,
    /// The embedder-supplied version string.
    pub version: &'a str,
    /// The node config's `metadata` as JSON text, `"null"` when unset; see
    /// `AdminLocalData::metadata_json`.
    pub metadata_json: &'a str,
    /// The admin GET permission: `false` answers nothing (`AdminAnswerCtx::read`).
    pub read: bool,
    /// This node's stats registry, if it has one (`AdminAnswerCtx::stats`). A registry
    /// is a heap structure, so a node with no allocator holds none: the field is there
    /// on both profiles, and without one it can only be `None`.
    #[cfg(feature = "alloc")]
    pub stats: Option<&'a wz_session_core::stats_registry::StatsRegistry>,
    /// See the heap form: a reference to nothing, so `None` is the only value.
    #[cfg(not(feature = "alloc"))]
    pub stats: Option<&'a core::convert::Infallible>,
    /// The node's listening locators.
    pub locators: L,
    /// The connected unicast peers.
    pub sessions: S,
    /// The members of the multicast groups this node is on.
    pub multicast_peers: M,
}

/// What [`answer_admin_query_in`] did: the outcome of the read gate, and every leg
/// it refused, counted by why.
///
/// A leg is refused, never cut: a body that does not fit its buffer is answered
/// with a typed error reply and counted in [`crate::admin_reply::AdminReplyRefusals::too_large`]; a key
/// that does not fit is counted in `key_too_long` and the leg is not answered; a
/// reply the session's stage refused is counted in `refused_by_stage`. One leg's
/// refusal leaves the others served.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[must_use = "an admin answer reports the legs it refused"]
pub struct AdminAnswer {
    /// Whether the `read` gate served the GET or denied it.
    pub outcome: AdminAnswerOutcome,
    /// The legs this call refused, by why.
    pub refusals: crate::admin_reply::AdminReplyRefusals,
    /// The first refusal, for a caller that wants one value to act on.
    pub first_error: Option<AdminReplyError>,
}

impl AdminAnswer {
    fn served() -> Self {
        Self {
            outcome: AdminAnswerOutcome::Served,
            refusals: crate::admin_reply::AdminReplyRefusals::default(),
            first_error: None,
        }
    }

    fn note(&mut self, error: AdminReplyError) {
        self.refusals.note(&error);
        self.first_error.get_or_insert(error);
    }

    /// The outcome, or the first refusal: `Ok` means every leg the GET reached was
    /// replied to whole.
    pub fn into_result(self) -> Result<AdminAnswerOutcome, AdminReplyError> {
        match self.first_error {
            Some(error) => Err(error),
            None => Ok(self.outcome),
        }
    }
}

/// The typed refusal a querier receives in place of a body that did not fit: an
/// Err reply (JSON) naming what was refused and the two sizes, so an operator reads
/// from the querier's side how large the node's reply buffer would have to be.
fn refuse_too_large(out: &mut dyn wz_session_core::query_sink::ReplyOut, overflow: Overflow) {
    use core::fmt::Write as _;
    let mut message: wz_session_core::text_out::FixedText<128> =
        wz_session_core::text_out::FixedText::new();
    let _ = write!(
        message,
        "{{\"error\":\"admin_reply_too_large\",\"needed\":{},\"capacity\":{}}}",
        overflow.needed, overflow.capacity
    );
    // 128 bytes hold the longest message a 64-bit `usize` makes, so this is the
    // whole message; if it were not, an Err reply with a cut message is the one
    // thing not worth sending.
    if let Ok(text) = message.finish() {
        let _ = out.send_err(wz_session_core::query_sink::ErrParts::new(
            Some(u32::from(wz_session_core::encoding::ID_APPLICATION_JSON)),
            None,
            text.as_bytes(),
        ));
    }
}

/// One GET's run over the admin legs: the buffers each leg is written into, the
/// reply sink, the query's keyexpr, and what has been refused so far.
struct LegRun<'r, K: AdminBuffer, B: AdminBuffer> {
    key: &'r mut K,
    body: &'r mut B,
    out: &'r mut dyn wz_session_core::query_sink::ReplyOut,
    query: PreparedQuery<'r>,
    report: AdminAnswer,
}

impl<K: AdminBuffer, B: AdminBuffer> LegRun<'_, K, B> {
    /// Serve one leg whose body is WRITTEN: build its key, and if the GET
    /// intersects it, build the body and reply.
    ///
    /// `write_key` runs again after the body is written, because the manifest leg
    /// uses the key buffer to assemble the keys it lists and a key that has to
    /// survive the body is rebuilt, not kept: that is what lets the leg run in
    /// exactly the two buffers a node was given.
    fn serve(
        &mut self,
        encoding: AdminLegEncoding,
        write_key: impl Fn(&mut K),
        write_body: impl FnOnce(&mut B, &mut K) -> Result<(), Overflow>,
    ) {
        self.serve_sent(write_key, write_body, |out, key, body| {
            reply_leg(out, key, body, encoding)
        });
    }

    /// [`Self::serve`] with the reply sent by `send`, which is handed the reply sink, the leg's key
    /// and its whole document: what a host does that sends a document in another form than the
    /// text it was written as (a node that seals its reply, decision D21 of
    /// `docs/session-lifecycle-intent.md`). A refusal `send` answers is counted as the stage's.
    fn serve_sent(
        &mut self,
        write_key: impl Fn(&mut K),
        write_body: impl FnOnce(&mut B, &mut K) -> Result<(), Overflow>,
        send: impl FnOnce(
            &mut dyn wz_session_core::query_sink::ReplyOut,
            &str,
            &str,
        ) -> Result<(), wz_session_core::query_sink::ReplyError>,
    ) {
        self.key.reset();
        write_key(self.key);
        match self.key.contents() {
            Ok(key) if !self.query.intersects(key) => return,
            Ok(_) => {}
            Err(overflow) => {
                self.report.note(AdminReplyError::KeyTooLong(overflow));
                return;
            }
        }
        self.body.reset();
        let scratch = write_body(self.body, self.key);
        self.key.reset();
        write_key(self.key);
        // A document that listed a key which did not fit the key buffer is not the
        // whole document, whatever its own buffer says: the leg is not answered.
        if let Err(overflow) = scratch {
            self.report.note(AdminReplyError::KeyTooLong(overflow));
            return;
        }
        // The key fit a moment ago and the same writer wrote it again, so it fits;
        // were that ever not so, it is counted like any other key that did not.
        let key = match self.key.contents() {
            Ok(key) => key,
            Err(overflow) => {
                self.report.note(AdminReplyError::KeyTooLong(overflow));
                return;
            }
        };
        match self.body.contents() {
            Ok(body) => {
                if let Err(e) = send(self.out, key, body) {
                    self.report.note(AdminReplyError::Refused(e));
                }
            }
            Err(overflow) => {
                refuse_too_large(self.out, overflow);
                self.report.note(AdminReplyError::TooLarge(overflow));
            }
        }
    }

    /// Serve one leg whose body is ALREADY text (a rendered config, a plugin's
    /// path, a leaf the host rendered): build its key, and if the GET intersects
    /// it, reply with `body` as it is. Nothing is copied.
    ///
    /// `body` is a result because a host that rendered it into a fixed buffer
    /// hands over that buffer's refusal with it: a leg whose document did not fit
    /// is refused, counted and answered with the typed error, and it is the leg
    /// that is refused, not the whole GET.
    fn serve_text(
        &mut self,
        encoding: AdminLegEncoding,
        write_key: impl FnOnce(&mut K),
        body: Result<&str, Overflow>,
    ) {
        self.key.reset();
        write_key(self.key);
        match (self.key.contents(), body) {
            (Ok(key), _) if !self.query.intersects(key) => {}
            (Ok(key), Ok(body)) => {
                if let Err(e) = reply_leg(self.out, key, body, encoding) {
                    self.report.note(AdminReplyError::Refused(e));
                }
            }
            (Ok(_), Err(overflow)) => {
                refuse_too_large(self.out, overflow);
                self.report.note(AdminReplyError::TooLarge(overflow));
            }
            (Err(overflow), _) => self.report.note(AdminReplyError::KeyTooLong(overflow)),
        }
    }
}

/// Serve ONE extra leg a host owns (a wz-native key under the node's admin root,
/// such as the connection status a node reports beside upstream's legs) through the
/// same machinery as every leg of [`answer_admin_query_in`]: its key is built and
/// matched against the GET, its body written into `body`, and a key or a body that
/// does not fit is refused and counted exactly as theirs are.
#[allow(clippy::too_many_arguments)]
pub(crate) fn serve_one_leg<K: AdminBuffer, B: AdminBuffer>(
    key: &mut K,
    body: &mut B,
    view: &wz_session_core::query_sink::QueryRef<'_>,
    out: &mut dyn wz_session_core::query_sink::ReplyOut,
    zid_hex: &str,
    whatami: &str,
    tail: &str,
    encoding: AdminLegEncoding,
    write_body: impl FnOnce(&mut B),
) -> AdminAnswer {
    serve_one_leg_sent(
        key,
        body,
        view,
        out,
        zid_hex,
        whatami,
        tail,
        write_body,
        |out, key, body| reply_leg(out, key, body, encoding),
    )
}

/// [`serve_one_leg`] with the reply sent by `send`, which is handed the reply sink, the leg's key
/// and its whole document, for a host that sends the document in another form than the text it
/// wrote (a sealed reply, decision D21 of `docs/session-lifecycle-intent.md`). The key, the match
/// against the GET and a document that does not fit are as every leg's.
#[allow(clippy::too_many_arguments)]
pub(crate) fn serve_one_leg_sent<K: AdminBuffer, B: AdminBuffer>(
    key: &mut K,
    body: &mut B,
    view: &wz_session_core::query_sink::QueryRef<'_>,
    out: &mut dyn wz_session_core::query_sink::ReplyOut,
    zid_hex: &str,
    whatami: &str,
    tail: &str,
    write_body: impl FnOnce(&mut B),
    send: impl FnOnce(
        &mut dyn wz_session_core::query_sink::ReplyOut,
        &str,
        &str,
    ) -> Result<(), wz_session_core::query_sink::ReplyError>,
) -> AdminAnswer {
    let mut run = LegRun {
        key,
        body,
        out,
        query: PreparedQuery::new(view.keyexpr),
        report: AdminAnswer::served(),
    };
    run.serve_sent(
        |k| write_admin_leg_key(k, zid_hex, whatami, tail),
        |b, _| {
            write_body(b);
            Ok(())
        },
        send,
    );
    run.report
}

/// The admin-query answerer written into buffers its caller supplies, and reading
/// its node's state as borrowed rows: the allocation-free form of
/// `answer_admin_query`, which is this function called with `String` buffers over
/// an owned `AdminAnswerCtx` (both the heap profile's).
///
/// `key` receives each leg's reply key and `body` each leg's document, one leg at a
/// time. With a fixed buffer ([`wz_session_core::text_out::FixedText`]) nothing is allocated
/// here; a leg that does not fit is refused, counted in the returned
/// [`AdminAnswer`] and answered to the querier as a typed error, never cut short. See
/// `answer_admin_query` for the legs and their gates.
///
/// `config_json` is the `config` leg's document as a RESULT, because a node that
/// rendered it into a fixed buffer hands that buffer's refusal over with it
/// ([`wz_session_core::text_out::FixedText::finish`]): the leg is then refused, counted and
/// answered with the typed error, and the other legs of the GET are served.
#[allow(clippy::too_many_arguments)]
pub fn answer_admin_query_in<'a, K, B, S, M, L>(
    key: &mut K,
    body: &mut B,
    view: &wz_session_core::query_sink::QueryRef<'_>,
    out: &mut dyn wz_session_core::query_sink::ReplyOut,
    node: AdminNodeFacts<'a, S, M, L>,
    declarations: &[AdminDeclaration],
    plugins: &[AdminPlugin],
    config_json: Result<&str, Overflow>,
) -> AdminAnswer
where
    K: AdminBuffer,
    B: AdminBuffer,
    S: Iterator<Item = AdminSessionRef<'a>>,
    M: Iterator<Item = AdminMulticastPeerRef<'a>>,
    L: Iterator<Item = &'a str>,
{
    let mut run = LegRun {
        key,
        body,
        out,
        query: PreparedQuery::new(view.keyexpr),
        report: AdminAnswer::served(),
    };
    if !node.read {
        run.report.outcome = AdminAnswerOutcome::DeniedRead;
        return run.report;
    }
    let AdminNodeFacts {
        zid_hex,
        whatami,
        version,
        metadata_json,
        stats,
        locators,
        sessions,
        multicast_peers,
        read: _,
    } = node;
    // `declarations` is consumed ONLY by the `adminspace-introspection-handlers`
    // reply block below; keep the parameter unconditional (signature stability) and
    // consume it here when the feature is off.
    #[cfg(not(feature = "adminspace-introspection-handlers"))]
    let _ = declarations;
    #[cfg(not(feature = "adminspace-metrics"))]
    let _ = (stats, version);
    #[cfg(all(feature = "adminspace-metrics", not(feature = "adminspace-stats")))]
    let _ = stats;

    // `local_data` (root key `@/<zid>/<whatami>`).
    run.serve(
        AdminLegEncoding::Json,
        |k| write_admin_root_key(k, zid_hex, whatami),
        |b, _| {
            // Surface A: the `plugins` field object (started-only) — always passed so
            // `plugins` is a used parameter regardless of the feature; the writer
            // emits `null` when `adminspace-plugins-handlers` is off.
            write_local_data_json(
                b,
                zid_hex,
                version,
                metadata_json,
                locators,
                sessions,
                multicast_peers,
                plugins,
            );
            Ok(())
        },
    );

    // `metrics` (`@/<zid>/<whatami>/metrics`, OpenMetrics text) — under
    // adminspace-metrics. R2414 moved the encoding to the pin's own
    // `METRICS_ENCODING` and the document now closes with `# EOF`.
    #[cfg(feature = "adminspace-metrics")]
    {
        // The one leg whose document is NOT written by the writers of this module:
        // a stats registry renders itself into a `String` (`StatsRegistry::encode_metrics`),
        // so this leg builds that `String` and copies it into the buffer. It is an
        // AP leg (a registry is a heap structure the host owns, and a node without
        // an allocator holds none); it is the only leg here that allocates.
        let parameters = view.parameters;
        run.serve(
            metrics_encoding_for(parameters),
            |k| write_admin_leg_key(k, zid_hex, whatami, "metrics"),
            |b, _| {
                let param = |key: &str| {
                    wz_session_core::selector_params::param_value_bytes(parameters, key)
                };
                // R2843 — the two bodies upstream serves, chosen by the VALUE the
                // host passed (the same shape `ctx.read` uses).
                // With a registry the body IS its document, build info first and
                // `# EOF` last, under the four partition parameters upstream reads
                // (`zenoh/src/net/runtime/adminspace.rs` @ `.encode_metrics(`).
                // Without one it is the build-info block alone, upstream's
                // `not(feature = "stats")` arm. Both are whole documents, so the
                // terminator is part of each rather than appended after it.
                //
                // The registry's encoder is linked only where a host can hand one in
                // (`adminspace-stats`): upstream's body without `stats` is the build-info
                // block whatever the node holds, and the encoder is most of the leg's code.
                let build_info = || {
                    let mut doc = metrics_text(zid_hex, whatami, version);
                    doc.push_str(metrics_eof());
                    doc
                };
                #[cfg(feature = "adminspace-stats")]
                let doc = match stats {
                    Some(registry) => {
                        let mut doc = String::new();
                        registry.encode_metrics(
                            &mut doc,
                            wz_session_core::stats_registry::MetricsQuery::from_parameters(param),
                        );
                        doc
                    }
                    None => build_info(),
                };
                #[cfg(not(feature = "adminspace-stats"))]
                let doc = build_info();
                // R2494 (open-debt item 677) — upstream's `descriptors` parameter.
                // Upstream's own arm drops every `#` line and re-appends the
                // terminator it dropped with them:
                // `zenoh/src/net/runtime/adminspace.rs` @ `if query.parameters().get("descriptors") == Some("false") {`
                //
                // EQUALITY against `"false"`, not a presence test:
                // [`wz_session_core::selector_params::param_value`] documents that a VALUELESS
                // key yields `Some("")` (zenoh's own `get` semantics), so a bare
                // `?descriptors` must leave the descriptors ON. Upstream's `==
                // Some("false")` says the same; `is_some()` would not.
                //
                // ⚠ R2843: the re-append is now upstream's step for upstream's
                // reason. Until this round wz appended `metrics_eof()` AFTER the
                // filter and could skip it; both bodies above are now whole
                // documents with the terminator inside the filtered text, which is
                // the shape upstream's `.chain(["# EOF\n"])` exists for.
                if param("descriptors") == Some("false") {
                    for line in doc.lines().filter(|l| !l.starts_with('#')) {
                        b.push_str(line);
                        b.push('\n');
                    }
                    b.push_str(metrics_eof());
                } else {
                    b.push_str(&doc);
                }
                Ok(())
            },
        );
    }

    // `config` (`@/<zid>/<whatami>/config`): the typed WzConfig read-at-open JSON
    // the caller supplies (a routing peer reads its LIVE shared instance per query).
    run.serve_text(
        AdminLegEncoding::Json,
        |k| write_admin_leg_key(k, zid_hex, whatami, "config"),
        config_json,
    );

    // `subscriber` / `queryable` per-entity introspection (`@/<zid>/<whatami>/
    // {subscriber,queryable}/<keyexpr>`) — under `adminspace-introspection-handlers`.
    // ONE reply per declared entity whose entity key INTERSECTS the GET (the wz
    // analogue of zenoh's `subscribers_data` / `queryables_data` per-item loop,
    // `adminspace.rs:781,831`). The entity key is built from the entity's canonical
    // declared keyexpr; an ill-formed key is silently skipped by the intersection
    // matcher's well-formed guard (wz never replicates zenoh's `.unwrap()` panic).
    #[cfg(feature = "adminspace-introspection-handlers")]
    for decl in declarations {
        // Body = the entity's `Sources` (`{routers,peers,clients}`) — the SAME
        // struct zenoh serializes for BOTH subscriber and queryable admin replies.
        run.serve(
            AdminLegEncoding::Json,
            |k| write_admin_entity_key(k, zid_hex, whatami, decl.kind.as_str(), &decl.keyexpr),
            |b, _| {
                decl.sources.write_json(b);
                Ok(())
            },
        );
    }

    // `plugins/**` (surface B) + `status/plugins/**` (surface C) — under
    // `adminspace-plugins-handlers`. The wz-native superset of zenoh's
    // PluginsManager admin handlers (adminspace.rs:922 `plugins_data` + :952
    // `plugins_status`): the plugin list is the compiled-in subsystem registry the
    // HOST supplies, NOT a dlopen enumeration.
    #[cfg(feature = "adminspace-plugins-handlers")]
    {
        // Surface B — `@/<zid>/<whatami>/plugins/<id>`: ONE reply per DECLARED
        // plugin (any state) whose entity key INTERSECTS the GET, body the zenoh
        // `PluginStatusRec` (zenoh replies every `plugins_status(names)` item,
        // adminspace.rs:930-934). The wz registry is the compiled-subsystem list,
        // so "declared" = "compiled in" (every entry the host passes).
        for p in plugins {
            run.serve(
                AdminLegEncoding::Json,
                |k| write_admin_plugin_key(k, zid_hex, whatami, &p.id),
                |b, _| {
                    p.write_status_json(b);
                    Ok(())
                },
            );
            for sub in &p.subplugins {
                run.serve_text(
                    AdminLegEncoding::Json,
                    |k| write_admin_plugin_key(k, zid_hex, whatami, &sub.suffix),
                    Ok(&sub.json_body),
                );
            }
        }
        // Surface C — `@/<zid>/<whatami>/status/plugins/<id>/**`: for each STARTED
        // plugin, the `__path__` leg (text/plain, the plugin path) followed by the
        // plugin's OWN sub-tree. zenoh iterates `started_plugins_iter()`, replies
        // `__path__` as TEXT_PLAIN (adminspace.rs:960-969) and then delegates the
        // rest of the sub-tree to the plugin's `adminspace_getter` (:987), replying
        // each response as APPLICATION_JSON (:992-996). R311y828 closed that
        // delegation: the leaves arrive on the record the host already rebuilds per
        // GET ([`AdminPluginStatusLeaf`]), so the two halves of a reply describe the
        // same instant. Emission order matches upstream — `__path__` first, then the
        // getter's responses in the order the plugin produced them.
        for p in plugins {
            if p.state != AdminPluginState::Started {
                continue;
            }
            run.serve_text(
                AdminLegEncoding::Text,
                |k| write_admin_plugin_status_path_key(k, zid_hex, whatami, &p.id),
                Ok(&p.path),
            );
            for leaf in &p.status_leaves {
                run.serve_text(
                    AdminLegEncoding::Json,
                    |k| {
                        write_admin_plugin_status_root_key(k, zid_hex, whatami, &p.id);
                        k.push('/');
                        k.push_str(&leaf.suffix);
                    },
                    Ok(&leaf.json_body),
                );
            }
        }
    }

    // `zext/surface` (`@/<zid>/<whatami>/zext/surface`) — the node's description of
    // its OWN adminspace: which keys this build answers, in which encoding, and
    // what every `local_data` null means, silence or answer. R2413
    // (open-debt item 676). Ungated within `adminspace-core`, deliberately: a
    // build that has an adminspace but cannot say what is in it puts the consumer
    // straight back to guessing, which is the whole defect. Emitted LAST so it
    // does not displace an upstream-shaped reply from the position a consumer
    // reading upstream's fan-out expects.
    run.serve(
        AdminLegEncoding::Json,
        |k| {
            write_admin_leg_key(
                k,
                zid_hex,
                whatami,
                wz_session_core::wz_root::ADMIN_SURFACE_LEG,
            )
        },
        |b, k| write_admin_surface_json(b, k, zid_hex, whatami),
    );
    run.report
}

/// R311y45 (§5.23 Phase 2b) — the Session-INDEPENDENT admin-query answerer: the
/// match+reply SSOT BOTH the Session-level adminspace queryable AND the
/// forwarder-hosted routing-peer admin call, so both emit byte-identical replies.
/// Fires every admin handler whose key INTERSECTS the GET keyexpr (zenoh's
/// `for (key, handler) in handlers { if key_expr.intersects(key) { .. } }`,
/// `adminspace.rs:499-503`): root `local_data`, `metrics` (under
/// `adminspace-metrics`), `config`, the per-entity `subscriber`/`queryable`
/// introspection (under `adminspace-introspection-handlers`), and the
/// `plugins`/`status/plugins` legs (under `adminspace-plugins-handlers`).
/// `read=false` answers NOTHING (the dispatch SSOT still emits the terminating
/// Final — zenoh's bare ResponseFinal on deny, `:462-467`) and RETURNS
/// [`AdminAnswerOutcome::DeniedRead`], which is the host's cue to emit the deny
/// diagnostic zenoh logs inside its own gate. The reply path is the same
/// `AnswerParts::keyed_encoded_parts` the Session queryable uses.
///
/// `plugins` is the node's compiled-in subsystem registry (surface A/B/C); it is
/// consumed by [`AdminLocalData::plugins`] unconditionally (so the parameter is
/// always used) and by the `plugins/**` + `status/plugins/**` reply blocks under
/// the feature.
///
/// S9b — this is [`answer_admin_query_in`] over `String` buffers it makes and an
/// owned context, so the AP and a node with no allocator write one set of legs.
#[cfg(feature = "alloc")]
pub fn answer_admin_query(
    view: &wz_session_core::query_sink::QueryRef<'_>,
    out: &mut dyn wz_session_core::query_sink::ReplyOut,
    ctx: &AdminAnswerCtx,
    sessions: &[AdminSession],
    declarations: &[AdminDeclaration],
    plugins: &[AdminPlugin],
    config_json: &str,
) -> AdminAnswerOutcome {
    // The key buffer is written for every leg the GET is tried against (its intersection with the
    // query is what decides whether the leg answers), so it is always used and starts at the size
    // of a node's longest leg key; grown from empty it was three allocations for a key of 40
    // bytes. The body buffer is used only by a leg that answers, so it stays lazy.
    let mut key = String::with_capacity(ADMIN_KEY_RESERVE);
    let mut body = String::new();
    // On the AP no refusal is possible (`String` buffers do not fill and the
    // growable stage takes every reply), and a stage refusal has been logged.
    answer_admin_query_in(
        &mut key,
        &mut body,
        view,
        out,
        AdminNodeFacts {
            zid_hex: ctx.zid_hex,
            whatami: ctx.whatami,
            version: ctx.version,
            metadata_json: ctx.metadata_json,
            read: ctx.read,
            stats: ctx.stats,
            locators: ctx.locators.iter().map(String::as_str),
            sessions: sessions.iter().map(AdminSession::view),
            multicast_peers: ctx.multicast_peers.iter().map(AdminMulticastPeer::view),
        },
        declarations,
        plugins,
        Ok(config_json),
    )
    .outcome
}

/// The key of one region's graph, [`write_admin_linkstate_key`] as a `String`.
#[cfg(all(test, feature = "adminspace-router-linkstate"))]
fn admin_linkstate_key(zid_hex: &str, whatami: &str, region: &str) -> String {
    let mut s = String::new();
    write_admin_linkstate_key(&mut s, zid_hex, whatami, region);
    s
}

/// The admin route-successor key PREFIX `@/<zid>/<whatami>/route/successor` — zenoh
/// declares the handler on `.../route/successor/**` (`adminspace.rs:213`) and each
/// reply hangs `/src/<src>/dst/<dst>` under this prefix (`:891,:909`). Router-only.
#[cfg(all(test, feature = "adminspace-router-linkstate"))]
fn admin_route_successor_prefix(zid_hex: &str, whatami: &str) -> String {
    let mut s = String::new();
    write_admin_leg_key(&mut s, zid_hex, whatami, "route/successor");
    s
}

/// One route-successor entry key `<prefix>/src/<src>/dst/<dst>` — the key zenoh
/// replies each `SuccessorEntry` under (`adminspace.rs:909-913`). Both zids are
/// already in zenoh `ZenohId` Display (hex) form.
#[cfg(all(test, feature = "adminspace-router-linkstate"))]
fn route_successor_entry_key(prefix: &str, src_hex: &str, dst_hex: &str) -> String {
    let mut s = String::with_capacity(prefix.len() + 10 + src_hex.len() + dst_hex.len());
    s.push_str(prefix);
    write_route_successor_entry_suffix(&mut s, src_hex, dst_hex);
    s
}

/// The part of a route-successor entry key after the prefix, `/src/<src>/dst/<dst>`,
/// written into any sink.
#[cfg(feature = "adminspace-router-linkstate")]
fn write_route_successor_entry_suffix<W: TextOut + ?Sized>(
    out: &mut W,
    src_hex: &str,
    dst_hex: &str,
) {
    out.push_str("/src/");
    out.push_str(src_hex);
    out.push_str("/dst/");
    out.push_str(dst_hex);
}

/// A plane of a node's router tables, as the `zext/limits/<plane>` legs name it
/// ([`wz_session_core::wz_root::ADMIN_LIMITS_LEG`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AdminTablePlane {
    /// The subscribers the node holds for its faces and sources.
    Subscriber,
    /// The queryables.
    Queryable,
    /// The liveliness tokens.
    Token,
    /// The future interests the node keeps, a row for each kind of declaration one asks for.
    Interest,
}

impl AdminTablePlane {
    /// The plane's chunk of its leg's key.
    pub const fn word(self) -> &'static str {
        match self {
            Self::Subscriber => "subscriber",
            Self::Queryable => "queryable",
            Self::Token => "token",
            Self::Interest => "interest",
        }
    }
}

/// One plane of a node's router tables as its `zext/limits/<plane>` leg reports it: how near the
/// plane is to its limit and whether the limit was reached.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AdminTableLimit {
    /// Which plane.
    pub plane: AdminTablePlane,
    /// The most rows the node's limits state for the plane; `None` where they state none, which
    /// is zenohd's behaviour and the default where the tables grow.
    pub limit: Option<usize>,
    /// The rows the plane holds now, what the node hosts among them.
    pub rows: usize,
    /// The ids the node keeps for the faces that number their declarations of the plane, an index
    /// the same limit bounds apart from the rows; `None` for a plane that keeps no such index.
    pub ids: Option<usize>,
    /// The rows the plane refused because it held as many as its limit, since the node was made.
    pub refused: usize,
}

impl AdminTableLimit {
    /// The leg's document: `{"limit":<n>|null,"rows":<n>,"ids":<n>,"refused":<n>}`, `limit`
    /// `null` for a plane the node holds to no number and `ids` left out for a plane that keeps
    /// no index of ids.
    pub fn write_json<W: TextOut + ?Sized>(&self, out: &mut W) {
        out.push_str("{\"limit\":");
        match self.limit {
            Some(most) => out.push_u64(most as u64),
            None => out.push_str("null"),
        }
        out.push_str(",\"rows\":");
        out.push_u64(self.rows as u64);
        if let Some(ids) = self.ids {
            out.push_str(",\"ids\":");
            out.push_u64(ids as u64);
        }
        out.push_str(",\"refused\":");
        out.push_u64(self.refused as u64);
        out.push('}');
    }
}

/// R311y204 (§5.23 `adminspace-router-linkstate`) — the pre-rendered ROUTER-tier
/// topology view an [`answer_router_admin_query`] call replies from. The router
/// host renders these at the wz-runtime-tokio layer (from its two
/// `LinkstateNetwork`s via `dot_with(zid_to_zenoh_hex)` / `route_successors()`)
/// and passes them IN — the SAME host-agnostic seam [`answer_admin_query`] uses
/// for `config_json`, keeping this data-view net-agnostic + no_std-feasible.
/// Every zid string is already zenoh `ZenohId` Display (hex) form.
#[cfg(feature = "alloc")]
pub struct AdminRouterCtx<'a> {
    /// This node's zid in zenoh hex form.
    pub zid_hex: &'a str,
    /// This node's role string: `"router"` or `"peer"`, the two whose hats hold
    /// a graph.
    pub whatami: &'a str,
    /// `(region, graph)` for each region of the node's peer and router hats, the
    /// region named as upstream's `Region` displays it (`north`,
    /// `south:<id>:<mode>`): one `linkstate/<region>` leg each, the graph as
    /// text (`zenoh/src/net/runtime/adminspace.rs` @
    /// `fn linkstate_data(prefix: &keyexpr, context: &AdminContext, query: Query) {`).
    /// Empty for a node that holds no graph, which answers no `linkstate` leg.
    pub linkstate: &'a [(String, String)],
    /// Every `(source, destination, successor)` triple (all zenoh-hex), the
    /// enumeration zenoh's `route_successors()` produces from the router hats;
    /// empty for a node that is no router.
    pub successors: &'a [(String, String, String)],
    /// Each plane of the node's router tables: one `zext/limits/<plane>` leg each, the plane's
    /// [`AdminTableLimit::write_json`]. Empty for a node whose session holds no router tables,
    /// which answers no such leg.
    pub limits: &'a [AdminTableLimit],
    /// The admin GET permission (zenoh `permissions.read`): `false` answers
    /// nothing, the same gate [`answer_admin_query`] applies.
    pub read: bool,
}

/// R311y204 (§5.23 `adminspace-router-linkstate`) — the Session-independent
/// ROUTER-tier admin answerer, the router-legs sibling of [`answer_admin_query`]:
/// fires every router leg whose key INTERSECTS the GET keyexpr (zenoh's
/// per-handler `if key_expr.intersects(key)` dispatch, `adminspace.rs:499-503`):
/// one `linkstate/<region>` reply per region the host passed (TEXT_PLAIN graph,
/// upstream's `fn linkstate_data`), and one `route/successor/src/<src>/dst/<dst>` reply per triple
/// whose entry key intersects the GET (APPLICATION_JSON, the successor zid as a
/// JSON string `"<hex>"`, zenoh `:884`), and one `zext/limits/<plane>` reply per plane of
/// the router tables whose key intersects it ([`AdminTableLimit::write_json`]). A narrowed `/src/X/dst/Y` GET intersects
/// only its one entry, so the enumerate+intersect path subsumes zenoh's `route_
/// successor(src,dst)` perf shortcut (`:896-904`) — same observable result, no
/// separate parse. `read=false` answers NOTHING (the dispatch SSOT still emits the
/// terminating Final). The reply path is the same `AnswerParts::keyed_encoded` the Session
/// queryable uses. The signature is feature-toggle-independent; the reply BODY is
/// `#[cfg]`-gated (the caller passes an empty/`None` ctx with the feature off).
///
/// S9b — this is [`answer_router_admin_query_in`] over `String` buffers it makes.
#[cfg(feature = "alloc")]
pub fn answer_router_admin_query(
    view: &wz_session_core::query_sink::QueryRef<'_>,
    out: &mut dyn wz_session_core::query_sink::ReplyOut,
    ctx: &AdminRouterCtx,
) -> AdminAnswerOutcome {
    let mut key = String::new();
    let mut body = String::new();
    answer_router_admin_query_in(&mut key, &mut body, view, out, ctx).outcome
}

/// The region a peer's hat holds its graph for, as upstream's `Region` displays it
/// (`commons/zenoh-protocol/src/core/region.rs` @ `Region::North => f.write_str("north"),`).
#[cfg(feature = "alloc")]
const NORTH_REGION: &str = "north";

/// What a node's admin space answers beside its root's own facts at one query, read off the
/// session as it stands: the root's `sessions` and the members of its groups, each declaration
/// the entity legs answer, and the router legs' graphs, successor routes and table planes
/// ([`AdminRouterCtx`]). The rows are the admin documents', built here for every engine's space
/// to answer from, so no engine keeps a table of them.
#[cfg(feature = "alloc")]
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AdminReading {
    /// The root's `sessions` rows of the faces of links ([`AdminReading::rows_of_faces`]).
    pub sessions: Vec<AdminSession>,
    /// The members of the groups the session joined, listed after the sessions.
    pub multicast_peers: Vec<AdminMulticastPeer>,
    /// Each declaration the entity legs answer.
    pub declarations: Vec<AdminDeclaration>,
    /// `(region, graph)` for each `linkstate` leg ([`AdminRouterCtx::linkstate`]).
    pub linkstate: Vec<(String, String)>,
    /// Each `(source, destination, successor)` route ([`AdminRouterCtx::successors`]).
    pub successors: Vec<(String, String, String)>,
    /// Each plane of the router tables ([`AdminRouterCtx::limits`]).
    pub limits: Vec<AdminTableLimit>,
}

#[cfg(feature = "alloc")]
impl AdminReading {
    /// The graphs a node of role `whatami` answers `linkstate` for, of the `regions` its session
    /// holds one of: a client's hat holds none, as upstream's
    /// (@ `.filter(|(_, hat)| hat.mode().is_peer() || hat.mode().is_router())`), and a peer's
    /// that holds none answers an empty graph (`zenoh/src/net/routing/hat/peer/mod.rs` @
    /// `.unwrap_or_else(|| "graph {}".to_string())`).
    pub fn linkstate_of(
        whatami: wz_session_core::WhatAmI,
        regions: Vec<(String, String)>,
    ) -> Vec<(String, String)> {
        match whatami {
            wz_session_core::WhatAmI::Client => Vec::new(),
            _ if regions.is_empty() => {
                alloc::vec![(String::from(NORTH_REGION), String::from("graph {}"))]
            }
            _ => regions,
        }
    }

    /// The root's rows of `faces`, each with the region the engine placed its peer in: a
    /// `sessions` row for each face of a link, and a member row for each member of a group the
    /// session joined, as upstream lists its unicast transports and then each multicast
    /// transport's peers (`zenoh/src/net/runtime/adminspace.rs` @
    /// `let transport_multicast_peer_to_json =`).
    #[cfg(target_has_atomic = "ptr")]
    pub fn rows_of_faces(
        faces: Vec<(wz_session_core::face::FaceSnapshot, Option<String>)>,
    ) -> (Vec<AdminSession>, Vec<AdminMulticastPeer>) {
        use wz_session_core::WhatAmI;
        let mut sessions = Vec::new();
        let mut members = Vec::new();
        for (face, region) in faces {
            let peer_zid_hex = wz_session_core::zid_hex::zid_to_zenoh_hex(&face.zid);
            let role = WhatAmI::from_wire(face.whatami).map(WhatAmI::to_str);
            let links = face
                .links
                .iter()
                .map(|link| AdminLink {
                    src: String::from(link.src.as_str()),
                    dst: String::from(link.dst.as_str()),
                })
                .collect();
            if face.is_multicast {
                // A Join of no role the protocol defines admits no member, so a member always
                // has one.
                let Some(role) = role else { continue };
                members.push(AdminMulticastPeer {
                    peer_zid_hex,
                    whatami: String::from(role),
                    group: face
                        .links
                        .first()
                        .and_then(|link| link.group.as_ref())
                        .map(|group| String::from(group.locator.as_str())),
                    links,
                });
            } else {
                sessions.push(AdminSession {
                    peer_zid_hex,
                    whatami: role.map(String::from),
                    links,
                    shm: face.is_shm,
                    // A weight is a router graph's, which no row of a face holds.
                    weight: None,
                    region,
                });
            }
        }
        (sessions, members)
    }
}

#[cfg(all(test, feature = "alloc", target_has_atomic = "ptr"))]
mod reading_tests {
    use super::*;
    use wz_session_core::face::{FaceSnapshot, LinkSnapshot};
    use wz_session_core::WhatAmI;

    /// A client answers no graph, a peer without one an empty graph, and a peer with one its
    /// graph. Turned red by a client given a graph or a peer left without one.
    #[test]
    fn admin_reading_gives_a_peer_a_graph_and_a_client_none() {
        let held = alloc::vec![(String::from(NORTH_REGION), String::from("graph { 0 }"))];
        assert!(AdminReading::linkstate_of(WhatAmI::Client, held.clone()).is_empty());
        assert_eq!(
            AdminReading::linkstate_of(WhatAmI::Peer, held.clone()),
            held
        );
        assert_eq!(
            AdminReading::linkstate_of(WhatAmI::Peer, Vec::new()),
            alloc::vec![(String::from("north"), String::from("graph {}"))]
        );
    }

    /// A face of a link is a session row with its region, and a member of a group a member row
    /// with its group; a member of no role is left out. Turned red by a member listed as a
    /// session, a region left out or a member with no role listed.
    #[test]
    fn admin_reading_makes_faces_sessions_and_members_a_groups() {
        let link = LinkSnapshot::unicast("tcp/127.0.0.1:1", "tcp/127.0.0.1:2", None, 512);
        let unicast = FaceSnapshot {
            zid: [0x22; 16],
            whatami: WhatAmI::Peer.to_wire(),
            is_qos: true,
            is_multicast: false,
            is_shm: false,
            links: wz_session_core::face::FaceLinks::one(link.clone()),
            closed_whole: false,
        };
        let member = FaceSnapshot {
            is_multicast: true,
            whatami: WhatAmI::Client.to_wire(),
            ..unicast.clone()
        };
        let roleless = FaceSnapshot {
            is_multicast: true,
            whatami: 0xff,
            ..unicast.clone()
        };
        let (sessions, members) = AdminReading::rows_of_faces(alloc::vec![
            (unicast, Some(String::from("north"))),
            (member, None),
            (roleless, None),
        ]);
        assert_eq!(sessions.len(), 1);
        assert_eq!(sessions[0].peer_zid_hex, "22".repeat(16));
        assert_eq!(sessions[0].whatami.as_deref(), Some("peer"));
        assert_eq!(sessions[0].region.as_deref(), Some("north"));
        assert_eq!(sessions[0].links[0].dst, "tcp/127.0.0.1:2");
        assert_eq!(members.len(), 1);
        assert_eq!(members[0].whatami, "client");
        assert_eq!(members[0].group, None);
    }
}

// The keys of the documents wz serves that upstream does not are `wz_session_core::wz_root`'s, so a host
// that serves one without the rest of the admin space names the same key.
#[cfg(feature = "alloc")]
pub use wz_session_core::wz_root::{
    capacity_report_key, snapshot_key, DOCUMENT_SPACE, WZ_EXTENSION_ROOT,
};

/// Answer a GET with the capacity report ([`wz_session_core::capacity::CapacityReport`]) as
/// `application/json` under [`capacity_report_key`], when the GET intersects that key and `read`
/// (the node's admin read permission, the same gate upstream's admin answers pass) permits.
///
/// `read = false` answers nothing, as every admin leg does: the querier receives only the
/// terminating Final, and the outcome is [`AdminAnswerOutcome::DeniedRead`] so the host says so.
/// A GET that does not intersect the key is served nothing and is not a denial.
#[cfg(feature = "alloc")]
pub fn answer_capacity_query(
    view: &wz_session_core::query_sink::QueryRef<'_>,
    out: &mut dyn wz_session_core::query_sink::ReplyOut,
    zid_hex: &str,
    read: bool,
    report: &wz_session_core::capacity::CapacityReport,
) -> AdminAnswerOutcome {
    let key = capacity_report_key(zid_hex);
    answer_wz_json(view, out, &key, read, || {
        let mut body = String::new();
        // Writing into a `String` cannot fail.
        let _ = report.write_json(&mut body);
        Some(body)
    })
}

/// Answer a GET with the latest resource snapshot as `application/json` under [`snapshot_key`],
/// when the GET intersects that key and `read` permits, exactly as [`answer_capacity_query`]
/// does. `latest` runs only for a GET that reaches the key and is allowed to read it, and answers
/// `None` before the host has taken its first snapshot, when there is nothing to serve: the GET
/// is then served no reply and is not a denial. The body is
/// [`Snapshot::write_json`](wz_session_core::resource_snapshot::Snapshot::write_json)'s, written by the
/// host that holds the sampler.
#[cfg(feature = "alloc")]
pub fn answer_snapshot_query(
    view: &wz_session_core::query_sink::QueryRef<'_>,
    out: &mut dyn wz_session_core::query_sink::ReplyOut,
    zid_hex: &str,
    read: bool,
    latest: impl FnOnce() -> Option<String>,
) -> AdminAnswerOutcome {
    answer_wz_json(view, out, &snapshot_key(zid_hex), read, latest)
}

/// What every document under [`WZ_EXTENSION_ROOT`] shares: reply `body()` as `application/json`
/// at `key` to a GET that intersects it, answer nothing to one that does not, and answer a denial
/// to one that does when `read` is false.
#[cfg(feature = "alloc")]
fn answer_wz_json(
    view: &wz_session_core::query_sink::QueryRef<'_>,
    out: &mut dyn wz_session_core::query_sink::ReplyOut,
    key: &str,
    read: bool,
    body: impl FnOnce() -> Option<String>,
) -> AdminAnswerOutcome {
    if !key_intersects_query(view.keyexpr, key) {
        return AdminAnswerOutcome::Served;
    }
    if !read {
        return AdminAnswerOutcome::DeniedRead;
    }
    let Some(body) = body() else {
        return AdminAnswerOutcome::Served;
    };
    let (packed_id, schema) = AdminLegEncoding::Json.parts();
    // A refusal here is the fixed backing's, which a router does not have; the sink counts it.
    let _ = out.send(
        wz_session_core::query_sink::AnswerParts::keyed_encoded_parts(
            key,
            body.as_bytes(),
            packed_id,
            schema,
        ),
    );
    AdminAnswerOutcome::Served
}

/// [`answer_router_admin_query`] written into buffers its caller supplies, with
/// the refusals reported as [`answer_admin_query_in`] reports them.
#[cfg(feature = "alloc")]
pub fn answer_router_admin_query_in<K: AdminBuffer, B: AdminBuffer>(
    key: &mut K,
    body: &mut B,
    view: &wz_session_core::query_sink::QueryRef<'_>,
    out: &mut dyn wz_session_core::query_sink::ReplyOut,
    ctx: &AdminRouterCtx,
) -> AdminAnswer {
    let mut run = LegRun {
        key,
        body,
        out,
        query: PreparedQuery::new(view.keyexpr),
        report: AdminAnswer::served(),
    };
    if !ctx.read {
        run.report.outcome = AdminAnswerOutcome::DeniedRead;
        return run.report;
    }
    // The reply legs are consumed ONLY under the feature; keep the signature
    // stable and consume the params here when the feature is off.
    #[cfg(feature = "adminspace-router-linkstate")]
    {
        let (zid_hex, whatami) = (ctx.zid_hex, ctx.whatami);

        // `linkstate/<region>` (`@/<zid>/<whatami>/linkstate/north`, text/plain),
        // one leg for each region whose graph the host passed.
        for (region, graph) in ctx.linkstate {
            run.serve_text(
                AdminLegEncoding::Text,
                |k| write_admin_linkstate_key(k, zid_hex, whatami, region),
                Ok(graph.as_str()),
            );
        }

        // `route/successor/**` — ONE reply per (src,dst) triple whose entry key
        // intersects the GET; body = the successor zid as a JSON string `"<hex>"`.
        for (src_hex, dst_hex, successor_hex) in ctx.successors {
            run.serve(
                AdminLegEncoding::Json,
                |k| {
                    write_admin_leg_key(k, zid_hex, whatami, "route/successor");
                    write_route_successor_entry_suffix(k, src_hex, dst_hex);
                },
                |b, _| {
                    wz_session_core::json::escape_into(successor_hex, b);
                    Ok(())
                },
            );
        }

        // `zext/limits/<plane>` — one reply per plane of the router tables the host passed.
        for limit in ctx.limits {
            run.serve(
                AdminLegEncoding::Json,
                |k| write_admin_table_limits_key(k, zid_hex, whatami, limit.plane.word()),
                |b, _| {
                    limit.write_json(b);
                    Ok(())
                },
            );
        }
    }
    run.report
}

/// R311y51 (§5.23 `adminspace-write`) — the typed intent a recognized admin
/// config-WRITE PUT decodes to. MVP affordance (NOT zenoh's full json5/json-pointer
/// config engine — see the [`AdminConfigWriteSpace`] fidelity caveat): the bespoke
/// `acl-deny` sub-key (R311y51), and — under `adminspace-config-hotreload` (R311y239)
/// — the `storage-add` / `storage-del` sub-keys that live-spawn / -despawn a storage
/// via the compiled storage-manager subsystem (the wz-native superset of zenoh's
/// config-hotreload, which is dlopen plugin start/stop — no wz analogue). The
/// variants are ALWAYS compiled (signature stability); only the PARSE arms that
/// construct the storage ones are `#[cfg]`-gated.
#[cfg(feature = "alloc")]
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AdminConfigWrite {
    /// R2644 — `.../config/<a/config/key/path> <json5>`: write ONE config key at
    /// runtime, which is the ONLY shape upstream's admin PUT has.
    ///
    /// The variants below are wz's own per-capability spellings, and each cost a
    /// decoder arm, an intent and a host arm to add. This one costs none of
    /// that: the key travels as data and the runtime places it against the
    /// registry of runtime-mutable keys.
    ///
    /// ⚠ NEITHER HALF IS VALIDATED HERE. This crate cannot see that registry —
    /// it is in the crate that depends on this one — so `key` may name nothing
    /// and `value` may not be JSON5. Both are checked where they are applied,
    /// and both refusals name the key. A host must not assume this intent is
    /// applicable merely because it decoded.
    ///
    /// ⚠ `AdminReadPermit` below is the LEGACY spelling of the key
    /// `adminspace/permissions/read`, which this variant now also carries. It
    /// stays because a foreign client speaks it and a lane witnesses it; it is
    /// not the shape to copy for a new key.
    SetKey {
        /// The upstream config key path, `/`-separated, exactly as the PUT spelled it.
        key: String,
        /// The value's JSON5 text, trimmed.
        value: String,
    },
    /// R2646 — `.../config/<a/config/key/path>` arriving as a DELETE: drop the
    /// override on ONE config key, which is upstream's other write shape
    /// (`zenoh/src/net/runtime/adminspace.rs` @ `PushBody::Del(_) => {`
    /// reaching @ `config.remove(key)`). The [`SetKey`](Self::SetKey) twin, and
    /// it carries no value because a `MsgDel` has no payload slot on the wire.
    ///
    /// ⚠ The same non-validation warning [`SetKey`](Self::SetKey) carries
    /// applies: `key` may name nothing, and the runtime refuses it by name.
    ///
    /// ⚠ The runtime applies this as "restore that key to its schema default",
    /// which is what a delete can mean against a config of TYPED FIELDS with no
    /// absent state — see `WzConfig::remove_by_key`, which carries the
    /// derivation and names what it does not cover.
    RemoveKey {
        /// The upstream config key path, `/`-separated, exactly as the DEL spelled it.
        key: String,
    },
    /// `.../config/acl-deny <keyexpr>` — deny the keyexpr carried in the payload.
    AclDeny(String),
    /// `.../config/storage-add <name>[@<volume_id>]:<keyexpr>` — live-spawn a
    /// storage `name` owning `key_expr`. The config-diff-driven subsystem
    /// activation the host applies via the runtime storage manager (R311y239).
    /// Split on the FIRST `:` only, so `key_expr` may itself contain `:`.
    AddStorage {
        /// The storage's unique name within the manager.
        name: String,
        /// The keyexpr the storage captures + answers on.
        key_expr: String,
        /// The volume the client NAMED, or `None` when it named none.
        ///
        /// R311y497 made this `Option`, and the distinction is the whole point:
        /// before it, the wire always said `"mem"` and the host unconditionally
        /// overrode it, so a client could not choose a volume and a host could not
        /// tell "the client wants mem" from "the client did not say". A
        /// `dlopen`ed volume (`storage-mgr-dynamic-volume-loading`) is
        /// unreachable from a foreign client without that distinction — which is
        /// what made this the follow-up R311y496 named and this round closed.
        ///
        /// `None` keeps the pre-y497 behaviour byte-for-byte:
        /// `to_storage_config` (under `adminspace-config-hotreload`) resolves it to `"mem"`,
        /// and a host that maps storages onto its own volume still may.
        volume_id: Option<String>,
        /// R2571 — the PER-STORAGE volume payload the client sent, the wire half
        /// of `StorageConfig::volume_cfg` (the wz-storage crate's, under `adminspace-config-hotreload`).
        /// EMPTY is upstream's `Value::Null`: the client named a bare volume id.
        ///
        /// Upstream's `volume` field is a string OR an object carrying a
        /// mandatory `id` plus arbitrary backend keys
        /// (`plugins/zenoh-backend-traits/src/config.rs` @ `Some(Value::Object(volume)) => {`).
        /// wz's wire had only the string
        /// form; `@<volume_id>?<k>=<v>&…` is the object form, and the mandatory
        /// `id` is structural here rather than checked — it is the `@` field
        /// itself, which was already refused when empty.
        ///
        /// R2802 — each value is the JSON value its text spells, for the reason
        /// `StorageConfig::volume_cfg`
        /// gives: `?read_only=true` is the boolean, `?read_only="true"` the
        /// string, and text that is no JSON5 value at all (`?dir=/srv/a`) is
        /// carried as the string it is. Upstream's admin plane is written in JSON
        /// and so never loses the type; this text form now keeps it too.
        volume_cfg: Vec<(String, wz_session_core::json5::Json5Value)>,
    },
    /// `.../config/storage-del <name>` — live-despawn the storage named `name`
    /// (RAII undeclare of its capture-sub + queryable). R311y239.
    RemoveStorage(String),
    /// R2696 — `.../config/volume-add <id>[@<backend>][?<k>=<v>&…]`: register a
    /// storage VOLUME at runtime, the half of the lifecycle that was reachable
    /// only at host startup.
    ///
    /// # Why this exists, and why its fields are upstream's
    ///
    /// Upstream's config-diff set carries `AddVolume` beside `AddStorage`
    /// (`plugins/zenoh-backend-traits/src/config.rs` @ `AddVolume(VolumeConfig),`),
    /// applied by `plugins/zenoh-plugin-storage-manager/src/lib.rs` @
    /// `fn spawn_volume`. wz could add a STORAGE over the wire and never a
    /// VOLUME, so a client could only ever mount on what the operator had already
    /// registered at startup — the residual this atom names as "no volume
    /// lifecycle from the wire".
    ///
    /// The fields are `VolumeConfig`'s, not invented: `volume_id` is its `name`,
    /// `backend` is its `backend`, and the `?k=v` pairs are its `rest`. The
    /// default follows upstream's own accessor
    /// (`plugins/zenoh-backend-traits/src/config.rs` @ `pub fn backend(&self) -> &str {`,
    /// whose body is `self.backend.as_deref().unwrap_or(&self.name)`): a named
    /// volume with no backend is backed by the backend of its own name, which is
    /// exactly how the demo host's `fs` volume is registered today.
    ///
    /// ⚠ UPSTREAM'S `paths` IS DELIBERATELY NOT CARRIED, and that is a scope line
    /// rather than an omission. `paths` names dynamic libraries to `dlopen`, and
    /// wz's dynamic-volume seam is a three-phase operator flow (load every path,
    /// refuse two libraries declaring one id, bind configs by declared id, only
    /// then register) whose refusals are operator errors reported before ANY
    /// volume is registered. Routing that through a per-client wire verb needs
    /// that flow's decisions re-made for a caller who cannot see the other
    /// clients' paths, which is its own round. A `volume-add` naming a backend no
    /// build compiled in is refused by name where it is applied.
    ///
    /// ⚠ Nothing is validated here, exactly as [`SetKey`](Self::SetKey) warns:
    /// this crate cannot see which backends the host compiled in, so `backend`
    /// may name nothing. The refusal names it at the host.
    AddVolume {
        /// The volume's id, unique within the manager. Upstream's `name`.
        volume_id: String,
        /// The backend to build it from, or `None` when the client named none —
        /// which resolves to `volume_id` itself, upstream's own default.
        backend: Option<String>,
        /// The backend's parameters, upstream's `rest`. Empty is a bare backend.
        volume_cfg: Vec<(String, String)>,
    },
    /// R2696 — `.../config/volume-del <id>`: unregister the volume named `id`
    /// AND tear down every storage hosted on it.
    ///
    /// THE CASCADE IS THE POINT, and it is upstream's: `kill_volume`
    /// (`plugins/zenoh-plugin-storage-manager/src/lib.rs` @ `fn kill_volume`)
    /// stops every storage in the volume's map before stopping the volume,
    /// because a storage outliving its volume answers out of a backend nothing
    /// can re-create. The intent therefore does NOT mean "unregister": it means
    /// the whole of upstream's operation, and the host applies it through
    /// `RuntimeStorageManager::remove_volume`, which owns both maps.
    ///
    /// ⚠ It is the one intent here whose effect reaches state the CLIENT did not
    /// name — the storages another client added onto that volume. That is
    /// upstream's semantics and the reason the reply reports which storages went.
    RemoveVolume(String),
    /// R2374 (§5.23 `adminspace-read`) — `.../config/admin-read true|false`: set
    /// this node's `adminspace.permissions.read` on the LIVE config.
    ///
    /// # Why this key and not another bespoke one
    ///
    /// The three sub-keys above are wz-shaped affordances with no single upstream
    /// pointer behind them. This one is different: `adminspace/permissions/read`
    /// is a key upstream's own admin PUT can write, because upstream's config is a
    /// json5 document and its write path routes any pointer into the live
    /// `Config` -- the same admin handler this module's header already cites for
    /// the read gate. So a wz node that could not be told
    /// to change its own read permit over the wire was NARROWER than upstream on a
    /// key upstream carries -- which is a divergence, where inventing a fourth
    /// bespoke intent would have been a widening.
    ///
    /// It is what makes the read gate's LIVENESS observable from outside the
    /// process: before this, nothing on a wz node's wire could move its
    /// permissions, so "the permit is re-read per GET" could only be witnessed by
    /// a test that reached inside. See
    /// `wz_storage_host_adminspace_read_permit_flips_over_the_wire`.
    AdminReadPermit(bool),
    /// R2393 (`router-connect-reconcile`) — `.../config/connect-add <endpoint>[,…]`
    /// — dial these endpoints now. Upstream has no such trigger: it re-reads its
    /// connect list only when a session closes, so this is wz's own.
    ///
    /// # Why this key is admissible, on the test [`AdminReadPermit`](Self::AdminReadPermit) used
    ///
    /// The atom's last live residual said wz's runtime connect ADD is reachable only
    /// from a ONE-SHOT CLI argument (`--connect-after`), where upstream re-reads the
    /// list on a config change
    /// (`zenoh/src/net/runtime/orchestrator.rs` @ `connect_peers`). That
    /// is a DIVERGENCE on a capability upstream HAS, not a wz affordance nobody asked
    /// for — the same test that admitted the read permit and would have refused a
    /// bespoke fifth intent.
    ///
    /// Deliberately an ADD, mirroring the mechanism behind it: the reconcile seam is
    /// add-only because a close-removed teardown is a Client-only mesh-blackhole
    /// footgun the atom excludes on purpose, and an intent that could REMOVE would be
    /// wider than what it drives.
    ///
    /// The payload is one or more endpoints separated by `,`. An empty payload, or
    /// any empty element, is `Malformed` — never a partial dial, because a node told
    /// to join two peers and silently joining one is the shape an operator cannot
    /// see.
    ConnectAdd(alloc::vec::Vec<alloc::string::String>),
}

#[cfg(feature = "adminspace-config-hotreload")]
impl AdminConfigWrite {
    /// R311y239 — the intent → [`wz_storage::storage_config::StorageConfig`] SSOT: an
    /// [`AddStorage`](Self::AddStorage) intent maps to a `StorageConfig` (zenoh-faithful
    /// defaults, [`StorageConfig::new`](wz_storage::storage_config::StorageConfig::new)) the
    /// runtime storage manager spawns, on the volume it names or, when it names none, where
    /// `unnamed` places it (the in-memory one is [`DEFAULT_STORAGE_VOLUME_ID`]); any other
    /// intent yields `None`. Kept here (not at the runtime layer) because both the intent and
    /// `StorageConfig` sit below the runtime — one mapping, no drift.
    pub fn to_storage_config(
        &self,
        unnamed: &UnnamedStorageVolume,
    ) -> Option<Result<wz_storage::storage_config::StorageConfig, StorageDocumentRefusal>> {
        let AdminConfigWrite::AddStorage {
            name,
            key_expr,
            volume_id,
            volume_cfg,
        } = self
        else {
            return None;
        };
        Some(
            storage_volume(
                name,
                volume_id.as_deref(),
                volume_cfg,
                unnamed,
                DEFAULT_STORAGE_VOLUME_ID,
            )
            .map(|(volume_id, volume_cfg)| {
                let mut config =
                    wz_storage::storage_config::StorageConfig::new(name, key_expr, &volume_id);
                // R2571 — the per-storage payload rides with it, which keeps the field from
                // being a knob nothing fills: `Volume::create_storage` already takes
                // `&StorageConfig`, as upstream hands `volume_cfg` to `create_storage`.
                config.volume_cfg = volume_cfg;
                config
            }),
        )
    }

    /// The storage manager's document (`plugins/storage_manager`, upstream's `PluginConfig`)
    /// this intent leaves of `document`, or why it leaves none; `None` for an intent that is not
    /// one of the four storage ones.
    ///
    /// A node that runs the storage manager as a plugin hosts what that document declares and
    /// applies a write of it as the difference to the one before
    /// (`wz_storage::storage_plugin_config::diffs`), so an intent written as the document it
    /// leaves reaches the storages by the one path a write of the document takes, and the
    /// document a node reports is what it hosts. The intent keeps the meaning it has on every
    /// host: an add names what the document does not declare yet and a removal what it does, a
    /// storage that names no volume is where `unnamed` places it (the manager's built-in volume,
    /// [`MEMORY_VOLUME`](wz_storage::storage_plugin_config::MEMORY_VOLUME), unless the node
    /// hosts such storages on a filesystem volume), and a removed volume takes the storages
    /// declared on it, upstream's `kill_volume`.
    ///
    /// Each member it writes is in the form upstream's reader takes: a storage is
    /// `{ key_expr, volume }`, its volume the bare id or, with per-storage parameters, the object
    /// `{ id, ... }`; a volume is `{ backend?, ... }` with its parameters as strings, as the
    /// wire carries them.
    pub fn storage_manager_document(
        &self,
        mut document: wz_session_core::json5::Json5Value,
        unnamed: &UnnamedStorageVolume,
    ) -> Option<Result<wz_session_core::json5::Json5Value, StorageDocumentRefusal>> {
        use wz_session_core::json5::Json5Value;
        if !matches!(
            self,
            AdminConfigWrite::AddStorage { .. }
                | AdminConfigWrite::RemoveStorage(_)
                | AdminConfigWrite::AddVolume { .. }
                | AdminConfigWrite::RemoveVolume(_)
        ) {
            return None;
        }
        let Json5Value::Object(root) = &mut document else {
            return Some(Err(StorageDocumentRefusal::NotAnObject("")));
        };
        let edited = match self {
            AdminConfigWrite::AddStorage {
                name,
                key_expr,
                volume_id,
                volume_cfg,
            } => document_section(root, "storages").and_then(|storages| {
                if storages.iter().any(|(declared, _)| declared == name) {
                    return Err(StorageDocumentRefusal::StorageDeclared(name.clone()));
                }
                let (volume_id, volume_cfg) = storage_volume(
                    name,
                    volume_id.as_deref(),
                    volume_cfg,
                    unnamed,
                    wz_storage::storage_plugin_config::MEMORY_VOLUME,
                )?;
                let volume = if volume_cfg.is_empty() {
                    Json5Value::String(volume_id)
                } else {
                    Json5Value::Object(
                        core::iter::once((String::from("id"), Json5Value::String(volume_id)))
                            .chain(volume_cfg)
                            .collect(),
                    )
                };
                storages.push((
                    name.clone(),
                    Json5Value::Object(alloc::vec![
                        (
                            String::from("key_expr"),
                            Json5Value::String(key_expr.clone())
                        ),
                        (String::from("volume"), volume),
                    ]),
                ));
                Ok(())
            }),
            AdminConfigWrite::RemoveStorage(name) => {
                document_section(root, "storages").and_then(|storages| {
                    let before = storages.len();
                    storages.retain(|(declared, _)| declared != name);
                    if storages.len() == before {
                        return Err(StorageDocumentRefusal::StorageUndeclared(name.clone()));
                    }
                    Ok(())
                })
            }
            AdminConfigWrite::AddVolume {
                volume_id,
                backend,
                volume_cfg,
            } => document_section(root, "volumes").and_then(|volumes| {
                if volumes.iter().any(|(declared, _)| declared == volume_id) {
                    return Err(StorageDocumentRefusal::VolumeDeclared(volume_id.clone()));
                }
                let declaration = backend
                    .iter()
                    .map(|backend| (String::from("backend"), Json5Value::String(backend.clone())))
                    .chain(
                        volume_cfg
                            .iter()
                            .map(|(key, value)| (key.clone(), Json5Value::String(value.clone()))),
                    )
                    .collect();
                volumes.push((volume_id.clone(), Json5Value::Object(declaration)));
                Ok(())
            }),
            AdminConfigWrite::RemoveVolume(volume_id) => remove_document_volume(root, volume_id),
            _ => unreachable!("the four storage intents were matched above"),
        };
        Some(edited.map(|()| document))
    }
}

/// Why a storage intent leaves no storage manager's document
/// ([`AdminConfigWrite::storage_manager_document`]).
#[cfg(feature = "adminspace-config-hotreload")]
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StorageDocumentRefusal {
    /// The document, or its member of this name (`storages`, `volumes`), is not an object; the
    /// document itself is named by the empty member.
    NotAnObject(&'static str),
    /// An add names a storage the document declares.
    StorageDeclared(String),
    /// A removal names a storage the document does not declare.
    StorageUndeclared(String),
    /// An add names a volume the document declares.
    VolumeDeclared(String),
    /// A removal names a volume the document does not declare.
    VolumeUndeclared(String),
    /// An add names no volume, the node places such a storage on the filesystem volume
    /// `volume` in the directory of its name, and the name `storage` cannot be one.
    NameIsNoDirectory {
        /// The storage the add names.
        storage: String,
        /// The filesystem volume the node places it on.
        volume: String,
    },
}

#[cfg(feature = "adminspace-config-hotreload")]
impl core::fmt::Display for StorageDocumentRefusal {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        let plugin = wz_storage::storage_plugin_config::STORAGE_MANAGER_PLUGIN;
        match self {
            StorageDocumentRefusal::NotAnObject("") => {
                write!(f, "plugins/{plugin} is not an object")
            }
            StorageDocumentRefusal::NotAnObject(member) => {
                write!(f, "`{member}` of plugins/{plugin} is not an object")
            }
            StorageDocumentRefusal::StorageDeclared(name) => {
                write!(f, "a storage named '{name}' is already declared")
            }
            StorageDocumentRefusal::StorageUndeclared(name) => {
                write!(f, "no storage named '{name}' is declared")
            }
            StorageDocumentRefusal::VolumeDeclared(id) => {
                write!(f, "a volume named '{id}' is already declared")
            }
            StorageDocumentRefusal::VolumeUndeclared(id) => {
                write!(f, "no volume named '{id}' is declared")
            }
            StorageDocumentRefusal::NameIsNoDirectory { storage, volume } => write!(
                f,
                "storage '{storage}' names no volume and would be placed on the filesystem \
                 volume '{volume}' in the directory of its name, which is one path segment: \
                 not empty, '.' or '..', and without '/', '\\', ':' or NUL"
            ),
        }
    }
}

#[cfg(feature = "adminspace-config-hotreload")]
impl core::error::Error for StorageDocumentRefusal {}

/// The member `key` of the document's root, an object, made empty when the document has none.
#[cfg(feature = "adminspace-config-hotreload")]
fn document_section<'d>(
    root: &'d mut Vec<(String, wz_session_core::json5::Json5Value)>,
    key: &'static str,
) -> Result<&'d mut Vec<(String, wz_session_core::json5::Json5Value)>, StorageDocumentRefusal> {
    use wz_session_core::json5::Json5Value;
    // The last of a key written twice is the one a reader keeps.
    let at = match root.iter().rposition(|(member, _)| member == key) {
        Some(at) => at,
        None => {
            root.push((String::from(key), Json5Value::Object(Vec::new())));
            root.len() - 1
        }
    };
    match &mut root[at].1 {
        Json5Value::Object(entries) => Ok(entries),
        _ => Err(StorageDocumentRefusal::NotAnObject(key)),
    }
}

/// Remove the volume `volume_id` from the document and the storages declared on it.
#[cfg(feature = "adminspace-config-hotreload")]
fn remove_document_volume(
    root: &mut Vec<(String, wz_session_core::json5::Json5Value)>,
    volume_id: &str,
) -> Result<(), StorageDocumentRefusal> {
    let volumes = document_section(root, "volumes")?;
    let before = volumes.len();
    volumes.retain(|(declared, _)| declared != volume_id);
    if volumes.len() == before {
        return Err(StorageDocumentRefusal::VolumeUndeclared(String::from(
            volume_id,
        )));
    }
    document_section(root, "storages")?
        .retain(|(_, storage)| declared_volume(storage) != Some(volume_id));
    Ok(())
}

/// The volume a storage's declaration names: its `volume`, or that object's `id`.
#[cfg(feature = "adminspace-config-hotreload")]
fn declared_volume(storage: &wz_session_core::json5::Json5Value) -> Option<&str> {
    use wz_session_core::json5::Json5Value;
    match storage.get("volume")? {
        Json5Value::String(id) => Some(id.as_str()),
        volume @ Json5Value::Object(_) => match volume.get("id")? {
            Json5Value::String(id) => Some(id.as_str()),
            _ => None,
        },
        _ => None,
    }
}

/// R311y51 (§5.23 `adminspace-write`) — the outcome of gating + decoding an admin
/// config-WRITE PUT, so the caller logs each case as zenoh does (a permission
/// deny is an `error`, `adminspace.rs:397`; a malformed / unknown write is benign).
#[cfg(feature = "alloc")]
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AdminConfigWriteOutcome {
    /// Permitted + recognized: the caller applies this intent.
    Apply(AdminConfigWrite),
    /// `permissions.write == false`: rejected before decode, the wz mirror of
    /// zenoh's `if !permissions().write { error!; return }` (`adminspace.rs:396`).
    Denied,
    /// The PUT key is not under the `@/<zid>/<whatami>/config/` write prefix
    /// (e.g. the bare `.../config` GET key the `/**` subscriber also matches) —
    /// silently ignored, not a write.
    NotAWrite,
    /// A recognized sub-key with an unusable payload (an empty `acl-deny`, or a
    /// `storage-add`/`storage-del` with an empty name / keyexpr / no `:`).
    Malformed,
    /// An unrecognized sub-key — `acl-deny` (always) + `storage-add`/`storage-del`
    /// (under `adminspace-config-hotreload`) are decoded; the full json5 engine is
    /// deferred. The caller logs + ignores an unknown sub-key.
    UnknownKey(String),
    /// R2646 — the sub-key IS recognized, and a DELETE of it means nothing.
    ///
    /// Distinct from both neighbours on purpose. `Malformed` would blame a
    /// payload, and a delete has none to blame; `UnknownKey` would claim wz has
    /// never heard of the sub-key. The population is exactly wz's own
    /// capability-named sub-keys (`acl-deny`, `connect-add`, `storage-add`,
    /// `storage-del`, `admin-read`), which name ACTIONS rather than config
    /// paths — deleting an action has no meaning, whereas deleting a config key
    /// has one upstream states. Upstream never meets this case because it has
    /// no such sub-keys: every one of its admin writes is a config path.
    NotDeletable(String),
    /// R2660 — the PUT carried a payload that is not UTF-8, so there is no text
    /// to interpret and nothing is written.
    ///
    /// ⛔ NOT `Malformed`, and the distinction is upstream's own. Upstream
    /// decodes the payload ONCE per Put and, on failure, logs "Received non utf8
    /// conf value" and performs no write —
    /// `zenoh/src/net/runtime/adminspace.rs` @ `Received non utf8 conf value`.
    /// `Malformed` here says "the text was read and
    /// means nothing usable"; this says the bytes were never text. Collapsing
    /// them would tell an operator their value was rejected when the truth is
    /// their ENCODING was.
    ///
    /// ⚠ IT OUTRANKS `UnknownKey` AND IS OUTRANKED BY `NotAWrite`, which is
    /// upstream's order rather than a choice: it returns at the keyexpr
    /// membership test before touching the payload, and decides whether the key
    /// is one it holds only at `insert`, which is AFTER the utf8 decode. So a
    /// broken byte under an unrecognized sub-key reports the encoding, not the
    /// name.
    NotUtf8,
    /// R2661 — the keyexpr intersects this node's config space but puts a `**`
    /// where the space's format writes a ONE-CHUNK slot (`${zid:*}` /
    /// `${whatami:*}`), so it addresses a SET of config spaces without saying
    /// which chunks are the sub-key. Nothing is written.
    ///
    /// ⛔ NOT `NotAWrite`, and the distinction is the whole reason this variant
    /// exists. `NotAWrite` means "not my config space", and its handler arm is
    /// SILENT BY DESIGN — every node on a bus sees every other node's admin
    /// writes and must not log them. This case is the opposite: the write IS
    /// aimed at this space, and wz is declining to guess the alignment. Folding
    /// it into `NotAWrite` would make wz drop, without a word, a write upstream
    /// applies — the exact shape of defect this gate exists to prevent.
    ///
    /// ⚠ IT IS A DELIBERATE DIVERGENCE FROM UPSTREAM, counted rather than
    /// asserted — see [`AdminConfigWriteSpace::subkey`] for the census and for
    /// the proof that such a keyexpr's sub-key is UNDERDETERMINED, so upstream's
    /// greedy `KeFormat::parse` answers with one arbitrary member of a set whose
    /// members disagree. On a write plane, applying a key the operator did not
    /// name is worse than applying none.
    AmbiguousSpaceAddress,
}

/// R2646 — the body of an admin config write, as the wire carries it.
///
/// Upstream's write gate is ONE gate that checks the permission once, extracts
/// the key once, and then matches on the body
/// (`zenoh/src/net/runtime/adminspace.rs` @ `match &msg.payload {`). This type
/// is what lets `parse_admin_config_write` have that shape instead of a
/// second entry point for deletes, which would have put the permission check in
/// two places.
///
/// ⭐ A TYPE RATHER THAN AN `is_delete` FLAG BESIDE THE PAYLOAD, and the
/// difference is the point: a flag makes `(payload = b"x", is_delete = true)`
/// representable and meaningless, and a decoder reached from the wire must not
/// have states its caller can only get wrong. A `MsgDel` has no payload slot,
/// so `Del` carries nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AdminConfigWriteBody<'a> {
    /// A `MsgPut` body and its payload bytes.
    Put(&'a [u8]),
    /// A `MsgDel` body, which carries no payload.
    Del,
}

impl<'a> AdminConfigWriteBody<'a> {
    // R2661 — `put_payload()` IS GONE. It was the accessor every action arm
    // used to say "this arm needs a value", and R2660 replaced all five with a
    // single decode ahead of the sub-key match, leaving it with zero callers
    // while its doc still claimed "there is no way to reach an arm's payload
    // logic without having answered the question". Being `pub`, dead-code
    // analysis said nothing. The pattern it served no longer exists, so neither
    // does it: `Option<&str>` from that one decode is what an arm now refuses
    // on, and keeping a `pub` accessor with a false doc beside it is worse than
    // having none.

    /// The body an inbound sample carries.
    ///
    /// THE one derivation of "which body is this", living beside the type
    /// rather than in each host. Three hosts subscribe to the config write
    /// keyexpr in this tree, and a mapping written three times is three chances
    /// to pass `sample.payload()` under a Del — which is not a hypothetical:
    /// until R2646 every one of them passed exactly that, because the payload
    /// was all the gate accepted.
    pub fn of_sample(sample: &wz_session_core::sink::SampleRef<'a>) -> Self {
        match sample.kind {
            wz_session_core::sample_kind::SampleKind::Put => Self::Put(sample.payload),
            wz_session_core::sample_kind::SampleKind::Del => Self::Del,
        }
    }
}

/// R2658 — wz's OWN sub-key vocabulary under the config write prefix, closed and
/// stated once.
///
/// Upstream has no action names in that space at all: every sub-key of `config/`
/// is a config PATH there. wz put seven verbs of its own beside them, and
/// `parse_admin_config_write` needs a discriminator between the two
/// vocabularies. This const is wz's half of it — the half this crate owns — and
/// the config half arrives as the `is_config_key` parameter, because the
/// runtime-mutable registry lives in a crate that depends on this one.
///
/// ⛔ IT CARRIES ALL SEVEN UNCONDITIONALLY, including the four whose arms are
/// `#[cfg(feature = "adminspace-config-hotreload")]`. That is the whole reason
/// it is load-bearing rather than documentation: on a build that compiles those
/// arms out, `storage-add` must still not read as a config path — it is a name
/// wz owns, and the honest answer for it is the same `UnknownKey` a caller got
/// before, not a config write the runtime would refuse a crate away under a
/// different message. A predicate this crate cannot see must not be able to
/// claim one of wz's verbs, whatever it answers.
pub const ADMIN_CONFIG_WRITE_ACTIONS: &[&str] = &[
    "acl-deny",
    "connect-add",
    "storage-add",
    "storage-del",
    // R2696 — the VOLUME half of the same lifecycle. They join for the reason
    // the paragraph above gives about `storage-add`: a build with the hotreload
    // arms compiled out must answer `UnknownKey` for a verb wz owns, never treat
    // it as a config path.
    "volume-add",
    "volume-del",
    "admin-read",
];

/// R311y51 (§5.23 `adminspace-write`) — the Session-independent config-WRITE
/// permission gate + decoder, the write-side SSOT mirror of [`answer_admin_query`]
/// (the read SSOT). Gates on `permissions_write` FIRST — the wz mirror of zenoh's
/// `if !conf.adminspace.permissions().write { return }` at the top of the admin
/// `send_push` handler (`adminspace.rs:396`) — and only then asks the
/// [`AdminConfigWriteSpace`] whether the keyexpr belongs to this node's config
/// space, and decodes the sub-key it names there.
///
/// The caller supplies `permissions_write`, which is
/// [`AdminSpacePermissions::write`] (default `false`, the zenoh asymmetry), so
/// this decoder stays feature-toggle-independent (the gate is the value, not a
/// cfg here). R2822: there is no longer a build that passes a constant `true`;
/// a host exists only where `adminspace-write` is compiled. The payload
/// is decoded lossily then trimmed, byte-for-byte the demo's prior inline parse.
///
/// R2646 — `body` replaced a bare `payload: &[u8]`, so this gate covers BOTH of
/// upstream's write shapes rather than only the Put. The permission check
/// therefore still happens exactly once for both, which is the property that
/// would have been lost to a separate `parse_admin_config_delete`: a delete is
/// a write, and a node that gates one and not the other has a write path that
/// ignores `permissions.write`.
///
/// R2658 — `is_config_key` answers "is this sub-key a config key this node can
/// place". It is a PARAMETER because the registry that knows lives in
/// `wz-runtime-tokio`, which depends on this crate and not the other way round:
/// before this, the decoder had no config vocabulary at all and substituted a
/// shape heuristic (`subkey.contains('/')`) for one. See
/// [`ADMIN_CONFIG_WRITE_ACTIONS`] for the half of the discriminator this crate
/// owns.
///
/// ⚠ THE PREDICATE IS THE ACCEPTANCE BOUNDARY, NOT "does wz honour it". A key
/// upstream carries and wz deliberately ignores (`plugins`) must answer `true`
/// here, so it decodes as a config write and is refused BY NAME where it is
/// applied. R2644 built a three-way distinction — never-heard-of /
/// known-and-ignored / known-and-not-runtime-mutable — and a predicate narrowed
/// to "honoured" collapses the middle case into the first.
#[cfg(feature = "alloc")]
pub fn parse_admin_config_write(
    space: &AdminConfigWriteSpace,
    keyexpr: &str,
    body: AdminConfigWriteBody<'_>,
    permissions_write: bool,
    is_config_key: &dyn Fn(&str) -> bool,
) -> AdminConfigWriteOutcome {
    if !permissions_write {
        return AdminConfigWriteOutcome::Denied;
    }
    // R2661 — MEMBERSHIP IS THE SPACE'S ANSWER, not a `strip_prefix` of a
    // literal a caller built. Upstream asks the same question with keyexpr SET
    // semantics and in three steps; [`AdminConfigWriteSpace::subkey`] is those
    // three steps, and the refusal it returns is the one that gets reported.
    let subkey = match space.subkey(keyexpr) {
        Ok(subkey) => subkey,
        Err(outcome) => return outcome,
    };
    // R2646 — THE KEY IS MATCHED FIRST AND THE BODY SECOND, which is upstream's
    // own order (`adminspace.rs` extracts `key` and only then reaches `match
    // &msg.payload`). Each action sub-key below asks whether the single decode
    // below produced text and
    // answers `NotDeletable` when there is none, so "which sub-keys exist" is
    // stated ONCE — by these arms — instead of once here and once in a list of
    // deletable names that would drift from them. The feature-gated arms are
    // the proof this matters: a second list would have to carry their `#[cfg]`s
    // too, and a build where it did not would answer `NotDeletable` for a
    // sub-key it does not have.
    //
    // ⛔⛔ R2660 — THE PAYLOAD IS DECODED ONCE, HERE, and every arm below takes
    // the `&str`. It used to be decoded per arm with `String::from_utf8_lossy`
    // in six places, which SUBSTITUTES U+FFFD for an invalid byte and then
    // writes: an `acl-deny` carrying a bad byte installed a deny keyexpr with a
    // replacement character in it. Upstream refuses such a write outright —
    // `zenoh/src/net/runtime/adminspace.rs` @ `Received non utf8 conf value` —
    // and it decodes ONCE inside the Put arm for the same
    // reason this does: six decoders are six chances to differ.
    //
    // ⚠ THE POSITION IS THE PRECEDENCE. It sits AFTER the prefix strip, so a
    // write for another node's config space still answers `NotAWrite` without
    // the payload being read — upstream returns at its membership test before
    // touching it. And it sits BEFORE the sub-key match, so a broken byte
    // outranks `UnknownKey`, which is again upstream's order: it decides whether
    // the key is one it holds at `insert`, after the decode.
    let text = match body {
        AdminConfigWriteBody::Put(payload) => match core::str::from_utf8(payload) {
            Ok(text) => Some(text),
            Err(_) => return AdminConfigWriteOutcome::NotUtf8,
        },
        AdminConfigWriteBody::Del => None,
    };
    match subkey {
        "acl-deny" => {
            let Some(deny) = text else {
                return AdminConfigWriteOutcome::NotDeletable(String::from(subkey));
            };
            let deny = deny.trim();
            if deny.is_empty() {
                AdminConfigWriteOutcome::Malformed
            } else {
                AdminConfigWriteOutcome::Apply(AdminConfigWrite::AclDeny(String::from(deny)))
            }
        }
        // R2393 (router-connect-reconcile) — `connect-add <ep>[,<ep>…]`: the live
        // config-change producer for the runtime connect list, beside the one-shot
        // `--connect-after` timer that was until now its ONLY producer. The dial
        // machinery is untouched; this decodes an intent and the host feeds the
        // `ReconcileSender` the accept loop already drains.
        //
        // ALL-OR-NOTHING on the split: a trailing or doubled `,` makes the WHOLE
        // payload Malformed rather than dialling the members that did parse. A
        // partially-applied connect list is the one outcome an operator cannot
        // observe from outside — the node comes up, joins some peers, reports
        // nothing — and it is the same reasoning the `admin-read` arm gives for
        // refusing anything but a strict `true`/`false`.
        //
        // Ungated for the reason the whole decoder is: the gate is the VALUE
        // `permissions_write`, not a `#[cfg]`. A host holding no reconcile sender
        // simply has nothing to apply it to, and says so.
        "connect-add" => {
            let Some(raw) = text else {
                return AdminConfigWriteOutcome::NotDeletable(String::from(subkey));
            };
            let eps: alloc::vec::Vec<alloc::string::String> = raw
                .split(',')
                .map(|e| alloc::string::String::from(e.trim()))
                .collect();
            if eps.iter().any(|e| e.is_empty()) {
                AdminConfigWriteOutcome::Malformed
            } else {
                AdminConfigWriteOutcome::Apply(AdminConfigWrite::ConnectAdd(eps))
            }
        }
        // R311y239 (adminspace-config-hotreload) — the config-diff-driven storage
        // lifecycle. `storage-add <name>:<keyexpr>` decodes to AddStorage (split on the
        // FIRST `:` only, so the keyexpr may contain `:`; volume is always the in-memory
        // one — the host live-spawns it via the runtime storage manager); an empty name
        // or keyexpr is Malformed. Gated so a build without the feature falls the
        // sub-key through to UnknownKey (signature-stable; the decoder is one SSOT).
        #[cfg(feature = "adminspace-config-hotreload")]
        "storage-add" => {
            let Some(payload) = text else {
                return AdminConfigWriteOutcome::NotDeletable(String::from(subkey));
            };
            match parse_storage_add_payload(payload) {
                Some((name, key_expr, volume_id, volume_cfg)) => {
                    AdminConfigWriteOutcome::Apply(AdminConfigWrite::AddStorage {
                        name,
                        key_expr,
                        volume_id,
                        volume_cfg,
                    })
                }
                None => AdminConfigWriteOutcome::Malformed,
            }
        }
        // `storage-del <name>` — despawn the named storage; empty name is Malformed.
        #[cfg(feature = "adminspace-config-hotreload")]
        "storage-del" => {
            let Some(name) = text else {
                return AdminConfigWriteOutcome::NotDeletable(String::from(subkey));
            };
            let name = name.trim();
            if name.is_empty() {
                AdminConfigWriteOutcome::Malformed
            } else {
                AdminConfigWriteOutcome::Apply(AdminConfigWrite::RemoveStorage(String::from(name)))
            }
        }
        // R2696 — the VOLUME half of the same lifecycle, gated with the storage
        // half for the same reason: a build without the feature must answer
        // UnknownKey rather than decode an intent no host here can apply.
        // `volume-add <id>[@<backend>][?k=v&…]`.
        #[cfg(feature = "adminspace-config-hotreload")]
        "volume-add" => {
            let Some(payload) = text else {
                return AdminConfigWriteOutcome::NotDeletable(String::from(subkey));
            };
            match parse_volume_add_payload(payload) {
                Some(intent) => AdminConfigWriteOutcome::Apply(intent),
                None => AdminConfigWriteOutcome::Malformed,
            }
        }
        // `volume-del <id>` — unregister the volume AND tear down the storages
        // hosted on it (upstream's `kill_volume` cascade). Empty id is Malformed.
        #[cfg(feature = "adminspace-config-hotreload")]
        "volume-del" => {
            let Some(volume_id) = text else {
                return AdminConfigWriteOutcome::NotDeletable(String::from(subkey));
            };
            let volume_id = volume_id.trim();
            if volume_id.is_empty() {
                AdminConfigWriteOutcome::Malformed
            } else {
                AdminConfigWriteOutcome::Apply(AdminConfigWrite::RemoveVolume(String::from(
                    volume_id,
                )))
            }
        }
        // R2374 (§5.23 adminspace-read) — `admin-read true|false`, the one sub-key
        // here that names a key UPSTREAM's config document also carries
        // (`adminspace/permissions/read`). Ungated for the reason this decoder is
        // ungated everywhere: the gate is the VALUE `permissions_write`, not a
        // `#[cfg]`, so a build with the read gate compiled out still decodes the
        // intent and its host is free to apply it to a permit nothing consults.
        //
        // Strict `true` / `false` after trimming, and anything else is Malformed
        // rather than falsy: a permission that reads "yes" as "deny" is the
        // failure this whole gate exists to prevent, and a typo must be reported
        // to the operator rather than silently locking or unlocking a node.
        "admin-read" => {
            let Some(value) = text else {
                return AdminConfigWriteOutcome::NotDeletable(String::from(subkey));
            };
            match value.trim() {
                "true" => AdminConfigWriteOutcome::Apply(AdminConfigWrite::AdminReadPermit(true)),
                "false" => AdminConfigWriteOutcome::Apply(AdminConfigWrite::AdminReadPermit(false)),
                _ => AdminConfigWriteOutcome::Malformed,
            }
        }
        // R2644 — THE GENERIC CONFIG PATH, which is the only shape upstream has:
        // its admin PUT carries the config key as the suffix and the value as
        // the payload, and it refuses an unknown path at insert. wz grew a
        // bespoke sub-key per capability instead (`acl-deny`, `storage-add`,
        // `admin-read`), which is why writing a new key has cost a new arm here
        // plus a new intent plus a host edit. This arm is the one that scales.
        //
        // ⛔ THE KEY IS NOT PLACED HERE, and that is forced rather than lazy:
        // the runtime-mutable registry lives in `wz-runtime-tokio`, which
        // depends on THIS crate and not the other way round, so this decoder
        // structurally cannot reach it. The runtime refuses an unplaceable key
        // by name when it applies — the same split every other arm here uses,
        // shape decided here and applied there.
        //
        // ⛔⛔ R2658 — WHAT IS DECIDED HERE IS *WHICH VOCABULARY THE SUB-KEY IS
        // IN*, and until this round that question was answered by the key's
        // SHAPE. The arm read `other if other.contains('/')`, i.e. "a config key
        // has more than one segment", and the comment it carried admitted the
        // bound while calling it inert: a single-segment config key reached
        // `UnknownKey` below. R2651 honoured `downsampling` and
        // `low_pass_filter` and R2654 made every runtime-mutable key writable
        // through the sinks, at which point a wire write to `downsampling`
        // decoded `UnknownKey` on a node that could apply it while its MEMBER
        // form `downsampling/id=x` — one `/` longer — decoded fine. A key whose
        // whole-value write is unreachable while one of its rows is reachable is
        // not a bound, it is a defect, and the shape heuristic is what generated
        // it.
        //
        // THE BASE WAS THE MISSING VOCABULARY, NOT THE HEURISTIC. A classifier
        // with no list of config keys substitutes something that correlates with
        // one; `contains('/')` correlated until it did not. So the list is now a
        // PARAMETER (`is_config_key`), supplied by the crate that owns the
        // registry, and the two vocabularies are named rather than guessed:
        //
        //     a name wz owns       -> its arm, or `UnknownKey` if this build
        //                             compiled that arm out
        //     else a config key    -> HERE
        //     else                 -> `UnknownKey`
        //
        // ⚠ THE LAST LINE IS NOT SPARE. R2644 pinned `acl-denyy` — a typo of
        // `acl-deny` — as decoding `UnknownKey`, because a typo of a bespoke
        // sub-key that silently became a config write would be refused a whole
        // crate away under a different message. A plain catch-all here would
        // lose that control to buy the single-segment key; the predicate buys
        // both, because a typo is in NEITHER vocabulary.
        //
        // ⚠ AND `ADMIN_CONFIG_WRITE_ACTIONS` IS CHECKED FIRST rather than left
        // to arm order: the arms above are the five names, but two of them are
        // `#[cfg]`-gated, so on a build without `adminspace-config-hotreload`
        // there IS no `storage-add` arm for this one to sit after. The const is
        // what keeps a name wz owns out of the config vocabulary on every build,
        // whatever the supplied predicate answers about it.
        //
        // R2646 — the one arm that takes BOTH bodies, because it is the one that
        // names a config PATH rather than an action, and a config path is
        // exactly what upstream's delete removes.
        other if !ADMIN_CONFIG_WRITE_ACTIONS.contains(&other) && is_config_key(other) => match text
        {
            Some(value) => {
                let value = value.trim();
                AdminConfigWriteOutcome::Apply(AdminConfigWrite::SetKey {
                    key: String::from(other),
                    value: String::from(value),
                })
            }
            None => AdminConfigWriteOutcome::Apply(AdminConfigWrite::RemoveKey {
                key: String::from(other),
            }),
        },
        other => AdminConfigWriteOutcome::UnknownKey(String::from(other)),
    }
}

/// The volume an [`AddStorage`](AdminConfigWrite::AddStorage) that named none
/// resolves to — the in-memory volume every host registers.
///
/// Named rather than repeated because it is the value the wire encoded
/// unconditionally before R311y497, so it is what "unchanged for a legacy
/// payload" means, in one place.
#[cfg(feature = "adminspace-config-hotreload")]
pub const DEFAULT_STORAGE_VOLUME_ID: &str = "mem";

/// Where the node that hosts the storage manager places a storage whose
/// [`AddStorage`](AdminConfigWrite::AddStorage) named no volume. The node states it, not the
/// client: a storage's volume is a choice of the deployment, as upstream's storages are
/// configured on the node that runs them, and a client that names a volume gets that one.
#[cfg(feature = "adminspace-config-hotreload")]
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum UnnamedStorageVolume {
    /// The manager's in-memory volume.
    #[default]
    Memory,
    /// The filesystem volume of this id, each storage in the directory of its own name below
    /// the volume's root: upstream's filesystem backend takes no storage without a `dir` of its
    /// own (R2802).
    Filesystem(String),
}

/// The filesystem volume's per-storage parameter that names the storage's directory below the
/// volume's root.
#[cfg(feature = "adminspace-config-hotreload")]
const FILESYSTEM_STORAGE_DIR: &str = "dir";

#[cfg(feature = "adminspace-config-hotreload")]
impl UnnamedStorageVolume {
    /// The volume and the per-storage parameters of the storage `name` whose add named none,
    /// `memory` being the id of the in-memory volume on the manager it is added to.
    fn place(
        &self,
        name: &str,
        memory: &str,
    ) -> Result<(String, Vec<(String, wz_session_core::json5::Json5Value)>), StorageDocumentRefusal>
    {
        match self {
            UnnamedStorageVolume::Memory => Ok((String::from(memory), Vec::new())),
            UnnamedStorageVolume::Filesystem(volume) => {
                // One normal path segment: a separator, a drive prefix or `..` would put the
                // storage in another storage's directory or outside the volume's root, where two
                // storages share files and one reads the other's keys.
                let one_segment =
                    !matches!(name, "" | "." | "..") && !name.contains(['/', '\\', ':', '\0']);
                if !one_segment {
                    return Err(StorageDocumentRefusal::NameIsNoDirectory {
                        storage: String::from(name),
                        volume: volume.clone(),
                    });
                }
                Ok((
                    volume.clone(),
                    alloc::vec![(
                        String::from(FILESYSTEM_STORAGE_DIR),
                        wz_session_core::json5::Json5Value::String(String::from(name)),
                    )],
                ))
            }
        }
    }
}

/// The volume and per-storage parameters of the storage an add names: the ones it names, or,
/// for an add that names no volume, where `unnamed` places it. The one place either form of the
/// add (the config a manager spawns, the document a node hosts) decides a storage's volume.
#[cfg(feature = "adminspace-config-hotreload")]
fn storage_volume(
    name: &str,
    volume_id: Option<&str>,
    volume_cfg: &[(String, wz_session_core::json5::Json5Value)],
    unnamed: &UnnamedStorageVolume,
    memory: &str,
) -> Result<(String, Vec<(String, wz_session_core::json5::Json5Value)>), StorageDocumentRefusal> {
    match volume_id {
        Some(volume_id) => Ok((String::from(volume_id), volume_cfg.to_vec())),
        None => unnamed.place(name, memory),
    }
}

/// R311y239 (`adminspace-config-hotreload`) — decode a `storage-add` payload
/// `<name>[@<volume_id>]:<keyexpr>` into `(name, key_expr, volume_id)`.
///
/// The payload is split on the FIRST `:` only: the leading field is the storage's
/// IDENTITY and `key_expr` is the entire remainder — so a keyexpr that itself
/// contains `:` (a legal keyexpr byte per the zenoh grammar) is preserved
/// verbatim, not silently truncated. Returns `None`
/// (→ [`AdminConfigWriteOutcome::Malformed`]) if `name` or `key_expr` is empty, or
/// if there is no `:` at all.
///
/// R311y497 — the leading field may carry `@<volume_id>`, split on its LAST `@`.
/// Volume selection is what a `dlopen`ed volume
/// (`storage-mgr-dynamic-volume-loading`) needs to be reachable from a foreign
/// client at all: before this, the wire always encoded `"mem"` and the host
/// overrode it, so no client could ask for any other volume. R311y496 named this
/// as the deferred follow-up and recorded WHY it had been deferred — "it needs a
/// keyexpr-safe delimiter or a json5 body". The delimiter is keyexpr-safe by
/// CONSTRUCTION here, not by luck: it is applied only to the leading NAME field,
/// which is a manager-unique identifier and not a keyexpr, so the keyexpr's
/// grammar freedom (which `@` is part of — every adminspace key begins `@/`) is
/// untouched. Splitting on the LAST `@` keeps a name that itself contains one
/// addressable, and an empty volume (`demo@:ke`) is Malformed rather than a
/// storage on a volume called "".
#[cfg(feature = "adminspace-config-hotreload")]
#[allow(clippy::type_complexity)]
// R2660 — takes `&str`, not `&[u8]`. The decoder now decodes the payload ONCE
// before its sub-key match, so this helper is the one place the single decode
// could not reach: it was the sixth `from_utf8_lossy` site and the only one
// behind a function boundary, which is why counting the six as "six arms"
// understated the change.
fn parse_storage_add_payload(
    text: &str,
) -> Option<(
    String,
    String,
    Option<String>,
    Vec<(String, wz_session_core::json5::Json5Value)>,
)> {
    let (head, key_expr) = text.split_once(':')?;
    let head = head.trim();
    let key_expr = key_expr.trim();
    if key_expr.is_empty() {
        return None;
    }
    let mut volume_cfg: Vec<(String, wz_session_core::json5::Json5Value)> = Vec::new();
    let (name, volume_id) = match head.rsplit_once('@') {
        Some((n, v)) => {
            let (n, v) = (n.trim(), v.trim());
            // R2571 — the object form: `@<volume_id>?<k>=<v>&<k>=<v>`. Split on
            // the FIRST `?` so a `?` inside a value survives, the same polarity
            // the `:` split above uses for the keyexpr. The volume id is what is
            // left of it, so the mandatory-`id` rule upstream checks by hand
            // (`config.rs` @ `misses mandatory string-typed field`) is
            // structural here: an empty id is refused below either way.
            let (v, cfg_text) = match v.split_once('?') {
                Some((id, cfg)) => (id.trim(), Some(cfg)),
                None => (v, None),
            };
            if v.is_empty() {
                return None;
            }
            if let Some(cfg) = cfg_text {
                volume_cfg = parse_volume_cfg_pairs(cfg)?
                    .into_iter()
                    .map(|(key, text)| (key, typed_volume_value(&text)))
                    .collect();
            }
            (n, Some(String::from(v)))
        }
        None => (head, None),
    };
    if name.is_empty() {
        return None;
    }
    Some((
        String::from(name),
        String::from(key_expr),
        volume_id,
        volume_cfg,
    ))
}

/// R2696 — the `?<k>=<v>&<k>=<v>` tail that BOTH volume-carrying payloads end
/// in: `storage-add`'s `@<volume_id>?…` object form (R2571) and `volume-add`'s
/// own. One parser rather than two, because a second copy of a grammar is a
/// second answer to "is `?k` a key with an empty value" — and the answer is no.
///
/// A pair with no `=` is a client error, not a key with an empty value: refusing
/// it is what keeps `?k` from silently becoming `k=""`. An empty KEY is refused
/// for the same reason. An empty VALUE is allowed — `?k=` says the key is
/// present and blank, which is a thing a backend can act on.
///
/// The cfg is its CALLERS' — both are `adminspace-config-hotreload` arms, so a
/// build without the feature has no caller and a wider gate here would be dead
/// code under `-D warnings`.
#[cfg(feature = "adminspace-config-hotreload")]
fn parse_volume_cfg_pairs(cfg: &str) -> Option<Vec<(String, String)>> {
    let mut pairs = Vec::new();
    for pair in cfg.split('&') {
        let (key, value) = pair.split_once('=')?;
        let key = key.trim();
        if key.is_empty() {
            return None;
        }
        pairs.push((String::from(key), String::from(value.trim())));
    }
    Some(pairs)
}

/// R2802 — the JSON value a storage payload's value TEXT spells: `true` is the
/// boolean, `3` the number, `"x"` the string, and text that is no JSON5 value
/// at all -- a bare path like `/srv/a`, which is how every pre-R2802 client
/// wrote one -- is the string it reads as. A storage payload's values are
/// typed because the backends that read them are (see
/// `StorageConfig::volume_cfg`, the wz-storage crate's under `adminspace-config-hotreload`);
/// a VOLUME's `?k=v` stays text, since the one backend that reads those takes
/// only a path.
///
/// The consequence a client must know: text that IS a JSON5 value is read as
/// that value, so a directory named `123` is written `?dir="123"` -- as bare
/// `?dir=123` it is the number, which the filesystem backend refuses for `dir`
/// exactly as upstream's refuses a number there.
#[cfg(feature = "adminspace-config-hotreload")]
fn typed_volume_value(text: &str) -> wz_session_core::json5::Json5Value {
    wz_session_core::json5::parse(text)
        .unwrap_or_else(|_| wz_session_core::json5::Json5Value::String(String::from(text)))
}

/// R2696 — decode `volume-add`'s payload: `<id>[@<backend>][?<k>=<v>&…]`.
///
/// `None` is Malformed. An empty id is refused, and so is an empty backend after
/// `@` — `x@` is a client that meant to name one and did not, where `x` with no
/// `@` at all is a client that meant the default. The two are different inputs
/// and they get different answers.
///
/// The `?` split comes FIRST here, where [`parse_storage_add_payload`] takes it
/// inside the `@` half. That is not a style difference: a storage payload ends
/// in a KEYEXPR that may itself contain `?`, so its cfg tail can only be found
/// within the volume part, and a volume payload has no such tail to protect.
///
/// Returns the INTENT rather than its parts, where its storage twin returns a
/// tuple. The twin's shape is older and its parts are rearranged by the caller
/// (the host's volume default lands there); nothing rearranges these, so handing
/// back three positional values for one call site to re-assemble would be a
/// second place the field order has to be right.
#[cfg(feature = "adminspace-config-hotreload")]
fn parse_volume_add_payload(text: &str) -> Option<AdminConfigWrite> {
    let text = text.trim();
    let (head, cfg_text) = match text.split_once('?') {
        Some((head, cfg)) => (head.trim(), Some(cfg)),
        None => (text, None),
    };
    let (volume_id, backend) = match head.rsplit_once('@') {
        Some((id, backend)) => {
            let (id, backend) = (id.trim(), backend.trim());
            if backend.is_empty() {
                return None;
            }
            (id, Some(String::from(backend)))
        }
        None => (head, None),
    };
    if volume_id.is_empty() {
        return None;
    }
    let volume_cfg = match cfg_text {
        Some(cfg) => parse_volume_cfg_pairs(cfg)?,
        None => Vec::new(),
    };
    Some(AdminConfigWrite::AddVolume {
        volume_id: String::from(volume_id),
        backend,
        volume_cfg,
    })
}

/// The OpenMetrics build-info block the admin `@/<zid>/<whatami>/metrics` GET
/// opens with. R2414 (open-debt items 675/677) re-measured this against the PIN
/// and rewrote it; the shape below is zenoh 1.10.0's
/// (`zenoh/src/net/runtime/adminspace.rs` @ `fn metrics`, its no-stats literal).
///
/// # What the re-measure found — the previous body was wrong on four counts
///
/// It was graded against zenoh 1.5.0 and had drifted on every axis at once: the
/// HELP string, the TYPE (`gauge`, where the pin declares `info`), the sample
/// name (`zenoh_build`, where the pin emits `zenoh_build_info`), and the label
/// set (`version` alone, where the pin also carries `local_id` and
/// `local_whatami`). An OpenMetrics `info` family named `zenoh_build` emits its
/// sample as `zenoh_build_info`, which is why the two names differ by design.
///
/// # `# EOF` is NOT emitted here, and that is the point
///
/// OpenMetrics requires `# EOF` to be the LAST line, and this node appends its
/// `transport-stats` block AFTER this block — so putting EOF here would place
/// counters after the terminator and produce an invalid document. The caller
/// closes the document instead. Upstream never has content after EOF either:
/// its `descriptors=false` path strips every `#` line and re-appends `# EOF\n`
/// at the end, which is what establishes EOF as terminal rather than positional.
///
/// ⚠ One deliberate divergence from the pin's literal, named rather than hidden:
/// upstream writes `"# EOF\n "` — a stray space AFTER the final newline. wz does
/// not copy it. It is a byte past the document terminator, it belongs to no line,
/// and a strict reader may reject trailing content; copying a typo into a wire
/// format is not fidelity. Everything before it is byte-for-byte the pin's.
///
/// R2821 — the three lines are written by
/// [`wz_session_core::stats_registry::push_build_info`], the same writer the registry's
/// document opens with, so the no-stats body and the stats body cannot drift
/// apart on the one block they share.
#[cfg(feature = "adminspace-metrics")]
pub fn metrics_text(zid_hex: &str, whatami: &str, version: &str) -> String {
    let mut out = String::new();
    wz_session_core::stats_registry::push_build_info(&mut out, zid_hex, whatami, version);
    out
}

/// The OpenMetrics document terminator. Its own function so the ONE rule that
/// governs it — last line, after everything — has one place to be stated and one
/// place to be changed.
#[cfg(feature = "adminspace-metrics")]
pub fn metrics_eof() -> &'static str {
    "# EOF\n"
}

/// Append `s` to `out` as a quoted, escaped JSON string. R311y50 — delegates to
/// the [`wz_session_core::json::escape_into`] SSOT escaper (hoisted so it is not duplicated
/// by the `config`-side admin-JSON emitter); the thin local name is kept because
/// the `local_data` builder above calls it at ~8 sites.
fn push_json_str<W: TextOut + ?Sized>(s: &str, out: &mut W) {
    wz_session_core::json::escape_into(s, out);
}

// The tests build their payloads and read their answers through the heap forms (`alloc::format`,
// the `String` helpers, the owned rows), so they compile only where the heap is.
#[cfg(all(test, feature = "alloc"))]
mod tests {
    use super::*;
    use alloc::format;
    use alloc::string::ToString as _;
    use alloc::vec;

    /// Every key and query of up to three chunks over a vocabulary with the wildcards, an empty
    /// chunk and chunks that share a prefix: the shortcut for a plain key and a plain query
    /// answers exactly as the general rule does for every pair, and the keys deeper than the
    /// scans accept are answered by the rule, not by equality.
    #[test]
    fn the_exact_key_shortcut_answers_as_the_general_rule_does() {
        let chunks = ["a", "b", "ab", "*", "**", "$*", "a$*", ""];
        let mut texts: Vec<String> = Vec::new();
        for depth in 1..=3usize {
            let mut next = 0usize;
            let total = chunks.len().pow(depth as u32);
            while next < total {
                let mut rest = next;
                let mut parts: Vec<&str> = Vec::new();
                for _ in 0..depth {
                    parts.push(chunks[rest % chunks.len()]);
                    rest /= chunks.len();
                }
                texts.push(parts.join("/"));
                next += 1;
            }
        }
        let mut shortcut_taken = 0usize;
        for query in &texts {
            // One preparation, asked of every key, as an answer's legs ask it: it must serve
            // every key as the rule would.
            let prepared = PreparedQuery::new(query);
            for key in &texts {
                assert_eq!(
                    prepared.intersects(key),
                    key_intersects_query_by_rule(query, key),
                    "query {query:?}, key {key:?}"
                );
                assert_eq!(
                    key_intersects_query(query, key),
                    key_intersects_query_by_rule(query, key),
                    "query {query:?}, key {key:?} (a fresh preparation)"
                );
                if prepared.plain && is_plain_key(key) {
                    shortcut_taken += 1;
                }
            }
        }
        // The test would pass vacuously if the shortcut were never the path taken.
        assert!(
            shortcut_taken > 100,
            "the shortcut was taken {shortcut_taken} times"
        );
        // A key deeper than the scans accept is not a plain key: the rule decides it. One the
        // scans accept whole is.
        let deep = vec!["k"; wz_session_core::keyexpr_match::MAX_KEYEXPR_CHUNKS + 1].join("/");
        assert!(!is_plain_key(&deep));
        let shallow = vec!["k"; wz_session_core::keyexpr_match::MAX_KEYEXPR_CHUNKS].join("/");
        assert!(is_plain_key(&shallow));
        assert_eq!(
            key_intersects_query(&shallow, &shallow),
            key_intersects_query_by_rule(&shallow, &shallow)
        );
        assert_eq!(
            key_intersects_query(&deep, &deep),
            key_intersects_query_by_rule(&deep, &deep)
        );
    }

    /// R2658 — the config-key vocabulary every decoder test below supplies.
    ///
    /// The REAL one is `wz-runtime-tokio`'s `zenoh_config::wz_accepts`, and this
    /// crate cannot see it — which is precisely why
    /// [`parse_admin_config_write`] takes it as a parameter. What this stub
    /// reproduces is not that list but the one STRUCTURAL property the decoder's
    /// contract rests on, measured over this tree's six key lists: upstream's
    /// config keys are `validated_struct` field names, i.e. Rust identifiers, so
    /// across 177 keys and 133 distinct segments not one contains a `-`. Every
    /// name wz owns does.
    ///
    /// It reproduces the real predicate's MEMBER-key step too — a key carrying
    /// `=` resolves to the array key left of its last `/` — because a stub that
    /// refused `downsampling/id=x` would let these tests pass while the real
    /// vocabulary accepted it, and the decoder's contract is the same for both.
    ///
    /// ⛔ SO THESE TESTS LEAVE THE REAL VOCABULARY UNWITNESSED, and saying so
    /// here is the point: a stub that agrees with the decoder by construction
    /// can prove the decoder's SHAPE and nothing about the join. The join is
    /// tested where both halves are visible — `wz-runtime-tokio`, driving this
    /// same decoder with `accepts_config_key` itself.
    fn stub_config_key(path: &str) -> bool {
        let whole = match path.split_once('=') {
            Some((prefix, _)) => match prefix.rsplit_once('/') {
                Some((array_key, _)) => array_key,
                None => return false,
            },
            None => path,
        };
        !whole.is_empty()
            && whole.split('/').all(|seg| {
                !seg.is_empty() && seg.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
            })
    }

    #[test]
    fn stub_vocabulary_is_the_shape_the_real_one_has() {
        // The two goals this parameter exists to hold at once (R2658): a
        // SINGLE-SEGMENT upstream key is a config key, and a typo of one of
        // wz's verbs is in neither vocabulary.
        assert!(stub_config_key("downsampling"));
        assert!(stub_config_key("low_pass_filter"));
        assert!(stub_config_key("adminspace/permissions/read"));
        assert!(stub_config_key("downsampling/id=my_rule"));
        assert!(!stub_config_key("acl-denyy"));
        assert!(!stub_config_key("batch-size"));
        assert!(!stub_config_key("downsampling=my_rule"));
        for action in ADMIN_CONFIG_WRITE_ACTIONS {
            assert!(
                !stub_config_key(action),
                "a name wz owns is not in the config vocabulary: {action}"
            );
        }
    }

    #[test]
    fn root_and_queryable_keys_match_zenoh_form() {
        // zenoh root_key = `@/{zid}/{whatami}` (adminspace.rs:159); the queryable
        // is declared on `[root_key, "/**"].concat()` (:341).
        assert_eq!(admin_root_key("a1b2", "peer"), "@/a1b2/peer");
        assert_eq!(admin_queryable_key("a1b2", "peer"), "@/a1b2/peer/**");
        assert_eq!(admin_config_key("a1b2", "peer"), "@/a1b2/peer/config");
        // R311y48 — the config-WRITE pattern hangs `/**` under the config key
        // (zenoh's write-only config subscriber, adminspace.rs:350-353).
        assert_eq!(
            AdminConfigWriteSpace::new("a1b2", "peer").subscription_pattern(),
            "@/a1b2/peer/config/**"
        );
        assert_eq!(admin_root_key("0", "router"), "@/0/router");
    }

    /// R2393, carried forward by R2661 — the SUBSCRIPTION pattern and the key a
    /// client writes to agree, on the only thing they must agree about: a
    /// concrete key under the pattern names exactly the sub-key
    /// [`parse_admin_config_write`] switches on.
    ///
    /// # What this test was, and what R2661 took away from it
    ///
    /// It existed because the pattern (`…/config/**`) and the strip prefix
    /// (`…/config/`) were two `String`s, interchangeable to the COMPILER and not
    /// to `strip_prefix`. `82fd09b2` wired the router-hat's config-write handler
    /// with the PATTERN where the PREFIX belonged, which type-checks, registers,
    /// logs that it is hosting the subscriber, and then decodes every arriving
    /// PUT as `NotAWrite`, whose arm is silent by design. Every unit test of that
    /// round still passed: they pass the prefix as a `const` literal, so not one
    /// of them had to DERIVE it.
    ///
    /// It made FOUR assertions: the prefix's shape, the pair's single origin,
    /// the round trip, and a CONTROL feeding the decoder the PATTERN where the
    /// PREFIX belongs and requiring `NotAWrite` — the defect itself, reproduced.
    ///
    /// ⭐ THE CONTROL IS GONE, AND ONLY THE CONTROL, because
    /// [`AdminConfigWriteSpace`] made that transposition INEXPRESSIBLE: the
    /// decoder takes the space, there is no second string to hand it, and the
    /// strip prefix is a private slice of the one stored pattern rather than a
    /// value anything can hold. A control that cannot be written is the one
    /// thing a type is allowed to take away from a test — it is the difference
    /// between "the defect is caught" and "the defect has no shape". The other
    /// three survive below, re-aimed at the type's own outputs, and the round
    /// trip is still a ROUND TRIP rather than two string equalities: an equality
    /// only re-states the constructors and would hold if both drifted together.
    #[test]
    fn the_space_is_one_origin_and_round_trips() {
        let space = AdminConfigWriteSpace::new("a1b2", "router");

        // (1) SHAPE — what a client writes to, pinned.
        assert_eq!(space.key_for(""), "@/a1b2/router/config/");
        // (2) ONE ORIGIN — the subscription pattern IS that shape with the `**`
        // chunk appended, so an edit to either cannot silently drift from the
        // other. It is now a derivation rather than a coincidence: both come
        // out of the single stored string.
        assert_eq!(
            space.subscription_pattern(),
            format!("{}**", space.key_for(""))
        );

        // (3) ROUND TRIP — a concrete key the pattern matches names its sub-key
        // back, and a real intent comes out of the decoder.
        let key = space.key_for("connect-add");
        assert_eq!(space.subkey(&key), Ok("connect-add"));
        assert_eq!(
            parse_admin_config_write(
                &space,
                &key,
                AdminConfigWriteBody::Put(b"tcp/127.0.0.1:7447"),
                true,
                &stub_config_key
            ),
            AdminConfigWriteOutcome::Apply(AdminConfigWrite::ConnectAdd(vec![String::from(
                "tcp/127.0.0.1:7447"
            )])),
            "a key built by this space must decode through this space; NotAWrite \
             here means `key_for` and `subkey` have drifted apart"
        );
    }

    /// R2661 — gate 1: MEMBERSHIP IS KEYEXPR SET SEMANTICS, which is the defect
    /// this round closed.
    ///
    /// Upstream decides whether a PUT targets its config space with
    /// `local_config_key.intersects(&key_expr)`
    /// (`zenoh/src/net/runtime/adminspace.rs` @ `if !local_config_key.intersects`),
    /// and its own NOTE says that is deliberate. wz compared a CONCRETE literal
    /// prefix with `strip_prefix`, so a wildcard write upstream applies to its
    /// own config was silently dropped here — `NotAWrite`, whose arm is silent
    /// by design, on a node that can apply it.
    ///
    /// ⛔ IT IS ALSO THIS FEATURE COMPOSITION'S PIN, exactly as
    /// `admin_queryable_double_wildcard_routes_root_and_subpath_gets` is
    /// `keyexpr-wildcard-double`'s. A `*` chunk is honoured ONLY when
    /// `keyexpr-wildcard-single` is on — `keyexpr_match.rs`
    /// @ `fn chunk_intersects` compiles its `*` arm behind that feature — so
    /// drop it from `adminspace-core` and every positive assertion below flips
    /// to a non-match. That is not hypothetical: the composition was MISSING
    /// when this test was written, and `cargo test -p wz-session-core
    /// --no-default-features --features adminspace-core` is what said so, while
    /// the same suite on default features passed. A slim adminspace build would
    /// have registered its config-write subscriber, logged that it was hosting
    /// it, and ignored a write upstream applies.
    #[test]
    fn a_wildcard_addressed_write_reaches_this_nodes_config_space() {
        let space = AdminConfigWriteSpace::new("a1b2", "peer");

        // The shapes upstream applies and the old `strip_prefix` dropped.
        for key in [
            "@/*/peer/config/connect-add",
            "@/*/*/config/connect-add",
            "@/a1b2/*/config/connect-add",
        ] {
            assert_eq!(
                space.subkey(key),
                Ok("connect-add"),
                "{key} intersects this node's config space, so it addresses it"
            );
        }

        // NEGATIVE CONTROL — a concrete FOREIGN zid still does not, which is the
        // property `strip_prefix` did have and set semantics must not lose.
        assert_eq!(
            space.subkey("@/ffff/peer/config/connect-add"),
            Err(AdminConfigWriteOutcome::NotAWrite)
        );
        // ... and so does a foreign WHATAMI.
        assert_eq!(
            space.subkey("@/a1b2/router/config/connect-add"),
            Err(AdminConfigWriteOutcome::NotAWrite)
        );
    }

    /// R2661 — gates 2 and 3, including the one place wz deliberately answers
    /// differently from upstream.
    ///
    /// The rows below are the MEASURED boundary, not a guess: each was run
    /// against the pin's own `KeFormat::noalloc_new("@/${zid:*}/${whatami:*}/config/${key:**}")`
    /// plus `OwnedKeyExpr::intersects` before being written here. See
    /// [`AdminConfigWriteSpace::subkey`] for the census and for why the
    /// positional reading is the one the format denotes.
    #[test]
    fn the_space_reads_the_format_positionally_and_says_so_when_it_refuses() {
        let space = AdminConfigWriteSpace::new("a1b2", "peer");

        // A `**` in a ONE-CHUNK slot: upstream's greedy parser re-anchors the
        // literal `config` and extracts a concrete key; wz refuses and NAMES the
        // reason. Every measured divergence is this shape and answers this
        // variant — that is what makes the variant a claim about a class.
        for key in [
            "@/**/peer/config/batch-size",
            "@/a1b2/**/config/batch-size",
            "@/**/peer/x/config/y",
            "@/**",
        ] {
            assert_eq!(
                space.subkey(key),
                Err(AdminConfigWriteOutcome::AmbiguousSpaceAddress),
                "{key} puts `**` where the format writes a one-chunk slot"
            );
        }

        // ⛔ AND IT IS NOT `NotAWrite`. The two refusals are different facts and
        // one of them is silent by design; collapsing them is how a write
        // upstream applies would vanish without a word.
        assert_ne!(
            space.subkey("@/**/peer/config/batch-size"),
            Err(AdminConfigWriteOutcome::NotAWrite)
        );

        // Gate 2b — the four-chunk prefix must be PRESENT. `@/a1b2/peer/**`
        // intersects the space and names no sub-key position at all.
        for key in ["@/a1b2/peer/**", "@/*/*/**"] {
            assert_eq!(
                space.subkey(key),
                Err(AdminConfigWriteOutcome::NotAWrite),
                "{key} does not present the four-chunk config prefix"
            );
        }

        // The bare config key is the READ key and names no sub-key. Upstream
        // refuses it at its own gate 3 (@ `.filter(|key| !key.is_empty())`);
        // here the chunk COUNT already refuses it, and gate 3 is defensive
        // rather than reachable — the only way to a five-chunk key with an empty
        // fifth chunk is a trailing `/`, which gate 1 rejects as non-canonical.
        assert_eq!(
            space.subkey("@/a1b2/peer/config"),
            Err(AdminConfigWriteOutcome::NotAWrite)
        );
        assert_eq!(
            space.subkey("@/a1b2/peer/config/"),
            Err(AdminConfigWriteOutcome::NotAWrite),
            "a trailing slash is a non-canonical target and matches nothing"
        );

        // A deeper sub-key is the whole contiguous suffix, not just one chunk.
        assert_eq!(
            space.subkey("@/a1b2/peer/config/adminspace/permissions/read"),
            Ok("adminspace/permissions/read")
        );
        // A wildcard SUB-KEY is passed through — upstream extracts it too, and
        // what refuses it is the vocabulary, a crate away, not this gate.
        assert_eq!(space.subkey("@/a1b2/peer/config/**"), Ok("**"));
    }

    #[test]
    fn admin_queryable_double_wildcard_routes_root_and_subpath_gets() {
        // The `@/<zid>/<whatami>/**` built-in queryable must INTERSECT both the
        // bare root admin GET and any sub-path GET (`.../metrics`, deeper) so a
        // remote peer's Query reaches the handler — the wire-path match
        // (`QueryableRegistry::has_matching` → `keyexpr_intersects`). The
        // trailing `**` is honored ONLY when `keyexpr-wildcard-double` is on;
        // `adminspace-core` pulls it, so a slim `--no-default-features`
        // adminspace build still routes remote admin GETs. The local loopback
        // GET does not exercise `**`, so THIS matcher assertion — not the e2e —
        // is what locks the dep: drop `keyexpr-wildcard-double` from
        // `adminspace-core` and the `**` degrades to a literal chunk, flipping
        // every positive assertion below to a non-match.
        use wz_session_core::keyexpr_match::keyexpr_intersects;
        let qk = admin_queryable_key("a1b2", "peer"); // "@/a1b2/peer/**"
        assert!(
            keyexpr_intersects(&qk, "@/a1b2/peer"),
            "bare root admin GET reaches the /** queryable (trailing ** matches zero chunks)"
        );
        assert!(
            keyexpr_intersects(&qk, "@/a1b2/peer/metrics"),
            "a /metrics sub-path GET reaches the /** queryable"
        );
        assert!(
            keyexpr_intersects(&qk, "@/a1b2/peer/subscriber/foo"),
            "a deep sub-path GET reaches the /** queryable"
        );
        assert!(
            !keyexpr_intersects(&qk, "@/ffff/peer"),
            "a foreign zid does NOT match (negative control)"
        );
    }

    #[test]
    fn empty_local_data_emits_the_full_key_set() {
        let data = AdminLocalData {
            zid_hex: "a1b2".to_string(),
            version: "0.1.0".to_string(),
            locators: vec![],
            sessions: vec![],
            multicast_peers: vec![],
            plugins: vec![],
            // An unset `metadata`, which upstream serves as `null` too.
            metadata_json: "null".to_string(),
        };
        // The zenoh `local_data` key set with no peers / locators, in
        // serde_json's BTreeMap (alphabetical) key order:
        // locators/metadata/plugins/sessions/version/zid. `plugins` is `null`
        // without `adminspace-plugins-handlers` (the original byte-behavior) and
        // `{}` with it (an empty started-plugins object, faithful to zenoh's
        // `started_plugins_iter().collect()` on no started plugins).
        #[cfg(not(feature = "adminspace-plugins-handlers"))]
        let plugins_tok = "null";
        #[cfg(feature = "adminspace-plugins-handlers")]
        let plugins_tok = "{}";
        assert_eq!(
            data.to_json(),
            format!(
                r#"{{"locators":[],"metadata":null,"plugins":{plugins_tok},"sessions":[],"version":"0.1.0","zid":"a1b2"}}"#
            )
        );
    }

    #[test]
    fn populated_local_data_mirrors_transport_unicast_json() {
        let data = AdminLocalData {
            zid_hex: "a1b2".to_string(),
            version: "0.1.0".to_string(),
            locators: vec!["tcp/127.0.0.1:7447".to_string()],
            multicast_peers: vec![],
            sessions: vec![AdminSession {
                peer_zid_hex: "c3d4".to_string(),
                whatami: Some("router".to_string()),
                links: vec![AdminLink {
                    src: "tcp/127.0.0.1:7447".to_string(),
                    dst: "tcp/127.0.0.1:51000".to_string(),
                }],
                // R2415 — a session that DID negotiate SHM, so this test pins the
                // `true` rendering and its alphabetical slot; the sibling below
                // pins `false`. A single fixture would leave one of the two
                // renderings unexercised.
                shm: true,
                // R2637 — the SOME rendering, with the two Options deliberately
                // DIFFERENT so their alphabetical slots cannot be transposed
                // unnoticed; the sibling below pins the `null` rendering. A
                // `dst`/`src` pair with equal values would pass either order.
                weight: Some(AdminLinkWeight {
                    actual_weight: 300,
                    dst_weight: Some(50),
                    src_weight: None,
                }),
                // R2858 — a computed region, so its slot between `peer` and
                // `shm` is pinned; the sibling below pins the `unknown` word.
                region: Some("south:0:router".to_string()),
            }],
            plugins: vec![],
            // §5.23 `adminspace-core` — a SET `metadata`, so this test pins the
            // value's slot and its verbatim write; its sibling above pins the
            // unset `null`.
            metadata_json: r#"{"location":"Penny Lane","name":"strawberry"}"#.to_string(),
        };
        // serde_json BTreeMap (alphabetical) key order at every level:
        // top locators/metadata/plugins/sessions/version/zid; session
        // links/peer/region/shm/weight/whatami; link dst/src. `plugins` = `null` (feature
        // off) or `{}` (feature on, no STARTED plugin).
        #[cfg(not(feature = "adminspace-plugins-handlers"))]
        let plugins_tok = "null";
        #[cfg(feature = "adminspace-plugins-handlers")]
        let plugins_tok = "{}";
        assert_eq!(
            data.to_json(),
            format!(
                concat!(
                    r#"{{"locators":["tcp/127.0.0.1:7447"],"#,
                    r#""metadata":{{"location":"Penny Lane","name":"strawberry"}},"#,
                    r#""plugins":{plugins_tok},"#,
                    r#""sessions":[{{"links":[{{"dst":"tcp/127.0.0.1:51000","src":"tcp/127.0.0.1:7447"}}],"#,
                    // R2637 — the weight OBJECT, with its own keys alphabetical
                    // for the same BTreeMap reason the outer levels are, and an
                    // unadvertised end rendering `null` rather than the default.
                    r#""peer":"c3d4","region":"south:0:router","shm":true,"#,
                    r#""weight":{{"actual_weight":300,"dst_weight":50,"src_weight":null}},"#,
                    r#""whatami":"router"}}],"#,
                    r#""version":"0.1.0","zid":"a1b2"}}"#
                ),
                plugins_tok = plugins_tok
            )
        );
    }

    /// R2859 — a multicast member is a `sessions[]` row of its OWN shape, after
    /// every unicast row: upstream's `transport_multicast_peer_to_json`, whose
    /// four keys are `group, links, peer, whatami` and which carries none of
    /// the unicast row's `region`, `shm` or `weight`.
    ///
    /// Two documents, so both comma paths are pinned: one with a unicast row
    /// ahead of two members (a member after a unicast row, and a member after
    /// a member), and one with members alone (no separator before the first).
    /// Each is also re-serialized through `serde_json`, the writer upstream
    /// uses, so the key order is graded by that writer rather than by this
    /// test's own spelling.
    #[test]
    fn local_data_writes_multicast_members_after_the_unicast_rows() {
        let member = |zid: &str, whatami: &str, port: u16| AdminMulticastPeer {
            peer_zid_hex: zid.to_string(),
            whatami: whatami.to_string(),
            group: Some("udp/224.0.0.224:7446".to_string()),
            links: vec![AdminLink {
                src: "udp/10.0.0.1:41000".to_string(),
                dst: format!("udp/10.0.0.2:{port}"),
            }],
        };
        let members = vec![
            member("e5f6", "client", 40000),
            member("a7b8", "peer", 40001),
        ];
        let unicast = AdminSession {
            peer_zid_hex: "c3d4".to_string(),
            whatami: Some("router".to_string()),
            links: vec![],
            shm: false,
            weight: None,
            region: None,
        };
        #[cfg(not(feature = "adminspace-plugins-handlers"))]
        let plugins_tok = "null";
        #[cfg(feature = "adminspace-plugins-handlers")]
        let plugins_tok = "{}";
        let rows = concat!(
            r#"{"group":"udp/224.0.0.224:7446","links":[{"dst":"udp/10.0.0.2:40000","src":"udp/10.0.0.1:41000"}],"peer":"e5f6","whatami":"client"},"#,
            r#"{"group":"udp/224.0.0.224:7446","links":[{"dst":"udp/10.0.0.2:40001","src":"udp/10.0.0.1:41000"}],"peer":"a7b8","whatami":"peer"}"#,
        );
        let document = |sessions: Vec<AdminSession>| {
            AdminLocalData {
                zid_hex: "a1b2".to_string(),
                version: "0.1.0".to_string(),
                locators: vec![],
                sessions,
                multicast_peers: members.clone(),
                plugins: vec![],
                metadata_json: "null".to_string(),
            }
            .to_json()
        };
        let head =
            format!(r#"{{"locators":[],"metadata":null,"plugins":{plugins_tok},"sessions":["#);
        let tail = r#"],"version":"0.1.0","zid":"a1b2"}"#;
        let with_unicast = document(vec![unicast]);
        assert_eq!(
            with_unicast,
            format!(
                r#"{head}{{"links":[],"peer":"c3d4","region":"unknown","shm":false,"weight":null,"whatami":"router"}},{rows}{tail}"#
            )
        );
        let alone = document(vec![]);
        assert_eq!(alone, format!("{head}{rows}{tail}"));
        for doc in [&with_unicast, &alone] {
            let value: serde_json::Value =
                serde_json::from_str(doc).expect("the document parses as JSON");
            assert_eq!(
                &serde_json::to_string(&value).expect("re-serializes"),
                doc,
                "upstream's writer orders the keys the same way"
            );
        }
    }

    #[test]
    fn unknown_peer_whatami_renders_as_zenoh_fallback() {
        // zenoh renders an unresolved peer role as the literal "unknown"
        // (`get_whatami().map_or_else(|_| "unknown", ..)`, adminspace.rs:630).
        let data = AdminLocalData {
            zid_hex: "a1b2".to_string(),
            version: "0.1.0".to_string(),
            locators: vec![],
            multicast_peers: vec![],
            sessions: vec![AdminSession {
                peer_zid_hex: "c3d4".to_string(),
                whatami: None,
                links: vec![],
                shm: false,
                // R2637 — the `null` rendering, the twin of the `Some` above.
                weight: None,
                // R2858 — no region computed: upstream writes `"unknown"`.
                region: None,
            }],
            plugins: vec![],
            metadata_json: "null".to_string(),
        };
        assert!(data.to_json().contains(r#""whatami":"unknown""#));
        // R2415 — the `false` rendering and its alphabetical slot, the pair to the
        // `true` case pinned above. `shm` sits between `region` and `weight`.
        assert!(
            data.to_json()
                .contains(r#""peer":"c3d4","region":"unknown","shm":false,"weight":null"#),
            "{}",
            data.to_json()
        );
    }

    #[test]
    fn json_strings_are_escaped() {
        // A defensively-escaped emitter: a quote / backslash / control byte in a
        // string value must not break the JSON.
        let data = AdminLocalData {
            zid_hex: "a1b2".to_string(),
            version: "v\"1\\0\n".to_string(),
            locators: vec![],
            sessions: vec![],
            multicast_peers: vec![],
            plugins: vec![],
            metadata_json: "null".to_string(),
        };
        assert!(data.to_json().contains(r#""version":"v\"1\\0\n""#));
    }

    #[test]
    fn permissions_default_matches_zenoh_read_true_write_false() {
        // zenoh PermissionsConf::default() = read:true, write:false (lib.rs:892-893)
        // — permissive GET, default-deny config-WRITE (the asymmetry).
        assert!(AdminSpacePermissions::default().read);
        assert!(!AdminSpacePermissions::default().write);
    }

    // R311y51 — the config-WRITE gate + decoder (the write-side SSOT).
    //
    // ⭐ R2661 — THESE FIXTURES NOW DERIVE THE SPACE instead of passing a
    // `const` prefix literal, and that is not cosmetic. R2393's own docstring
    // names the reason the `82fd09b2` defect survived a whole round of unit
    // tests: "they pass the prefix as a `const` literal, so not one of them had
    // to DERIVE it". Every fixture below now runs the real derivation, so a
    // wrong one reds here rather than only in a demo no unit test drives.
    //
    // ⚠ The KEYEXPRS below stay LITERAL on purpose. Deriving both sides from the
    // same origin would make the shape they pin unfalsifiable — the round trip
    // that does derive both sides is `the_space_is_one_origin_and_round_trips`,
    // and it is one test rather than forty for exactly that reason.
    fn write_space() -> AdminConfigWriteSpace {
        AdminConfigWriteSpace::new("a1b2", "peer")
    }

    #[test]
    fn parse_config_write_acl_deny_when_permitted() {
        // permissions.write=true + a recognized acl-deny -> Apply, payload trimmed
        // (byte-for-byte the demo's prior from_utf8_lossy().trim() parse).
        let out = parse_admin_config_write(
            &write_space(),
            "@/a1b2/peer/config/acl-deny",
            AdminConfigWriteBody::Put(b"  mesh/data  "),
            true,
            &stub_config_key,
        );
        assert_eq!(
            out,
            AdminConfigWriteOutcome::Apply(AdminConfigWrite::AclDeny(String::from("mesh/data")))
        );
    }

    /// R2644 — a config KEY PATH decodes to the generic write, carrying both
    /// halves as data. This is upstream's only admin-PUT shape.
    #[test]
    fn parse_config_write_takes_a_config_key_path() {
        let out = parse_admin_config_write(
            &write_space(),
            "@/a1b2/peer/config/adminspace/permissions/read",
            AdminConfigWriteBody::Put(b"  true  "),
            true,
            &stub_config_key,
        );
        assert_eq!(
            out,
            AdminConfigWriteOutcome::Apply(AdminConfigWrite::SetKey {
                key: String::from("adminspace/permissions/read"),
                value: String::from("true"),
            })
        );
    }

    /// R2644 — ⭐ THE CONTROL that the generic arm did not swallow the sub-key
    /// space. A name that is not a path must still reach `UnknownKey`, or every
    /// typo of a bespoke sub-key would silently become a config write and be
    /// refused a whole crate away with a different message.
    #[test]
    fn parse_config_write_leaves_non_path_subkeys_to_the_named_arms() {
        let out = parse_admin_config_write(
            &write_space(),
            "@/a1b2/peer/config/acl-denyy",
            AdminConfigWriteBody::Put(b"mesh/data"),
            true,
            &stub_config_key,
        );
        assert_eq!(
            out,
            AdminConfigWriteOutcome::UnknownKey(String::from("acl-denyy"))
        );
    }

    /// R2644 — the write gate still precedes the generic arm, exactly as it
    /// precedes every named one.
    #[test]
    fn parse_config_write_gate_precedes_the_generic_arm() {
        let out = parse_admin_config_write(
            &write_space(),
            "@/a1b2/peer/config/adminspace/permissions/read",
            AdminConfigWriteBody::Put(b"true"),
            false,
            &stub_config_key,
        );
        assert_eq!(out, AdminConfigWriteOutcome::Denied);
    }

    #[test]
    fn parse_config_write_denied_when_permission_off() {
        // permissions.write=false -> Denied, the adminspace-write gate (zenoh
        // `if !permissions().write { return }`, adminspace.rs:396).
        let out = parse_admin_config_write(
            &write_space(),
            "@/a1b2/peer/config/acl-deny",
            AdminConfigWriteBody::Put(b"mesh/data"),
            false,
            &stub_config_key,
        );
        assert_eq!(out, AdminConfigWriteOutcome::Denied);
    }

    #[test]
    fn parse_config_write_gate_precedes_decode() {
        // The gate is checked BEFORE strip/decode (zenoh order): even a well-formed
        // acl-deny is Denied when the permission is off — the deny does not depend
        // on the payload being valid.
        let out = parse_admin_config_write(
            &write_space(),
            "@/a1b2/peer/config/acl-deny",
            AdminConfigWriteBody::Put(b""),
            false,
            &stub_config_key,
        );
        assert_eq!(out, AdminConfigWriteOutcome::Denied);
    }

    // ── R2393 (router-connect-reconcile) — the live connect-list producer ──

    #[test]
    fn parse_config_write_connect_add_decodes_each_endpoint() {
        // Whitespace around each element is trimmed, as every other arm here
        // trims, so an operator's spaced list dials what a tight one does.
        let out = parse_admin_config_write(
            &write_space(),
            "@/a1b2/peer/config/connect-add",
            AdminConfigWriteBody::Put(b" tcp/127.0.0.1:7447 , tcp/127.0.0.1:7448 "),
            true,
            &stub_config_key,
        );
        assert_eq!(
            out,
            AdminConfigWriteOutcome::Apply(AdminConfigWrite::ConnectAdd(vec![
                String::from("tcp/127.0.0.1:7447"),
                String::from("tcp/127.0.0.1:7448"),
            ]))
        );
    }

    #[test]
    fn parse_config_write_connect_add_is_all_or_nothing() {
        // Four shapes, because they fail on DIFFERENT halves of the guard: a
        // trailing comma yields a trailing EMPTY element, an empty payload yields a
        // SINGLE empty one. A guard checking only `is_empty()` on the VECTOR would
        // pass both, since `"".split(',')` yields one element rather than none —
        // which is why the per-element check carries the weight.
        for payload in [
            &b"tcp/127.0.0.1:7447,"[..],
            &b"tcp/127.0.0.1:7447,,tcp/127.0.0.1:7448"[..],
            &b""[..],
            &b"   "[..],
        ] {
            assert_eq!(
                parse_admin_config_write(
                    &write_space(),
                    "@/a1b2/peer/config/connect-add",
                    AdminConfigWriteBody::Put(payload),
                    true,
                    &stub_config_key,
                ),
                AdminConfigWriteOutcome::Malformed,
                "a partially-parsable connect list must not dial its parsable half"
            );
        }
    }

    #[test]
    fn parse_config_write_connect_add_obeys_the_write_gate() {
        // The gate precedes decode for this arm as for every other, so the new
        // intent cannot become a way around `permissions.write` — it is the one arm
        // that makes a node dial arbitrary endpoints from the wire.
        let out = parse_admin_config_write(
            &write_space(),
            "@/a1b2/peer/config/connect-add",
            AdminConfigWriteBody::Put(b"tcp/127.0.0.1:7447"),
            false,
            &stub_config_key,
        );
        assert_eq!(out, AdminConfigWriteOutcome::Denied);
    }

    #[test]
    fn parse_config_write_empty_acl_deny_is_malformed() {
        let out = parse_admin_config_write(
            &write_space(),
            "@/a1b2/peer/config/acl-deny",
            AdminConfigWriteBody::Put(b"   "),
            true,
            &stub_config_key,
        );
        assert_eq!(out, AdminConfigWriteOutcome::Malformed);
    }

    #[test]
    fn parse_config_write_unknown_subkey() {
        // R2658 — `batch-size` is in NEITHER vocabulary: it is not one of wz's
        // seven verbs, and it is not a config key (upstream spells that one
        // `transport/link/tx/batch_size`, with an underscore, because its keys
        // are `validated_struct` field names). A sub-key in neither vocabulary
        // is what `UnknownKey` is for. Until R2658 this arm was reached because
        // the name carried no `/`, which is the same answer for the wrong
        // reason — `downsampling` carries no `/` either and IS a config key.
        let out = parse_admin_config_write(
            &write_space(),
            "@/a1b2/peer/config/batch-size",
            AdminConfigWriteBody::Put(b"100"),
            true,
            &stub_config_key,
        );
        assert_eq!(
            out,
            AdminConfigWriteOutcome::UnknownKey(String::from("batch-size"))
        );
    }

    /// R2660 — a PUT whose payload is not UTF-8 is REFUSED, and the refusal
    /// outranks the sub-key's own answer.
    ///
    /// Upstream decodes once per Put and, on failure, logs and writes nothing —
    /// `zenoh/src/net/runtime/adminspace.rs` @ `Received non utf8 conf value`.
    /// wz used `String::from_utf8_lossy` in six places,
    /// which SUBSTITUTES U+FFFD and proceeds: an `acl-deny` carrying a bad byte
    /// installed a deny keyexpr with a replacement character in it.
    ///
    /// ⚠ THE THIRD CASE IS THE PRECEDENCE AND IS THE POINT. `batch-size` is in
    /// neither vocabulary, so before this round it answered `UnknownKey` — and
    /// it still would if the decode sat inside the arms rather than before the
    /// match. Upstream reports the ENCODING there, because it decides whether a
    /// key is one it holds at `insert`, which runs after the decode. The fourth
    /// case pins the other side: `NotAWrite` still wins, because upstream
    /// returns at the keyexpr membership test without reading the payload.
    #[test]
    fn a_non_utf8_put_is_refused_before_the_subkey_is_judged() {
        // 0x80 is a continuation byte with no lead byte: never valid UTF-8.
        for (keyexpr, expected) in [
            (
                "@/a1b2/peer/config/acl-deny",
                AdminConfigWriteOutcome::NotUtf8,
            ),
            (
                "@/a1b2/peer/config/adminspace/permissions/read",
                AdminConfigWriteOutcome::NotUtf8,
            ),
            // outranks UnknownKey
            (
                "@/a1b2/peer/config/batch-size",
                AdminConfigWriteOutcome::NotUtf8,
            ),
            // ... but NOT NotAWrite: another node's config space is refused
            // before the payload is looked at.
            ("@/a1b2/other/config/x", AdminConfigWriteOutcome::NotAWrite),
        ] {
            assert_eq!(
                parse_admin_config_write(
                    &write_space(),
                    keyexpr,
                    AdminConfigWriteBody::Put(b"\x80"),
                    true,
                    &stub_config_key,
                ),
                expected,
                "a non-utf8 payload at '{keyexpr}'"
            );
        }
    }

    /// R2660 — the ANTI-VACUITY twin: the same keyexprs with VALID utf8 must
    /// still reach their own answers, or the test above would pass on a decoder
    /// that refused everything.
    #[test]
    fn a_valid_utf8_put_still_reaches_the_subkeys_own_answer() {
        assert_eq!(
            parse_admin_config_write(
                &write_space(),
                "@/a1b2/peer/config/batch-size",
                AdminConfigWriteBody::Put(b"100"),
                true,
                &stub_config_key,
            ),
            AdminConfigWriteOutcome::UnknownKey(String::from("batch-size"))
        );
        assert_eq!(
            parse_admin_config_write(
                &write_space(),
                "@/a1b2/peer/config/acl-deny",
                AdminConfigWriteBody::Put(b"mesh/data"),
                true,
                &stub_config_key,
            ),
            AdminConfigWriteOutcome::Apply(AdminConfigWrite::AclDeny(String::from("mesh/data")))
        );
    }

    /// R2658 — THE DEFECT THIS ROUND CLOSED, as a control.
    ///
    /// A SINGLE-SEGMENT config key decodes as a config write. It did not until
    /// this round: the arm asked `subkey.contains('/')`, so `downsampling` — a
    /// key R2651 honoured and R2654 made writable through the interceptor sinks
    /// — answered `UnknownKey` on a node that could apply it, while its MEMBER
    /// form `downsampling/id=x` was one `/` longer and decoded fine.
    ///
    /// ⚠ BOTH FORMS ARE ASSERTED HERE, in that order, because the pair is the
    /// evidence: a fixture that drove only the whole-value form could be
    /// satisfied by any rule that admits it, and would say nothing about the
    /// absurdity of a key whose row is reachable while the key is not.
    #[test]
    fn parse_config_write_takes_a_single_segment_config_key() {
        for key in ["downsampling", "downsampling/id=my_rule"] {
            let keyexpr = write_space().key_for(key);
            assert_eq!(
                parse_admin_config_write(
                    &write_space(),
                    &keyexpr,
                    AdminConfigWriteBody::Put(b"  [{\"rate\": 1}]  "),
                    true,
                    &stub_config_key,
                ),
                AdminConfigWriteOutcome::Apply(AdminConfigWrite::SetKey {
                    key: String::from(key),
                    value: String::from("[{\"rate\": 1}]"),
                }),
                "the whole-value write of '{key}' must reach the runtime that can apply it"
            );
        }
    }

    /// R2658 — a name wz owns is never a config path, on EVERY build and
    /// whatever vocabulary the host supplies.
    ///
    /// The hostile input is the point: `|_| true` is a vocabulary that claims
    /// every name, which is what a host would effectively pass if the decoder
    /// trusted its parameter alone. `ADMIN_CONFIG_WRITE_ACTIONS` is what keeps
    /// the seven verbs out of the config vocabulary regardless.
    ///
    /// ⛔⛔ THE FIRST HALF OF THIS TEST IS VACUOUS ON A BUILD THAT COMPILES ALL
    /// SEVEN ARMS, and measuring that is why the second half exists. Dropping the
    /// const guard was probed both ways: with `adminspace-config-hotreload` the
    /// whole suite stayed GREEN, because arm order alone answers a verb whose
    /// arm is present; without it, `storage-add` decoded
    /// `Apply(SetKey { key: "storage-add", value: "x" })`. So the const is
    /// load-bearing on exactly the leg where an arm is ELIDED, and a control
    /// that only ran on the full leg would have reported coverage it did not
    /// have.
    #[test]
    fn no_name_wz_owns_decodes_as_a_config_write() {
        for action in ADMIN_CONFIG_WRITE_ACTIONS {
            let keyexpr = write_space().key_for(action);
            for body in [AdminConfigWriteBody::Put(b"x"), AdminConfigWriteBody::Del] {
                let out = parse_admin_config_write(&write_space(), &keyexpr, body, true, &|_| true);
                assert!(
                    !matches!(
                        out,
                        AdminConfigWriteOutcome::Apply(
                            AdminConfigWrite::SetKey { .. } | AdminConfigWrite::RemoveKey { .. }
                        )
                    ),
                    "'{action}' is a name wz owns and must never decode as a config write, \
                     got {out:?}"
                );
            }
        }
        // The elided-arm leg, where the const is the only thing answering. The
        // expected outcome is the one such a build gave before R2658 and must
        // keep giving: a verb this build does not carry is a name it does not
        // know, never a config key.
        // R2696 — all FOUR verbs behind that feature, not the two this leg was
        // written with. The list is hand-written because the const carries its
        // seven names unconditionally and cannot say which arms a build elides;
        // what keeps it honest is that it is the same feature gating all four,
        // so a fifth verb joining that gate joins here or the leg silently stops
        // covering it.
        #[cfg(not(feature = "adminspace-config-hotreload"))]
        for action in ["storage-add", "storage-del", "volume-add", "volume-del"] {
            let keyexpr = write_space().key_for(action);
            assert_eq!(
                parse_admin_config_write(
                    &write_space(),
                    &keyexpr,
                    AdminConfigWriteBody::Put(b"x"),
                    true,
                    &|_| true,
                ),
                AdminConfigWriteOutcome::UnknownKey(String::from(action)),
                "a verb compiled out of this build is unknown, not a config key"
            );
        }
    }

    /// R2646 — the DELETE half of the gate, across the whole sub-key
    /// population at once rather than on the one case that motivated it.
    ///
    /// The population is what makes this a test of the DISPATCH rather than of
    /// one arm: a config PATH deletes to a remove-key intent, wz's own
    /// action-named sub-keys answer `NotDeletable`, an unrecognized sub-key
    /// still answers `UnknownKey` (it is not "recognized but undeletable"), and
    /// a key outside the write prefix is still `NotAWrite`. Collapsing any two
    /// of those four is a behaviour an operator reads off the node's log, so
    /// each is asserted by NAME.
    ///
    /// ⚠ `admin-read` is in the list deliberately: it names the same underlying
    /// permission as the path `adminspace/permissions/read` one row below, and
    /// the two answer DIFFERENTLY to a delete. That is correct rather than
    /// inconsistent — one is an action spelling, the other is the config path
    /// upstream would remove — and asserting both here is what stops a later
    /// round "fixing" the asymmetry by making the action spelling deletable.
    #[test]
    fn the_delete_half_decodes_by_sub_key_shape() {
        for (keyexpr, expected) in [
            (
                "@/a1b2/peer/config/adminspace/permissions/read",
                AdminConfigWriteOutcome::Apply(AdminConfigWrite::RemoveKey {
                    key: String::from("adminspace/permissions/read"),
                }),
            ),
            (
                "@/a1b2/peer/config/acl-deny",
                AdminConfigWriteOutcome::NotDeletable(String::from("acl-deny")),
            ),
            (
                "@/a1b2/peer/config/connect-add",
                AdminConfigWriteOutcome::NotDeletable(String::from("connect-add")),
            ),
            (
                "@/a1b2/peer/config/admin-read",
                AdminConfigWriteOutcome::NotDeletable(String::from("admin-read")),
            ),
            (
                "@/a1b2/peer/config/batch-size",
                AdminConfigWriteOutcome::UnknownKey(String::from("batch-size")),
            ),
            (
                "@/a1b2/other/config/x/y",
                AdminConfigWriteOutcome::NotAWrite,
            ),
        ] {
            assert_eq!(
                parse_admin_config_write(
                    &write_space(),
                    keyexpr,
                    AdminConfigWriteBody::Del,
                    true,
                    &stub_config_key,
                ),
                expected,
                "the delete of '{keyexpr}'"
            );
        }
    }

    /// R2646 — THE JOIN: a real sample carries its kind through
    /// [`AdminConfigWriteBody::of_sample`] into the gate, and the gate answers
    /// for the body the sample actually had.
    ///
    /// ⚠ This test exists because the two ends were proven separately and the
    /// SEAM between them was not. The forwarder was proven to deliver a Del
    /// sample; the gate was proven to decode an `AdminConfigWriteBody::Del`;
    /// neither says that a Del SAMPLE becomes a Del BODY, and `of_sample` is the
    /// one line where that could go wrong for every host at once. A claim true
    /// at both ends can be false in the join.
    ///
    /// Both kinds go through one fixture with the SAME keyexpr, so the only
    /// difference between the two halves is the kind — which makes the differing
    /// outcomes attributable to it and nothing else. The Put half also carries a
    /// payload the Del half cannot, so a mapping that ignored the kind would fail
    /// on whichever half it defaulted to.
    #[test]
    fn a_samples_kind_reaches_the_gate_through_of_sample() {
        use wz_session_core::sink::SampleRef;

        let key = "@/a1b2/peer/config/adminspace/permissions/read";
        let put = SampleRef::new(
            key,
            b"false",
            wz_session_core::sample_kind::SampleKind::Put,
            wz_session_core::reliability::Reliability::Reliable,
        );
        assert_eq!(
            parse_admin_config_write(
                &write_space(),
                put.keyexpr,
                AdminConfigWriteBody::of_sample(&put),
                true,
                &stub_config_key
            ),
            AdminConfigWriteOutcome::Apply(AdminConfigWrite::SetKey {
                key: String::from("adminspace/permissions/read"),
                value: String::from("false"),
            }),
            "a Put sample reaches the gate as a Put, carrying its payload"
        );

        let del = SampleRef::new(
            key,
            b"",
            wz_session_core::sample_kind::SampleKind::Del,
            wz_session_core::reliability::Reliability::Reliable,
        );
        assert_eq!(
            parse_admin_config_write(
                &write_space(),
                del.keyexpr,
                AdminConfigWriteBody::of_sample(&del),
                true,
                &stub_config_key
            ),
            AdminConfigWriteOutcome::Apply(AdminConfigWrite::RemoveKey {
                key: String::from("adminspace/permissions/read"),
            }),
            "a Del sample reaches the gate as a Del — the join the forwarder's \
             delivery test and the gate's decode test do not cover between them"
        );
    }

    /// R2646 — a DELETE is a WRITE, so `permissions.write == false` refuses it.
    ///
    /// The half of the permission gate that a separate delete entry point would
    /// have lost. Asserted on the key that WOULD otherwise decode to an intent,
    /// so a `Denied` here cannot be the sub-key failing to decode for some
    /// other reason.
    #[test]
    fn a_delete_is_denied_without_the_write_permission() {
        assert_eq!(
            parse_admin_config_write(
                &write_space(),
                "@/a1b2/peer/config/adminspace/permissions/read",
                AdminConfigWriteBody::Del,
                false,
                &stub_config_key
            ),
            AdminConfigWriteOutcome::Denied,
            "a delete is a write and the write permission gates it"
        );
    }

    #[test]
    fn parse_config_write_bare_config_key_is_not_a_write() {
        // The bare `.../config` GET key the `/**` write subscriber also matches has
        // no trailing sub-key -> NotAWrite (the demo's prior `else { return }`).
        let out = parse_admin_config_write(
            &write_space(),
            "@/a1b2/peer/config",
            AdminConfigWriteBody::Put(b"x"),
            true,
            &stub_config_key,
        );
        assert_eq!(out, AdminConfigWriteOutcome::NotAWrite);
    }

    /// R2374 (§5.23 adminspace-read) — `admin-read` decodes BOTH truth values, and
    /// the population is the two of them rather than the one a test would reach
    /// for. A decoder that recognised only `false` would pass a deny test and
    /// leave a node no way back.
    #[test]
    fn parse_config_write_admin_read_decodes_both_truth_values() {
        for (payload, want) in [(&b"true"[..], true), (&b"false"[..], false)] {
            let out = parse_admin_config_write(
                &write_space(),
                "@/a1b2/peer/config/admin-read",
                AdminConfigWriteBody::Put(payload),
                true,
                &stub_config_key,
            );
            assert_eq!(
                out,
                AdminConfigWriteOutcome::Apply(AdminConfigWrite::AdminReadPermit(want)),
                "payload {:?}",
                core::str::from_utf8(payload)
            );
        }
        // Surrounding whitespace is trimmed, as it is for every other sub-key: a
        // shell that appends a newline must not lock a node out.
        assert_eq!(
            parse_admin_config_write(
                &write_space(),
                "@/a1b2/peer/config/admin-read",
                AdminConfigWriteBody::Put(b" false\n"),
                true,
                &stub_config_key
            ),
            AdminConfigWriteOutcome::Apply(AdminConfigWrite::AdminReadPermit(false))
        );
    }

    /// R2374 — anything that is not exactly `true` or `false` is MALFORMED, not
    /// falsy.
    ///
    /// This is the arm worth its own test: the tempting decode is
    /// `payload == b"true"`, which reads every typo as a DENY. A permission that
    /// turns a misspelling into a locked node is the failure the gate exists to
    /// prevent, and an operator gets told rather than obeyed.
    #[test]
    fn parse_config_write_admin_read_refuses_anything_but_the_two_words() {
        for payload in [&b""[..], b"1", b"0", b"yes", b"no", b"True", b"FALSE"] {
            assert_eq!(
                parse_admin_config_write(
                    &write_space(),
                    "@/a1b2/peer/config/admin-read",
                    AdminConfigWriteBody::Put(payload),
                    true,
                    &stub_config_key
                ),
                AdminConfigWriteOutcome::Malformed,
                "payload {:?} must not be read as a permission",
                core::str::from_utf8(payload)
            );
        }
    }

    /// R2374 — the write GATE precedes this decode too, like every other sub-key.
    /// A node that honoured `admin-read` from an unpermitted writer would let
    /// anyone on the wire grant themselves the read permit, which is a strictly
    /// worse hole than the one the gate closes.
    #[test]
    fn parse_config_write_admin_read_is_refused_without_the_write_permit() {
        assert_eq!(
            parse_admin_config_write(
                &write_space(),
                "@/a1b2/peer/config/admin-read",
                AdminConfigWriteBody::Put(b"true"),
                false,
                &stub_config_key
            ),
            AdminConfigWriteOutcome::Denied
        );
    }

    // A storage intent as the storage manager's document it leaves.
    #[cfg(feature = "adminspace-config-hotreload")]
    mod storage_manager_document {
        use super::*;
        use wz_session_core::json5::{parse, Json5Value};
        use wz_storage::storage_plugin_config::{StoragePluginConfig, STORAGE_MANAGER_PLUGIN};

        fn document(text: &str) -> Json5Value {
            parse(text).expect("a JSON5 document")
        }

        fn add_storage(name: &str, key_expr: &str, volume_id: Option<&str>) -> AdminConfigWrite {
            AdminConfigWrite::AddStorage {
                name: String::from(name),
                key_expr: String::from(key_expr),
                volume_id: volume_id.map(String::from),
                volume_cfg: Vec::new(),
            }
        }

        fn after(
            intent: &AdminConfigWrite,
            before: &str,
        ) -> Result<Json5Value, StorageDocumentRefusal> {
            intent
                .storage_manager_document(document(before), &UnnamedStorageVolume::Memory)
                .expect("a storage intent")
        }

        /// Turned red by a storage written under another member, by a default volume that is not
        /// the manager's built-in one, or by per-storage parameters not in the object form.
        #[test]
        fn an_added_storage_is_declared_on_the_volume_it_names() {
            assert_eq!(
                after(&add_storage("s1", "demo/**", None), "{}"),
                Ok(document(
                    r#"{ storages: { s1: { key_expr: "demo/**", volume: "memory" } } }"#
                ))
            );
            assert_eq!(
                after(
                    &add_storage("s2", "other/**", Some("v")),
                    r#"{ volumes: { v: {} },
                         storages: { s1: { key_expr: "demo/**", volume: "memory" } } }"#
                ),
                Ok(document(
                    r#"{ volumes: { v: {} },
                         storages: { s1: { key_expr: "demo/**", volume: "memory" },
                                     s2: { key_expr: "other/**", volume: "v" } } }"#
                ))
            );
            let with_parameters = AdminConfigWrite::AddStorage {
                name: String::from("s3"),
                key_expr: String::from("fs/**"),
                volume_id: Some(String::from("v")),
                volume_cfg: vec![(String::from("read_only"), Json5Value::Bool(true))],
            };
            assert_eq!(
                after(&with_parameters, "{}"),
                Ok(document(
                    r#"{ storages: { s3: { key_expr: "fs/**", volume: { id: "v", read_only: true } } } }"#
                ))
            );
        }

        /// An add of a declared name, a removal of an undeclared one and a document that is not
        /// an object leave no document. Turned red by an add that replaces what is declared, or a
        /// removal of nothing that reports a change.
        #[test]
        fn an_intent_on_what_the_document_does_not_hold_as_it_says_is_refused() {
            let declared = r#"{ volumes: { v: { backend: "memory" } },
                                storages: { s1: { key_expr: "demo/**", volume: "memory" } } }"#;
            assert_eq!(
                after(&add_storage("s1", "other/**", None), declared),
                Err(StorageDocumentRefusal::StorageDeclared(String::from("s1")))
            );
            assert_eq!(
                after(
                    &AdminConfigWrite::RemoveStorage(String::from("s9")),
                    declared
                ),
                Err(StorageDocumentRefusal::StorageUndeclared(String::from(
                    "s9"
                )))
            );
            let add_volume = AdminConfigWrite::AddVolume {
                volume_id: String::from("v"),
                backend: None,
                volume_cfg: Vec::new(),
            };
            assert_eq!(
                after(&add_volume, declared),
                Err(StorageDocumentRefusal::VolumeDeclared(String::from("v")))
            );
            assert_eq!(
                after(
                    &AdminConfigWrite::RemoveVolume(String::from("memory")),
                    declared
                ),
                Err(StorageDocumentRefusal::VolumeUndeclared(String::from(
                    "memory"
                )))
            );
            let not_an_object = after(&add_storage("s2", "x/**", None), "[]");
            assert_eq!(not_an_object, Err(StorageDocumentRefusal::NotAnObject("")));
            assert_eq!(
                not_an_object.unwrap_err().to_string(),
                "plugins/storage_manager is not an object"
            );
            let member = after(&add_storage("s2", "x/**", None), "{ storages: 1 }");
            assert_eq!(member, Err(StorageDocumentRefusal::NotAnObject("storages")));
            assert_eq!(
                member.unwrap_err().to_string(),
                "`storages` of plugins/storage_manager is not an object"
            );
        }

        /// Turned red by a removal that keeps the storage, a volume declared without its backend
        /// or parameters, or a volume removed without the storages declared on it by either form.
        #[test]
        fn a_removed_volume_takes_the_storages_declared_on_it() {
            assert_eq!(
                after(
                    &AdminConfigWrite::RemoveStorage(String::from("s1")),
                    r#"{ storages: { s1: { key_expr: "demo/**", volume: "memory" } } }"#
                ),
                Ok(document("{ storages: {} }"))
            );
            let add_volume = AdminConfigWrite::AddVolume {
                volume_id: String::from("v"),
                backend: Some(String::from("memory")),
                volume_cfg: vec![(String::from("dir"), String::from("/srv/a"))],
            };
            assert_eq!(
                after(&add_volume, "{}"),
                Ok(document(
                    r#"{ volumes: { v: { backend: "memory", dir: "/srv/a" } } }"#
                ))
            );
            assert_eq!(
                after(
                    &AdminConfigWrite::RemoveVolume(String::from("v")),
                    r#"{ volumes: { v: {}, w: {} },
                         storages: { a: { key_expr: "a/**", volume: "v" },
                                     b: { key_expr: "b/**", volume: { id: "v", x: 1 } },
                                     c: { key_expr: "c/**", volume: "w" } } }"#
                ),
                Ok(document(
                    r#"{ volumes: { w: {} },
                         storages: { c: { key_expr: "c/**", volume: "w" } } }"#
                ))
            );
        }

        /// A storage whose add names no volume is placed where the node hosts such storages: on
        /// a filesystem volume, in the directory of its name, written in upstream's object form,
        /// and the config a manager spawns is the one the document reads back as. A storage that
        /// names its volume keeps it. Turned red by a placement that drops `dir`, a second
        /// decision that differs between the config and the document, or a placement applied to
        /// a named volume.
        #[test]
        fn a_storage_naming_no_volume_is_placed_where_the_node_hosts_such_storages() {
            let on_fs = UnnamedStorageVolume::Filesystem(String::from("fs"));
            let unnamed = add_storage("s1", "demo/**", None);
            let written = unnamed
                .storage_manager_document(document("{}"), &on_fs)
                .expect("a storage intent");
            assert_eq!(
                written,
                Ok(document(
                    r#"{ storages: { s1: { key_expr: "demo/**", volume: { id: "fs", dir: "s1" } } } }"#
                ))
            );
            let read =
                StoragePluginConfig::from_json5(STORAGE_MANAGER_PLUGIN, &written.expect("written"))
                    .expect("the reader takes the document");
            let spawned = unnamed
                .to_storage_config(&on_fs)
                .expect("a storage intent")
                .expect("placed");
            assert_eq!(read.storages[0].to_storage_config(), spawned);
            assert_eq!(spawned.volume_id, "fs");
            assert_eq!(
                spawned.volume_cfg,
                vec![(String::from("dir"), Json5Value::String(String::from("s1")))]
            );
            assert_eq!(
                after(&add_storage("s2", "other/**", Some("v")), "{}"),
                Ok(document(
                    r#"{ storages: { s2: { key_expr: "other/**", volume: "v" } } }"#
                ))
            );
            assert_eq!(
                add_storage("s2", "other/**", Some("v"))
                    .storage_manager_document(document("{}"), &on_fs),
                Some(after(&add_storage("s2", "other/**", Some("v")), "{}"))
            );
            assert_eq!(
                unnamed
                    .to_storage_config(&UnnamedStorageVolume::Memory)
                    .expect("a storage intent")
                    .map(|config| config.volume_id),
                Ok(String::from(DEFAULT_STORAGE_VOLUME_ID))
            );
        }

        /// A name that is not one path segment cannot be a storage's directory, so an add that
        /// names no volume is refused on a node that places such storages on the filesystem
        /// volume, by the config and the document alike; the in-memory placement and a named
        /// volume take the same name. Turned red by a name with a separator, a drive prefix or
        /// `..` accepted as a directory.
        #[test]
        fn a_name_that_is_no_directory_is_refused_on_the_filesystem_volume() {
            let on_fs = UnnamedStorageVolume::Filesystem(String::from("fs"));
            for name in ["", ".", "..", "a/b", "a\\b", "c:", "a\0b", "../up"] {
                let refusal = StorageDocumentRefusal::NameIsNoDirectory {
                    storage: String::from(name),
                    volume: String::from("fs"),
                };
                let intent = add_storage(name, "demo/**", None);
                assert_eq!(
                    intent.to_storage_config(&on_fs).expect("a storage intent"),
                    Err(refusal.clone()),
                    "{name:?}"
                );
                assert_eq!(
                    intent
                        .storage_manager_document(document("{}"), &on_fs)
                        .expect("a storage intent"),
                    Err(refusal),
                    "{name:?}"
                );
            }
            assert!(add_storage("a/b", "demo/**", None)
                .to_storage_config(&UnnamedStorageVolume::Memory)
                .expect("a storage intent")
                .is_ok());
            assert!(add_storage("a/b", "demo/**", Some("fs"))
                .storage_manager_document(document("{}"), &on_fs)
                .expect("a storage intent")
                .is_ok());
            assert!(add_storage("s.1-x", "demo/**", None)
                .to_storage_config(&on_fs)
                .expect("a storage intent")
                .is_ok());
        }

        /// Turned red by a document written for an intent that is not a storage one.
        #[test]
        fn an_intent_that_is_not_a_storage_one_leaves_no_document() {
            assert_eq!(
                AdminConfigWrite::AclDeny(String::from("demo/**"))
                    .storage_manager_document(document("{}"), &UnnamedStorageVolume::Memory),
                None
            );
        }

        /// What the decoder makes of the wire's `storage-add` and `volume-add` is read back by
        /// the document's reader as the storage and the volume they name. Turned red by a member
        /// written in a form upstream's reader does not take, or one it reads as another storage.
        #[test]
        fn a_decoded_intent_reads_back_as_what_it_names() {
            let decoded = |subkey: &str, payload: &[u8]| match parse_admin_config_write(
                &write_space(),
                &format!("@/a1b2/peer/config/{subkey}"),
                AdminConfigWriteBody::Put(payload),
                true,
                &stub_config_key,
            ) {
                AdminConfigWriteOutcome::Apply(intent) => intent,
                other => panic!("{subkey} must Apply, got {other:?}"),
            };
            let volume = decoded("volume-add", b"v@memory");
            let storage = decoded("storage-add", b"s@v?read_only=true:demo/**");
            let written = volume
                .storage_manager_document(document("{}"), &UnnamedStorageVolume::Memory)
                .and_then(Result::ok)
                .and_then(|written| {
                    storage.storage_manager_document(written, &UnnamedStorageVolume::Memory)
                })
                .and_then(Result::ok)
                .expect("both are written");
            let read = StoragePluginConfig::from_json5(STORAGE_MANAGER_PLUGIN, &written)
                .expect("the reader takes the document");
            assert_eq!(read.volumes.len(), 1);
            assert_eq!(read.volumes[0].name, "v");
            assert_eq!(read.volumes[0].backend(), "memory");
            assert_eq!(read.storages.len(), 1);
            assert_eq!(
                read.storages[0].to_storage_config(),
                storage
                    .to_storage_config(&UnnamedStorageVolume::Memory)
                    .expect("a storage intent")
                    .expect("on the volume it names")
            );
        }
    }

    // R311y239 — the config-hotreload storage-lifecycle decode (adminspace-config-hotreload).
    #[cfg(feature = "adminspace-config-hotreload")]
    mod config_hotreload {
        use super::*;
        use wz_session_core::json5::Json5Value;

        #[test]
        fn storage_add_decodes_name_keyexpr_and_names_no_volume() {
            // `storage-add demo:demo/**` -> AddStorage naming NO volume. R311y497
            // made that distinct from naming "mem": a host may map an un-named
            // storage onto its own volume, and must not do that to a named one.
            let out = parse_admin_config_write(
                &write_space(),
                "@/a1b2/peer/config/storage-add",
                AdminConfigWriteBody::Put(b"demo:demo/**"),
                true,
                &stub_config_key,
            );
            assert_eq!(
                out,
                AdminConfigWriteOutcome::Apply(AdminConfigWrite::AddStorage {
                    name: String::from("demo"),
                    key_expr: String::from("demo/**"),
                    volume_id: None,
                    volume_cfg: Vec::new(),
                })
            );
        }

        /// R311y497 — a legacy payload's CONFIG is byte-identical to what it
        /// produced before the wire gained volume selection. This is the leg that
        /// makes `volume_id: None` a widening rather than a change.
        #[test]
        fn a_payload_naming_no_volume_still_resolves_to_the_in_memory_one() {
            let out = parse_admin_config_write(
                &write_space(),
                "@/a1b2/peer/config/storage-add",
                AdminConfigWriteBody::Put(b"demo:demo/**"),
                true,
                &stub_config_key,
            );
            let AdminConfigWriteOutcome::Apply(intent) = out else {
                panic!("storage-add must Apply");
            };
            let cfg = intent
                .to_storage_config(&UnnamedStorageVolume::Memory)
                .expect("AddStorage -> config")
                .expect("on its volume");
            assert_eq!(cfg.volume_id, DEFAULT_STORAGE_VOLUME_ID);
            assert_eq!(cfg.volume_id, "mem");
        }

        /// R311y497 — the client SELECTS a volume, which is what makes a `dlopen`ed
        /// volume reachable from a foreign peer.
        #[test]
        fn storage_add_may_name_a_volume_after_the_name() {
            let out = parse_admin_config_write(
                &write_space(),
                "@/a1b2/peer/config/storage-add",
                AdminConfigWriteBody::Put(b"demo@wzvol_example:demo/**"),
                true,
                &stub_config_key,
            );
            assert_eq!(
                out,
                AdminConfigWriteOutcome::Apply(AdminConfigWrite::AddStorage {
                    name: String::from("demo"),
                    key_expr: String::from("demo/**"),
                    volume_id: Some(String::from("wzvol_example")),
                    volume_cfg: Vec::new(),
                })
            );
            let AdminConfigWriteOutcome::Apply(intent) = out else {
                unreachable!("asserted Apply above")
            };
            assert_eq!(
                intent
                    .to_storage_config(&UnnamedStorageVolume::Memory)
                    .expect("AddStorage -> config")
                    .expect("on the volume it names")
                    .volume_id,
                "wzvol_example",
                "the NAMED volume reaches the config, not the default"
            );
        }

        /// The `@` delimiter must not narrow the keyexpr grammar, and this is the
        /// leg that holds it to that: `@` is legal in a keyexpr (every adminspace
        /// key starts `@/`), and the split is applied ONLY to the leading name
        /// field. A keyexpr carrying `@` therefore survives intact.
        #[test]
        fn the_volume_delimiter_does_not_touch_an_at_sign_in_the_keyexpr() {
            let out = parse_admin_config_write(
                &write_space(),
                "@/a1b2/peer/config/storage-add",
                AdminConfigWriteBody::Put(b"mirror:@/a1b2/peer/**"),
                true,
                &stub_config_key,
            );
            assert_eq!(
                out,
                AdminConfigWriteOutcome::Apply(AdminConfigWrite::AddStorage {
                    name: String::from("mirror"),
                    key_expr: String::from("@/a1b2/peer/**"),
                    volume_id: None,
                    volume_cfg: Vec::new(),
                })
            );
        }

        /// A name that itself contains `@` stays addressable: the split is on the
        /// LAST one, so the volume is unambiguous either way.
        #[test]
        fn a_name_containing_an_at_sign_splits_on_the_last_one() {
            let out = parse_admin_config_write(
                &write_space(),
                "@/a1b2/peer/config/storage-add",
                AdminConfigWriteBody::Put(b"a@b@fsdyn:demo/**"),
                true,
                &stub_config_key,
            );
            assert_eq!(
                out,
                AdminConfigWriteOutcome::Apply(AdminConfigWrite::AddStorage {
                    name: String::from("a@b"),
                    key_expr: String::from("demo/**"),
                    volume_id: Some(String::from("fsdyn")),
                    volume_cfg: Vec::new(),
                })
            );
        }

        /// R2571 — upstream's OBJECT form for `volume`, which wz's wire had no
        /// spelling for: `@<volume_id>?<k>=<v>&<k>=<v>` is
        /// `volume: {id: …, k: v}` (`plugins/zenoh-backend-traits/src/config.rs`
        /// @ `Some(Value::Object(volume)) => {`). The payload must reach the
        /// CONFIG, not merely parse — that is the difference between a knob and
        /// a knob nothing fills.
        #[test]
        fn storage_add_carries_a_per_storage_volume_payload() {
            let out = parse_admin_config_write(
                &write_space(),
                "@/a1b2/peer/config/storage-add",
                AdminConfigWriteBody::Put(b"demo@fsdyn?dir=/tmp/wz&mode=rw:demo/**"),
                true,
                &stub_config_key,
            );
            let AdminConfigWriteOutcome::Apply(intent) = out else {
                panic!("expected Apply, got {out:?}")
            };
            let config = intent
                .to_storage_config(&UnnamedStorageVolume::Memory)
                .expect("AddStorage -> config")
                .expect("on its volume");
            assert_eq!(config.volume_id, "fsdyn");
            assert_eq!(
                config.volume_cfg,
                alloc::vec![
                    (
                        String::from("dir"),
                        Json5Value::String(String::from("/tmp/wz"))
                    ),
                    (String::from("mode"), Json5Value::String(String::from("rw"))),
                ],
                "the payload reaches the config in wire order"
            );
        }

        /// R2802 — a value keeps the JSON type its text spells, so a backend that
        /// takes a boolean can refuse the string exactly as upstream's does.
        /// Text that is no JSON5 value at all is the string it reads as, which is
        /// what keeps every pre-R2802 payload (`?dir=/tmp/wz`) meaning what it
        /// meant.
        #[test]
        fn storage_add_payload_values_keep_their_json_type() {
            let out = parse_admin_config_write(
                &write_space(),
                "@/a1b2/peer/config/storage-add",
                AdminConfigWriteBody::Put(
                    br#"demo@fs?dir=sub&read_only=true&keep_mime_types="true"&size=3:demo/**"#,
                ),
                true,
                &stub_config_key,
            );
            let AdminConfigWriteOutcome::Apply(intent) = out else {
                panic!("expected Apply, got {out:?}")
            };
            let config = intent
                .to_storage_config(&UnnamedStorageVolume::Memory)
                .expect("AddStorage -> config")
                .expect("on its volume");
            assert_eq!(
                config.volume_cfg,
                alloc::vec![
                    (String::from("dir"), Json5Value::String(String::from("sub"))),
                    (String::from("read_only"), Json5Value::Bool(true)),
                    (
                        String::from("keep_mime_types"),
                        Json5Value::String(String::from("true"))
                    ),
                    (String::from("size"), Json5Value::Number(String::from("3"))),
                ]
            );
        }

        /// The string form still yields NO payload — upstream's `Value::Null`
        /// arm. This is the back-compat pin: every pre-R2571 payload must
        /// produce the config it always did.
        #[test]
        fn storage_add_without_a_payload_is_unchanged() {
            let out = parse_admin_config_write(
                &write_space(),
                "@/a1b2/peer/config/storage-add",
                AdminConfigWriteBody::Put(b"demo@fsdyn:demo/**"),
                true,
                &stub_config_key,
            );
            let AdminConfigWriteOutcome::Apply(intent) = out else {
                panic!("expected Apply, got {out:?}")
            };
            let config = intent
                .to_storage_config(&UnnamedStorageVolume::Memory)
                .expect("AddStorage -> config")
                .expect("on its volume");
            assert_eq!(config.volume_id, "fsdyn");
            assert!(config.volume_cfg.is_empty(), "no `?` means upstream's Null");
        }

        /// A pair with no `=`, or with an empty key, is MALFORMED rather than a
        /// key with an empty value. Silently reading `?dir` as `dir=""` is how a
        /// storage comes up configured differently from what the operator wrote.
        #[test]
        fn storage_add_payload_without_a_value_is_malformed() {
            for payload in [
                &b"demo@fsdyn?dir:demo/**"[..],
                &b"demo@fsdyn?=rw:demo/**"[..],
            ] {
                assert_eq!(
                    parse_admin_config_write(
                        &write_space(),
                        "@/a1b2/peer/config/storage-add",
                        AdminConfigWriteBody::Put(payload),
                        true,
                        &stub_config_key,
                    ),
                    AdminConfigWriteOutcome::Malformed,
                    "payload {:?} must not resolve",
                    core::str::from_utf8(payload).unwrap(),
                );
            }
        }

        /// The mandatory `id` upstream checks by hand is STRUCTURAL here — it is
        /// the `@` field, and an empty one was already refused. `@?k=v` has no
        /// id, so it is Malformed for the reason it always was.
        #[test]
        fn storage_add_payload_without_a_volume_id_is_malformed() {
            assert_eq!(
                parse_admin_config_write(
                    &write_space(),
                    "@/a1b2/peer/config/storage-add",
                    AdminConfigWriteBody::Put(b"demo@?dir=/tmp:demo/**"),
                    true,
                    &stub_config_key,
                ),
                AdminConfigWriteOutcome::Malformed,
            );
        }

        #[test]
        fn storage_add_keyexpr_may_contain_colon() {
            // Split on the FIRST `:` only: a keyexpr containing `:` (a legal keyexpr
            // byte) is preserved verbatim, NOT truncated.
            let out = parse_admin_config_write(
                &write_space(),
                "@/a1b2/peer/config/storage-add",
                AdminConfigWriteBody::Put(b"  demo : foo:bar/**  "),
                true,
                &stub_config_key,
            );
            assert_eq!(
                out,
                AdminConfigWriteOutcome::Apply(AdminConfigWrite::AddStorage {
                    name: String::from("demo"),
                    key_expr: String::from("foo:bar/**"),
                    volume_id: None,
                    volume_cfg: Vec::new(),
                })
            );
        }

        #[test]
        fn storage_add_empty_name_or_keyexpr_is_malformed() {
            // R311y497 adds the empty-VOLUME cases: `demo@:ke` must be Malformed
            // rather than a storage on a volume called "", which would resolve to
            // no registered volume and fail one layer later with a worse message.
            for payload in [
                &b":demo/**"[..],
                b"demo:",
                b"",
                b"  :  ",
                b"demo@:demo/**",
                b"demo@   :demo/**",
                b"@fsdyn:demo/**",
            ] {
                let out = parse_admin_config_write(
                    &write_space(),
                    "@/a1b2/peer/config/storage-add",
                    AdminConfigWriteBody::Put(payload),
                    true,
                    &stub_config_key,
                );
                assert_eq!(
                    out,
                    AdminConfigWriteOutcome::Malformed,
                    "payload {payload:?}"
                );
            }
        }

        #[test]
        fn storage_del_decodes_name() {
            let out = parse_admin_config_write(
                &write_space(),
                "@/a1b2/peer/config/storage-del",
                AdminConfigWriteBody::Put(b"  demo  "),
                true,
                &stub_config_key,
            );
            assert_eq!(
                out,
                AdminConfigWriteOutcome::Apply(AdminConfigWrite::RemoveStorage(String::from(
                    "demo"
                )))
            );
        }

        #[test]
        fn storage_del_empty_is_malformed() {
            let out = parse_admin_config_write(
                &write_space(),
                "@/a1b2/peer/config/storage-del",
                AdminConfigWriteBody::Put(b"  "),
                true,
                &stub_config_key,
            );
            assert_eq!(out, AdminConfigWriteOutcome::Malformed);
        }

        // ── R2696: the VOLUME half of the lifecycle ──────────────────────────
        #[test]
        fn volume_add_decodes_an_id_a_backend_and_the_backend_parameters() {
            let out = parse_admin_config_write(
                &write_space(),
                "@/a1b2/peer/config/volume-add",
                AdminConfigWriteBody::Put(b"  archive@fs?root=/srv/wz&mode=rw  "),
                true,
                &stub_config_key,
            );
            assert_eq!(
                out,
                AdminConfigWriteOutcome::Apply(AdminConfigWrite::AddVolume {
                    volume_id: String::from("archive"),
                    backend: Some(String::from("fs")),
                    volume_cfg: vec![
                        (String::from("root"), String::from("/srv/wz")),
                        (String::from("mode"), String::from("rw")),
                    ],
                })
            );
        }

        // Upstream's own default: a volume that names no backend is backed by
        // the backend of its own name
        // (`plugins/zenoh-backend-traits/src/config.rs` @ `pub fn backend(&self) -> &str {`).
        // The DECODER must not resolve it — it records that the client named
        // none, so the host can tell "the client asked for backend `fs`" from
        // "the client asked for a volume called `fs`", which is the same
        // distinction R311y497 drew for `storage-add`'s volume field.
        #[test]
        fn volume_add_without_a_backend_records_that_none_was_named() {
            let out = parse_admin_config_write(
                &write_space(),
                "@/a1b2/peer/config/volume-add",
                AdminConfigWriteBody::Put(b"mem"),
                true,
                &stub_config_key,
            );
            assert_eq!(
                out,
                AdminConfigWriteOutcome::Apply(AdminConfigWrite::AddVolume {
                    volume_id: String::from("mem"),
                    backend: None,
                    volume_cfg: Vec::new(),
                })
            );
        }

        // `x@` is a client that meant to name a backend and did not; `x` is one
        // that meant the default. Different inputs, different answers — a
        // decoder that read `x@` as `x` would build a volume from a payload the
        // client can see is incomplete.
        #[test]
        fn volume_add_refuses_an_empty_id_or_an_empty_backend() {
            for payload in [&b""[..], b"  ", b"archive@", b"@fs", b"?root=/srv"] {
                let out = parse_admin_config_write(
                    &write_space(),
                    "@/a1b2/peer/config/volume-add",
                    AdminConfigWriteBody::Put(payload),
                    true,
                    &stub_config_key,
                );
                assert_eq!(
                    out,
                    AdminConfigWriteOutcome::Malformed,
                    "payload {:?} must not decode",
                    core::str::from_utf8(payload).unwrap()
                );
            }
        }

        // The pair grammar is SHARED with `storage-add`'s object form, so this
        // is the one place it is asserted from the volume side: a pair with no
        // `=` is a client error rather than a key with an empty value.
        #[test]
        fn volume_add_refuses_a_parameter_that_is_not_a_pair() {
            for payload in [&b"archive@fs?root"[..], b"archive@fs?=/srv"] {
                let out = parse_admin_config_write(
                    &write_space(),
                    "@/a1b2/peer/config/volume-add",
                    AdminConfigWriteBody::Put(payload),
                    true,
                    &stub_config_key,
                );
                assert_eq!(
                    out,
                    AdminConfigWriteOutcome::Malformed,
                    "payload {:?} must not decode",
                    core::str::from_utf8(payload).unwrap()
                );
            }
        }

        #[test]
        fn volume_del_decodes_the_id() {
            let out = parse_admin_config_write(
                &write_space(),
                "@/a1b2/peer/config/volume-del",
                AdminConfigWriteBody::Put(b"  archive  "),
                true,
                &stub_config_key,
            );
            assert_eq!(
                out,
                AdminConfigWriteOutcome::Apply(AdminConfigWrite::RemoveVolume(String::from(
                    "archive"
                )))
            );
        }

        #[test]
        fn volume_del_empty_is_malformed() {
            let out = parse_admin_config_write(
                &write_space(),
                "@/a1b2/peer/config/volume-del",
                AdminConfigWriteBody::Put(b"  "),
                true,
                &stub_config_key,
            );
            assert_eq!(out, AdminConfigWriteOutcome::Malformed);
        }

        // ⚠ NO vocabulary test for the two verbs lives here, and that is a
        // measured decision rather than an omission. One was written — "a
        // predicate that claims every name must still not take them" — and its
        // control, withdrawing both names from `ADMIN_CONFIG_WRITE_ACTIONS`,
        // came back GREEN: on a build that COMPILES the arms, the literal match
        // answers first and the const is never consulted, exactly as
        // `no_name_wz_owns_decodes_as_a_config_write`'s own doc says. That test
        // owns this property on both legs, and its elided-arm leg now names all
        // four gated verbs. A second copy here would have asserted nothing while
        // reading like coverage.
        #[test]
        fn storage_write_gated_by_permission() {
            // permissions.write=false denies BEFORE decode (same gate as acl-deny).
            let out = parse_admin_config_write(
                &write_space(),
                "@/a1b2/peer/config/storage-add",
                AdminConfigWriteBody::Put(b"demo:demo/**"),
                false,
                &stub_config_key,
            );
            assert_eq!(out, AdminConfigWriteOutcome::Denied);
        }
    }

    #[cfg(feature = "adminspace-metrics")]
    #[test]
    fn metrics_key_and_build_info_match_zenoh() {
        assert_eq!(admin_metrics_key("a1b2", "peer"), "@/a1b2/peer/metrics");
        // R2414 — byte-faithful to the PIN's build-info block (zenoh 1.10.0
        // `zenoh/src/net/runtime/adminspace.rs` @ `fn metrics`): HELP + TYPE `info`
        // + the `zenoh_build_info` sample carrying local_id, local_whatami and
        // version. Re-measured from 1.5.0, where this asserted a `gauge` named
        // `zenoh_build` with a version label alone — wrong on four counts.
        assert_eq!(
            metrics_text("a1b2", "peer", "0.1.0"),
            "# HELP zenoh_build Zenoh build version.\n\
             # TYPE zenoh_build info\n\
             zenoh_build_info{local_id=\"a1b2\",local_whatami=\"peer\",version=\"0.1.0\"} 1\n"
        );
        // The terminator is NOT part of this block — the caller appends it after
        // any counters, because OpenMetrics ends at `# EOF`.
        assert!(!metrics_text("a1b2", "peer", "0.1.0").contains("# EOF"));
        assert_eq!(metrics_eof(), "# EOF\n");
    }

    #[cfg(feature = "adminspace-metrics")]
    #[test]
    fn metrics_label_escapes_pathological_version() {
        assert!(metrics_text("a1b2", "peer", "v\"x").contains(r#"version="v\"x""#));
    }

    /// R311y810 — the metrics leg APPENDS the counter block after the build-info
    /// gauge, which is where upstream appends its own
    /// (`zenoh/src/net/runtime/adminspace.rs` @ `.stats()`). Pinned on the
    /// ANSWERER, not on the
    /// A build without the compressor answers the metrics leg uncompressed, and the encoding it
    /// sends never claims a content encoding.
    ///
    /// Upstream gzips by default, appending `;content-encoding=gzip` to the encoding:
    /// `zenoh/src/net/runtime/adminspace.rs` @ `if query.parameters().get("compression") != Some("false") {`
    /// The owner's decision of 2026-12-09 takes that compressor for the zenoh preset alone
    /// (`metrics-gzip`, tested below) where the one of 2026-09-10 took none; every other build
    /// still has none, and a consumer reads the encoding to decide whether to inflate, so an
    /// encoding that claimed gzip over a plain document would break every such consumer while the
    /// body stayed valid OpenMetrics text.
    ///
    /// The encoding graded is the one put on the reply, read back off the recorder, and the leg
    /// is first shown to answer as OpenMetrics at all, so a build that drops the encoding cannot
    /// pass by emitting less.
    #[cfg(all(feature = "adminspace-stats", not(feature = "metrics-gzip")))]
    #[test]
    fn metrics_encoding_never_claims_a_content_encoding() {
        let out = metrics_answer(&registry_with_traffic(), None);
        let (_, mime) = metrics_reply(&out);
        assert!(
            mime.starts_with("application/openmetrics-text"),
            "the metrics leg must answer as openmetrics; got {mime:?}"
        );
        assert!(
            !mime.contains("content-encoding") && !mime.contains("gzip"),
            "a build without `metrics-gzip` does not compress metrics, so its encoding must \
             not claim a content-encoding; got {mime:?}"
        );
    }

    /// The zenoh preset's build compresses the metrics leg as upstream does (the owner's decision
    /// of 2026-12-09): a GET that states no `compression` is answered with a gzip stream under the
    /// encoding that says so, and the stream inflates to the very document the uncompressed reply
    /// carries. Turned red by a leg that compresses without claiming it, claims it without
    /// compressing, or compresses another document.
    #[cfg(all(feature = "metrics-gzip", feature = "adminspace-stats"))]
    #[test]
    fn metrics_reply_is_gzipped_and_its_encoding_says_so() {
        let registry = registry_with_traffic();
        let out = metrics_answer(&registry, None);
        let (payload, mime) = metrics_reply(&out);
        assert_eq!(
            mime,
            "application/openmetrics-text; version=1.0.0; charset=utf-8;content-encoding=gzip"
        );
        assert_eq!(&payload[..2], &[0x1f, 0x8b], "the payload is a gzip stream");
        let mut expected = String::new();
        registry.encode_metrics(
            &mut expected,
            wz_session_core::stats_registry::MetricsQuery::default(),
        );
        assert_eq!(metrics_reply_text(&out), expected);
    }

    /// `compression=false` is answered with the document as written, under the OpenMetrics
    /// encoding alone, in every build: the plain path a client that reads no content encoding
    /// asks for. Turned red, in a build that compresses, by a leg that ignores the parameter.
    #[cfg(feature = "adminspace-stats")]
    #[test]
    fn metrics_compression_false_answers_the_document_uncompressed() {
        let registry = registry_with_traffic();
        let out = metrics_answer(&registry, Some("compression=false"));
        let (payload, mime) = metrics_reply(&out);
        assert_eq!(
            mime,
            "application/openmetrics-text; version=1.0.0; charset=utf-8"
        );
        let mut expected = String::new();
        registry.encode_metrics(
            &mut expected,
            wz_session_core::stats_registry::MetricsQuery::default(),
        );
        assert_eq!(payload, expected.as_bytes());
    }

    /// The gzip encoding is the metrics encoding with upstream's suffix after it, the two
    /// constants it is written out from. Turned red by an edit of either one alone.
    #[cfg(feature = "metrics-gzip")]
    #[test]
    fn the_gzip_encoding_is_the_metrics_encoding_with_the_suffix() {
        assert_eq!(
            METRICS_GZIP_ENCODING,
            alloc::format!("{METRICS_ENCODING}{}", crate::content_encoding::GZIP_SUFFIX)
        );
    }

    /// R2494 (open-debt item 677) — `descriptors=false` strips the `# HELP` and
    /// `# TYPE` lines, which is the ONE of upstream's six metrics parameters
    /// that is honourable against wz's body today. The other five quantify over
    /// structure wz does not emit (no per-transport / per-link / per-key
    /// breakdown, no disconnected reporting) or, for `compression`, a compressor
    /// a build carries only with `metrics-gzip` (its own tests below).
    ///
    /// ⚠ THE TERMINATOR IS NOT A DESCRIPTOR. Upstream strips every `#` line and
    /// re-appends `# EOF` with `.chain(["# EOF\n"])` because its terminator sits
    /// INSIDE the filtered text; wz appends `metrics_eof()` after the filter's
    /// subject, so copying that re-append here would be cargo-culting a step
    /// wz's assembly already gives for free. The assertion below pins that.
    #[cfg(feature = "adminspace-stats")]
    #[test]
    fn metrics_descriptors_false_strips_help_and_type_but_not_eof() {
        let body = metrics_body(&registry_with_traffic(), Some("descriptors=false"));
        assert!(
            !body.contains("# HELP") && !body.contains("# TYPE"),
            "descriptors=false strips HELP/TYPE; got:\n{body}"
        );
        // R2843 — ONCE, and last. The registry's document carries its own
        // terminator, so the strip removes it with the descriptors and the
        // re-append puts back exactly one.
        assert!(
            body.ends_with("# EOF\n") && body.matches("# EOF").count() == 1,
            "the terminator survives the descriptor strip, once; got:\n{body}"
        );
        assert!(
            body.contains("zenoh_tx_bytes_total{") && body.contains("} 140\n"),
            "the SAMPLES survive -- only their descriptors go; got:\n{body}"
        );
    }

    /// R2843 — with a registry the body IS the registry's document, byte for
    /// byte: build info first (the registry writes it), counters, terminator.
    /// Before this round the leg appended the flat per-session counter block
    /// after its own build-info block, a shape the pin no longer writes.
    #[cfg(feature = "adminspace-stats")]
    #[test]
    fn metrics_reply_is_the_registry_document() {
        let registry = registry_with_traffic();
        let body = metrics_body(&registry, None);
        let mut expected = String::new();
        registry.encode_metrics(
            &mut expected,
            wz_session_core::stats_registry::MetricsQuery::default(),
        );
        assert_eq!(body, expected);
        // Stated separately from the equality, which would also hold if the
        // registry itself had lost its counters or its descriptors.
        assert!(
            body.starts_with(&metrics_text("a1b2", "peer", "0.1.0")),
            "the build-info block opens the document:\n{body}"
        );
        assert!(
            body.contains("# HELP") && body.contains("# TYPE"),
            "the default reply carries its descriptors; got:\n{body}"
        );
        assert!(
            body.contains("remote_zid=\"c3d4\"") && body.contains("} 140\n"),
            "the transport's counters are in it:\n{body}"
        );
        assert!(
            body.ends_with("# EOF\n") && body.matches("# EOF").count() == 1,
            "the document ends at its one terminator:\n{body}"
        );
    }

    /// R2843 — the four partition parameters reach the registry, each with
    /// upstream's polarity: `per_transport`, `per_link` and `per_key` are ON
    /// unless `=false`, `disconnected` is OFF unless `=true`. Each arm is
    /// compared against the registry answering that query directly, and each
    /// must DIFFER from the default body — otherwise a parameter the answerer
    /// dropped would pass by the default document happening to match.
    #[cfg(feature = "adminspace-stats")]
    #[test]
    fn metrics_parameters_reach_the_registry() {
        use wz_session_core::stats_registry::MetricsQuery;
        let mut registry = registry_with_traffic();
        // A disconnected transport WITH counts, so `disconnected=true` has a
        // series to list — one without any writes nothing either way, which is
        // what the first run of this test measured.
        let gone = registry.open_unicast_transport("e5f6", wz_session_core::WhatAmI::Client, None);
        let slot = registry
            .open_link(
                gone,
                wz_session_core::stats_registry::LinkLabels::new(
                    "tcp/127.0.0.1:7447",
                    "tcp/127.0.0.1:50001",
                ),
            )
            .expect("the transport was just registered");
        registry
            .transport_mut(gone)
            .expect("the transport was just registered")
            .inc_bytes(wz_session_core::stats_registry::StatsDirection::Rx, slot, 7);
        registry.close_link(gone, slot);
        registry.close_transport(gone, 0);
        let default_body = metrics_body(&registry, None);
        let arms = [
            (
                "per_transport=false",
                MetricsQuery {
                    per_transport: false,
                    ..MetricsQuery::default()
                },
            ),
            (
                "per_link=false",
                MetricsQuery {
                    per_link: false,
                    ..MetricsQuery::default()
                },
            ),
            (
                "disconnected=true",
                MetricsQuery {
                    disconnected: true,
                    ..MetricsQuery::default()
                },
            ),
            (
                "per_key=false",
                MetricsQuery {
                    per_key: false,
                    ..MetricsQuery::default()
                },
            ),
        ];
        for (parameters, query) in arms {
            let mut expected = String::new();
            registry.encode_metrics(&mut expected, query);
            let body = metrics_body(&registry, Some(parameters));
            assert_eq!(body, expected, "`{parameters}` answered differently");
            assert_ne!(
                body, default_body,
                "`{parameters}` must change the document, or this arm proves nothing"
            );
        }
        // A bare key is not `=false`: the partition stays on.
        assert_eq!(metrics_body(&registry, Some("per_link")), default_body);
    }

    /// The same leg with NO report serves the build-info block ALONE — byte-
    /// identical to what it served before R311y810. This is the paired negative:
    /// without it, a composition that always appended (or that appended an empty
    /// block) would pass the test above and silently change every node that has
    /// no counters to report.
    #[cfg(feature = "adminspace-metrics")]
    #[test]
    fn metrics_reply_without_a_report_is_unchanged() {
        let mut out = RecordingReply::default();
        let view = admin_view("@/a1b2/peer/metrics");
        let _ = answer_admin_query(&view, &mut out, &admin_ctx(true), &[], &[], &[], "{}");
        let body = metrics_reply_text(&out);
        assert_eq!(body, metrics_text("a1b2", "peer", "0.1.0") + metrics_eof());
    }

    /// A build without `adminspace-stats` links no registry encoder, so the leg serves the
    /// build-info block alone even for a context that names a registry: upstream's body without
    /// its `stats` feature. Turned red by a leg that renders a registry in that build.
    #[cfg(all(feature = "adminspace-metrics", not(feature = "adminspace-stats")))]
    #[test]
    fn metrics_without_the_registry_encoder_serves_build_info_alone() {
        let registry = wz_session_core::stats_registry::StatsRegistry::new(
            "a1b2",
            wz_session_core::WhatAmI::Peer,
            "0.1.0",
        );
        let ctx = AdminAnswerCtx {
            stats: Some(&registry),
            ..admin_ctx(true)
        };
        let mut out = RecordingReply::default();
        let view = admin_view("@/a1b2/peer/metrics");
        let _ = answer_admin_query(&view, &mut out, &ctx, &[], &[], &[], "{}");
        assert_eq!(
            metrics_reply_text(&out),
            metrics_text("a1b2", "peer", "0.1.0") + metrics_eof()
        );
    }

    /// R2691 — the manifest lists a leg for EVERY entity kind the answerer can
    /// express.
    ///
    /// # Why this stands beside the stronger gate below rather than inside it
    ///
    /// That gate compares the manifest against what the answerer actually
    /// REPLIED, in both directions, which is stronger in every respect but one:
    /// its population is the fixture. For a kind no fixture item exercises, the
    /// answerer emits nothing, so "replied but not declared" and "declared but
    /// never observed" are BOTH vacuous — it stays green while the manifest omits
    /// the leg entirely. And the manifest is the document a consumer reads to
    /// learn what this node answers (open-debt 676).
    ///
    /// So this asserts against the KIND SET rather than against what either
    /// surface lists.
    ///
    /// ⚠ WHAT IT IS NOW, after the manifest was made to derive from that same set:
    /// a REGRESSION GUARD, not a completeness proof. It caught the real defect
    /// once — with the manifest carrying a literal pair and five kinds declared,
    /// it named `publisher`, `querier` and `token` while the stronger gate below
    /// stayed green — and the repair that followed put both surfaces on one
    /// source, which is what makes that defect unrepresentable rather than merely
    /// detected. What is left for this test to fail on is someone re-listing the
    /// kinds at the manifest by hand. That is worth a test; it is not worth
    /// describing as more than it is, and it says nothing about whether
    /// [`AdminEntityKind::ALL`] itself names every variant — it cannot, since a
    /// variant missing from `ALL` is missing from this loop too.
    #[cfg(feature = "adminspace-introspection-handlers")]
    #[test]
    fn the_manifest_lists_a_leg_for_every_entity_kind() {
        let declared = admin_legs("a1b2", "peer");
        let missing: Vec<&'static str> = AdminEntityKind::ALL
            .iter()
            .map(|kind| kind.as_str())
            .filter(|chunk| {
                let key = admin_entity_key("a1b2", "peer", chunk, "**");
                !declared.iter().any(|leg| leg.key == key)
            })
            .collect();
        assert!(
            missing.is_empty(),
            "the manifest omits a per-entity leg the answerer can express: \
             {missing:?} — the surface document under-reports what this node serves"
        );
    }

    /// R2413 (open-debt item 676) — the manifest declares EXACTLY the legs this
    /// build answers, with the encoding each one actually replied in.
    ///
    /// # Why the population is RUN rather than listed
    ///
    /// [`admin_legs`] is a table, and a test that re-read that table would pass on
    /// any table, including one that has drifted away from the answerer it claims
    /// to describe. So the population here is DERIVED: the fixture drives
    /// [`answer_admin_query`] with a `**` GET and a node state that exercises every
    /// per-item leg (one declaration of each entity kind, one STARTED plugin
    /// carrying a status leaf), and the set of keys it actually replied is the
    /// thing the manifest is compared against. A leg that stops firing, a leg that
    /// fires and is not declared, and a declared leg that fires with a different
    /// encoding are three distinct reds here.
    ///
    /// The fixture is what makes zero impossible: it declares items, so an
    /// answerer that replied nothing fails at the `is_empty` guard rather than
    /// reporting a vacuous agreement between two empty sets.
    #[test]
    fn the_manifest_describes_exactly_the_legs_this_build_answers() {
        let mut out = RecordingReply::default();
        let view = admin_view("@/a1b2/peer/**");
        let _ = answer_admin_query(
            &view,
            &mut out,
            &admin_ctx(true),
            &[],
            &fixture_declarations(),
            &fixture_plugins(),
            "{}",
        );
        // A peer that holds a graph answers its region through the router-tier
        // answerer, as every host that holds one calls it beside the first.
        #[cfg(feature = "adminspace-router-linkstate")]
        {
            let regions = [(String::from("north"), String::from("graph {\n}\n"))];
            let _ = answer_router_admin_query(
                &view,
                &mut out,
                &AdminRouterCtx {
                    zid_hex: "a1b2",
                    whatami: "peer",
                    linkstate: &regions,
                    successors: &[],
                    limits: &fixture_table_limits(),
                    read: true,
                },
            );
        }
        assert!(
            !out.replies.is_empty(),
            "the wildcard GET fired no handler at all — the population this test \
             derives is empty, so every comparison below would hold vacuously"
        );

        // What the build DECLARES, as (pattern, encoding, cardinality).
        let declared = admin_legs("a1b2", "peer");
        assert!(
            !declared.is_empty(),
            "the manifest declares no leg; see the guard above for why an empty \
             population is a failure rather than an agreement"
        );

        // Every reply the answerer actually produced must be covered by exactly one
        // declared row, and the encodings must agree.
        for (i, (key, _)) in out.replies.iter().enumerate() {
            let observed = out.encodings[i]
                .as_ref()
                .map(leg_encoding_name)
                .expect("every admin leg replies with an explicit encoding");
            let matching: Vec<&AdminLeg> = declared
                .iter()
                .filter(|leg| pattern_covers(&leg.key, key))
                .collect();
            assert!(
                !matching.is_empty(),
                "the answerer replied `{key}` and no declared leg describes it — a \
                 reply the manifest cannot name sends the consumer straight back to \
                 the guessing item 676 reported"
            );
            // The stated resolution rule: most non-wildcard chunks wins, and the
            // winner must be unique. Asserting the tie is impossible is what keeps
            // the rule a rule rather than a preference.
            let best = matching
                .iter()
                .map(|leg| literal_chunks(&leg.key))
                .max()
                .expect("non-empty");
            let winners: Vec<&&AdminLeg> = matching
                .iter()
                .filter(|leg| literal_chunks(&leg.key) == best)
                .collect();
            assert_eq!(
                winners.len(),
                1,
                "`{key}` is matched by {} equally-literal rows ({:?}) — the \
                 most-literal rule cannot pick between them, so the manifest is \
                 ambiguous for this key",
                winners.len(),
                winners.iter().map(|l| &l.key).collect::<Vec<_>>()
            );
            assert_eq!(
                winners[0].encoding, observed,
                "leg `{}` is declared `{}` but replied `{observed}` for key `{key}`",
                winners[0].key, winners[0].encoding
            );
        }

        // And the other direction: every declared leg must have fired. The fixture
        // supplies an item for each per-item leg precisely so that "declared but
        // never observed" means the declaration is wrong, not that the fixture was
        // too thin.
        for leg in &declared {
            let fired = out
                .replies
                .iter()
                .any(|(key, _)| pattern_covers(&leg.key, key));
            assert!(
                fired,
                "the manifest declares `{}` but the answerer never replied under \
                 it — a key a consumer is told to GET and that answers nothing is \
                 worse than an absent row",
                leg.key
            );
        }
    }

    /// R2414 (items 675/677) — the document names the metrics leg's media type by
    /// its REAL name, not merely by a name it also uses on the other side.
    ///
    /// # Why the sibling gate cannot stand in for this
    ///
    /// `the_manifest_describes_exactly_the_legs_this_build_answers` compares the
    /// declared name against the observed one, and BOTH are rendered by
    /// [`leg_encoding_name`]. That catches a one-sided change and is blind to a
    /// two-sided one — which is precisely the change a correct implementer makes.
    /// Before R2414 that renderer answered `application/json` for anything that
    /// was not text/plain, so moving the metrics leg to OpenMetrics would have
    /// left both sides agreeing on `application/json`: green gate, lying document.
    ///
    /// This test is the outside check. It names the expected media type as a
    /// LITERAL rather than deriving it, deliberately: a derivation here would go
    /// through the same renderer and inherit whatever it says.
    ///
    /// The row names what a GET that states no parameter is answered in: the build that
    /// compresses names the gzip content encoding too.
    #[cfg(feature = "adminspace-metrics")]
    #[test]
    fn the_document_names_the_metrics_media_type_literally() {
        let doc = admin_surface_json("a1b2", "peer");
        #[cfg(not(feature = "metrics-gzip"))]
        let row = r#""key":"@/a1b2/peer/metrics","encoding":"application/openmetrics-text; version=1.0.0; charset=utf-8""#;
        #[cfg(feature = "metrics-gzip")]
        let row = r#""key":"@/a1b2/peer/metrics","encoding":"application/openmetrics-text; version=1.0.0; charset=utf-8;content-encoding=gzip""#;
        assert!(
            doc.contains(row),
            "the metrics row must carry the OpenMetrics media type verbatim — a \
             renderer that collapses unknown encodings to `application/json` \
             passes its own sibling gate and lies here:\n{doc}"
        );
    }

    /// R2413 — `unspoken` names exactly the root-document fields this build emits
    /// as `null`.
    ///
    /// Derived by PARSING the `local_data` body this build actually produced and
    /// collecting its nulls, so the declaration is checked against bytes rather
    /// than against the `#[cfg]`s that were used to write it. A field that becomes
    /// real without leaving the list, and a field that turns `null` without
    /// joining it, both fail here.
    #[test]
    fn unspoken_names_exactly_the_nulls_the_root_document_emits() {
        let data = AdminLocalData {
            zid_hex: String::from("a1b2"),
            version: String::from("0.1.0"),
            locators: alloc::vec![String::from("tcp/127.0.0.1:7447")],
            multicast_peers: alloc::vec![],
            // One session, so the `sessions[]` paths have an element to be null in.
            sessions: alloc::vec![AdminSession {
                peer_zid_hex: String::from("c3d4"),
                whatami: Some(String::from("peer")),
                links: alloc::vec![],
                shm: false,
                // R2637 — FILLED on purpose. This test compares the document's
                // nulls to `admin_unspoken_fields()` by set equality, so a `None`
                // here would put `sessions[].weight` back among the observed nulls
                // and demand it rejoin a list of SILENCES — which it is not: a
                // null weight is the answer "no weighted link to this peer". The
                // fixture therefore shows a session that HAS one.
                weight: Some(AdminLinkWeight {
                    actual_weight: 100,
                    dst_weight: None,
                    src_weight: None,
                }),
                region: Some(String::from("south:0:peer")),
            }],
            plugins: fixture_plugins(),
            // §5.23 `adminspace-core` — FILLED for `weight`'s reason: an unset
            // `metadata` is `null` as an ANSWER ("the config set none"), and set
            // equality would otherwise demand it rejoin the list of silences.
            metadata_json: String::from(r#"{"name":"strawberry"}"#),
        };
        let root: serde_json::Value =
            serde_json::from_str(&data.to_json()).expect("local_data is JSON");

        let mut observed: Vec<String> = Vec::new();
        for (k, v) in root.as_object().expect("a JSON object") {
            if v.is_null() {
                observed.push(k.clone());
            }
        }
        for (k, v) in root["sessions"][0]
            .as_object()
            .expect("the session entry is an object")
        {
            if v.is_null() {
                observed.push(alloc::format!("sessions[].{k}"));
            }
        }
        observed.sort();

        let mut declared: Vec<String> = admin_unspoken_fields()
            .iter()
            .map(|s| String::from(*s))
            .collect();
        declared.sort();
        assert_eq!(
            observed, declared,
            "`unspoken` must name exactly the nulls `local_data` emits: a null the \
             list omits is the ambiguity item 676 reported, and a name the document \
             no longer emits tells a consumer to expect silence that has ended"
        );
    }

    /// R2413 — the DISCRIMINATOR the consumer asked for, exercised in the one
    /// direction a single build can exercise it.
    ///
    /// Measured live on 2026-09-07: `plugins` is `null` without
    /// `adminspace-plugins-handlers` and `{}` with it and no started plugin. So the
    /// bytes already told the two apart and nothing said so, which is why the
    /// manifest declares it. Each arm asserts the pairing this build can see — the
    /// emitted shape AND the `unspoken` membership that explains it.
    #[test]
    fn the_plugins_null_and_the_manifest_agree_about_which_it_is() {
        let data = AdminLocalData {
            zid_hex: String::from("a1b2"),
            version: String::from("0.1.0"),
            locators: alloc::vec![],
            sessions: alloc::vec![],
            multicast_peers: alloc::vec![],
            // Deliberately EMPTY: this is the case the consumer could not read.
            plugins: alloc::vec![],
            metadata_json: String::from("null"),
        };
        let root: serde_json::Value =
            serde_json::from_str(&data.to_json()).expect("local_data is JSON");
        let unspoken = admin_unspoken_fields();

        #[cfg(feature = "adminspace-plugins-handlers")]
        {
            assert!(
                root["plugins"].is_object() && root["plugins"].as_object().unwrap().is_empty(),
                "a build that speaks plugins reports NONE as an empty object: {}",
                data.to_json()
            );
            assert!(
                !unspoken.contains(&"plugins"),
                "this build speaks plugins, so `plugins` must not be listed as silence"
            );
        }
        #[cfg(not(feature = "adminspace-plugins-handlers"))]
        {
            assert!(
                root["plugins"].is_null(),
                "a build without the feature emits `plugins: null`: {}",
                data.to_json()
            );
            assert!(
                unspoken.contains(&"plugins"),
                "the `null` this build emits is silence, and only `unspoken` can say so"
            );
        }
    }

    /// Every path at which `value` holds `null`, written the way
    /// `admin_nullable_fields` writes them: dotted, `[]` for every element of an
    /// array. The value of `metadata` is the config's content and not a path of
    /// the document, so a non-null `metadata` is not walked into.
    fn null_paths(value: &serde_json::Value, prefix: &str, out: &mut Vec<String>) {
        match value {
            serde_json::Value::Null => out.push(String::from(prefix)),
            serde_json::Value::Object(map) => {
                for (k, v) in map {
                    if prefix.is_empty() && k == "metadata" && !v.is_null() {
                        continue;
                    }
                    let path = if prefix.is_empty() {
                        k.clone()
                    } else {
                        format!("{prefix}.{k}")
                    };
                    null_paths(v, &path, out);
                }
            }
            serde_json::Value::Array(items) => {
                let path = format!("{prefix}[]");
                for v in items {
                    null_paths(v, &path, out);
                }
            }
            _ => {}
        }
    }

    /// A root document with one unicast session holding `weight`, one multicast
    /// member, `metadata` as given and the fixture's plugins.
    fn root_with(weight: Option<AdminLinkWeight>, metadata_json: &str) -> serde_json::Value {
        let data = AdminLocalData {
            zid_hex: String::from("a1b2"),
            version: String::from("0.1.0"),
            locators: alloc::vec![String::from("tcp/127.0.0.1:7447")],
            sessions: alloc::vec![AdminSession {
                peer_zid_hex: String::from("c3d4"),
                whatami: None,
                links: alloc::vec![AdminLink {
                    src: String::from("tcp/127.0.0.1:7447"),
                    dst: String::from("tcp/127.0.0.1:50000"),
                }],
                shm: false,
                weight,
                region: None,
            }],
            multicast_peers: alloc::vec![AdminMulticastPeer {
                peer_zid_hex: String::from("e5f6"),
                whatami: String::from("peer"),
                group: None,
                links: alloc::vec![],
            }],
            plugins: fixture_plugins(),
            metadata_json: String::from(metadata_json),
        };
        serde_json::from_str(&data.to_json()).expect("local_data is JSON")
    }

    /// `nulls` declares EVERY path at which the root document can be `null`.
    ///
    /// The document is built with each optional value present and absent, and
    /// the union of the paths it held `null` at must be exactly the declared
    /// ones: a path that turns `null` without a meaning, and a declared path the
    /// document can no longer write `null`, both fail. With every value present
    /// the only `null`s left are the silences.
    #[test]
    fn nulls_declares_every_null_the_root_document_can_emit() {
        let weighted = |dst, src| {
            Some(AdminLinkWeight {
                actual_weight: 100,
                dst_weight: dst,
                src_weight: src,
            })
        };
        let filled = root_with(weighted(Some(10), Some(20)), r#"{"name":"strawberry"}"#);
        let documents = [
            filled.clone(),
            root_with(None, "null"),
            root_with(weighted(None, None), r#"{"name":null}"#),
        ];
        let mut observed: Vec<String> = Vec::new();
        for doc in &documents {
            null_paths(doc, "", &mut observed);
        }
        observed.sort();
        observed.dedup();
        let mut declared: Vec<String> = admin_nullable_fields()
            .iter()
            .map(|n| String::from(n.path))
            .collect();
        declared.sort();
        assert_eq!(
            observed, declared,
            "`nulls` must name exactly the paths the root document can write `null` at"
        );

        let mut silent: Vec<String> = Vec::new();
        null_paths(&filled, "", &mut silent);
        silent.sort();
        let mut silences: Vec<String> = admin_nullable_fields()
            .iter()
            .filter(|n| n.meaning.is_silence())
            .map(|n| String::from(n.path))
            .collect();
        silences.sort();
        assert_eq!(
            silent, silences,
            "with every value present only the build's silences are `null`"
        );
    }

    /// `unspoken` is the silences of `nulls`, and the surface document writes
    /// both as declared, so the two lists cannot tell a consumer different things.
    #[test]
    fn unspoken_is_the_silences_of_nulls() {
        let silences: Vec<&str> = admin_nullable_fields()
            .iter()
            .filter(|n| n.meaning.is_silence())
            .map(|n| n.path)
            .collect();
        assert_eq!(admin_unspoken_fields(), silences.as_slice());

        let doc: serde_json::Value =
            serde_json::from_str(&admin_surface_json("a1b2", "peer")).expect("JSON");
        let written: Vec<(String, String, String)> = doc["nulls"]
            .as_array()
            .expect("`nulls` is an array")
            .iter()
            .map(|entry| {
                let word = |k: &str| String::from(entry[k].as_str().expect("a string"));
                (word("path"), word("null_is"), word("reason"))
            })
            .collect();
        let declared: Vec<(String, String, String)> = admin_nullable_fields()
            .iter()
            .map(|n| {
                (
                    String::from(n.path),
                    String::from(n.meaning.kind_word()),
                    String::from(n.meaning.word()),
                )
            })
            .collect();
        assert_eq!(written, declared);
        assert_eq!(
            doc["unspoken"],
            serde_json::Value::from(silences),
            "`unspoken` in the document is the silences"
        );
    }

    /// Each meaning has its own word, and exactly one kind of meaning is silence.
    #[test]
    fn every_null_meaning_has_its_own_word() {
        let mut words: Vec<&str> = AdminNullMeaning::ALL.iter().map(|m| m.word()).collect();
        words.sort_unstable();
        words.dedup();
        assert_eq!(words.len(), AdminNullMeaning::ALL.len());
        for m in AdminNullMeaning::ALL {
            assert_eq!(m.is_silence(), m == AdminNullMeaning::FeatureOff, "{m:?}");
            let kind = m.kind_word();
            assert!(kind == "silence" || kind == "answer", "{m:?} {kind}");
        }
    }

    /// The document's `read_denied` is what the answerers do with a refused GET: nothing is
    /// written into the reply sink, neither a reply nor an error, so the dispatch's Final is
    /// the whole answer. The same wildcard GET with `read` granted writes replies, so an
    /// answerer that wrote nothing either way could not pass.
    #[test]
    fn a_denied_read_is_answered_with_the_final_alone_as_the_document_says() {
        /// Counts every call an answerer makes on its reply sink, of any kind.
        #[derive(Default)]
        struct EveryCall(usize);
        impl wz_session_core::query_sink::ReplyOut for EveryCall {
            fn send(
                &mut self,
                _: wz_session_core::query_sink::AnswerParts<'_>,
            ) -> Result<(), wz_session_core::query_sink::ReplyError> {
                self.0 += 1;
                Ok(())
            }
            fn send_err(
                &mut self,
                _: wz_session_core::query_sink::ErrParts<'_>,
            ) -> Result<(), wz_session_core::query_sink::ReplyError> {
                self.0 += 1;
                Ok(())
            }
            fn with_responder(&mut self, _: &[u8], _: u32) {}
            fn clear_responder(&mut self) {}
            fn responder(&self) -> Option<(&[u8], u32)> {
                None
            }
        }

        let doc: serde_json::Value =
            serde_json::from_str(&admin_surface_json("a1b2", "peer")).expect("JSON");
        assert_eq!(doc["read_denied"], "final_only");
        assert_eq!(doc["read_denied"], ADMIN_READ_DENIED);

        let view = admin_view("@/a1b2/peer/**");
        let answer = |read: bool| {
            let mut out = EveryCall::default();
            let outcome = answer_admin_query(
                &view,
                &mut out,
                &admin_ctx(read),
                &[],
                &fixture_declarations(),
                &fixture_plugins(),
                "{}",
            );
            (outcome, out.0)
        };
        assert_eq!(
            answer(false),
            (AdminAnswerOutcome::DeniedRead, 0),
            "a refused GET is answered with nothing before the Final"
        );
        let (outcome, calls) = answer(true);
        assert_eq!(outcome, AdminAnswerOutcome::Served);
        assert!(calls > 0, "the control: the same GET granted is answered");

        // A granted GET that reaches no admin key of this node is answered the same
        // way, so the querier's observation of a denied read is also that of a GET
        // no node answers, which the module documentation states and no key adds to.
        let elsewhere = admin_view("@/ffff/peer/**");
        let mut out = EveryCall::default();
        let outcome = answer_admin_query(
            &elsewhere,
            &mut out,
            &admin_ctx(true),
            &[],
            &fixture_declarations(),
            &fixture_plugins(),
            "{}",
        );
        assert_eq!(
            (outcome, out.0),
            (AdminAnswerOutcome::Served, 0),
            "a GET that reaches no admin key writes nothing before the Final either"
        );

        #[cfg(feature = "adminspace-router-linkstate")]
        {
            let regions = [(String::from("north"), String::from("graph {\n}\n"))];
            let mut out = EveryCall::default();
            let outcome = answer_router_admin_query(
                &view,
                &mut out,
                &AdminRouterCtx {
                    zid_hex: "a1b2",
                    whatami: "peer",
                    linkstate: &regions,
                    successors: &[],
                    limits: &fixture_table_limits(),
                    read: false,
                },
            );
            assert_eq!(
                (outcome, out.0),
                (AdminAnswerOutcome::DeniedRead, 0),
                "the router-tier answerer refuses the same way"
            );
        }
    }

    /// The document's `config_write` is what the decoder of this build decodes: each wz
    /// action it names decodes as that action and each it leaves out as an unknown key
    /// (a DEL of an action is refused as not deletable, which is the decoder naming it),
    /// a config path decodes when the host's registry holds it, and the permission's
    /// default refuses the write. The action list moves with `adminspace-config-hotreload`.
    ///
    /// `put`, `del` and `applies` are what the decoder does with a config path: a PUT
    /// carries its value whole, so a second PUT holds nothing of the first (`replace`),
    /// and a DEL decodes to the key's removal (`default`), each from one write alone
    /// (`on_arrival`). Turned red by a decoder that merges or stages a write, or by a
    /// document whose words differ from `admin_config_write_effect`.
    #[test]
    fn the_document_declares_the_config_write_this_build_decodes() {
        let doc: serde_json::Value =
            serde_json::from_str(&admin_surface_json("a1b2", "peer")).expect("JSON");
        let write = &doc["config_write"];
        assert_eq!(write["permit_default"], serde_json::Value::Bool(false));
        assert_eq!(write["reply"], "none");
        assert_eq!(write["keys"], serde_json::json!(["**"]));
        let effect = admin_config_write_effect();
        assert_eq!(
            effect,
            AdminConfigWriteEffect {
                put: "replace",
                del: "default",
                applies: "on_arrival",
            },
            "a build with a heap decodes config writes"
        );
        assert_eq!(write["put"], effect.put);
        assert_eq!(write["del"], effect.del);
        assert_eq!(write["applies"], effect.applies);
        assert_eq!(
            write["actions"],
            serde_json::Value::from(admin_config_write_actions())
        );

        #[cfg(feature = "adminspace-config-hotreload")]
        assert_eq!(admin_config_write_actions(), ADMIN_CONFIG_WRITE_ACTIONS);
        #[cfg(not(feature = "adminspace-config-hotreload"))]
        assert_eq!(
            admin_config_write_actions(),
            &["acl-deny", "connect-add", "admin-read"][..]
        );

        let space = AdminConfigWriteSpace::new("a1b2", "peer");
        let decoded: Vec<&str> = ADMIN_CONFIG_WRITE_ACTIONS
            .iter()
            .copied()
            .filter(|action| {
                let key = format!("@/a1b2/peer/config/{action}");
                match parse_admin_config_write(
                    &space,
                    &key,
                    AdminConfigWriteBody::Del,
                    true,
                    &|_| false,
                ) {
                    AdminConfigWriteOutcome::NotDeletable(_) => true,
                    AdminConfigWriteOutcome::UnknownKey(_) => false,
                    other => {
                        panic!("`{action}` decoded as {other:?}, neither an action nor unknown")
                    }
                }
            })
            .collect();
        assert_eq!(
            decoded.as_slice(),
            admin_config_write_actions(),
            "the document names exactly the actions the decoder of this build decodes"
        );

        let path = "@/a1b2/peer/config/a/config/path";
        assert_eq!(
            parse_admin_config_write(&space, path, AdminConfigWriteBody::Del, true, &|key| key
                == "a/config/path"),
            AdminConfigWriteOutcome::Apply(AdminConfigWrite::RemoveKey {
                key: String::from("a/config/path")
            }),
            "`**`: a config path the host holds decodes; `default`: a DEL removes the key"
        );
        let put = |value: &str| {
            parse_admin_config_write(
                &space,
                path,
                AdminConfigWriteBody::Put(value.as_bytes()),
                true,
                &|key| key == "a/config/path",
            )
        };
        let set = |value: &str| {
            AdminConfigWriteOutcome::Apply(AdminConfigWrite::SetKey {
                key: String::from("a/config/path"),
                value: String::from(value),
            })
        };
        assert_eq!(put(" {a: 1, b: 2} "), set("{a: 1, b: 2}"));
        assert_eq!(
            put("{b: 3}"),
            set("{b: 3}"),
            "`replace` and `on_arrival`: each PUT is decided alone and carries its value whole"
        );
        assert_eq!(
            parse_admin_config_write(
                &space,
                path,
                AdminConfigWriteBody::Del,
                AdminSpacePermissions::default().write,
                &|_| true
            ),
            AdminConfigWriteOutcome::Denied,
            "`permit_default`: a node whose config grants nothing refuses the write"
        );
    }

    /// The document's `aggregated_links` is the build's, and the row it describes holds
    /// one entry per link of its session: a session over two links is one row whose
    /// `links` has two entries, not two rows.
    ///
    /// `links_at` names that array, and resolving it in the root document finds the
    /// session's two links with their own ends. Turned red by a document whose path
    /// names no array of the row, or by a writer that moves a session's links out of it.
    #[test]
    fn the_document_declares_whether_a_session_row_aggregates_links() {
        let doc: serde_json::Value =
            serde_json::from_str(&admin_surface_json("a1b2", "peer")).expect("JSON");
        assert_eq!(
            doc["aggregated_links"],
            serde_json::Value::Bool(wz_session_core::link::SESSION_LINKS_AGGREGATE)
        );
        assert_eq!(doc["links_at"], ADMIN_SESSION_LINKS_AT);

        let link = |port: u16| AdminLink {
            src: String::from("tcp/127.0.0.1:7447"),
            dst: format!("tcp/127.0.0.1:{port}"),
        };
        let data = AdminLocalData {
            zid_hex: String::from("a1b2"),
            version: String::from("0.1.0"),
            locators: vec![],
            sessions: vec![AdminSession {
                peer_zid_hex: String::from("c3d4"),
                whatami: Some(String::from("peer")),
                links: vec![link(50000), link(50001)],
                shm: false,
                weight: None,
                region: None,
            }],
            multicast_peers: vec![],
            plugins: vec![],
            metadata_json: String::from("null"),
        };
        let root: serde_json::Value =
            serde_json::from_str(&data.to_json()).expect("local_data is JSON");
        let sessions = root["sessions"].as_array().expect("`sessions` is an array");
        assert_eq!(sessions.len(), 1, "one row per session");
        assert_eq!(
            sessions[0]["links"].as_array().map(Vec::len),
            Some(2),
            "every link of the session is in its row"
        );
        let (rows, field) = ADMIN_SESSION_LINKS_AT
            .split_once("[].")
            .expect("`links_at` is a field of an array's elements");
        let links = root[rows][0][field]
            .as_array()
            .expect("`links_at` names an array of the row");
        let ends: Vec<(&str, &str)> = links
            .iter()
            .map(|l| {
                (
                    l["src"].as_str().expect("a link's `src`"),
                    l["dst"].as_str().expect("a link's `dst`"),
                )
            })
            .collect();
        assert_eq!(
            ends,
            vec![
                ("tcp/127.0.0.1:7447", "tcp/127.0.0.1:50000"),
                ("tcp/127.0.0.1:7447", "tcp/127.0.0.1:50001"),
            ],
            "each element of the array at `links_at` is one link of the session"
        );
    }

    /// The specificity a manifest row carries under the document's stated
    /// resolution rule: how many of its chunks are literal rather than `*` / `**`.
    fn literal_chunks(pattern: &str) -> usize {
        pattern
            .split('/')
            .filter(|c| *c != "*" && *c != "**")
            .count()
    }

    /// Does a manifest row's pattern cover this concrete reply key? `*` matches one
    /// chunk, `**` matches zero or more — the keyexpr semantics the manifest
    /// promises a consumer.
    ///
    /// Implemented HERE rather than delegated to
    /// [`keyexpr_match::keyexpr_intersects`](wz_session_core::keyexpr_match) because
    /// that matcher honours `*` only under `keyexpr-wildcard-single`, and this
    /// build's own gate must not report agreement because a feature that reads
    /// wildcards was compiled out. The first draft did delegate, and a
    /// `--no-default-features` run failed on `@/a1b2/peer/plugins/storage_manager`
    /// with `*` degraded to a literal chunk — a gate that passes for the wrong
    /// reason in one direction fails for the wrong reason in the other.
    fn pattern_covers(pattern: &str, key: &str) -> bool {
        let p: Vec<&str> = pattern.split('/').collect();
        let k: Vec<&str> = key.split('/').collect();
        fn walk(p: &[&str], k: &[&str]) -> bool {
            match p.first() {
                None => k.is_empty(),
                Some(&"**") => (0..=k.len()).any(|skip| walk(&p[1..], &k[skip..])),
                Some(&"*") => !k.is_empty() && walk(&p[1..], &k[1..]),
                Some(lit) => !k.is_empty() && k[0] == *lit && walk(&p[1..], &k[1..]),
            }
        }
        walk(&p, &k)
    }

    /// The per-item fixture the manifest gate needs: one declared entity of EACH
    /// introspection kind. Empty when the build has no introspection leg, which is
    /// the same thing the manifest says.
    /// One declaration per entity kind, DERIVED from [`AdminEntityKind::ALL`].
    ///
    /// R2691 — this was a literal pair, and it is the input to
    /// `the_manifest_describes_exactly_the_legs_this_build_answers`, whose own
    /// comment explains why that matters: the fixture supplies an item per
    /// per-item leg precisely so "declared but never observed" means the
    /// declaration is wrong rather than the fixture being thin. A kind absent
    /// here is a kind that gate cannot judge in either direction.
    fn fixture_declarations() -> Vec<AdminDeclaration> {
        #[cfg(feature = "adminspace-introspection-handlers")]
        {
            AdminEntityKind::ALL
                .iter()
                .map(|kind| AdminDeclaration {
                    kind: *kind,
                    keyexpr: String::from("demo/example"),
                    sources: AdminSources::default(),
                })
                .collect()
        }
        #[cfg(not(feature = "adminspace-introspection-handlers"))]
        Vec::new()
    }

    /// The per-item fixture for the plugins legs: one STARTED plugin carrying a
    /// status leaf, so surfaces B and C both fan out. A non-started plugin would
    /// exercise B alone and leave C's declaration unchecked.
    fn fixture_plugins() -> Vec<AdminPlugin> {
        #[cfg(feature = "adminspace-plugins-handlers")]
        {
            alloc::vec![AdminPlugin::wz_static(
                "storage_manager",
                "storage-manager",
                Some("0.1.0"),
                AdminPluginState::Started,
            )
            .with_status_leaves(alloc::vec![AdminPluginStatusLeaf::new("stores", "{}")])]
        }
        #[cfg(not(feature = "adminspace-plugins-handlers"))]
        Vec::new()
    }

    // R311y45 — a recording ReplyOut for the answer_admin_query unit tests:
    // captures each emitted (keyexpr, payload).
    #[derive(Default)]
    struct RecordingReply {
        replies: Vec<(String, Vec<u8>)>,
        /// R2413 — the ENCODING each keyed reply carried, recorded in step with
        /// `replies`. It used to be dropped on the floor (`_encoding`), which made
        /// the manifest's encoding column unverifiable from here: a test can only
        /// compare a declaration against a measurement it kept.
        encodings: Vec<Option<wz_session_core::sample::EncodingHint>>,
    }
    impl wz_session_core::query_sink::ReplyOut for RecordingReply {
        fn send(
            &mut self,
            parts: wz_session_core::query_sink::AnswerParts<'_>,
        ) -> Result<(), wz_session_core::query_sink::ReplyError> {
            // A Del is not recorded; a Put under the query's own key is recorded under none.
            let Some(payload) = parts.body.bytes() else {
                return Ok(());
            };
            self.replies
                .push((parts.key.unwrap_or_default().to_string(), payload.to_vec()));
            self.encodings.push(parts.encoding.map(|encoding| {
                wz_session_core::sample::EncodingHint {
                    packed_id: encoding.packed_id,
                    schema: encoding.schema.map(|schema| schema.to_vec()),
                }
            }));
            Ok(())
        }
        fn send_err(
            &mut self,
            _: wz_session_core::query_sink::ErrParts<'_>,
        ) -> Result<(), wz_session_core::query_sink::ReplyError> {
            Ok(())
        }
        fn with_responder(&mut self, _: &[u8], _: u32) {}
        fn clear_responder(&mut self) {}
        fn responder(&self) -> Option<(&[u8], u32)> {
            None
        }
    }

    fn admin_ctx<'a>(read: bool) -> AdminAnswerCtx<'a> {
        AdminAnswerCtx {
            zid_hex: "a1b2",
            whatami: "peer",
            version: "0.1.0",
            locators: &[],
            metadata_json: "null",
            read,
            stats: None,
            multicast_peers: &[],
        }
    }

    /// §5.23 `adminspace-core` — the answerer serves the context's `metadata`
    /// as `local_data`'s field, and serves a CHANGED one on the next GET.
    ///
    /// Two GETs through one answerer with two contexts, because the host reads
    /// the value per GET off its live config (upstream does it inside the
    /// handler) and a field fixed at construction would pass a single GET. The
    /// second value differs from the first in every way the field can carry —
    /// an object against `null` — so neither can stand in for the other.
    #[test]
    fn local_data_serves_the_metadata_the_context_carries_on_each_get() {
        let get = |metadata_json: &str| {
            let mut out = RecordingReply::default();
            let view = admin_view("@/a1b2/peer");
            let ctx = AdminAnswerCtx {
                metadata_json,
                ..admin_ctx(true)
            };
            let _ = answer_admin_query(&view, &mut out, &ctx, &[], &[], &[], "{}");
            let body = out
                .replies
                .iter()
                .find(|(k, _)| k == "@/a1b2/peer")
                .map(|(_, p)| String::from_utf8_lossy(p).into_owned())
                .expect("local_data replied");
            let root: serde_json::Value = serde_json::from_str(&body).expect("local_data is JSON");
            root["metadata"].clone()
        };
        assert_eq!(
            get(r#"{"location":"Penny Lane","name":"strawberry"}"#),
            serde_json::json!({"location": "Penny Lane", "name": "strawberry"})
        );
        assert_eq!(get("null"), serde_json::Value::Null);
    }

    /// R311y810 — the same context carrying a stats registry, for the tests
    /// that pin the metrics body. Separate from [`admin_ctx`] so every OTHER
    /// admin test keeps asserting the no-stats body unchanged.
    #[cfg(feature = "adminspace-stats")]
    fn admin_ctx_with_stats(
        stats: &wz_session_core::stats_registry::StatsRegistry,
    ) -> AdminAnswerCtx<'_> {
        AdminAnswerCtx {
            stats: Some(stats),
            ..admin_ctx(true)
        }
    }

    /// R2843 — a registry for the node [`admin_ctx`] names, holding one
    /// transport with one open tcp link that has sent 140 bytes, so every
    /// partition a metrics parameter can switch off has a series in it.
    #[cfg(feature = "adminspace-stats")]
    fn registry_with_traffic() -> wz_session_core::stats_registry::StatsRegistry {
        use wz_session_core::stats_registry::{LinkLabels, StatsDirection, StatsRegistry};
        let mut registry = StatsRegistry::new("a1b2", wz_session_core::WhatAmI::Peer, "0.1.0");
        let transport =
            registry.open_unicast_transport("c3d4", wz_session_core::WhatAmI::Router, None);
        let slot = registry
            .open_link(
                transport,
                LinkLabels::new("tcp/127.0.0.1:7447", "tcp/127.0.0.1:50000"),
            )
            .expect("the transport was just registered");
        let metrics = registry
            .transport_mut(transport)
            .expect("the transport was just registered");
        // The key a payload counts under is a configured one, as upstream's is.
        metrics.set_key_filters(
            wz_session_core::stats_registry::StatsKeyFilters::new(alloc::vec![String::from(
                "demo/**",
            )])
            .expect("one key is within the list's capacity"),
        );
        metrics.inc_bytes(StatsDirection::Tx, slot, 140);
        metrics.observe_network_message_payload(
            StatsDirection::Tx,
            wz_session_core::stats_registry::NetworkMessagePayloadLabels {
                space: wz_session_core::stats::StatSpace::User,
                priority: wz_session_core::qos::Priority::DEFAULT,
                message: wz_session_core::stats_registry::MessageLabel::Put,
                shm: false,
            },
            12,
            ["demo/**"],
        );
        registry
    }

    /// The metrics leg's document for `parameters`, answered against `registry`.
    #[cfg(feature = "adminspace-stats")]
    fn metrics_body(
        registry: &wz_session_core::stats_registry::StatsRegistry,
        parameters: Option<&str>,
    ) -> String {
        metrics_reply_text(&metrics_answer(registry, parameters))
    }

    /// The metrics leg's reply and its encoding, as the wire names it.
    #[cfg(feature = "adminspace-metrics")]
    fn metrics_reply(out: &RecordingReply) -> (&[u8], String) {
        let ((_, payload), encoding) = out
            .replies
            .iter()
            .zip(out.encodings.iter())
            .find(|((k, _), _)| k == "@/a1b2/peer/metrics")
            .expect("the metrics leg replied");
        let hint = encoding
            .as_ref()
            .expect("the metrics leg carries an encoding");
        (
            payload.as_slice(),
            wz_session_core::encoding::encoding_to_mime(hint),
        )
    }

    /// The document of the metrics reply `out` recorded, read back with the one codec of its
    /// content encoding, so a test of the document reads the same text whether the build
    /// compresses it or not.
    #[cfg(feature = "adminspace-metrics")]
    fn metrics_reply_text(out: &RecordingReply) -> String {
        let (payload, encoding) = metrics_reply(out);
        document_of(payload, &encoding)
    }

    /// The document `payload` carries under `encoding`, inflated where the encoding claims gzip.
    #[cfg(feature = "metrics-gzip")]
    fn document_of(payload: &[u8], encoding: &str) -> String {
        let document = crate::content_encoding::decoded(encoding, payload)
            .expect("a compressed metrics reply inflates");
        String::from_utf8_lossy(&document).into_owned()
    }

    /// The document `payload` carries: a build without the compressor sends it as written.
    #[cfg(all(feature = "adminspace-metrics", not(feature = "metrics-gzip")))]
    fn document_of(payload: &[u8], _encoding: &str) -> String {
        String::from_utf8_lossy(payload).into_owned()
    }

    /// The metrics leg answered for `parameters` against `registry`.
    #[cfg(feature = "adminspace-stats")]
    fn metrics_answer(
        registry: &wz_session_core::stats_registry::StatsRegistry,
        parameters: Option<&str>,
    ) -> RecordingReply {
        let mut out = RecordingReply::default();
        let view = match parameters {
            Some(p) => admin_view_with_params("@/a1b2/peer/metrics", p),
            None => admin_view("@/a1b2/peer/metrics"),
        };
        let _ = answer_admin_query(
            &view,
            &mut out,
            &admin_ctx_with_stats(registry),
            &[],
            &[],
            &[],
            "{}",
        );
        out
    }

    fn admin_view(keyexpr: &str) -> wz_session_core::query_sink::QueryRef<'_> {
        wz_session_core::query_sink::QueryRef::new(
            1,
            keyexpr,
            wz_session_core::sample::QosLevel::DEFAULT,
        )
    }

    /// R2494 (open-debt item 677) — the same view WITH a selector parameter
    /// string, which `admin_view` above pins to `None`. Upstream reads six
    /// parameters on the metrics leg; wz read none, and the channel was already
    /// there (`QueryRef::parameters`), so what was missing was a READ SITE and
    /// a test that could see one.
    ///
    /// ⚠ GATED AT THE DEFINITION because its only caller is, exactly as
    /// `admin_ctx_with_stats` above is. A feature subset that compiles the
    /// caller out leaves this helper with no user, and `-D warnings` turns
    /// `dead_code` into a compile error — which the default-feature lane
    /// (pre-push gate 3) cannot see, so seven `run-ci.sh` adminspace legs
    /// were what caught it.
    #[cfg(feature = "adminspace-stats")]
    fn admin_view_with_params<'a>(
        keyexpr: &'a str,
        parameters: &'a str,
    ) -> wz_session_core::query_sink::QueryRef<'a> {
        wz_session_core::query_sink::QueryRef {
            parameters: Some(parameters.as_bytes()),
            ..admin_view(keyexpr)
        }
    }

    #[test]
    fn answer_admin_query_config_get_replies_only_the_config_json() {
        // A GET on `@/a1b2/peer/config` fires ONLY the config handler (root is 3
        // chunks, the query 4 — no intersect without a wildcard).
        let view = admin_view("@/a1b2/peer/config");
        let mut out = RecordingReply::default();
        let _ = answer_admin_query(
            &view,
            &mut out,
            &admin_ctx(true),
            &[],
            &[],
            &[],
            r#"{"batch_size":65535,"lease_ms":10000,"whatami":"peer"}"#,
        );
        assert_eq!(out.replies.len(), 1, "only the config handler fires");
        assert_eq!(out.replies[0].0, "@/a1b2/peer/config");
        assert_eq!(
            String::from_utf8(out.replies[0].1.clone()).unwrap(),
            r#"{"batch_size":65535,"lease_ms":10000,"whatami":"peer"}"#
        );
    }

    #[test]
    fn answer_admin_query_root_get_replies_local_data() {
        // A GET on the bare root fires ONLY local_data (config is 4 chunks).
        let view = admin_view("@/a1b2/peer");
        let mut out = RecordingReply::default();
        let _ = answer_admin_query(&view, &mut out, &admin_ctx(true), &[], &[], &[], "{}");
        assert_eq!(out.replies.len(), 1, "only local_data fires");
        assert_eq!(out.replies[0].0, "@/a1b2/peer");
        // No plugins passed: `plugins` is `null` without the feature, `{}` with it.
        #[cfg(not(feature = "adminspace-plugins-handlers"))]
        let plugins_tok = "null";
        #[cfg(feature = "adminspace-plugins-handlers")]
        let plugins_tok = "{}";
        assert_eq!(
            String::from_utf8(out.replies[0].1.clone()).unwrap(),
            format!(
                r#"{{"locators":[],"metadata":null,"plugins":{plugins_tok},"sessions":[],"version":"0.1.0","zid":"a1b2"}}"#
            )
        );
    }

    /// One answerer for every role: the node's role is the second chunk of
    /// every key it answers, the root document is the same object whatever the
    /// role, and a GET addressed to the same zid under another role meets
    /// nothing. Upstream roots the whole space at the runtime's role in every
    /// mode (`zenoh/src/net/runtime/adminspace.rs` @
    /// `let root_key: OwnedKeyExpr = format!("@/{zid_str}/{whatami_str}")`), and
    /// its `local_data` names no role at the top level, so a client and a router
    /// with the same facts answer the same bytes under different keys.
    #[test]
    fn every_role_answers_its_own_root_with_one_document() {
        #[cfg(not(feature = "adminspace-plugins-handlers"))]
        let plugins_tok = "null";
        #[cfg(feature = "adminspace-plugins-handlers")]
        let plugins_tok = "{}";
        let document = format!(
            r#"{{"locators":[],"metadata":null,"plugins":{plugins_tok},"sessions":[],"version":"0.1.0","zid":"a1b2"}}"#
        );
        let roles = ["client", "peer", "router"];
        for whatami in roles {
            let ctx = AdminAnswerCtx {
                whatami,
                ..admin_ctx(true)
            };
            let root = format!("@/a1b2/{whatami}");
            let subtree = format!("{root}/**");
            let view = admin_view(&subtree);
            let mut out = RecordingReply::default();
            let _ = answer_admin_query(&view, &mut out, &ctx, &[], &[], &[], "{}");
            let body = out
                .replies
                .iter()
                .find(|(k, _)| *k == root)
                .map(|(_, p)| String::from_utf8_lossy(p).into_owned())
                .unwrap_or_else(|| panic!("{whatami}: no reply at {root}: {:?}", out.replies));
            assert_eq!(body, document, "{whatami}: the root document");
            let own_prefix = format!("{root}/");
            for (key, _) in &out.replies {
                assert!(
                    *key == root || key.starts_with(&own_prefix),
                    "{whatami}: {key} is outside its own root"
                );
            }
            for other in roles.iter().filter(|r| **r != whatami) {
                let foreign = format!("@/a1b2/{other}/**");
                let view = admin_view(&foreign);
                let mut out = RecordingReply::default();
                let _ = answer_admin_query(&view, &mut out, &ctx, &[], &[], &[], "{}");
                assert!(
                    out.replies.is_empty(),
                    "{whatami}: a GET for the {other} role answered {:?}",
                    out.replies
                );
            }
        }
    }

    /// The manifest of a client and of a router list their own keys, and only
    /// the router lists the router-tier legs: upstream's client hat holds no
    /// link-state graph and no successor table, so its `linkstate` and
    /// `route/successor` handlers find no hat to answer from
    /// (`zenoh/src/net/runtime/adminspace.rs` @ `hat.mode().is_router()`).
    #[test]
    fn a_client_manifest_lists_its_own_keys_and_no_router_leg() {
        let client = admin_legs("a1b2", "client");
        assert!(!client.is_empty(), "a client answers at least its root");
        for leg in &client {
            assert!(
                leg.key == "@/a1b2/client" || leg.key.starts_with("@/a1b2/client/"),
                "{} is outside the client's root",
                leg.key
            );
            assert!(
                !leg.key.contains("/linkstate/") && !leg.key.contains("/route/"),
                "a client lists a router-tier leg: {}",
                leg.key
            );
        }
        #[cfg(feature = "adminspace-router-linkstate")]
        for role in ["router", "peer"] {
            assert!(
                admin_legs("a1b2", role)
                    .iter()
                    .any(|leg| leg.key == format!("@/a1b2/{role}/linkstate/*")),
                "the control: a {role} lists its link-state leg, one item per region"
            );
        }
        #[cfg(feature = "adminspace-router-linkstate")]
        assert!(
            !admin_legs("a1b2", "peer")
                .iter()
                .any(|leg| leg.key.contains("/route/")),
            "a peer holds no router hat, so it lists no successor route"
        );
    }

    #[cfg(feature = "adminspace-introspection-handlers")]
    fn sub_decl(keyexpr: &str, peers: &[&str]) -> AdminDeclaration {
        AdminDeclaration {
            kind: AdminEntityKind::Subscriber,
            keyexpr: String::from(keyexpr),
            sources: AdminSources {
                routers: Vec::new(),
                peers: peers.iter().map(|p| String::from(*p)).collect(),
                clients: Vec::new(),
            },
        }
    }

    #[cfg(feature = "adminspace-introspection-handlers")]
    fn qabl_decl(keyexpr: &str, peers: &[&str]) -> AdminDeclaration {
        AdminDeclaration {
            kind: AdminEntityKind::Queryable,
            ..sub_decl(keyexpr, peers)
        }
    }

    #[cfg(feature = "adminspace-introspection-handlers")]
    #[test]
    fn answer_admin_query_subscriber_get_lists_each_with_sources_body() {
        // A wildcard GET on `@/a1b2/peer/subscriber/**` replies ONE entry per declared
        // subscriber, keyed by the sub's keyexpr, body the zenoh `Sources` struct
        // `{"routers":[],"peers":[<declarers>],"clients":[]}` — NOT `null`. Neither root
        // (3 chunks) nor config (4th chunk `config`) intersects a 5-chunk `subscriber/**`
        // GET, so only the subs fire.
        let view = admin_view("@/a1b2/peer/subscriber/**");
        let mut out = RecordingReply::default();
        let decls = [
            sub_decl("demo/**", &["a1b2"]),
            sub_decl("other/data", &["a1b2", "c3d4"]),
        ];
        let _ = answer_admin_query(&view, &mut out, &admin_ctx(true), &[], &decls, &[], "{}");
        assert_eq!(out.replies.len(), 2, "one reply per declared subscriber");
        assert!(out
            .replies
            .iter()
            .any(|(k, v)| k == "@/a1b2/peer/subscriber/demo/**"
                && v == br#"{"routers":[],"peers":["a1b2"],"clients":[]}"#));
        // A keyexpr declared by two peers aggregates both zids into `peers`.
        assert!(out
            .replies
            .iter()
            .any(|(k, v)| k == "@/a1b2/peer/subscriber/other/data"
                && v == br#"{"routers":[],"peers":["a1b2","c3d4"],"clients":[]}"#));
    }

    #[cfg(feature = "adminspace-introspection-handlers")]
    #[test]
    fn answer_admin_query_subscriber_get_intersect_filters_by_keyexpr() {
        // A NARROWED GET replies only the intersecting subscriber (zenoh's per-entity
        // `query.intersects(entity_key)` gate) — `other/data` is excluded.
        let view = admin_view("@/a1b2/peer/subscriber/demo/**");
        let mut out = RecordingReply::default();
        let decls = [
            sub_decl("demo/**", &["a1b2"]),
            sub_decl("other/data", &["a1b2"]),
        ];
        let _ = answer_admin_query(&view, &mut out, &admin_ctx(true), &[], &decls, &[], "{}");
        assert_eq!(out.replies.len(), 1, "only the intersecting subscriber");
        assert_eq!(out.replies[0].0, "@/a1b2/peer/subscriber/demo/**");
    }

    #[cfg(feature = "adminspace-introspection-handlers")]
    #[test]
    fn answer_admin_query_queryable_get_serializes_sources() {
        // A queryable entry ALSO replies the `Sources` body (zenoh serializes the same
        // struct for `queryables_data`), at `@/<zid>/<whatami>/queryable/<keyexpr>`.
        let view = admin_view("@/a1b2/peer/queryable/**");
        let mut out = RecordingReply::default();
        let decls = [qabl_decl("demo/q", &["a1b2"])];
        let _ = answer_admin_query(&view, &mut out, &admin_ctx(true), &[], &decls, &[], "{}");
        assert_eq!(out.replies.len(), 1);
        assert_eq!(out.replies[0].0, "@/a1b2/peer/queryable/demo/q");
        assert_eq!(
            String::from_utf8(out.replies[0].1.clone()).unwrap(),
            r#"{"routers":[],"peers":["a1b2"],"clients":[]}"#
        );
    }

    #[cfg(feature = "adminspace-introspection-handlers")]
    #[test]
    fn answer_admin_query_introspection_is_read_gated_and_kind_scoped() {
        // read=false gates ALL replies (including introspection).
        let mut out = RecordingReply::default();
        let subs = [sub_decl("demo/**", &["a1b2"])];
        let _ = answer_admin_query(
            &admin_view("@/a1b2/peer/subscriber/**"),
            &mut out,
            &admin_ctx(false),
            &[],
            &subs,
            &[],
            "{}",
        );
        assert!(out.replies.is_empty(), "read=false gates all replies");
        // A `subscriber/**` GET must NOT list a Queryable declaration (kind scoping):
        // the queryable's entity key is `.../queryable/...`, disjoint from the GET.
        let mut out2 = RecordingReply::default();
        let qabls = [qabl_decl("demo/q", &["a1b2"])];
        let _ = answer_admin_query(
            &admin_view("@/a1b2/peer/subscriber/**"),
            &mut out2,
            &admin_ctx(true),
            &[],
            &qabls,
            &[],
            "{}",
        );
        assert!(
            out2.replies.is_empty(),
            "a subscriber GET must not list a queryable"
        );
    }

    #[test]
    fn answer_admin_query_read_false_answers_nothing() {
        // read=false: a deny answers NOTHING (the dispatch SSOT emits the Final).
        let view = admin_view("@/a1b2/peer/config");
        let mut out = RecordingReply::default();
        let outcome = answer_admin_query(&view, &mut out, &admin_ctx(false), &[], &[], &[], "{}");
        // The deny is REPORTED, not merely silent: the host logs off this value
        // (zenoh logs inside its own gate, adminspace.rs:458-461).
        assert_eq!(outcome, AdminAnswerOutcome::DeniedRead);
        assert!(out.replies.is_empty(), "read=false yields no replies");
    }

    // R311y237 — the wz-native plugins surface (adminspace-plugins-handlers).
    #[cfg(feature = "adminspace-plugins-handlers")]
    mod plugins {
        use super::*;

        // A compiled-but-not-started subsystem (Loaded) + an activated one (Started).
        fn storage_loaded() -> AdminPlugin {
            AdminPlugin::wz_static(
                "storage_manager",
                "storage_manager",
                Some("0.1.0"),
                AdminPluginState::Loaded,
            )
        }
        fn rest_started() -> AdminPlugin {
            AdminPlugin::wz_static("rest", "rest", Some("0.1.0"), AdminPluginState::Started)
        }

        #[test]
        fn status_json_matches_zenoh_pluginstatusrec_field_order() {
            // serde field-declaration order: name,id,version,long_version,path,state,
            // report; version present (Some), long_version null, report default Info.
            assert_eq!(
                storage_loaded().to_status_json(),
                concat!(
                    r#"{"name":"storage_manager","id":"storage_manager","version":"0.1.0","#,
                    r#""long_version":null,"path":"__static_lib__","state":"Loaded","#,
                    r#""report":{"level":"Info"}}"#
                )
            );
        }

        #[test]
        fn status_json_carries_a_stated_long_version_in_its_place() {
            let p = rest_started().with_long_version("v0.1.0-3-gabc-modified");
            assert_eq!(
                p.to_status_json(),
                concat!(
                    r#"{"name":"rest","id":"rest","version":"0.1.0","#,
                    r#""long_version":"v0.1.0-3-gabc-modified","path":"__static_lib__","#,
                    r#""state":"Started","report":{"level":"Info"}}"#
                )
            );
        }

        #[test]
        fn status_json_omits_version_when_none() {
            // zenoh's `version` has skip_serializing_if=Option::is_none, while
            // long_version is emitted as null (asymmetric).
            let p = AdminPlugin::wz_static("rest", "rest", None, AdminPluginState::Started);
            assert_eq!(
                p.to_status_json(),
                concat!(
                    r#"{"name":"rest","id":"rest","long_version":null,"path":"__static_lib__","#,
                    r#""state":"Started","report":{"level":"Info"}}"#
                )
            );
        }

        #[test]
        fn local_data_plugins_field_lists_started_only_id_sorted() {
            // Surface A: the root local_data `plugins` object lists STARTED plugins
            // only (a Loaded subsystem appears in handler B, not here), keyed by id.
            let view = admin_view("@/a1b2/peer");
            let mut out = RecordingReply::default();
            let plugins = [rest_started(), storage_loaded()];
            let _ = answer_admin_query(&view, &mut out, &admin_ctx(true), &[], &[], &plugins, "{}");
            assert_eq!(out.replies.len(), 1, "only local_data fires on a root GET");
            let body = String::from_utf8(out.replies[0].1.clone()).unwrap();
            // Only `rest` (Started); `storage_manager` (Loaded) is absent. Each value
            // is `{"name","path"}` (alphabetical), the object keyed+id-sorted.
            assert!(
                body.contains(r#""plugins":{"rest":{"name":"rest","path":"__static_lib__"}}"#),
                "local_data plugins field must list only the started rest: {body}"
            );
        }

        #[test]
        fn plugins_handler_lists_every_declared_plugin_full_status() {
            // Surface B: `plugins/**` replies ONE full PluginStatusRec per plugin
            // (any state — both Loaded and Started), keyed `@/<zid>/<whatami>/
            // plugins/<id>`.
            let view = admin_view("@/a1b2/peer/plugins/**");
            let mut out = RecordingReply::default();
            let plugins = [storage_loaded(), rest_started()];
            let _ = answer_admin_query(&view, &mut out, &admin_ctx(true), &[], &[], &plugins, "{}");
            assert_eq!(out.replies.len(), 2, "one reply per declared plugin");
            assert!(out
                .replies
                .iter()
                .any(|(k, v)| k == "@/a1b2/peer/plugins/storage_manager"
                    && v == storage_loaded().to_status_json().as_bytes()));
            assert!(out
                .replies
                .iter()
                .any(|(k, v)| k == "@/a1b2/peer/plugins/rest"
                    && v == rest_started().to_status_json().as_bytes()));
        }

        /// The plugins a plugin runs are listed at their own ids, after its record, by the queries
        /// that reach them, and neither the node's own document nor `status/plugins/**` names one.
        /// The record carries the report the plugin states. Turned red by a sub-plugin replied
        /// under its plugin's key, or by a report that stays the default.
        #[test]
        fn a_plugins_own_plugins_are_listed_beside_it_and_nowhere_else() {
            let nesting = rest_started()
                .with_report(String::from(r#"{"level":"Error","messages":["down"]}"#))
                .with_subplugins(vec![AdminPluginStatusLeaf::new(
                    "inner",
                    r#"{"name":"rest/inner"}"#,
                )]);
            let plugins = [nesting];
            let asked = |query: &str| {
                let view = admin_view(query);
                let mut out = RecordingReply::default();
                let _ =
                    answer_admin_query(&view, &mut out, &admin_ctx(true), &[], &[], &plugins, "{}");
                out.replies
                    .into_iter()
                    .map(|(key, body)| (key, String::from_utf8(body).expect("a text")))
                    .collect::<Vec<_>>()
            };
            let inner = (
                String::from("@/a1b2/peer/plugins/inner"),
                String::from(r#"{"name":"rest/inner"}"#),
            );
            let every = asked("@/a1b2/peer/plugins/**");
            assert_eq!(every.len(), 2);
            assert_eq!(every[0].0, "@/a1b2/peer/plugins/rest");
            assert!(every[0]
                .1
                .ends_with(r#""report":{"level":"Error","messages":["down"]}}"#));
            assert_eq!(every[1], inner);
            assert_eq!(asked("@/a1b2/peer/plugins/inner"), [inner]);
            assert!(asked("@/a1b2/peer/status/plugins/inner/**").is_empty());
            assert!(!asked("@/a1b2/peer")[0].1.contains("inner"));
        }

        #[test]
        fn plugins_handler_narrowed_get_filters_by_id() {
            // A narrowed `plugins/storage_manager` GET replies only that plugin.
            let view = admin_view("@/a1b2/peer/plugins/storage_manager");
            let mut out = RecordingReply::default();
            let plugins = [storage_loaded(), rest_started()];
            let _ = answer_admin_query(&view, &mut out, &admin_ctx(true), &[], &[], &plugins, "{}");
            assert_eq!(out.replies.len(), 1, "only the intersecting plugin");
            assert_eq!(out.replies[0].0, "@/a1b2/peer/plugins/storage_manager");
        }

        #[test]
        fn status_plugins_handler_replies_path_for_started_only() {
            // Surface C: `status/plugins/**` replies the `__path__` leg (text/plain)
            // for STARTED plugins only (zenoh's started_plugins_iter). A Loaded
            // subsystem is absent from C.
            let view = admin_view("@/a1b2/peer/status/plugins/**");
            let mut out = RecordingReply::default();
            let plugins = [storage_loaded(), rest_started()];
            let _ = answer_admin_query(&view, &mut out, &admin_ctx(true), &[], &[], &plugins, "{}");
            assert_eq!(out.replies.len(), 1, "only the started rest __path__ leg");
            assert_eq!(out.replies[0].0, "@/a1b2/peer/status/plugins/rest/__path__");
            assert_eq!(out.replies[0].1, WZ_STATIC_PLUGIN_PATH.as_bytes());
        }

        // R311y828 — a plugin that publishes leaves. `storage_manager` is the one
        // subsystem wz claims to mirror, and it is exactly the upstream plugin whose
        // `adminspace_getter` publishes `/version`, `/volumes/**` and `/storages/**`
        // (plugins/zenoh-plugin-storage-manager/src/lib.rs:336-389).
        fn storage_started_with_leaves() -> AdminPlugin {
            AdminPlugin::wz_static(
                "storage_manager",
                "storage_manager",
                Some("0.1.0"),
                AdminPluginState::Started,
            )
            .with_status_leaves(vec![
                AdminPluginStatusLeaf::new("version", "\"0.1.0\""),
                AdminPluginStatusLeaf::new("volumes/mem/__path__", "\"__static_lib__\""),
                AdminPluginStatusLeaf::new("volumes/mem", "{\"capability\":{}}"),
                AdminPluginStatusLeaf::new("storages/s1", "{\"key_expr\":\"demo/**\"}"),
            ])
        }

        #[test]
        fn a_plugin_publishing_no_leaves_serves_only_path() {
            // The CONTROL for the two tests below, and the state R311y828 measured
            // before changing anything: with no leaves the sub-tree GET yields the
            // `__path__` leg and NOTHING else. It is what makes a green
            // `status_subtree_serves_every_leaf` mean the leaves were served rather
            // than that the observation window was wrong.
            let view = admin_view("@/a1b2/peer/status/plugins/**");
            let mut out = RecordingReply::default();
            let plugins = [rest_started()];
            let _ = answer_admin_query(&view, &mut out, &admin_ctx(true), &[], &[], &plugins, "{}");
            assert_eq!(
                out.replies.len(),
                1,
                "a plugin with no sub-tree answers only __path__: {:?}",
                out.replies.iter().map(|(k, _)| k).collect::<Vec<_>>()
            );
        }

        #[test]
        fn status_subtree_serves_every_leaf_as_json_under_the_plugin_root() {
            // Surface C, the getter delegation: `__path__` FIRST (text/plain, zenoh's
            // order at adminspace.rs:963 before :987), then one JSON reply per leaf,
            // each keyed under the plugin's own status root.
            let view = admin_view("@/a1b2/peer/status/plugins/**");
            let mut out = RecordingReply::default();
            let plugins = [storage_started_with_leaves()];
            let _ = answer_admin_query(&view, &mut out, &admin_ctx(true), &[], &[], &plugins, "{}");
            let keys: Vec<&str> = out.replies.iter().map(|(k, _)| k.as_str()).collect();
            assert_eq!(
                keys,
                vec![
                    "@/a1b2/peer/status/plugins/storage_manager/__path__",
                    "@/a1b2/peer/status/plugins/storage_manager/version",
                    "@/a1b2/peer/status/plugins/storage_manager/volumes/mem/__path__",
                    "@/a1b2/peer/status/plugins/storage_manager/volumes/mem",
                    "@/a1b2/peer/status/plugins/storage_manager/storages/s1",
                ],
                "__path__ first, then the leaves in the order the plugin produced them"
            );
            // The BODY travels verbatim: the core does not re-render what the
            // subsystem rendered.
            assert_eq!(
                out.replies[4].1, b"{\"key_expr\":\"demo/**\"}",
                "the leaf body is replied byte-for-byte"
            );
        }

        #[test]
        fn a_narrowed_subtree_get_serves_only_the_leaves_it_covers() {
            // The wz analogue of upstream passing the GET's `key_expr` INTO the
            // getter so it filters its own responses (lib.rs:345, 357, 361, 374): a
            // GET narrowed to `volumes/**` must not drag in `/version` or
            // `/storages/**`, and must not drag in `__path__` either — that leg is a
            // sibling of `volumes`, not a parent.
            let view = admin_view("@/a1b2/peer/status/plugins/storage_manager/volumes/**");
            let mut out = RecordingReply::default();
            let plugins = [storage_started_with_leaves()];
            let _ = answer_admin_query(&view, &mut out, &admin_ctx(true), &[], &[], &plugins, "{}");
            let keys: Vec<&str> = out.replies.iter().map(|(k, _)| k.as_str()).collect();
            assert_eq!(
                keys,
                vec![
                    "@/a1b2/peer/status/plugins/storage_manager/volumes/mem/__path__",
                    "@/a1b2/peer/status/plugins/storage_manager/volumes/mem",
                ],
                "only the leaves the GET covers"
            );
        }

        #[test]
        fn a_loaded_plugins_leaves_are_not_served() {
            // The sub-tree is behind the SAME Started gate as `__path__` (zenoh's
            // `started_plugins_iter`, adminspace.rs:960): a subsystem that is
            // compiled in but not activated publishes no state, so a client cannot
            // read a stale sub-tree off a plugin that is not running.
            let mut loaded = storage_started_with_leaves();
            loaded.state = AdminPluginState::Loaded;
            let view = admin_view("@/a1b2/peer/status/plugins/**");
            let mut out = RecordingReply::default();
            let plugins = [loaded];
            let _ = answer_admin_query(&view, &mut out, &admin_ctx(true), &[], &[], &plugins, "{}");
            assert!(
                out.replies.is_empty(),
                "a Loaded plugin serves neither __path__ nor its sub-tree: {:?}",
                out.replies.iter().map(|(k, _)| k).collect::<Vec<_>>()
            );
        }

        #[test]
        fn plugins_surfaces_are_read_gated() {
            // read=false gates the plugins legs too (the dispatch SSOT emits Final).
            let mut out = RecordingReply::default();
            let plugins = [rest_started()];
            let _ = answer_admin_query(
                &admin_view("@/a1b2/peer/plugins/**"),
                &mut out,
                &admin_ctx(false),
                &[],
                &[],
                &plugins,
                "{}",
            );
            assert!(
                out.replies.is_empty(),
                "read=false yields no plugin replies"
            );
        }

        #[test]
        fn plugins_handler_empty_registry_replies_nothing() {
            // Surface B with an EMPTY registry: a `plugins/**` GET yields 0 replies
            // (distinct from the read-gate path — read=true, but nothing compiled).
            let view = admin_view("@/a1b2/peer/plugins/**");
            let mut out = RecordingReply::default();
            let _ = answer_admin_query(&view, &mut out, &admin_ctx(true), &[], &[], &[], "{}");
            assert!(
                out.replies.is_empty(),
                "an empty plugin registry replies nothing to plugins/**"
            );
        }

        #[test]
        fn status_plugins_all_loaded_replies_nothing() {
            // Surface C started-only filter: with ONLY a Loaded plugin, a
            // `status/plugins/**` GET yields nothing (the __path__ leg is started-only,
            // zenoh's `started_plugins_iter`). This guards against inverting the
            // `state != Started` filter — an inversion would wrongly reply here.
            let view = admin_view("@/a1b2/peer/status/plugins/**");
            let mut out = RecordingReply::default();
            let plugins = [storage_loaded()];
            let _ = answer_admin_query(&view, &mut out, &admin_ctx(true), &[], &[], &plugins, "{}");
            assert!(
                out.replies.is_empty(),
                "status/plugins/** replies nothing when no plugin is Started"
            );
        }
    }

    // R311y204 — the ROUTER-tier admin legs (adminspace-router-linkstate).
    #[cfg(feature = "adminspace-router-linkstate")]
    fn router_ctx<'a>(
        read: bool,
        linkstate: &'a [(String, String)],
        successors: &'a [(String, String, String)],
    ) -> AdminRouterCtx<'a> {
        AdminRouterCtx {
            zid_hex: "a1b2",
            whatami: "router",
            linkstate,
            successors,
            limits: &[],
            read,
        }
    }

    /// The planes of a node's router tables the limits leg is tried with: one held to a number,
    /// with an index of ids, and one held to none, which keeps no index.
    #[cfg(feature = "adminspace-router-linkstate")]
    fn fixture_table_limits() -> [AdminTableLimit; 2] {
        [
            AdminTableLimit {
                plane: AdminTablePlane::Subscriber,
                limit: Some(2),
                rows: 2,
                ids: Some(1),
                refused: 3,
            },
            AdminTableLimit {
                plane: AdminTablePlane::Interest,
                limit: None,
                rows: 0,
                ids: None,
                refused: 0,
            },
        ]
    }

    /// A router's context with no graph and no route, so that what it answers is its planes.
    #[cfg(feature = "adminspace-router-linkstate")]
    fn table_limits_ctx(read: bool, limits: &[AdminTableLimit]) -> AdminRouterCtx<'_> {
        AdminRouterCtx {
            zid_hex: "a1b2",
            whatami: "router",
            linkstate: &[],
            successors: &[],
            limits,
            read,
        }
    }

    /// A GET over the whole space is answered one JSON document per plane, under the plane's
    /// key: the limit (`null` for none), the rows, the ids where the plane keeps an index of
    /// them, and the refusals.
    #[cfg(feature = "adminspace-router-linkstate")]
    #[test]
    fn the_table_limits_leg_answers_one_document_per_plane() {
        let planes = fixture_table_limits();
        let mut out = RecordingReply::default();
        let outcome = answer_router_admin_query(
            &admin_view("@/a1b2/router/**"),
            &mut out,
            &table_limits_ctx(true, &planes),
        );
        assert_eq!(outcome, AdminAnswerOutcome::Served);
        let replies: Vec<(&str, &str)> = out
            .replies
            .iter()
            .map(|(key, body)| {
                (
                    key.as_str(),
                    core::str::from_utf8(body).expect("the document is UTF-8"),
                )
            })
            .collect();
        assert_eq!(
            replies,
            [
                (
                    "@/a1b2/router/zext/limits/subscriber",
                    r#"{"limit":2,"rows":2,"ids":1,"refused":3}"#
                ),
                (
                    "@/a1b2/router/zext/limits/interest",
                    r#"{"limit":null,"rows":0,"refused":0}"#
                ),
            ]
        );
        for encoding in &out.encodings {
            assert_eq!(
                encoding.as_ref().map(leg_encoding_name).as_deref(),
                Some("application/json")
            );
        }
    }

    /// A GET is answered only the planes whose keys it reaches, nothing when the read permission
    /// is off (and the outcome says so), and nothing by a node that passes no plane.
    #[cfg(feature = "adminspace-router-linkstate")]
    #[test]
    fn the_table_limits_leg_answers_only_the_planes_a_permitted_get_reaches() {
        let planes = fixture_table_limits();
        let answer = |keyexpr: &str, read: bool, planes: &[AdminTableLimit]| {
            let mut out = RecordingReply::default();
            let outcome = answer_router_admin_query(
                &admin_view(keyexpr),
                &mut out,
                &table_limits_ctx(read, planes),
            );
            let keys: Vec<String> = out.replies.into_iter().map(|(key, _)| key).collect();
            (outcome, keys)
        };
        assert_eq!(
            answer("@/a1b2/router/zext/limits/interest", true, &planes),
            (
                AdminAnswerOutcome::Served,
                vec![String::from("@/a1b2/router/zext/limits/interest")]
            )
        );
        assert_eq!(
            answer("@/a1b2/router/config", true, &planes),
            (AdminAnswerOutcome::Served, Vec::new())
        );
        assert_eq!(
            answer("@/a1b2/router/**", false, &planes),
            (AdminAnswerOutcome::DeniedRead, Vec::new())
        );
        assert_eq!(
            answer("@/a1b2/router/**", true, &[]),
            (AdminAnswerOutcome::Served, Vec::new())
        );
    }

    /// The manifest of a router and of a peer lists the limits leg, one JSON item per plane; a
    /// client holds no router tables and lists none.
    #[cfg(feature = "adminspace-router-linkstate")]
    #[test]
    fn a_node_that_routes_lists_its_table_limits_and_a_client_does_not() {
        for role in ["router", "peer"] {
            let key = format!("@/a1b2/{role}/zext/limits/*");
            assert!(
                admin_legs("a1b2", role).iter().any(|leg| {
                    leg.key == key
                        && leg.cardinality == AdminLegCardinality::PerItem
                        && leg.encoding == "application/json"
                }),
                "a {role} lists {key} as a JSON item per plane"
            );
        }
        assert!(
            !admin_legs("a1b2", "client")
                .iter()
                .any(|leg| leg.key.contains("/zext/limits")),
            "a client lists no limits leg"
        );
    }

    /// A router's two regions, named as upstream's `Region` displays them: its
    /// routers in `north`, its peers in the default peer subregion.
    #[cfg(feature = "adminspace-router-linkstate")]
    fn router_regions() -> Vec<(String, String)> {
        vec![
            (String::from("north"), String::from("graph { R }")),
            (String::from("south:0:peer"), String::from("graph { P }")),
        ]
    }

    #[cfg(feature = "adminspace-router-linkstate")]
    #[test]
    fn router_admin_keys_match_zenoh_form() {
        // Upstream replies each region's graph under `linkstate/<region>`
        // (`fn linkstate_data`) and each successor under
        // `.../route/successor/src/<src>/dst/<dst>` (`fn route_successor`).
        assert_eq!(
            admin_linkstate_key("a1b2", "router", "north"),
            "@/a1b2/router/linkstate/north"
        );
        assert_eq!(
            admin_linkstate_key("a1b2", "peer", "south:0:peer"),
            "@/a1b2/peer/linkstate/south:0:peer"
        );
        assert_eq!(
            admin_route_successor_prefix("a1b2", "router"),
            "@/a1b2/router/route/successor"
        );
        assert_eq!(
            route_successor_entry_key("@/a1b2/router/route/successor", "201", "c3d4"),
            "@/a1b2/router/route/successor/src/201/dst/c3d4"
        );
    }

    #[cfg(feature = "adminspace-router-linkstate")]
    #[test]
    fn router_admin_linkstate_get_replies_each_region_text_plain() {
        // A `@/a1b2/router/linkstate/**` GET replies every region's graph as the
        // host rendered it (passthrough: the answerer never re-renders).
        let regions = router_regions();
        let view = admin_view("@/a1b2/router/linkstate/**");
        let mut out = RecordingReply::default();
        let _ = answer_router_admin_query(&view, &mut out, &router_ctx(true, &regions, &[]));
        assert_eq!(out.replies.len(), 2, "one reply per region");
        assert!(out
            .replies
            .iter()
            .any(|(k, v)| k == "@/a1b2/router/linkstate/north" && v == b"graph { R }"));
        assert!(out
            .replies
            .iter()
            .any(|(k, v)| k == "@/a1b2/router/linkstate/south:0:peer" && v == b"graph { P }"));
    }

    /// A peer answers the region of its own hat under its own role, as upstream's
    /// peer does, and no successor route.
    #[cfg(feature = "adminspace-router-linkstate")]
    #[test]
    fn a_peer_answers_the_linkstate_of_its_region() {
        let regions = vec![(String::from("north"), String::from("graph { N }"))];
        let ctx = AdminRouterCtx {
            zid_hex: "a1b2",
            whatami: "peer",
            linkstate: &regions,
            successors: &[],
            limits: &[],
            read: true,
        };
        let mut out = RecordingReply::default();
        let _ = answer_router_admin_query(&admin_view("@/a1b2/peer/**"), &mut out, &ctx);
        assert_eq!(
            out.replies,
            vec![(
                String::from("@/a1b2/peer/linkstate/north"),
                b"graph { N }".to_vec()
            )]
        );
    }

    fn a_capacity_report() -> wz_session_core::capacity::CapacityReport {
        use wz_session_core::capacity::{CapacityReport, EffectiveBound, Limiter};
        CapacityReport {
            lease_ms: 10_000,
            share_ppm: Some(13_200),
            data_wait_ms: None,
            configured_max_sessions: 20_000,
            bound: EffectiveBound {
                limit: 1_100,
                limiter: Limiter::Liveness,
            },
            sessions_held: 12,
            emission_floor_ns: Some(4_500),
            emission_median_ns: Some(6_000),
            lateness_current_ms: 0,
            lateness_last_minute_ms: 880,
            lateness_since_start_ms: 1_263,
            refused_over_max_sessions: 0,
            refused_over_capacity: 3,
            parked_senders: 0,
            park_budget: 32,
            park_refused: 0,
            shed_over_capacity: 0,
            egress: None,
        }
    }

    #[test]
    fn the_capacity_report_is_served_as_json_under_the_wz_root() {
        let report = a_capacity_report();
        let mut expected = String::new();
        report.write_json(&mut expected).unwrap();
        // The exact key and the wildcards that meet it. The `@` chunk is verbatim, as upstream's
        // admin root is: a wildcard never stands for it, so the root's `**` does not reach the
        // report and a client has to ask for the `@` space on purpose (see the next test).
        for query in [
            capacity_report_key("a1b2"),
            capacity_report_key("*"),
            format!("{DOCUMENT_SPACE}/a1b2/*"),
            format!("{DOCUMENT_SPACE}/**"),
        ] {
            let mut out = RecordingReply::default();
            let outcome =
                answer_capacity_query(&admin_view(&query), &mut out, "a1b2", true, &report);
            assert_eq!(outcome, AdminAnswerOutcome::Served, "{query}");
            assert_eq!(out.replies.len(), 1, "{query}: one reply");
            assert_eq!(out.replies[0].0, capacity_report_key("a1b2"));
            assert_eq!(out.replies[0].1, expected.as_bytes());
            let json = AdminLegEncoding::Json.parts().0;
            assert_eq!(
                out.encodings[0].as_ref().map(|e| e.packed_id),
                Some(json),
                "{query}: application/json"
            );
        }
    }

    /// The property the extension root exists for: nothing upstream's admin space is asked for
    /// meets the key, so upstream's answers are the bytes they were.
    #[test]
    fn a_query_for_upstreams_admin_space_does_not_meet_the_capacity_key() {
        let report = a_capacity_report();
        for query in [
            String::from("@/**"),
            String::from("@/a1b2/**"),
            String::from("@/a1b2/router/**"),
            String::from("@/*/router"),
            String::from("@/a1b2/router/capacity"),
            capacity_report_key("other"),
            format!("{WZ_EXTENSION_ROOT}/**"),
            String::from("**"),
            String::from(WZ_EXTENSION_ROOT),
            String::from("demo/**"),
        ] {
            let mut out = RecordingReply::default();
            let outcome =
                answer_capacity_query(&admin_view(&query), &mut out, "a1b2", true, &report);
            assert_eq!(
                outcome,
                AdminAnswerOutcome::Served,
                "{query} is not a denial"
            );
            assert!(out.replies.is_empty(), "{query} must not be answered");
        }
    }

    #[test]
    fn a_denied_read_answers_nothing_and_says_so() {
        let mut out = RecordingReply::default();
        let outcome = answer_capacity_query(
            &admin_view(&capacity_report_key("a1b2")),
            &mut out,
            "a1b2",
            false,
            &a_capacity_report(),
        );
        assert_eq!(outcome, AdminAnswerOutcome::DeniedRead);
        assert!(out.replies.is_empty());
    }

    #[test]
    fn the_snapshot_is_served_under_the_wz_root_once_there_is_one_and_only_to_a_permitted_get() {
        let json = "{\"version\":1}".to_string();
        let mut out = RecordingReply::default();
        let key = snapshot_key("a1b2");
        let outcome = answer_snapshot_query(&admin_view(&key), &mut out, "a1b2", true, || {
            Some(json.clone())
        });
        assert_eq!(outcome, AdminAnswerOutcome::Served);
        assert_eq!(out.replies.len(), 1);
        assert_eq!(out.replies[0].0, key);
        assert_eq!(out.replies[0].1, json.as_bytes());
        // Before the host has taken one there is nothing to serve, and that is not a denial.
        let mut none = RecordingReply::default();
        let outcome = answer_snapshot_query(&admin_view(&key), &mut none, "a1b2", true, || None);
        assert_eq!(outcome, AdminAnswerOutcome::Served);
        assert!(none.replies.is_empty());
        // A denied read answers nothing, says so, and never runs the document.
        let mut denied = RecordingReply::default();
        let outcome = answer_snapshot_query(&admin_view(&key), &mut denied, "a1b2", false, || {
            panic!("a denied read must not build the document")
        });
        assert_eq!(outcome, AdminAnswerOutcome::DeniedRead);
        assert!(denied.replies.is_empty());
        // A GET for upstream's admin space, or another node's, does not meet the key, and the
        // document costs it nothing: the closure that writes it never runs.
        for query in [
            String::from("@/**"),
            String::from("@/a1b2/router/**"),
            snapshot_key("other"),
            format!("{WZ_EXTENSION_ROOT}/**"),
            String::from("**"),
        ] {
            let mut out = RecordingReply::default();
            let outcome =
                answer_snapshot_query(&admin_view(&query), &mut out, "a1b2", true, || {
                    panic!("{query} does not reach the key")
                });
            assert_eq!(outcome, AdminAnswerOutcome::Served, "{query}");
            assert!(out.replies.is_empty(), "{query}");
        }
    }

    #[cfg(feature = "adminspace-router-linkstate")]
    #[test]
    fn router_admin_linkstate_region_get_scopes_to_one_leg() {
        // A GET that names one region fires only that region's leg.
        let regions = router_regions();
        let view = admin_view("@/a1b2/router/linkstate/north");
        let mut out = RecordingReply::default();
        let _ = answer_router_admin_query(&view, &mut out, &router_ctx(true, &regions, &[]));
        assert_eq!(out.replies.len(), 1);
        assert_eq!(out.replies[0].0, "@/a1b2/router/linkstate/north");
    }

    #[cfg(feature = "adminspace-router-linkstate")]
    #[test]
    fn router_admin_successor_get_enumerates_filters_and_json_string_body() {
        let succ = vec![
            ("201".to_string(), "c3d4".to_string(), "aaaa".to_string()),
            ("201".to_string(), "e5f6".to_string(), "bbbb".to_string()),
        ];
        // A wildcard GET replies EVERY successor entry, body = the successor zid
        // as a JSON string `"<hex>"` (zenoh `json!(successor)` serialize_str).
        let mut out = RecordingReply::default();
        let _ = answer_router_admin_query(
            &admin_view("@/a1b2/router/route/successor/**"),
            &mut out,
            &router_ctx(true, &[], &succ),
        );
        assert_eq!(out.replies.len(), 2, "one reply per successor triple");
        assert!(out.replies.iter().any(|(k, v)| k
            == "@/a1b2/router/route/successor/src/201/dst/c3d4"
            && v == br#""aaaa""#));
        assert!(out.replies.iter().any(|(k, v)| k
            == "@/a1b2/router/route/successor/src/201/dst/e5f6"
            && v == br#""bbbb""#));
        // A narrowed `/src/201/dst/c3d4` GET hits ONLY that one entry — the
        // enumerate+intersect path subsumes zenoh's `route_successor(src,dst)`
        // perf shortcut (same observable result).
        let mut out2 = RecordingReply::default();
        let _ = answer_router_admin_query(
            &admin_view("@/a1b2/router/route/successor/src/201/dst/c3d4"),
            &mut out2,
            &router_ctx(true, &[], &succ),
        );
        assert_eq!(out2.replies.len(), 1);
        assert_eq!(
            out2.replies[0].0,
            "@/a1b2/router/route/successor/src/201/dst/c3d4"
        );
        assert_eq!(
            String::from_utf8(out2.replies[0].1.clone()).unwrap(),
            r#""aaaa""#
        );
    }

    #[cfg(feature = "adminspace-router-linkstate")]
    #[test]
    fn router_admin_read_false_and_none_legs_answer_nothing() {
        // read=false gates ALL router legs (the deny still emits the Final at the
        // dispatch SSOT).
        let succ = vec![("201".to_string(), "c3d4".to_string(), "aaaa".to_string())];
        let regions = router_regions();
        let mut out = RecordingReply::default();
        let outcome = answer_router_admin_query(
            &admin_view("@/a1b2/router/linkstate/**"),
            &mut out,
            &router_ctx(false, &regions, &succ),
        );
        assert!(out.replies.is_empty(), "read=false yields no replies");
        assert_eq!(outcome, AdminAnswerOutcome::DeniedRead);
        // A node that holds no graph passes no region and answers no leg, even on
        // a matching GET (the leg absent, not an empty body). The outcome
        // distinguishes this from the deny above: BOTH answer nothing, and only
        // one of them is a permission denial the host must report.
        let mut out2 = RecordingReply::default();
        let outcome2 = answer_router_admin_query(
            &admin_view("@/a1b2/router/linkstate/**"),
            &mut out2,
            &router_ctx(true, &[], &[]),
        );
        assert!(
            out2.replies.is_empty(),
            "no region passed, no linkstate leg answered"
        );
        assert_eq!(outcome2, AdminAnswerOutcome::Served);
    }
}
