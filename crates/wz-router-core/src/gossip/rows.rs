// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A peer's gossip held in rows, with nothing taken from the heap: the rules of
//! [`super::GossipCore`], single hop or multihop as its policy states, over a table whose rows a
//! store holds (`docs/design/gossip-fixed-rows.md`, steps 2 and 3).
//!
//! [`GossipTable`] is told what [`GossipCore`](super::GossipCore) is told (a face came up, went
//! down, a list arrived) and answers the same lists and the same nodes to dial. A list arrives as
//! the view a record read where its frame lies ([`LinkstateListView`]) and is walked entry by
//! entry; what the table owes is written into a span its caller lends ([`Owed`]): each list as
//! the bytes the codec writes, with the face it is for, and each node named to dial as its zid
//! and the locators it had when it was named. The caller sends and dials them once it lets go of
//! whatever it held the table under.
//!
//! The rows are a store's ([`GossipStore`]): [`FixedGossipStore`] holds a fixed number of nodes,
//! locators and faces, as a build that fixes what its peers add holds them. What does not fit is
//! not kept and is counted ([`GossipCounts`]), each bound its own count.
//!
//! A node's number on the wire is its row, given as the graph gives its indices: a row a node let
//! go of goes to the next node, the latest freed first, and a fresh row only when none is free
//! (`wz_routing_graph`'s `node_indices_are_reused_as_petgraph_0_6_5_reuses_them`), so a peer
//! reads the same numbers from either. Under multihop a list's entry can name, among its links,
//! nodes the table holds no row of; each takes a row as it is named, in the order the entry
//! lists them, where the graph takes them in the order of its own map: the numbers differ, the
//! nodes do not.

use core::fmt::Write as _;
use core::ops::DerefMut;

use sce_forge_runtime::codec::{Bounded, FrameBytes, FrameRun, FrameSlice, FrameText, SliceSink};
use wz_codecs::linkstate::{LinkstateOptionsH, LinkstateParts, LinkstateView};
use wz_codecs::linkstate_link::LinkstateLinkParts;
use wz_codecs::linkstate_list::LinkstateListView;
use wz_codecs::locator::{LocatorParts, MAX_DECODED_LOCATOR_LEN};
use wz_codecs::oam::OamView;
use wz_codecs::vle::{encode_zint, VLE_LEN};
use wz_routing_graph::{AutoConnect, WhatAmI, Zid};
use wz_session_core::extbound::{region_and_bound_of, Bound};
use wz_session_core::linkstate_oam::{read_linkstate_oam, LinkstateOamIn};
use wz_session_core::locator_directory::LocatorText;
use wz_session_core::text_out::TextOut;
use wz_session_core::zid_hex::write_zenoh_hex;

use super::{role_of_wire, FaceIdentity, GossipCore, GossipPolicy, WhatAmIMatcher};

/// The bits of an entry's options byte, as the graph writes them: the zid is carried (P), the role
/// (W), the locators (L), and the node is a gateway (G).
const OPT_P: u8 = 0x01;
const OPT_W: u8 = 0x02;
const OPT_L: u8 = 0x04;
const OPT_G: u8 = 0x10;

/// The row of the session's own node, which the table holds from its first moment.
const SELF_ROW: usize = 0;

/// What the handshake of a face says of its far end, borrowed: [`FaceIdentity`] with the zid
/// where the handshake left it.
#[derive(Clone, Copy, Debug, Default)]
pub struct FaceSeen<'a> {
    /// The far end's zid, as its INIT carried it.
    pub zid: Option<&'a [u8]>,
    /// Its role in the 2-bit wire form.
    pub whatami_wire: Option<u8>,
    /// The bound it announced on its Open.
    pub remote_bound: Option<Bound>,
}

impl FaceIdentity {
    /// What this identity says, as [`GossipTable::face_up`] reads it.
    pub fn seen(&self) -> FaceSeen<'_> {
        FaceSeen {
            zid: self.zid.as_deref(),
            whatami_wire: self.whatami_wire,
            remote_bound: self.remote_bound,
        }
    }
}

/// How many times a bound of the table refused something, one count for each bound. Each rises
/// once for each thing refused; the session goes on past every one of them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct GossipCounts {
    /// Nodes a list told of when no node row was free: not kept and not named to dial, until a
    /// list that names them finds a row.
    pub nodes_refused: u32,
    /// Faces whose far end found no node row free, or that found no face row: held as a face
    /// with no zid is, or not held, and told nothing that names them.
    pub neighbours_refused: u32,
    /// Locators skipped whole: past a node's locator rows, or longer than a locator row.
    pub locators_refused: u32,
    /// Entries dropped because the far end's number for their node found no room among the
    /// numbers its face keeps.
    pub entries_refused: u32,
    /// Lists not sent: longer than the owed span had room for.
    pub lists_unsent: u32,
    /// Nodes named to dial whose dial the owed span had no room for.
    pub dials_unsent: u32,
}

fn bump(count: &mut u32) {
    *count = count.saturating_add(1);
}

/// The locators a node row keeps.
pub trait KeptLocators: Default {
    /// Keep none.
    fn clear(&mut self);
    /// Keep `locator` after the ones kept: `false`, with nothing kept, when no row is left or
    /// the locator is longer than a row holds or than a receiver of this build's lists decodes.
    fn keep(&mut self, locator: &str) -> bool;
    /// The locator kept at `at`, in the order they were kept.
    fn get(&self, at: usize) -> Option<&str>;
    /// Whether none is kept.
    fn is_empty(&self) -> bool {
        self.get(0).is_none()
    }
    /// `f` handed the locators kept, as the codec's parts of them.
    fn with_parts<R>(&self, f: impl FnOnce(&[LocatorParts<'_>]) -> R) -> R;
}

/// The node rows a node row links to.
pub trait LinkedRows: Default {
    /// Link to `row`, once however often it is named. A store keeps room for every row it
    /// holds, so a link is never refused.
    fn insert(&mut self, row: usize);
    /// No longer link to `row`.
    fn remove(&mut self, row: usize);
    /// Link to none.
    fn clear(&mut self);
    /// The row linked at `at`, in the order they were linked.
    fn get(&self, at: usize) -> Option<usize>;
    /// `f` handed the rows linked, as the codec's parts of links to them.
    fn with_parts<R>(&self, f: impl FnOnce(&[LinkstateLinkParts]) -> R) -> R;
}

/// A face's far end's numbers for the nodes it names, each with the zid it stands for.
pub trait FaceNumbers: Default {
    /// `psid` stands for `zid` from now on: `false`, with nothing recorded, when the number is
    /// new and no room is left.
    fn set(&mut self, psid: u64, zid: Zid) -> bool;
    /// The zid `psid` stands for.
    fn get(&self, psid: u64) -> Option<Zid>;
}

/// A node the table holds: its identity and role, the sequence numbers that last set it and its
/// links, whether it is a gateway, its locators and its links.
pub struct NodeRow<L, K> {
    zid: Zid,
    whatami: Option<WhatAmI>,
    sn: u64,
    /// The sequence number of the entry that last set the links; none set is 0, as the graph
    /// reads a node it holds no row of. It goes with the row.
    links_sn: u64,
    gateway: bool,
    locators: L,
    links: K,
    /// Where the node stands among the nodes a list made new, or updated; 0 for none.
    new_at: u32,
    updated_at: u32,
    /// The entry of the list being read (counted from 1) whose links the node takes; 0 for none.
    links_from: usize,
    /// Whether a chain of links leads to the node from the session's own.
    reached: bool,
}

impl<L: KeptLocators, K: LinkedRows> NodeRow<L, K> {
    fn new(zid: Zid, whatami: WhatAmI, sn: u64, gateway: bool) -> Self {
        Self {
            whatami: Some(whatami),
            ..Self::named(zid)
        }
        .with(sn, gateway)
    }

    /// A node a link names before any entry of its own: no role, sequence number 0, as the graph
    /// introduces it.
    fn named(zid: Zid) -> Self {
        Self {
            zid,
            whatami: None,
            sn: 0,
            links_sn: 0,
            gateway: false,
            locators: L::default(),
            links: K::default(),
            new_at: 0,
            updated_at: 0,
            links_from: 0,
            reached: false,
        }
    }

    fn with(mut self, sn: u64, gateway: bool) -> Self {
        self.sn = sn;
        self.gateway = gateway;
        self
    }
}

/// A node row of a store: never used, let go of (with when, so the latest is taken first), or
/// holding a node.
pub enum NodeSlot<L, K> {
    /// No node has held the row.
    Fresh,
    /// The node the row held was let go of, at this point of the table's count of rows freed.
    Freed(u64),
    /// The row holds a node.
    Held(NodeRow<L, K>),
}

/// A face the table holds: its id, the zid of its far end where the handshake gave a usable one,
/// whether that far end is a node the table links to, its role, whether it announced itself
/// south of this node, and its numbers for the nodes.
pub struct FaceRow<M> {
    face: u64,
    zid: Option<Zid>,
    linked: bool,
    whatami: WhatAmI,
    south: bool,
    numbers: M,
}

/// Where a table's rows are held: its node rows (the first the session's own) and its face rows.
pub trait GossipStore {
    /// The locators of a node row.
    type Locators: KeptLocators;
    /// The links of a node row.
    type Links: LinkedRows;
    /// The numbers of a face row.
    type Numbers: FaceNumbers;
    /// The node rows.
    fn nodes(&self) -> &[NodeSlot<Self::Locators, Self::Links>];
    /// The node rows, to change.
    fn nodes_mut(&mut self) -> &mut [NodeSlot<Self::Locators, Self::Links>];
    /// The face rows.
    fn faces(&self) -> &[Option<FaceRow<Self::Numbers>>];
    /// The face rows, to change.
    fn faces_mut(&mut self) -> &mut [Option<FaceRow<Self::Numbers>>];
}

/// A node row of the shapes [`FixedGossipStore`] and [`HeldGossipStore`] hold: links to up to
/// `NODES` rows and `LOCATORS` locator rows.
pub type NodeSlotOf<const NODES: usize, const LOCATORS: usize> =
    NodeSlot<FixedLocators<LOCATORS>, FixedLinks<NODES>>;

/// A face row of the shape [`FixedGossipStore`] and [`HeldGossipStore`] hold: numbers for up to
/// `NODES` nodes.
pub type FaceSlotOf<const NODES: usize> = Option<FaceRow<FixedNumbers<NODES>>>;

/// The locators of a node row of [`FixedGossipStore`]: `N` rows of a locator each.
pub struct FixedLocators<const N: usize> {
    rows: [LocatorText; N],
    len: usize,
}

impl<const N: usize> Default for FixedLocators<N> {
    fn default() -> Self {
        Self {
            rows: core::array::from_fn(|_| LocatorText::new()),
            len: 0,
        }
    }
}

impl<const N: usize> KeptLocators for FixedLocators<N> {
    fn clear(&mut self) {
        self.len = 0;
    }

    fn keep(&mut self, locator: &str) -> bool {
        if locator.len() > MAX_DECODED_LOCATOR_LEN {
            return false;
        }
        let Some(row) = self.rows.get_mut(self.len) else {
            return false;
        };
        row.clear();
        if row.push_str(locator).is_err() {
            row.clear();
            return false;
        }
        self.len += 1;
        true
    }

    fn get(&self, at: usize) -> Option<&str> {
        self.rows
            .get(..self.len)
            .and_then(|kept| kept.get(at))
            .map(|row| row.as_str())
    }

    fn with_parts<R>(&self, f: impl FnOnce(&[LocatorParts<'_>]) -> R) -> R {
        let parts: [LocatorParts<'_>; N] = core::array::from_fn(|at| LocatorParts {
            // A kept locator is no longer than a receiver decodes (`keep`), which is within the
            // codec's bound, so the text is never the default.
            locator: Bounded::new(FrameText::new(self.get(at).unwrap_or(""))).unwrap_or_default(),
        });
        f(parts.get(..self.len).unwrap_or(&[]))
    }
}

/// The links of a node row of [`FixedGossipStore`]: up to `N` rows, the store's node rows.
pub struct FixedLinks<const N: usize> {
    rows: [u16; N],
    len: usize,
}

impl<const N: usize> Default for FixedLinks<N> {
    fn default() -> Self {
        Self {
            rows: [0; N],
            len: 0,
        }
    }
}

impl<const N: usize> FixedLinks<N> {
    fn linked(&self) -> &[u16] {
        self.rows.get(..self.len).unwrap_or(&[])
    }
}

impl<const N: usize> LinkedRows for FixedLinks<N> {
    fn insert(&mut self, row: usize) {
        let Ok(row) = u16::try_from(row) else {
            return;
        };
        if self.linked().contains(&row) {
            return;
        }
        if let Some(slot) = self.rows.get_mut(self.len) {
            *slot = row;
            self.len += 1;
        }
    }

    fn remove(&mut self, row: usize) {
        let Some(at) = self
            .linked()
            .iter()
            .position(|&held| usize::from(held) == row)
        else {
            return;
        };
        if let Some(linked) = self.rows.get_mut(..self.len) {
            linked.copy_within(at + 1.., at);
        }
        self.len -= 1;
    }

    fn clear(&mut self) {
        self.len = 0;
    }

    fn get(&self, at: usize) -> Option<usize> {
        self.linked().get(at).map(|&row| usize::from(row))
    }

    fn with_parts<R>(&self, f: impl FnOnce(&[LinkstateLinkParts]) -> R) -> R {
        let parts: [LinkstateLinkParts; N] = core::array::from_fn(|at| LinkstateLinkParts {
            psid: self.rows.get(at).map_or(0, |&row| u64::from(row)),
        });
        f(parts.get(..self.len).unwrap_or(&[]))
    }
}

/// The numbers of a face row of [`FixedGossipStore`]: as many as the store's node rows.
pub struct FixedNumbers<const N: usize> {
    psids: [u64; N],
    zids: [Zid; N],
    len: usize,
}

impl<const N: usize> Default for FixedNumbers<N> {
    fn default() -> Self {
        Self {
            psids: [0; N],
            zids: [Zid::from_slice(&[]); N],
            len: 0,
        }
    }
}

impl<const N: usize> FaceNumbers for FixedNumbers<N> {
    fn set(&mut self, psid: u64, zid: Zid) -> bool {
        let known = self.psids.get(..self.len).unwrap_or(&[]);
        let at = match known.iter().position(|&held| held == psid) {
            Some(at) => at,
            None if self.len < N => {
                self.len += 1;
                self.len - 1
            }
            None => return false,
        };
        match (self.psids.get_mut(at), self.zids.get_mut(at)) {
            (Some(slot_psid), Some(slot_zid)) => {
                *slot_psid = psid;
                *slot_zid = zid;
                true
            }
            _ => false,
        }
    }

    fn get(&self, psid: u64) -> Option<Zid> {
        let known = self.psids.get(..self.len)?;
        let at = known.iter().position(|&held| held == psid)?;
        self.zids.get(at).copied()
    }
}

/// A store of a fixed number of rows: `NODES` node rows, the session's own among them, each
/// keeping `LOCATORS` locators, and `FACES` face rows, each keeping as many numbers as there are
/// node rows. Nothing past them is held.
pub struct FixedGossipStore<const NODES: usize, const LOCATORS: usize, const FACES: usize> {
    nodes: [NodeSlot<FixedLocators<LOCATORS>, FixedLinks<NODES>>; NODES],
    faces: [Option<FaceRow<FixedNumbers<NODES>>>; FACES],
}

impl<const NODES: usize, const LOCATORS: usize, const FACES: usize>
    FixedGossipStore<NODES, LOCATORS, FACES>
{
    /// A store of no node and no face.
    pub fn new() -> Self {
        // The session's own node takes the first row, and a link keeps a row as a u16.
        const {
            assert!(
                NODES >= 1 && NODES <= 1 << 16,
                "a row for the session and rows a u16 numbers"
            )
        };
        Self {
            nodes: core::array::from_fn(|_| NodeSlot::Fresh),
            faces: core::array::from_fn(|_| None),
        }
    }
}

impl<const NODES: usize, const LOCATORS: usize, const FACES: usize> Default
    for FixedGossipStore<NODES, LOCATORS, FACES>
{
    fn default() -> Self {
        Self::new()
    }
}

impl<const NODES: usize, const LOCATORS: usize, const FACES: usize> GossipStore
    for FixedGossipStore<NODES, LOCATORS, FACES>
{
    type Locators = FixedLocators<LOCATORS>;
    type Links = FixedLinks<NODES>;
    type Numbers = FixedNumbers<NODES>;

    fn nodes(&self) -> &[NodeSlot<Self::Locators, Self::Links>] {
        &self.nodes
    }

    fn nodes_mut(&mut self) -> &mut [NodeSlot<Self::Locators, Self::Links>] {
        &mut self.nodes
    }

    fn faces(&self) -> &[Option<FaceRow<Self::Numbers>>] {
        &self.faces
    }

    fn faces_mut(&mut self) -> &mut [Option<FaceRow<Self::Numbers>>] {
        &mut self.faces
    }
}

/// A store over rows a host holds in containers of its own, of the shapes [`FixedGossipStore`]
/// holds: as many node rows as `nodes` holds, at most `NODES`, the first the session's own, and
/// as many face rows as `faces` holds. A host whose rows lie in memory it reserved, as a
/// session's arena lends them, holds them so; the containers hold their rows before the table is
/// made over them, which sets each.
pub struct HeldGossipStore<Nodes, Faces, const NODES: usize, const LOCATORS: usize> {
    nodes: Nodes,
    faces: Faces,
}

impl<Nodes, Faces, const NODES: usize, const LOCATORS: usize>
    HeldGossipStore<Nodes, Faces, NODES, LOCATORS>
{
    /// A store over `nodes` and `faces`.
    pub fn new(nodes: Nodes, faces: Faces) -> Self {
        // A link keeps a row as a u16.
        const { assert!(NODES <= 1 << 16, "rows a u16 numbers") };
        Self { nodes, faces }
    }
}

impl<Nodes, Faces, const NODES: usize, const LOCATORS: usize> GossipStore
    for HeldGossipStore<Nodes, Faces, NODES, LOCATORS>
where
    Nodes: DerefMut<Target = [NodeSlotOf<NODES, LOCATORS>]>,
    Faces: DerefMut<Target = [FaceSlotOf<NODES>]>,
{
    type Locators = FixedLocators<LOCATORS>;
    type Links = FixedLinks<NODES>;
    type Numbers = FixedNumbers<NODES>;

    // A row past `NODES` is none of the table's: a node's links and a face's numbers have room
    // for `NODES` rows alone.
    fn nodes(&self) -> &[NodeSlot<Self::Locators, Self::Links>] {
        let nodes = &*self.nodes;
        nodes.get(..NODES).unwrap_or(nodes)
    }

    fn nodes_mut(&mut self) -> &mut [NodeSlot<Self::Locators, Self::Links>] {
        let len = self.nodes.len().min(NODES);
        self.nodes.get_mut(..len).unwrap_or_default()
    }

    fn faces(&self) -> &[Option<FaceRow<Self::Numbers>>] {
        &self.faces
    }

    fn faces_mut(&mut self) -> &mut [Option<FaceRow<Self::Numbers>>] {
        &mut self.faces
    }
}

/// The record tags of an owed span.
const TAG_LIST: u8 = 1;
const TAG_DIAL: u8 = 2;
/// A list's record before its bytes: the tag, the face (8 bytes) and the length (4 bytes).
const LIST_HEAD: usize = 13;
/// A dial's record before its body: the tag and the body's length (4 bytes).
const DIAL_HEAD: usize = 5;

/// The most bytes a vle writes of a number below 2^16: a row's number, and a count of rows or of
/// locators.
const ROW_VLE: usize = 3;
/// The longest zid an entry carries.
const ZID_BYTES: usize = 16;
/// The longest locator a locator row keeps (`KeptLocators::keep`).
const LOCATOR_BYTES: usize = if MAX_DECODED_LOCATOR_LEN < wz_session_core::caps::MAX_LOCATOR_LEN {
    MAX_DECODED_LOCATOR_LEN
} else {
    wz_session_core::caps::MAX_LOCATOR_LEN
};

/// The most bytes one node's entry takes in a list a table of `nodes` node rows, each keeping
/// `locators` locators, writes: every field carried, the sequence number at its longest, each
/// locator at its longest and a link to every row.
pub const fn longest_entry_bytes(nodes: usize, locators: usize) -> usize {
    // The options byte, the number, the sequence number, the zid behind its length, the role.
    let head = 1 + ROW_VLE + VLE_LEN + 1 + ZID_BYTES + 1;
    // A locator's length is below 2^14, two bytes of vle.
    let locators = ROW_VLE + locators * (2 + LOCATOR_BYTES);
    let links = ROW_VLE + nodes * ROW_VLE;
    head + locators + links
}

/// The bytes of the span a table of `nodes` node rows, each keeping `locators` locators, is lent
/// to owe what it decides in ([`Owed`]): two lists of every node with every field, one for a new
/// face and one more for what a list read is passed on. What a turn owes past it is not sent and
/// is counted ([`GossipCounts::lists_unsent`], [`GossipCounts::dials_unsent`]).
pub const fn owed_span_bytes(nodes: usize, locators: usize) -> usize {
    2 * (LIST_HEAD + ROW_VLE + nodes * longest_entry_bytes(nodes, locators))
}

/// What a table owes once its caller lets go of it, written into a span the caller lends: lists,
/// each with the face it is for, and the nodes named to dial. Records are read back in the order
/// they were written ([`Self::records`]).
pub struct Owed<'s> {
    span: &'s mut [u8],
    used: usize,
}

impl<'s> Owed<'s> {
    /// Nothing owed, in `span`.
    pub fn new(span: &'s mut [u8]) -> Self {
        Self { span, used: 0 }
    }

    /// The records an earlier `Owed` wrote in its first `used` bytes, still owed, and room for
    /// more after them in `span`: what a caller that keeps its span between calls owes into.
    pub fn resume(span: &'s mut [u8], used: usize) -> Self {
        let used = used.min(span.len());
        Self { span, used }
    }

    /// The bytes the records owed take, from the span's first.
    pub fn used(&self) -> usize {
        self.used
    }

    /// Whether nothing is owed.
    pub fn is_empty(&self) -> bool {
        self.used == 0
    }

    /// Forget what is owed, once it was carried.
    pub fn clear(&mut self) {
        self.used = 0;
    }

    /// What is owed, in the order it was written.
    pub fn records(&self) -> OwedRecords<'_> {
        OwedRecords {
            rest: self.span.get(..self.used).unwrap_or(&[]),
        }
    }

    /// Owe the list of `count` entries `write` writes, for `face`: `false`, with nothing
    /// owed, when the span has no room for it or `write` fails.
    fn push_list(
        &mut self,
        face: u64,
        count: usize,
        write: impl FnOnce(&mut SliceSink<'_>) -> bool,
    ) -> bool {
        let Some(room) = self.span.get_mut(self.used..) else {
            return false;
        };
        let Some((head, body)) = room.split_at_mut_checked(LIST_HEAD) else {
            return false;
        };
        let mut prefix = [0u8; VLE_LEN];
        let prefix_len = encode_zint(&mut prefix, count as u64);
        let Some((count_at, entries)) = body.split_at_mut_checked(prefix_len) else {
            return false;
        };
        count_at.copy_from_slice(prefix.get(..prefix_len).unwrap_or(&[]));
        let written = {
            let mut sink = SliceSink::new(entries);
            if !write(&mut sink) {
                return false;
            }
            sink.position()
        };
        let len = prefix_len + written;
        let Ok(len_field) = u32::try_from(len) else {
            return false;
        };
        let mut header = [0u8; LIST_HEAD];
        header[0] = TAG_LIST;
        header[1..9].copy_from_slice(&face.to_le_bytes());
        header[9..13].copy_from_slice(&len_field.to_le_bytes());
        head.copy_from_slice(&header);
        self.used += LIST_HEAD + len;
        true
    }

    /// Owe a dial of `zid` at the locators `locators` keeps: `false`, with nothing owed, when
    /// the span has no room for it.
    fn push_dial<L: KeptLocators>(&mut self, zid: &Zid, locators: &L) -> bool {
        let kept = || (0..).map_while(|at| locators.get(at));
        let Ok(count) = u8::try_from(kept().count()) else {
            return false;
        };
        let body_len = 1 + zid.len() + 1 + kept().map(|l| 2 + l.len()).sum::<usize>();
        let Ok(len_field) = u32::try_from(body_len) else {
            return false;
        };
        let Some(record) = self
            .span
            .get_mut(self.used..)
            .and_then(|room| room.get_mut(..DIAL_HEAD + body_len))
        else {
            return false;
        };
        let mut at = 0;
        let mut put = |bytes: &[u8]| {
            if let Some(slot) = record.get_mut(at..at + bytes.len()) {
                slot.copy_from_slice(bytes);
            }
            at += bytes.len();
        };
        put(&[TAG_DIAL]);
        put(&len_field.to_le_bytes());
        // A zid is at most sixteen bytes.
        put(&[zid.len() as u8]);
        put(zid.as_slice());
        put(&[count]);
        for locator in kept() {
            // A kept locator is no longer than a receiver decodes (`KeptLocators::keep`).
            put(&(locator.len() as u16).to_le_bytes());
            put(locator.as_bytes());
        }
        self.used += DIAL_HEAD + body_len;
        true
    }
}

/// One thing a table owes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OwedRecord<'a> {
    /// A link-state list for `face`, the bytes its encode wrote: what a session sends as the
    /// link-state OAM that carries them.
    List {
        /// The face, by the id the host brought it up under.
        face: u64,
        /// The list's bytes.
        list: &'a [u8],
    },
    /// A node named to dial.
    Dial(NamedDial<'a>),
}

/// A node named to dial, as it stood when it was named: its zid and where it said it can be
/// reached, never nowhere.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NamedDial<'a> {
    zid: &'a [u8],
    locators: &'a [u8],
}

impl<'a> NamedDial<'a> {
    /// The node's zid, as the wire carries it.
    pub fn zid(&self) -> &'a [u8] {
        self.zid
    }

    /// Its locators, in the order it advertised them.
    pub fn locators(&self) -> NamedLocators<'a> {
        NamedLocators {
            rest: self.locators,
        }
    }
}

/// The locators of a [`NamedDial`].
#[derive(Clone, Debug)]
pub struct NamedLocators<'a> {
    rest: &'a [u8],
}

impl<'a> Iterator for NamedLocators<'a> {
    type Item = &'a str;

    fn next(&mut self) -> Option<&'a str> {
        let (len, rest) = self.rest.split_first_chunk::<2>()?;
        let (text, rest) = rest.split_at_checked(usize::from(u16::from_le_bytes(*len)))?;
        self.rest = rest;
        core::str::from_utf8(text).ok()
    }
}

/// The records of an [`Owed`] span.
#[derive(Clone, Debug)]
pub struct OwedRecords<'a> {
    rest: &'a [u8],
}

impl<'a> OwedRecords<'a> {
    /// The records an [`Owed`] wrote in `bytes`, the span's first [`Owed::used`] bytes: what a
    /// caller reads back of a span it kept once it let go of the table.
    pub fn of(bytes: &'a [u8]) -> Self {
        Self { rest: bytes }
    }
}

impl<'a> Iterator for OwedRecords<'a> {
    type Item = OwedRecord<'a>;

    fn next(&mut self) -> Option<OwedRecord<'a>> {
        let (&tag, rest) = self.rest.split_first()?;
        match tag {
            TAG_LIST => {
                let (face, rest) = rest.split_first_chunk::<8>()?;
                let (len, rest) = rest.split_first_chunk::<4>()?;
                let (list, rest) = rest.split_at_checked(u32::from_le_bytes(*len) as usize)?;
                self.rest = rest;
                Some(OwedRecord::List {
                    face: u64::from_le_bytes(*face),
                    list,
                })
            }
            TAG_DIAL => {
                let (len, rest) = rest.split_first_chunk::<4>()?;
                let (body, rest) = rest.split_at_checked(u32::from_le_bytes(*len) as usize)?;
                self.rest = rest;
                let (&zid_len, body) = body.split_first()?;
                let (zid, body) = body.split_at_checked(usize::from(zid_len))?;
                let (_, locators) = body.split_first()?;
                Some(OwedRecord::Dial(NamedDial { zid, locators }))
            }
            _ => None,
        }
    }
}

/// Which fields of a node's entry a list carries: a new link's bootstrap and what is passed on
/// carry each node by its zid, and the session's own entry carries its links where a gateway
/// hears of them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Details {
    Full,
    LinksOnly,
    ZidOnly,
}

impl Details {
    /// Whether the entry carries the zid, and whether it carries the links.
    fn fields(self) -> (bool, bool) {
        match self {
            Details::Full => (true, true),
            Details::LinksOnly => (false, true),
            Details::ZidOnly => (true, false),
        }
    }
}

/// Which of the two orders a node a list changed stands in: the graph's `Changes::new` and
/// `Changes::updated`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Change {
    New,
    Updated,
}

/// The link psids an entry names, whichever arm holds them.
fn link_psids<'e, 'f>(entry: &'e LinkstateView<'f>) -> impl Iterator<Item = u64> + use<'e, 'f> {
    let links = match &entry.options_h {
        LinkstateOptionsH::H { links_weights } => links_weights.first(),
        LinkstateOptionsH::NotH { links } => links,
    };
    links.iter().map(|link| link.psid)
}

/// Write the line of the node `zid` numbered `index` of a graph's text.
fn write_node(out: &mut dyn TextOut, index: usize, zid: &Zid) {
    let _ = write!(out, "    {index} [ label = \"");
    write_zenoh_hex(zid.as_slice(), out);
    out.push_str("\" ]\n");
}

/// Whether `node` links to the row `row`.
fn links_to<L, K: LinkedRows>(node: &NodeRow<L, K>, row: usize) -> bool {
    (0..)
        .map_while(|at| node.links.get(at))
        .any(|linked| linked == row)
}

/// The gossip rules of one node over the rows of `S`. See the module documentation.
pub struct GossipTable<S: GossipStore> {
    store: S,
    /// The roles this node sends topology to.
    target: WhatAmIMatcher,
    /// The roles it dials, and the tie-break under them.
    autoconnect: AutoConnect,
    counts: GossipCounts,
    /// Whether every node's announcement is passed on, with its links and its locators, and
    /// not only a direct neighbour's.
    multihop: bool,
    /// How many rows were let go of: the order a freed row is taken in.
    freed: u64,
    /// How many nodes the list being read changed so far.
    changed: u32,
}

impl<S: GossipStore> GossipTable<S> {
    /// The rules of a node with `self_zid` and role `whatami` in `store`'s rows, under zenoh's
    /// shipped policy. `None` as [`Self::with_policy`] says.
    pub fn new(store: S, self_zid: &[u8], whatami: WhatAmI) -> Option<Self> {
        Self::with_policy(store, self_zid, whatami, GossipPolicy::shipped(whatami))
    }

    /// [`Self::new`] under a policy a config stated. `None` when `self_zid` is not a zid
    /// ([`GossipCore::new`]'s rule), or when the store has no row for the session's own node.
    pub fn with_policy(
        mut store: S,
        self_zid: &[u8],
        whatami: WhatAmI,
        policy: GossipPolicy,
    ) -> Option<Self> {
        let zid = Zid::try_from(self_zid).ok()?;
        for slot in store.nodes_mut().iter_mut() {
            *slot = NodeSlot::Fresh;
        }
        for slot in store.faces_mut().iter_mut() {
            *slot = None;
        }
        // The session's own node starts at sn 1, as the graph seeds it.
        *store.nodes_mut().get_mut(SELF_ROW)? =
            NodeSlot::Held(NodeRow::new(zid, whatami, 1, false));
        Some(Self {
            store,
            target: policy.target,
            autoconnect: AutoConnect::with_strategies(zid, policy.autoconnect, policy.strategies),
            counts: GossipCounts::default(),
            multihop: policy.multihop,
            freed: 0,
            changed: 0,
        })
    }

    /// What the table's bounds refused so far.
    pub fn counts(&self) -> GossipCounts {
        self.counts
    }

    /// How many nodes the table holds, the session's own among them.
    pub fn node_count(&self) -> usize {
        self.held_rows().count()
    }

    /// Where this node can be reached: the locators that ride every entry it sends about itself,
    /// in place of the ones it had, each the text its `Display` writes, written into a locator's
    /// row with nothing of the heap. A locator a row cannot hold is skipped and counted.
    pub fn set_self_locators<D: core::fmt::Display>(
        &mut self,
        locators: impl IntoIterator<Item = D>,
    ) {
        let refused = &mut self.counts.locators_refused;
        if let Some(NodeSlot::Held(node)) = self.store.nodes_mut().get_mut(SELF_ROW) {
            node.locators.clear();
            for locator in locators {
                let mut text = LocatorText::new();
                // A text longer than a row is refused by the write, as `keep` refuses it.
                let written = write!(text, "{locator}").is_ok();
                if !(written && node.locators.keep(&text)) {
                    bump(refused);
                }
            }
        }
    }

    /// The graph the table holds, written into `out` as the text an admin space answers a
    /// `linkstate` query with, as [`GossipCore::graph_text`] writes it. Single hop: the
    /// session's node and the far end of each face, in the order of the faces' ids, each once,
    /// numbered from 0. Multihop: every node, numbered by its row, and an edge between each two
    /// that link to each other, of the cost the graph gives it ([`wz_routing_graph::edge_cost`]),
    /// at the weight of a link that states none, as the table keeps no weight.
    pub fn write_graph(&self, out: &mut dyn TextOut) {
        out.push_str("graph {\n");
        if self.multihop {
            for row in self.held_rows() {
                if let Some(node) = self.node(row) {
                    write_node(out, row, &node.zid);
                }
            }
            for row in self.held_rows() {
                let Some(node) = self.node(row) else {
                    continue;
                };
                for other in (0..).map_while(|at| node.links.get(at)) {
                    let Some(far) = self
                        .node(other)
                        .filter(|far| other > row && links_to(far, row))
                    else {
                        continue;
                    };
                    let cost = wz_routing_graph::edge_cost(
                        &node.zid,
                        &far.zid,
                        wz_routing_graph::LinkEdgeWeight::DEFAULT,
                    );
                    let _ = writeln!(out, "    {row} -- {other} [ label = \"{cost:?}\" ]");
                }
            }
        } else {
            let Some(own) = self.node(SELF_ROW) else {
                out.push_str("}\n");
                return;
            };
            write_node(out, 0, &own.zid);
            let mut index = 1;
            let mut after = None;
            while let Some(at) = self.next_face_after(after) {
                let Some(face) = self.face_row(at) else {
                    break;
                };
                after = Some(face.face);
                let Some(zid) = face.zid else {
                    continue;
                };
                let told = zid == own.zid
                    || self
                        .store
                        .faces()
                        .iter()
                        .flatten()
                        .any(|earlier| earlier.face < face.face && earlier.zid == Some(zid));
                if !told {
                    write_node(out, index, &zid);
                    index += 1;
                }
            }
        }
        out.push_str("}\n");
    }

    /// The slot of the face with the lowest id past `after`, or the lowest of all.
    fn next_face_after(&self, after: Option<u64>) -> Option<usize> {
        self.store
            .faces()
            .iter()
            .enumerate()
            .filter_map(|(at, slot)| slot.as_ref().map(|face| (at, face.face)))
            .filter(|&(_, id)| after.is_none_or(|after| id > after))
            .min_by_key(|&(_, id)| id)
            .map(|(at, _)| at)
    }

    fn node(&self, row: usize) -> Option<&NodeRow<S::Locators, S::Links>> {
        match self.store.nodes().get(row) {
            Some(NodeSlot::Held(node)) => Some(node),
            _ => None,
        }
    }

    fn node_mut(&mut self, row: usize) -> Option<&mut NodeRow<S::Locators, S::Links>> {
        match self.store.nodes_mut().get_mut(row) {
            Some(NodeSlot::Held(node)) => Some(node),
            _ => None,
        }
    }

    fn held_rows(&self) -> impl Iterator<Item = usize> + '_ {
        self.store
            .nodes()
            .iter()
            .enumerate()
            .filter(|(_, slot)| matches!(slot, NodeSlot::Held(_)))
            .map(|(row, _)| row)
    }

    fn row_of(&self, zid: &Zid) -> Option<usize> {
        self.store
            .nodes()
            .iter()
            .position(|slot| matches!(slot, NodeSlot::Held(node) if node.zid == *zid))
    }

    /// The row the next node takes: the one let go of last, or else the first never used.
    fn free_row(&self) -> Option<usize> {
        let nodes = self.store.nodes();
        let freed = nodes
            .iter()
            .enumerate()
            .filter_map(|(row, slot)| match slot {
                NodeSlot::Freed(at) => Some((*at, row)),
                _ => None,
            })
            .max();
        freed.map(|(_, row)| row).or_else(|| {
            nodes
                .iter()
                .position(|slot| matches!(slot, NodeSlot::Fresh))
        })
    }

    fn hold(&mut self, row: usize, node: NodeRow<S::Locators, S::Links>) {
        if let Some(slot) = self.store.nodes_mut().get_mut(row) {
            *slot = NodeSlot::Held(node);
        }
    }

    fn face_row(&self, at: usize) -> Option<&FaceRow<S::Numbers>> {
        self.store.faces().get(at).and_then(Option::as_ref)
    }

    fn face_at(&self, face: u64) -> Option<usize> {
        self.store
            .faces()
            .iter()
            .position(|slot| slot.as_ref().is_some_and(|row| row.face == face))
    }

    fn put_face(&mut self, slot: usize, row: FaceRow<S::Numbers>) {
        if let Some(place) = self.store.faces_mut().get_mut(slot) {
            *place = Some(row);
        }
    }

    /// Whether the table holds a face linked to `zid`: a node whose locators ride its entries,
    /// and whose own entry is passed on.
    fn is_direct_neighbour(&self, zid: &Zid) -> bool {
        self.store
            .faces()
            .iter()
            .flatten()
            .any(|face| face.linked && face.zid == Some(*zid))
    }

    fn gossips_to(&self, whatami: WhatAmI) -> bool {
        self.target.matches(whatami)
    }

    /// A face came up: what [`GossipCore::face_up`] does, its lists owed in `owed`.
    ///
    /// A far end with no node row free is held as a face with no zid is, and counted
    /// ([`GossipCounts::neighbours_refused`]); a face with no face row free is not held, and is
    /// counted the same way.
    pub fn face_up(&mut self, face: u64, who: FaceSeen<'_>, owed: &mut Owed<'_>) {
        if !GossipCore::takes_face_of(who.whatami_wire) {
            return;
        }
        let Some(self_zid) = self.node(SELF_ROW).map(|node| node.zid) else {
            return;
        };
        let whatami = role_of_wire(who.whatami_wire);
        let neighbour = who
            .zid
            .and_then(|bytes| Zid::try_from(bytes).ok())
            .filter(|zid| *zid != self_zid);
        let slot = self
            .face_at(face)
            .or_else(|| self.store.faces().iter().position(Option::is_none));
        let Some(slot) = slot else {
            bump(&mut self.counts.neighbours_refused);
            return;
        };
        let mut row = FaceRow {
            face,
            zid: neighbour,
            linked: false,
            whatami,
            south: false,
            numbers: S::Numbers::default(),
        };
        let Some(neighbour) = neighbour else {
            self.put_face(slot, row);
            return;
        };
        let self_whatami = self
            .node(SELF_ROW)
            .and_then(|node| node.whatami)
            .unwrap_or(WhatAmI::Peer);
        // The far end is a gateway of this node's region when it announced itself south of it,
        // or when the two roles put it there.
        let gateway = region_and_bound_of(self_whatami, whatami, who.remote_bound)
            .is_some_and(|(_, bound)| bound.is_south());
        // Whether the far end is new to the table and not merely a new face: under multihop, a
        // second link to a node already held tells the other links less.
        let was_new = self.row_of(&neighbour).is_none();
        let at = match self.row_of(&neighbour) {
            Some(at) => at,
            None => {
                let Some(at) = self.free_row() else {
                    bump(&mut self.counts.neighbours_refused);
                    self.put_face(slot, row);
                    return;
                };
                // Only single-hop gossip reads the bit off the face; a multihop node's own entry
                // brings it, as a link-state node's does.
                let bit = gateway && !self.multihop;
                self.hold(at, NodeRow::new(neighbour, whatami, 0, bit));
                at
            }
        };
        row.linked = true;
        row.south = gateway;
        self.put_face(slot, row);
        if let Some(own) = self.node_mut(SELF_ROW) {
            own.links.insert(at);
            own.sn += 1;
        }

        for index in 0..self.store.faces().len() {
            let Some((id, zid, linked, south, role)) = self
                .face_row(index)
                .map(|f| (f.face, f.zid, f.linked, f.south, f.whatami))
            else {
                continue;
            };
            if !self.gossips_to(role) {
                continue;
            }
            if id == face {
                // The new link is told every node: under multihop each with its links, and
                // otherwise by its zid, with the session's own links where it leads to a gateway.
                let multihop = self.multihop;
                self.owe_list(owed, id, |table, each| {
                    table.held_rows().all(|row| {
                        let details = if multihop || (row == SELF_ROW && gateway) {
                            Details::Full
                        } else {
                            Details::ZidOnly
                        };
                        each(row, details)
                    })
                });
            } else if zid == Some(neighbour) {
                // Another link to the same node: it learns of this one from the new link's own
                // bootstrap.
                continue;
            } else if linked && (south || self.multihop) {
                // Single hop tells a gateway the new node with the session's links, always; under
                // multihop every link hears it, and of a node already held only the links.
                if was_new || !self.multihop {
                    self.owe_list(owed, id, |_, each| {
                        each(at, Details::ZidOnly) && each(SELF_ROW, Details::LinksOnly)
                    });
                } else {
                    self.owe_list(owed, id, |_, each| each(SELF_ROW, Details::LinksOnly));
                }
            }
        }
    }

    /// A face went down: what [`GossipCore::face_down`] does. Nothing is owed.
    pub fn face_down(&mut self, face: u64) {
        let Some(slot) = self.face_at(face) else {
            return;
        };
        let Some(row) = self.store.faces_mut().get_mut(slot).and_then(Option::take) else {
            return;
        };
        if !row.linked {
            return;
        }
        let gone = row.zid.and_then(|zid| self.row_of(&zid));
        if let Some(own) = self.node_mut(SELF_ROW) {
            if let Some(gone) = gone {
                own.links.remove(gone);
            }
            own.sn += 1;
        }
        self.let_go_of_detached();
    }

    /// Let go of every node no chain of links leads to from the session's own, the rows freed in
    /// the order of their index, so the last of them is the first taken again.
    fn let_go_of_detached(&mut self) {
        for slot in self.store.nodes_mut().iter_mut() {
            if let NodeSlot::Held(node) = slot {
                node.reached = false;
            }
        }
        if let Some(own) = self.node_mut(SELF_ROW) {
            own.reached = true;
        }
        loop {
            let mut grew = false;
            for row in 0..self.store.nodes().len() {
                if !self.node(row).is_some_and(|node| node.reached) {
                    continue;
                }
                let mut at = 0;
                while let Some(target) = self.node(row).and_then(|node| node.links.get(at)) {
                    at += 1;
                    if let Some(node) = self.node_mut(target) {
                        if !node.reached {
                            node.reached = true;
                            grew = true;
                        }
                    }
                }
            }
            if !grew {
                break;
            }
        }
        for row in 0..self.store.nodes().len() {
            if self.node(row).is_none_or(|node| node.reached) {
                continue;
            }
            self.freed += 1;
            let freed = self.freed;
            if let Some(slot) = self.store.nodes_mut().get_mut(row) {
                *slot = NodeSlot::Freed(freed);
            }
            for slot in self.store.nodes_mut().iter_mut() {
                if let NodeSlot::Held(node) = slot {
                    node.links.remove(row);
                }
            }
        }
    }

    /// An OAM arrived on `face`, read where its frame lies: a link-state list is taken in
    /// ([`Self::received`]), and any other OAM is not gossip's.
    pub fn inbound(&mut self, face: u64, oam: &OamView<'_>, owed: &mut Owed<'_>) {
        if let LinkstateOamIn::List(list) = read_linkstate_oam(oam) {
            self.received(face, &list, owed);
        }
    }

    /// `list` arrived on `face`: what [`GossipCore::received`] does, read off the list where it
    /// lies, its lists and dials owed in `owed`. A list from a face that is not linked is
    /// dropped.
    ///
    /// The list is walked twice, and single hop three times: the far end's numbers are
    /// registered, then each entry is taken under the sequence gate, and single hop then gives
    /// each node an entry set that entry's links, so a link naming a node a later entry
    /// introduced resolves. Under multihop an entry's links are taken with it, a node they name
    /// that the table does not hold introduced as the graph introduces it, and the nodes no link
    /// reaches any longer are let go of once the list is read. A number with no room left drops
    /// its entry ([`GossipCounts::entries_refused`]), a node with no row left is not kept
    /// ([`GossipCounts::nodes_refused`]), and a single-hop link to a node the table does not hold
    /// is not kept. A number a list restates resolves, in that whole list, to what it last says.
    pub fn received(&mut self, face: u64, list: &LinkstateListView<'_>, owed: &mut Owed<'_>) {
        let Some(at) = self.face_at(face) else {
            return;
        };
        let Some(Some(row)) = self.store.faces_mut().get_mut(at) else {
            return;
        };
        if !row.linked {
            return;
        }
        for entry in list.link_states.iter() {
            if let Some(bytes) = entry.zid.as_option() {
                if let Ok(zid) = Zid::try_from(bytes.as_slice()) {
                    // A number with no room left is counted with its entry, below.
                    row.numbers.set(entry.psid, zid);
                }
            }
        }

        self.changed = 0;
        for (index, entry) in list.link_states.iter().enumerate() {
            self.take_entry(at, index + 1, &entry);
        }

        if self.multihop {
            self.let_go_of_detached();
        }
        for (index, entry) in list.link_states.iter().enumerate() {
            if self.multihop {
                break;
            }
            let Some(row) = self.store.nodes().iter().position(
                |slot| matches!(slot, NodeSlot::Held(node) if node.links_from == index + 1),
            ) else {
                continue;
            };
            if let Some(node) = self.node_mut(row) {
                node.links.clear();
            }
            for psid in link_psids(&entry) {
                let target = self
                    .face_row(at)
                    .and_then(|face| face.numbers.get(psid))
                    .and_then(|zid| self.row_of(&zid));
                if let (Some(target), Some(node)) = (target, self.node_mut(row)) {
                    node.links.insert(target);
                }
            }
        }

        for kind in [Change::New, Change::Updated] {
            let mut after = 0;
            while let Some((stamp, row)) = self.next_changed(kind, after) {
                after = stamp;
                self.name_to_dial(row, owed);
            }
        }

        for index in 0..self.store.faces().len() {
            let Some((id, target, role)) = self.face_row(index).map(|f| (f.face, f.zid, f.whatami))
            else {
                continue;
            };
            if !self.gossips_to(role) {
                continue;
            }
            let source = id == face;
            let mut count = 0;
            self.passed_on(target, source, &mut |_, _| {
                count += 1;
                true
            });
            if count == 0 {
                continue;
            }
            self.owe_list(owed, id, |table, each| {
                table.passed_on(target, source, each)
            });
        }

        for slot in self.store.nodes_mut().iter_mut() {
            if let NodeSlot::Held(node) = slot {
                node.new_at = 0;
                node.updated_at = 0;
                node.links_from = 0;
            }
        }
    }

    /// Take the entry `index` (counted from 1) of a list read on the face row `face`, under the
    /// sequence gate of the graph's ingest: single hop's, or under multihop the link-state one,
    /// which restates the role and the gateway bit and takes the entry's links with it.
    fn take_entry(&mut self, face: usize, index: usize, entry: &LinkstateView<'_>) {
        let Some(numbers) = self.face_row(face).map(|row| &row.numbers) else {
            return;
        };
        // An entry that states its zid is taken only under the number it registered; one that
        // does not is resolved by the number the face holds.
        let resolved = match entry.zid.as_option() {
            Some(bytes) => match Zid::try_from(bytes.as_slice()) {
                Ok(zid) => (numbers.get(entry.psid) == Some(zid))
                    .then_some(zid)
                    .ok_or(true),
                Err(_) => Err(false),
            },
            None => numbers.get(entry.psid).ok_or(false),
        };
        let names_links = link_psids(entry).any(|psid| numbers.get(psid).is_some());
        let zid = match resolved {
            Ok(zid) => zid,
            Err(refused) => {
                if refused {
                    bump(&mut self.counts.entries_refused);
                }
                return;
            }
        };
        let whatami = match entry.whatami.as_option() {
            None => WhatAmI::Router,
            Some(&wire) => match WhatAmI::try_from(wire) {
                Ok(role) => role,
                Err(()) => return,
            },
        };
        let locators = entry
            .locators
            .as_option()
            .filter(|locators| !locators.is_empty());
        let sn = entry.sn;

        let (row, change) = match self.row_of(&zid) {
            None => {
                let Some(row) = self.free_row() else {
                    bump(&mut self.counts.nodes_refused);
                    return;
                };
                let mut node = NodeRow::new(zid, whatami, sn, entry.g());
                if names_links {
                    node.links_sn = sn;
                }
                self.hold(row, node);
                (row, Change::New)
            }
            Some(row) => {
                let multihop = self.multihop;
                let Some(node) = self.node_mut(row) else {
                    return;
                };
                // The pin's gate, with the graph's one exception single hop has: an entry of the
                // same sn that carries the links no entry of that sn has set yet.
                let completes_hearsay =
                    !multihop && node.sn == sn && names_links && node.links_sn < sn;
                if node.sn > sn || (node.sn == sn && !completes_hearsay) {
                    return;
                }
                let was_placeholder = node.sn == 0;
                node.sn = sn;
                node.links_sn = sn;
                if multihop {
                    node.whatami = Some(whatami);
                    node.gateway = entry.g();
                } else if node.whatami.is_none() {
                    node.whatami = Some(whatami);
                }
                let change = if was_placeholder {
                    Change::New
                } else {
                    Change::Updated
                };
                (row, change)
            }
        };
        if self.multihop {
            self.take_links(face, row, entry);
        }
        self.changed += 1;
        let stamp = self.changed;
        let refused = &mut self.counts.locators_refused;
        if let Some(NodeSlot::Held(node)) = self.store.nodes_mut().get_mut(row) {
            node.links_from = index;
            if let Some(locators) = locators {
                node.locators.clear();
                for locator in locators.iter() {
                    if !node.locators.keep(locator.locator.as_str()) {
                        bump(refused);
                    }
                }
            }
            match change {
                Change::New if node.new_at == 0 => node.new_at = stamp,
                Change::Updated if node.updated_at == 0 => node.updated_at = stamp,
                _ => {}
            }
        }
    }

    /// The links of `entry` as the node of `row`'s, under multihop: each a node the face's
    /// numbers name, and one the table does not hold introduced as a link-state graph introduces
    /// it, with no role and sequence number 0, and made new by the list. A node with no row left
    /// is not linked and is counted.
    fn take_links(&mut self, face: usize, row: usize, entry: &LinkstateView<'_>) {
        if let Some(node) = self.node_mut(row) {
            node.links.clear();
        }
        for psid in link_psids(entry) {
            let Some(zid) = self.face_row(face).and_then(|face| face.numbers.get(psid)) else {
                continue;
            };
            let target = match self.row_of(&zid) {
                Some(target) => target,
                None => {
                    let Some(target) = self.free_row() else {
                        bump(&mut self.counts.nodes_refused);
                        continue;
                    };
                    let mut named = NodeRow::named(zid);
                    self.changed += 1;
                    named.new_at = self.changed;
                    self.hold(target, named);
                    target
                }
            };
            if let Some(node) = self.node_mut(row) {
                node.links.insert(target);
            }
        }
    }

    /// The node the list being read changed next after the stamp `after`, in `kind`'s order.
    fn next_changed(&self, kind: Change, after: u32) -> Option<(u32, usize)> {
        self.store
            .nodes()
            .iter()
            .enumerate()
            .filter_map(|(row, slot)| match slot {
                NodeSlot::Held(node) => {
                    let stamp = match kind {
                        Change::New => node.new_at,
                        Change::Updated => node.updated_at,
                    };
                    (stamp > after).then_some((stamp, row))
                }
                _ => None,
            })
            .min()
    }

    /// Hand `each` the nodes the list being read changed that a face whose far end is `target`
    /// is told of, with the fields each carries, in the order the graph passes them on: those it
    /// made new, then those it updated, never the far end's own. Single hop passes on only the
    /// session's direct neighbours, by their zid; multihop passes on every node, a new one whole
    /// and an updated one by its links, and tells the face the list came on (`source`) only of
    /// the new. `false` as soon as `each` answers it.
    fn passed_on(
        &self,
        target: Option<Zid>,
        source: bool,
        each: &mut dyn FnMut(usize, Details) -> bool,
    ) -> bool {
        for kind in [Change::New, Change::Updated] {
            if self.multihop && source && kind == Change::Updated {
                continue;
            }
            let details = match (self.multihop, kind) {
                (false, _) => Details::ZidOnly,
                (true, Change::New) => Details::Full,
                (true, Change::Updated) => Details::LinksOnly,
            };
            let mut after = 0;
            while let Some((stamp, row)) = self.next_changed(kind, after) {
                after = stamp;
                let Some(zid) = self.node(row).map(|node| node.zid) else {
                    continue;
                };
                if target == Some(zid) || !(self.multihop || self.is_direct_neighbour(&zid)) {
                    continue;
                }
                if !each(row, details) {
                    return false;
                }
            }
        }
        true
    }

    /// Name the node of `row` to dial where the graph's core does: not the session itself, nor a
    /// node it holds a face to, of a role its policy admits, and advertising a locator.
    fn name_to_dial(&mut self, row: usize, owed: &mut Owed<'_>) {
        let Some(node) = self.node(row) else {
            return;
        };
        if row == SELF_ROW
            || self
                .store
                .faces()
                .iter()
                .flatten()
                .any(|face| face.zid == Some(node.zid))
        {
            return;
        }
        let Some(whatami) = node.whatami else {
            return;
        };
        if !self.autoconnect.should_autoconnect(node.zid, whatami) || node.locators.is_empty() {
            return;
        }
        if !owed.push_dial(&node.zid, &node.locators) {
            bump(&mut self.counts.dials_unsent);
        }
    }

    /// Owe for `face` the list whose entries `select` hands its callback, each a row and the
    /// fields it carries. A list the span has no room for is not sent, and is counted.
    fn owe_list(
        &mut self,
        owed: &mut Owed<'_>,
        face: u64,
        select: impl Fn(&Self, &mut dyn FnMut(usize, Details) -> bool) -> bool,
    ) {
        let mut count = 0;
        select(self, &mut |_, _| {
            count += 1;
            true
        });
        let sent = owed.push_list(face, count, |sink| {
            select(self, &mut |row, details| {
                self.write_entry(sink, row, details)
            })
        });
        if !sent {
            bump(&mut self.counts.lists_unsent);
        }
    }

    /// Write the entry of the node of `row` with `details`'s fields into `sink`, as the graph
    /// makes it: numbered by its row, the zid where it is carried, the role, the locators where
    /// the node is the session or a direct neighbour or the policy is multihop, the links where
    /// they are carried, and the gateway bit.
    fn write_entry(&self, sink: &mut SliceSink<'_>, row: usize, details: Details) -> bool {
        let Some(node) = self.node(row) else {
            return false;
        };
        let (want_zid, want_links) = details.fields();
        let carry_locators =
            (self.multihop || row == SELF_ROW || self.is_direct_neighbour(&node.zid))
                && !node.locators.is_empty();
        let zid_bytes = FrameBytes::new(node.zid.as_slice());
        let zid = if want_zid {
            let Some(zid) = Bounded::new(FrameRun::one(&zid_bytes)) else {
                return false;
            };
            Some(zid)
        } else {
            None
        };
        let mut options = if want_zid { OPT_P } else { 0 };
        if node.whatami.is_some() {
            options |= OPT_W;
        }
        if carry_locators {
            options |= OPT_L;
        }
        if node.gateway {
            options |= OPT_G;
        }
        node.locators.with_parts(|locators| {
            node.links.with_parts(|links| {
                let links = if want_links { links } else { &[] };
                let Some(links) = Bounded::new(FrameSlice::new(links)) else {
                    return false;
                };
                let locators = if carry_locators {
                    Bounded::new(FrameSlice::new(locators))
                } else {
                    None
                };
                let parts = LinkstateParts {
                    options,
                    psid: row as u64,
                    sn: node.sn,
                    zid: zid.into(),
                    whatami: node.whatami.map(WhatAmI::to_api).into(),
                    locators: locators.into(),
                    options_h: LinkstateOptionsH::NotH { links },
                };
                parts.encode(sink).is_ok()
            })
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::collections::BTreeMap;
    use alloc::string::{String, ToString};
    use alloc::vec::Vec;
    use alloc::{format, vec};

    use sce_forge_runtime::codec::{SceCursor, VecSink};
    use wz_session_core::linkstate_oam::{try_parse_linkstate_oam, LinkstateOam};
    use wz_session_core::transport_profile::owned::LinkstateListOwned;

    use crate::gossip::{Effects, Outbound};

    const WIRE_ROUTER: u8 = 0;
    const WIRE_PEER: u8 = 1;

    /// Rows enough that no bound of the table is met: the store the parity with the core is read
    /// in.
    type Ample = FixedGossipStore<12, 4, 12>;

    fn zid(n: u8) -> Vec<u8> {
        vec![n; 16]
    }

    fn locator(n: u8) -> String {
        format!("tcp/10.0.0.{n}:7447")
    }

    fn identity(n: u8, wire: u8, remote_bound: Option<Bound>) -> FaceIdentity {
        FaceIdentity {
            zid: Some(zid(n)),
            whatami_wire: Some(wire),
            remote_bound,
        }
    }

    fn table_of<const N: usize, const L: usize, const F: usize>(
        n: u8,
    ) -> GossipTable<FixedGossipStore<N, L, F>> {
        GossipTable::new(FixedGossipStore::new(), &zid(n), WhatAmI::Peer).expect("a zid")
    }

    /// One entry of a list as two readers compare it: every field, the links as a set, since
    /// the graph writes them in the order of a hash.
    #[derive(Debug, PartialEq, Eq)]
    struct Entry {
        options: u8,
        psid: u64,
        sn: u64,
        zid: Option<Vec<u8>>,
        whatami: Option<u8>,
        locators: Option<Vec<String>>,
        links: Vec<u64>,
    }

    fn read(list: &[u8]) -> Vec<Entry> {
        let view = LinkstateListView::decode(&mut SceCursor::new(list)).expect("a list");
        view.link_states
            .iter()
            .map(|entry| {
                let mut links: Vec<u64> = link_psids(&entry).collect();
                links.sort_unstable();
                Entry {
                    options: entry.options,
                    psid: entry.psid,
                    sn: entry.sn,
                    zid: entry.zid.as_option().map(|z| z.as_slice().to_vec()),
                    whatami: entry.whatami.as_option().copied(),
                    locators: entry.locators.as_option().map(|kept| {
                        kept.iter()
                            .map(|l| l.locator.as_str().to_string())
                            .collect()
                    }),
                    links,
                }
            })
            .collect()
    }

    fn list_of(out: &Outbound) -> LinkstateListOwned {
        let LinkstateOam::Decoded(list) = try_parse_linkstate_oam(&out.oam) else {
            panic!("a gossip message is a topology list");
        };
        list
    }

    /// The lists, by face, and the dials, in order, a table owes.
    type Said = (BTreeMap<u64, Vec<Entry>>, Vec<(Vec<u8>, Vec<String>)>);

    fn owed_said(owed: &Owed<'_>) -> Said {
        let mut lists = BTreeMap::new();
        let mut dials = Vec::new();
        for record in owed.records() {
            match record {
                OwedRecord::List { face, list } => {
                    let view =
                        LinkstateListView::decode(&mut SceCursor::new(list)).expect("a list");
                    let mut again = Vec::new();
                    let Ok(()) = view.encode(&mut VecSink::new(&mut again));
                    assert_eq!(again, list, "the codec's own bytes for the list");
                    assert!(lists.insert(face, read(list)).is_none(), "one list a face");
                }
                OwedRecord::Dial(dial) => dials.push((
                    dial.zid().to_vec(),
                    dial.locators().map(str::to_string).collect(),
                )),
            }
        }
        (lists, dials)
    }

    /// A node of a mesh twice: the graph's core and the table, each told the same events.
    struct Twin {
        id: u8,
        wire: u8,
        core: GossipCore,
        table: GossipTable<Ample>,
    }

    /// Twins and the faces between them, every list the cores send delivered to both twins of
    /// the far end, and what the two answer to each event compared.
    struct Twins {
        nodes: Vec<Twin>,
        wires: BTreeMap<(usize, u64), (usize, u64)>,
        next_face: u64,
        compared: usize,
        multihop: bool,
    }

    impl Twins {
        fn new(multihop: bool) -> Self {
            Self {
                nodes: Vec::new(),
                wires: BTreeMap::new(),
                next_face: 0,
                compared: 0,
                multihop,
            }
        }

        fn node(&mut self, id: u8, wire: u8, locators: &[String]) -> usize {
            let whatami = WhatAmI::from_wire(wire).expect("a role");
            let policy = policy_of(whatami, self.multihop);
            let mut core = GossipCore::with_policy(&zid(id), whatami, policy).expect("a zid");
            core.set_self_locators(locators.to_vec());
            let mut table =
                GossipTable::with_policy(Ample::new(), &zid(id), whatami, policy).expect("a zid");
            table.set_self_locators(locators.iter().map(String::as_str));
            self.nodes.push(Twin {
                id,
                wire,
                core,
                table,
            });
            self.nodes.len() - 1
        }

        /// A link between `a` and `b`, each end on a face of its own; `a_bound` is the bound
        /// `a` announces to `b`, and `b_bound` the one `b` announces to `a`.
        fn link(
            &mut self,
            a: usize,
            b: usize,
            a_bound: Option<Bound>,
            b_bound: Option<Bound>,
        ) -> u64 {
            let (fa, fb) = (self.next_face, self.next_face + 1);
            self.next_face += 2;
            self.wires.insert((a, fa), (b, fb));
            self.wires.insert((b, fb), (a, fa));
            let who_b = identity(self.nodes[b].id, self.nodes[b].wire, b_bound);
            let who_a = identity(self.nodes[a].id, self.nodes[a].wire, a_bound);
            let mut queue = self.up(a, fa, &who_b);
            queue.extend(self.up(b, fb, &who_a));
            self.pump(queue);
            fa
        }

        fn up(
            &mut self,
            node: usize,
            face: u64,
            who: &FaceIdentity,
        ) -> Vec<(usize, u64, LinkstateListOwned)> {
            let effects = self.nodes[node].core.face_up(face, who);
            let mut span = vec![0u8; 1 << 16];
            let mut owed = Owed::new(&mut span);
            self.nodes[node].table.face_up(face, who.seen(), &mut owed);
            self.compare(node, effects, &owed)
        }

        /// Both ends of the link `a` holds on `face` go down.
        fn down(&mut self, a: usize, face: u64) {
            let (b, far) = self.wires.remove(&(a, face)).expect("a link");
            self.wires.remove(&(b, far));
            for (node, face) in [(a, face), (b, far)] {
                let twin = &mut self.nodes[node];
                twin.core.face_down(face);
                twin.table.face_down(face);
                let mut core: Vec<Zid> = twin.core.net.node_zids().collect();
                core.sort_unstable();
                let mut table: Vec<Zid> = twin
                    .table
                    .held_rows()
                    .filter_map(|row| twin.table.node(row).map(|n| n.zid))
                    .collect();
                table.sort_unstable();
                assert_eq!(table, core, "node {node} keeps the nodes the core keeps");
            }
        }

        fn compare(
            &mut self,
            node: usize,
            effects: Effects,
            owed: &Owed<'_>,
        ) -> Vec<(usize, u64, LinkstateListOwned)> {
            let mut lists = BTreeMap::new();
            let mut out = Vec::new();
            for sent in effects.sends {
                let list = list_of(&sent);
                assert!(
                    lists
                        .insert(sent.face, read(&list.encode_to_vec()))
                        .is_none(),
                    "one list a face"
                );
                out.push((node, sent.face, list));
            }
            let mut dials: Vec<(Vec<u8>, Vec<String>)> = effects
                .dials
                .into_iter()
                .map(|dial| (dial.zid, dial.locators))
                .collect();
            let (mut owed_lists, mut owed_dials) = owed_said(owed);
            if self.multihop {
                // The two number the nodes an entry introduces in orders of their own, so each
                // number is read as the node it stands for, and the entries and the dials as sets.
                let twin = &self.nodes[node];
                let by_core: BTreeMap<u64, Vec<u8>> = twin
                    .core
                    .net
                    .node_zids()
                    .filter_map(|z| Some((twin.core.net.local_psid_of(&z)?, z.as_slice().to_vec())))
                    .collect();
                let by_table: BTreeMap<u64, Vec<u8>> = twin
                    .table
                    .held_rows()
                    .filter_map(|row| {
                        Some((row as u64, twin.table.node(row)?.zid.as_slice().to_vec()))
                    })
                    .collect();
                lists = named(lists, &by_core);
                owed_lists = named(owed_lists, &by_table);
                dials.sort();
                owed_dials.sort();
            }
            assert_eq!(owed_lists, lists, "node {node}: the lists the core sends");
            assert_eq!(owed_dials, dials, "node {node}: the nodes the core dials");
            assert_eq!(
                self.nodes[node].table.counts(),
                GossipCounts::default(),
                "no bound is met"
            );
            self.compared += 1;
            out
        }

        fn pump(&mut self, mut queue: Vec<(usize, u64, LinkstateListOwned)>) {
            let mut crossed = 0;
            while let Some((from, face, list)) = queue.pop() {
                crossed += 1;
                assert!(crossed < 5000, "the mesh does not settle");
                let Some(&(to, at)) = self.wires.get(&(from, face)) else {
                    continue;
                };
                let bytes = list.encode_to_vec();
                let effects = self.nodes[to].core.received(at, list);
                let mut span = vec![0u8; 1 << 16];
                let mut owed = Owed::new(&mut span);
                let view = LinkstateListView::decode(&mut SceCursor::new(&bytes)).expect("a list");
                self.nodes[to].table.received(at, &view, &mut owed);
                queue.extend(self.compare(to, effects, &owed));
            }
        }
    }

    /// The policy a node of the twins runs: the shipped one, multihop or not.
    fn policy_of(whatami: WhatAmI, multihop: bool) -> GossipPolicy {
        GossipPolicy {
            multihop,
            ..GossipPolicy::shipped(whatami)
        }
    }

    /// `lists` with each number read as the node it stands for in `names` (an entry's own, and
    /// its links'), and each list's entries as a set.
    fn named(
        lists: BTreeMap<u64, Vec<Entry>>,
        names: &BTreeMap<u64, Vec<u8>>,
    ) -> BTreeMap<u64, Vec<Entry>> {
        let name = |psid: u64| names.get(&psid).map_or(0, |zid| u64::from(zid[0]) << 32);
        lists
            .into_iter()
            .map(|(face, entries)| {
                let mut entries: Vec<Entry> = entries
                    .into_iter()
                    .map(|entry| {
                        let mut links: Vec<u64> = entry.links.iter().map(|&l| name(l)).collect();
                        links.sort_unstable();
                        Entry {
                            psid: name(entry.psid),
                            links,
                            ..entry
                        }
                    })
                    .collect();
                entries.sort_by_key(|entry| entry.psid);
                (face, entries)
            })
            .collect()
    }

    /// A seeded mesh of four peers and a router, linked and unlinked in the seed's order, parallel
    /// links among them: how many events the twins compared.
    fn seeded_mesh(seed: u64, multihop: bool) -> usize {
        let mut twins = Twins::new(multihop);
        twins.node(1, WIRE_PEER, &[locator(1)]);
        twins.node(2, WIRE_PEER, &[locator(2), "udp/10.0.1.2:7447".to_string()]);
        twins.node(3, WIRE_PEER, &[]);
        twins.node(4, WIRE_ROUTER, &[locator(4)]);
        twins.node(5, WIRE_PEER, &[locator(5)]);
        let mut held: Vec<(usize, u64)> = Vec::new();
        let mut rng = seed;
        for _ in 0..24 {
            rng = rng
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            let pick = (rng >> 33) as usize;
            if held.is_empty() || pick % 3 != 0 {
                let a = pick % 5;
                let b = (pick / 5) % 5;
                if a != b {
                    let face = twins.link(a, b, None, None);
                    held.push((a, face));
                }
            } else {
                let (a, face) = held.swap_remove((pick / 3) % held.len());
                twins.down(a, face);
            }
        }
        twins.compared
    }

    /// Multihop, the table is held to the core the same way, with each number read as the node it
    /// stands for and the entries of a list and the dials of an event compared as sets: the
    /// nodes an entry introduces take numbers in the order the entry lists them in the table
    /// and in the order of a hash map in the graph. Turned red by any rule of the table that
    /// differs from the graph's multihop gossip: the link-state sequence gate, the role and
    /// gateway bit an update restates, the nodes a link introduces, what a bootstrap, a new link
    /// or a passed-on list carries, whose locators ride, which nodes are let go of.
    #[test]
    fn the_table_answers_what_the_core_answers_in_seeded_multihop_meshes() {
        let seeds = [0x5eed_0001_u64, 0x5eed_0002, 0x5eed_0003, 0x5eed_0004];
        let compared: usize = seeds.iter().map(|&seed| seeded_mesh(seed, true)).sum();
        assert!(
            compared > 100,
            "CONTROL: the meshes carried lists: {compared}"
        );
    }

    /// The table is held to the core it replaces: in meshes of peers and a router linked and
    /// unlinked in seeded orders, parallel links among them, each event answers the same lists on
    /// the same faces (every field, a node by the same number) and names the same nodes to dial,
    /// in the same order, and each node keeps the nodes the core keeps once a link goes down.
    /// Turned red by any rule of the table that differs from the graph's single-hop gossip: the
    /// sequence gate, what a bootstrap or a passed-on list carries, which locators ride, how a
    /// row is numbered, which nodes are let go of.
    #[test]
    fn the_table_answers_what_the_core_answers_in_seeded_meshes() {
        let mut compared = 0;
        for seed in [0x5eed_0001_u64, 0x5eed_0002, 0x5eed_0003, 0x5eed_0004] {
            compared += seeded_mesh(seed, false);
        }
        assert!(
            compared > 100,
            "CONTROL: the meshes carried lists: {compared}"
        );
    }

    /// Where a far end announces itself south, the session's own entry carries its links: to that
    /// gateway in its bootstrap, and in what it is told of each later link. The table writes them
    /// as the core does, a hub's gateway hearing of a peer that comes and goes and comes back.
    /// Turned red by a table that writes the session's links where the core writes none, or
    /// numbers a link otherwise.
    #[test]
    fn the_table_answers_what_the_core_answers_where_a_gateway_hears_links() {
        for multihop in [false, true] {
            assert!(gateway_hears_links(multihop) > 8, "CONTROL: lists crossed");
        }
    }

    /// A hub's gateway hearing of a peer that comes and goes and comes back, and of a router:
    /// how many events the twins compared.
    fn gateway_hears_links(multihop: bool) -> usize {
        let mut twins = Twins::new(multihop);
        let hub = twins.node(1, WIRE_PEER, &[locator(1)]);
        let gateway = twins.node(2, WIRE_PEER, &[locator(2)]);
        let peer = twins.node(3, WIRE_PEER, &[locator(3)]);
        let router = twins.node(4, WIRE_ROUTER, &[locator(4)]);
        twins.link(hub, gateway, None, Some(Bound::South));
        let face = twins.link(peer, hub, None, None);
        twins.link(router, hub, None, None);
        twins.down(peer, face);
        twins.link(hub, peer, None, None);
        twins.compared
    }

    /// The list a hub (zid 1, reachable at `locator(1)`) tells a new face from node 9, once each
    /// of `neighbours` linked to it and told it where it is reachable.
    fn hub_bootstrap(hub_locators: &[String], neighbours: &[u8]) -> Vec<u8> {
        hub_list(hub_locators, neighbours, false)
    }

    /// [`hub_bootstrap`], every node of it multihop or not.
    fn hub_list(hub_locators: &[String], neighbours: &[u8], multihop: bool) -> Vec<u8> {
        let policy = policy_of(WhatAmI::Peer, multihop);
        let core = |n: u8| GossipCore::with_policy(&zid(n), WhatAmI::Peer, policy).expect("a zid");
        let mut hub = core(1);
        hub.set_self_locators(hub_locators.to_vec());
        for (face, &n) in (0u64..).zip(neighbours) {
            let mut peer = core(n);
            peer.set_self_locators(vec![locator(n)]);
            let _ = hub.face_up(face, &identity(n, WIRE_PEER, None));
            for sent in peer.face_up(0, &identity(1, WIRE_PEER, None)).sends {
                let _ = hub.received(face, list_of(&sent));
            }
        }
        let told = hub.face_up(99, &identity(9, WIRE_PEER, None));
        let sent = told
            .sends
            .iter()
            .find(|sent| sent.face == 99)
            .expect("the new face is told");
        list_of(sent).encode_to_vec()
    }

    fn view(list: &[u8]) -> LinkstateListView<'_> {
        LinkstateListView::decode(&mut SceCursor::new(list)).expect("a list")
    }

    fn hub_seen(hub: &[u8]) -> FaceSeen<'_> {
        FaceSeen {
            zid: Some(hub),
            whatami_wire: Some(WIRE_PEER),
            remote_bound: None,
        }
    }

    /// A list that names more nodes than the rows hold, and more numbers than the face keeps:
    /// the entries whose numbers found no room are dropped and counted, the node that found no
    /// row is neither kept nor named to dial and is counted, and the node that found one is kept
    /// and dialled. Turned red by a refusal that is not counted, by a refused node named to dial,
    /// or by a node kept past the rows.
    #[test]
    fn nodes_and_numbers_past_the_rows_are_refused_and_counted() {
        let list = hub_bootstrap(&[locator(1)], &[2, 3, 4]);
        let hub = zid(1);
        let mut table = table_of::<3, 2, 4>(9);
        let mut span = vec![0u8; 4096];
        let mut owed = Owed::new(&mut span);
        table.face_up(5, hub_seen(&hub), &mut owed);
        owed.clear();
        table.received(5, &view(&list), &mut owed);
        // The hub's list: itself, 2, 3, 4 and this node, numbered 0 to 4; the face keeps three.
        assert_eq!(
            table.counts(),
            GossipCounts {
                nodes_refused: 1,
                entries_refused: 2,
                ..GossipCounts::default()
            }
        );
        let (lists, dials) = owed_said(&owed);
        assert!(lists.is_empty(), "nothing is passed on to the hub alone");
        assert_eq!(
            dials,
            [(zid(2), vec![locator(2)])],
            "the kept node is dialled"
        );
        assert_eq!(table.node_count(), 3);
        assert!(
            table.row_of(&Zid::from_slice(&zid(3))).is_none(),
            "3 is not kept"
        );
    }

    /// A face whose far end finds no node row is held as a face with no zid is: it is told
    /// nothing and what it sends is dropped. A face that finds no face row is not held. Each is
    /// counted. Turned red by a refused face that is told a list, or whose list is taken in.
    #[test]
    fn a_far_end_past_the_rows_is_held_unlinked_and_counted() {
        let list = hub_bootstrap(&[locator(1)], &[2]);
        let mut table = table_of::<2, 2, 4>(9);
        let mut span = vec![0u8; 4096];
        let mut owed = Owed::new(&mut span);
        let (two, hub) = (zid(2), zid(1));
        table.face_up(1, hub_seen(&two), &mut owed);
        table.face_up(2, hub_seen(&hub), &mut owed);
        let (lists, _) = owed_said(&owed);
        assert_eq!(
            lists.keys().copied().collect::<Vec<_>>(),
            [1],
            "CONTROL: the face that found a row is told; the other is not"
        );
        assert_eq!(table.counts().neighbours_refused, 1);
        owed.clear();
        table.received(2, &view(&list), &mut owed);
        assert!(owed.is_empty(), "a list from the refused face is dropped");
        assert_eq!(table.node_count(), 2);

        let mut narrow = table_of::<4, 2, 1>(9);
        owed.clear();
        narrow.face_up(1, hub_seen(&two), &mut owed);
        narrow.face_up(2, hub_seen(&hub), &mut owed);
        assert_eq!(narrow.counts().neighbours_refused, 1, "no face row is left");
        assert_eq!(narrow.node_count(), 2);
    }

    /// A locator past a node's locator rows, or longer than a row, is skipped whole and counted,
    /// and the locators kept ride the node's entry: the session's own as it states them, and a
    /// node's as a list tells them. Turned red by a locator cut short, one kept past the rows, or
    /// a refusal not counted.
    #[test]
    fn locators_past_a_row_are_skipped_and_counted() {
        let row = LocatorText::new().capacity();
        let long = format!("tcp/{}:7447", "a".repeat(row));
        let mut table = table_of::<4, 1, 4>(9);
        table.set_self_locators([long.as_str(), locator(9).as_str(), "udp/10.0.0.9:7447"]);
        assert_eq!(
            table.counts().locators_refused,
            2,
            "too long, and past the row"
        );

        let mut span = vec![0u8; 4096];
        let mut owed = Owed::new(&mut span);
        let hub = zid(1);
        table.face_up(5, hub_seen(&hub), &mut owed);
        let (lists, _) = owed_said(&owed);
        let own = lists[&5]
            .iter()
            .find(|entry| entry.psid == 0)
            .and_then(|entry| entry.locators.clone());
        assert_eq!(own, Some(vec![locator(9)]), "the kept locator rides");

        let list = hub_bootstrap(&[locator(1), "udp/10.0.0.1:7447".to_string()], &[]);
        owed.clear();
        table.received(5, &view(&list), &mut owed);
        assert_eq!(
            table.counts().locators_refused,
            3,
            "the hub's second locator"
        );
        let kept = table
            .row_of(&Zid::from_slice(&hub))
            .and_then(|row| table.node(row))
            .and_then(|node| node.locators.get(0).map(str::to_string));
        assert_eq!(kept, Some(locator(1)));
    }

    /// A list or a dial the owed span has no room for is not written, and each is counted; what
    /// the list told is still taken in. Turned red by a record cut short, a refusal not counted,
    /// or a list dropped whole when only its owed answer had no room.
    #[test]
    fn what_the_span_has_no_room_for_is_unsent_and_counted() {
        let hub = zid(1);
        let mut table = table_of::<8, 2, 4>(9);
        let mut tight = [0u8; 8];
        let mut owed = Owed::new(&mut tight);
        table.face_up(5, hub_seen(&hub), &mut owed);
        assert!(owed.is_empty());
        assert_eq!(table.counts().lists_unsent, 1, "the bootstrap");

        let list = hub_bootstrap(&[locator(1)], &[2, 3]);
        let mut none: [u8; 0] = [];
        let mut owed = Owed::new(&mut none);
        table.received(5, &view(&list), &mut owed);
        assert!(owed.is_empty());
        assert_eq!(table.counts().dials_unsent, 2, "2 and 3");
        assert_eq!(table.counts().lists_unsent, 1, "nothing is passed on");
        assert_eq!(table.node_count(), 4, "CONTROL: the list was taken in");
    }

    /// A zid that is none is refused as the core refuses it, under either policy, and a policy
    /// that floods past the next hop is taken. Turned red by a table that refuses a policy the
    /// core runs, or takes a zid the core refuses.
    #[test]
    fn a_table_refuses_the_zid_the_core_refuses_under_either_policy() {
        let store = || FixedGossipStore::<4, 2, 4>::new();
        for multihop in [false, true] {
            let policy = policy_of(WhatAmI::Peer, multihop);
            assert!(GossipTable::with_policy(store(), &[0; 16], WhatAmI::Peer, policy).is_none());
            assert!(GossipCore::with_policy(&[0; 16], WhatAmI::Peer, policy).is_none());
            let table = GossipTable::with_policy(store(), &zid(9), WhatAmI::Peer, policy);
            assert_eq!(table.map(|table| table.multihop), Some(multihop));
        }
    }

    /// Multihop, a list's links name nodes the table holds no row of: each takes a row as it is
    /// named, and one that finds none is counted with the entry that comes for it later, a
    /// number the face has no room for drops its entry, and the node kept is named to dial at
    /// the locators the list carried for it. Turned red by a node introduced past the rows, a
    /// refusal not counted, or a kept node not dialled.
    #[test]
    fn multihop_links_past_the_rows_are_refused_and_counted() {
        // The hub's list: itself, linked to 2, 3 and this node, then 2, 3 and this node, numbered
        // 0 to 3; the face keeps three numbers, and the table has a row for two besides its own.
        let list = hub_list(&[locator(1)], &[2, 3], true);
        let hub = zid(1);
        let policy = policy_of(WhatAmI::Peer, true);
        let mut table = GossipTable::with_policy(
            FixedGossipStore::<3, 2, 4>::new(),
            &zid(9),
            WhatAmI::Peer,
            policy,
        )
        .expect("a zid");
        let mut span = vec![0u8; 4096];
        let mut owed = Owed::new(&mut span);
        table.face_up(5, hub_seen(&hub), &mut owed);
        owed.clear();
        table.received(5, &view(&list), &mut owed);
        assert_eq!(
            table.counts(),
            GossipCounts {
                nodes_refused: 2,
                entries_refused: 1,
                ..GossipCounts::default()
            },
            "the node past the rows, named by the hub's links and by its own entry; this node's \
             own entry, whose number found no room"
        );
        assert_eq!(table.node_count(), 3);
        let (_, dials) = owed_said(&owed);
        let [(dialled, at)] = dials.as_slice() else {
            panic!("one node is dialled: {dials:?}");
        };
        assert!(
            *dialled == zid(2) || *dialled == zid(3),
            "a node the hub linked"
        );
        assert_eq!(*at, vec![locator(dialled[0])]);
        assert!(
            table.row_of(&Zid::from_slice(dialled)).is_some(),
            "it is kept"
        );
    }

    /// The records of a span read back as they were written: a list's face and bytes, a dial's
    /// zid and locators, in order.
    #[test]
    fn owed_records_read_back_as_written() {
        let mut span = vec![0u8; 256];
        let mut owed = Owed::new(&mut span);
        assert!(owed.push_list(7, 0, |_| true));
        let mut kept = FixedLocators::<2>::default();
        assert!(kept.keep("tcp/1.2.3.4:5") && kept.keep("udp/1.2.3.4:5"));
        assert!(owed.push_dial(&Zid::from_slice(&zid(3)), &kept));
        let records: Vec<OwedRecord<'_>> = owed.records().collect();
        assert_eq!(records.len(), 2);
        assert_eq!(
            records[0],
            OwedRecord::List {
                face: 7,
                list: &[0]
            }
        );
        let OwedRecord::Dial(dial) = records[1] else {
            panic!("a dial");
        };
        assert_eq!(dial.zid(), zid(3));
        assert_eq!(
            dial.locators().collect::<Vec<_>>(),
            ["tcp/1.2.3.4:5", "udp/1.2.3.4:5"]
        );
    }

    /// A face comes up, hears a list that names two nodes to dial, and goes down, with every
    /// allocation of the thread refused: the table takes nothing of the heap. Each step answers
    /// `None` where it fails, since a panic under the refusal could not allocate its message.
    /// Turned red, as an aborted test process, by an owned list, an owned message or a vector
    /// anywhere in the three.
    #[test]
    fn a_face_comes_and_goes_with_the_heap_refusing() {
        // Single hop: the bootstrap and two dials. Multihop: those, and the two nodes the list
        // introduced passed back on the face it came on.
        for (multihop, expected) in [(false, (3, 2, 1)), (true, (4, 2, 1))] {
            assert_eq!(
                heap_refusing(multihop),
                Some(expected),
                "multihop {multihop}: only the session's own node once the hub left"
            );
        }
    }

    /// What `a_face_comes_and_goes_with_the_heap_refusing` reads: the records owed, the dials
    /// among them and the nodes held once the face went down.
    fn heap_refusing(multihop: bool) -> Option<(usize, usize, usize)> {
        let list = hub_list(&[locator(1)], &[2, 3], multihop);
        let hub = zid(1);
        let mut span = vec![0u8; 4096];
        let policy = policy_of(WhatAmI::Peer, multihop);
        let mut table = GossipTable::with_policy(
            FixedGossipStore::<12, 4, 12>::new(),
            &zid(9),
            WhatAmI::Peer,
            policy,
        )
        .expect("a zid");
        table.set_self_locators([locator(9).as_str()]);
        crate::test_heap::refused(|| {
            let mut owed = Owed::new(&mut span);
            table.face_up(5, hub_seen(&hub), &mut owed);
            let view = LinkstateListView::decode(&mut SceCursor::new(&list)).ok()?;
            table.received(5, &view, &mut owed);
            let records = owed.records().count();
            let dials = owed
                .records()
                .filter(|record| matches!(record, OwedRecord::Dial(_)))
                .count();
            table.face_down(5);
            Some((records, dials, table.node_count()))
        })
    }

    /// A table over rows a host holds answers what one over the fixed store answers, row for row,
    /// and holds no node row past `NODES` however many its container holds; a container of no
    /// node row has none for the session's own node, and no table is made over it. Turned red by
    /// a held store that reads its container's rows past `NODES` (a node kept that the fixed
    /// store refuses), or one that hands the table other rows than its own.
    #[test]
    fn a_held_store_answers_what_the_fixed_store_answers() {
        let list = hub_bootstrap(&[locator(1)], &[2, 3, 4]);
        let hub = zid(1);
        let policy = policy_of(WhatAmI::Peer, false);
        let mut fixed = GossipTable::with_policy(
            FixedGossipStore::<4, 2, 3>::new(),
            &zid(9),
            WhatAmI::Peer,
            policy,
        )
        .expect("a zid");
        // Two node rows more than `NODES`, which the table must not take.
        let nodes: Vec<NodeSlotOf<4, 2>> = (0..6).map(|_| NodeSlot::Fresh).collect();
        let faces: Vec<FaceSlotOf<4>> = (0..3).map(|_| None).collect();
        let mut held = GossipTable::with_policy(
            HeldGossipStore::<_, _, 4, 2>::new(nodes, faces),
            &zid(9),
            WhatAmI::Peer,
            policy,
        )
        .expect("a zid");
        fn said(table: &mut dyn FnMut(&mut Owed<'_>)) -> Vec<u8> {
            let mut span = vec![0u8; 4096];
            let used = {
                let mut owed = Owed::new(&mut span);
                table(&mut owed);
                owed.used()
            };
            span.truncate(used);
            span
        }
        let up_fixed = said(&mut |owed| fixed.face_up(5, hub_seen(&hub), owed));
        let up_held = said(&mut |owed| held.face_up(5, hub_seen(&hub), owed));
        assert!(!up_fixed.is_empty(), "CONTROL: the hub is told the session");
        assert_eq!(up_held, up_fixed);
        let heard_fixed = said(&mut |owed| fixed.received(5, &view(&list), owed));
        let heard_held = said(&mut |owed| held.received(5, &view(&list), owed));
        assert_eq!(heard_held, heard_fixed);
        assert_eq!(held.counts(), fixed.counts());
        assert_eq!(
            fixed.counts().nodes_refused,
            1,
            "CONTROL: the rows refuse a node"
        );
        assert_eq!(held.node_count(), fixed.node_count());

        let none: Vec<NodeSlotOf<4, 2>> = Vec::new();
        let faces: Vec<FaceSlotOf<4>> = (0..3).map(|_| None).collect();
        assert!(
            GossipTable::with_policy(
                HeldGossipStore::<_, _, 4, 2>::new(none, faces),
                &zid(9),
                WhatAmI::Peer,
                policy,
            )
            .is_none(),
            "no row for the session's own node"
        );
    }

    /// The graph's text of a single-hop table is the core's, character for character: the
    /// session's node and each face's far end in the order of the faces' ids, a node two faces
    /// reach written once. Turned red by faces written in the order of their slots, by a far end
    /// written twice, or by a label that is not the zid's zenoh text.
    #[test]
    fn a_single_hop_graph_reads_as_the_cores() {
        let mut core = GossipCore::new(&zid(1), WhatAmI::Peer).expect("a zid");
        let mut table = table_of::<6, 2, 4>(1);
        let mut span = vec![0u8; 4096];
        // Slots fill in the order the faces come; ids are not in that order.
        for (face, n) in [(9, 3), (2, 2), (5, 3), (7, 4)] {
            let _ = core.face_up(face, &identity(n, WIRE_PEER, None));
            table.face_up(
                face,
                identity(n, WIRE_PEER, None).seen(),
                &mut Owed::new(&mut span),
            );
        }
        let mut text = String::new();
        table.write_graph(&mut text);
        assert_eq!(text, core.graph_text());
        assert_eq!(text.matches("label").count(), 4, "{text}");
    }

    /// A multihop table writes each node once and an edge between each two that link to each
    /// other, costed as the graph costs it: the same labels and the same edges as the core's
    /// graph, whose numbers for the nodes are its own. Turned red by an edge written for a link
    /// only one end states, by an edge written twice, or by a cost that is not the graph's.
    #[test]
    fn a_multihop_graph_holds_the_cores_nodes_and_edges() {
        let policy = policy_of(WhatAmI::Peer, true);
        let list = hub_list(&[locator(1)], &[2, 3], true);
        let hub = zid(1);
        let mut core = GossipCore::with_policy(&zid(9), WhatAmI::Peer, policy).expect("a zid");
        let mut table =
            GossipTable::with_policy(Ample::new(), &zid(9), WhatAmI::Peer, policy).expect("a zid");
        let mut span = vec![0u8; 8192];
        let _ = core.face_up(5, &identity(1, WIRE_PEER, None));
        table.face_up(5, hub_seen(&hub), &mut Owed::new(&mut span));
        let owned = LinkstateListOwned::decode(&mut SceCursor::new(&list)).expect("a list");
        let _ = core.received(5, owned);
        table.received(5, &view(&list), &mut Owed::new(&mut span));
        // Each line without its numbers: a node's label, or an edge's cost.
        let shape = |text: &str| {
            let mut lines: Vec<String> = text
                .lines()
                .filter_map(|line| line.split_once("label").map(|(_, rest)| rest.to_string()))
                .collect();
            lines.sort_unstable();
            lines
        };
        let mut text = String::new();
        table.write_graph(&mut text);
        let ours = shape(&text);
        assert_eq!(ours, shape(&core.graph_text()));
        assert_eq!(
            text.matches(" -- ").count(),
            3,
            "the hub to each and to this node: {text}"
        );
        let cost = wz_routing_graph::edge_cost(
            &Zid::from_slice(&zid(1)),
            &Zid::from_slice(&zid(9)),
            wz_routing_graph::LinkEdgeWeight::DEFAULT,
        );
        assert!(
            text.contains(&format!("[ label = \"{cost:?}\" ]")),
            "{text}"
        );
    }

    /// A span kept between calls is owed into again where its records end, and its records are
    /// read back from its bytes alone. Turned red by a `resume` that writes over what was owed,
    /// or by a `used` that is not where the records end.
    #[test]
    fn a_resumed_span_owes_after_its_records() {
        let mut span = vec![0u8; 256];
        let first = {
            let mut owed = Owed::new(&mut span);
            assert!(owed.push_list(7, 0, |_| true));
            owed.used()
        };
        let mut kept = FixedLocators::<1>::default();
        assert!(kept.keep("tcp/1.2.3.4:5"));
        let used = {
            let mut owed = Owed::resume(&mut span, first);
            assert!(owed.push_dial(&Zid::from_slice(&zid(3)), &kept));
            owed.used()
        };
        assert!(used > first);
        let records: Vec<OwedRecord<'_>> =
            OwedRecords::of(span.get(..used).expect("within")).collect();
        assert_eq!(records.len(), 2, "{records:?}");
        assert_eq!(
            records[0],
            OwedRecord::List {
                face: 7,
                list: &[0]
            }
        );
        assert!(matches!(records[1], OwedRecord::Dial(dial) if dial.zid() == zid(3)));
        // A record count past the span is held to the span.
        assert_eq!(Owed::resume(&mut span, 999).used(), 256);
    }

    /// An entry with every field at its longest fits the bound the owed span is sized by: the
    /// longest sequence number, a zid of sixteen bytes, every locator row full and a link to every
    /// row, numbered by the highest row. Turned red by a bound that leaves out a field, or counts
    /// a vle short.
    #[test]
    fn the_longest_entry_fits_its_bound() {
        fn longest<const NODES: usize, const LOCATORS: usize>() -> (usize, usize) {
            let text = "x".repeat(LOCATOR_BYTES);
            let zid = [0xab; ZID_BYTES];
            let zid_bytes = FrameBytes::new(&zid);
            let locators: Vec<LocatorParts<'_>> = (0..LOCATORS)
                .map(|_| LocatorParts {
                    locator: Bounded::new(FrameText::new(&text)).expect("a row's text"),
                })
                .collect();
            let links: Vec<LinkstateLinkParts> = (0..NODES)
                .map(|_| LinkstateLinkParts {
                    psid: (NODES - 1) as u64,
                })
                .collect();
            let parts = LinkstateParts {
                options: OPT_P | OPT_W | OPT_L | OPT_G,
                psid: (NODES - 1) as u64,
                sn: u64::MAX,
                zid: Some(Bounded::new(FrameRun::one(&zid_bytes)).expect("a zid")).into(),
                whatami: Some(WhatAmI::Router.to_api()).into(),
                locators: Some(Bounded::new(FrameSlice::new(&locators)).expect("locators")).into(),
                options_h: LinkstateOptionsH::NotH {
                    links: Bounded::new(FrameSlice::new(&links)).expect("links"),
                },
            };
            let mut buffer = vec![0u8; 1 << 20];
            let mut sink = SliceSink::new(&mut buffer);
            assert!(parts.encode(&mut sink).is_ok());
            (sink.position(), longest_entry_bytes(NODES, LOCATORS))
        }
        for (written, bound) in [longest::<17, 4>(), longest::<1, 0>(), longest::<300, 2>()] {
            assert!(written <= bound, "{written} bytes past the bound {bound}");
        }
        assert!(owed_span_bytes(17, 4) >= 2 * (LIST_HEAD + 17 * longest_entry_bytes(17, 4)));
    }
}
