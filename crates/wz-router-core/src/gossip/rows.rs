// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A peer's gossip held in rows: the rules of the module above, single hop or multihop as its
//! policy states, over a table whose rows a store holds (`docs/design/gossip-fixed-rows.md`).
//!
//! [`GossipTable`] is told that a face came up, went down, or that a list arrived, and answers the
//! faces to tell and the nodes to dial. A list arrives as the view a record read where its frame
//! lies ([`LinkstateListView`]) and is walked entry by entry. What a face is to be told is kept in
//! its own row ([`FaceDebt`]): which fields of which nodes' entries. It is written as one list when
//! the face can take it ([`GossipTable::tell`]), from the table as it then stands, so what a face
//! that takes nothing is owed grows with no list and costs no other face its own. Each node named
//! to dial is written into bytes the caller holds ([`Owed`]), its zid and the locators it had when
//! it was named, for the caller to dial once it lets go of whatever it held the table under.
//!
//! The rows are a store's ([`GossipStore`]): [`FixedGossipStore`] and [`HeldGossipStore`] hold a
//! fixed number of nodes, locators and faces, as a build that fixes what its peers add holds them,
//! with nothing taken of the heap, and what does not fit is not kept and is counted
//! ([`GossipCounts`]), each bound its own count; [`GrowingGossipStore`] holds as many as the peers
//! add, as a build that grows with its peers holds them, and refuses none. The rules are one body
//! over either: a row is taken, numbered and let go of the same way in both.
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

use sce_forge_runtime::codec::{
    Bounded, FrameBytes, FrameRun, FrameSlice, FrameText, FrameTextRun, SliceSink,
};
use wz_codecs::declare::{DeclareView, DeclareViewVariant};
use wz_codecs::linkstate::{LinkstateOptionsH, LinkstateParts, LinkstateView};
use wz_codecs::linkstate_link::LinkstateLinkParts;
use wz_codecs::linkstate_list::LinkstateListView;
use wz_codecs::locator::{LocatorParts, MAX_DECODED_LOCATOR_LEN};
use wz_codecs::oam::OamView;
use wz_codecs::vle::{encode_zint, VLE_LEN};
use wz_routing_graph::{AutoConnect, WhatAmI, Zid};
use wz_session_core::extbound::{region_and_bound_of, Bound};
use wz_session_core::linkstate_oam::{read_linkstate_oam, LinkstateOamIn};
use wz_session_core::locator_directory::{LocatorText, LOCATOR_TEXT_BYTES};
use wz_session_core::text_out::TextOut;
use wz_session_core::zid_hex::write_zenoh_hex;

use alloc::string::String;
use alloc::vec::Vec;

use super::{role_of_wire, takes_face_of, FaceIdentity, GossipPolicy, WhatAmIMatcher};
use crate::gateway_handover::{Asked, Handover};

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
    /// Lists not sent: longer than the whole owed span.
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

/// What a face is still to be told: which fields ([`Details`]) of the entry of which node rows.
pub trait FaceDebt: Default {
    /// `fields` of the entry of the node of `row` are owed, beside those owed already. A store
    /// keeps room for every row it holds, so none is refused.
    fn owe(&mut self, row: usize, fields: u8);
    /// The fields owed of the entry of the node of `row`; 0 for none.
    fn owed(&self, row: usize) -> u8;
    /// Nothing is owed of the node of `row`.
    fn settle(&mut self, row: usize);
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
/// whether that far end is a node the table links to, whether it told a list, its role, whether it
/// announced itself south of this node, its numbers for the nodes, and what it is still to be told.
pub struct GossipFaceRow<M, D> {
    face: u64,
    zid: Option<Zid>,
    linked: bool,
    told: bool,
    whatami: WhatAmI,
    south: bool,
    numbers: M,
    debt: D,
    /// Whether `debt` owes anything: what `GossipTable::owing` counts.
    owes: bool,
    /// Where the face stands in a handing over to a new gateway.
    handover: Handover,
    /// Whether the lists the face is told leave the session's links out, as one of them is to a new
    /// gateway that does not hold what the session declares yet.
    links_wait: bool,
    /// Whether a list the face took holds the session's entry without the links it left out.
    links_missed: bool,
}

/// Where a table's rows are held: its node rows (the first the session's own) and its face rows.
pub trait GossipStore {
    /// The locators of a node row.
    type Locators: KeptLocators;
    /// The links of a node row.
    type Links: LinkedRows;
    /// The numbers of a face row.
    type Numbers: FaceNumbers;
    /// What a face row is still to be told.
    type Debt: FaceDebt;
    /// The node rows.
    fn nodes(&self) -> &[NodeSlot<Self::Locators, Self::Links>];
    /// The node rows, to change.
    fn nodes_mut(&mut self) -> &mut [NodeSlot<Self::Locators, Self::Links>];
    /// The face rows.
    fn faces(&self) -> &[Option<GossipFaceRow<Self::Numbers, Self::Debt>>];
    /// The face rows, to change.
    fn faces_mut(&mut self) -> &mut [Option<GossipFaceRow<Self::Numbers, Self::Debt>>];
    /// One more node row, never used, after the rows held, where the store grows with what the
    /// peers add: whether it added one. A store of a fixed number of rows adds none.
    fn grow_nodes(&mut self) -> bool {
        false
    }
    /// One more face row, free, after the rows held, as [`Self::grow_nodes`] adds a node row.
    fn grow_faces(&mut self) -> bool {
        false
    }
}

/// A node row of the shapes [`FixedGossipStore`] and [`HeldGossipStore`] hold: links to up to
/// `NODES` rows and `LOCATORS` locator rows.
pub type NodeSlotOf<const NODES: usize, const LOCATORS: usize> =
    NodeSlot<FixedLocators<LOCATORS>, FixedLinks<NODES>>;

/// A face row of the shape [`FixedGossipStore`] and [`HeldGossipStore`] hold: numbers for up to
/// `NODES` nodes.
pub type FaceSlotOf<const NODES: usize> =
    Option<GossipFaceRow<FixedNumbers<NODES>, FixedDebt<NODES>>>;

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
        let texts: [FrameText<'_>; N] =
            core::array::from_fn(|at| FrameText::new(self.get(at).unwrap_or("")));
        let parts: [LocatorParts<'_>; N] = core::array::from_fn(|at| LocatorParts {
            // A kept locator is no longer than a receiver decodes (`keep`), which is within the
            // codec's bound, so the text is never the empty one.
            locator: texts
                .get(at)
                .and_then(|text| Bounded::new(FrameTextRun::one(text)))
                .unwrap_or_else(Bounded::empty),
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

/// The debt of a face row of [`FixedGossipStore`]: a byte of fields for each of the store's node
/// rows.
pub struct FixedDebt<const N: usize> {
    fields: [u8; N],
}

impl<const N: usize> Default for FixedDebt<N> {
    fn default() -> Self {
        Self { fields: [0; N] }
    }
}

impl<const N: usize> FaceDebt for FixedDebt<N> {
    fn owe(&mut self, row: usize, fields: u8) {
        if let Some(owed) = self.fields.get_mut(row) {
            *owed |= fields;
        }
    }

    fn owed(&self, row: usize) -> u8 {
        self.fields.get(row).copied().unwrap_or(0)
    }

    fn settle(&mut self, row: usize) {
        if let Some(owed) = self.fields.get_mut(row) {
            *owed = 0;
        }
    }
}

/// A store of a fixed number of rows: `NODES` node rows, the session's own among them, each
/// keeping `LOCATORS` locators, and `FACES` face rows, each keeping as many numbers as there are
/// node rows. Nothing past them is held.
pub struct FixedGossipStore<const NODES: usize, const LOCATORS: usize, const FACES: usize> {
    nodes: [NodeSlot<FixedLocators<LOCATORS>, FixedLinks<NODES>>; NODES],
    faces: [FaceSlotOf<NODES>; FACES],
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
    type Debt = FixedDebt<NODES>;

    fn nodes(&self) -> &[NodeSlot<Self::Locators, Self::Links>] {
        &self.nodes
    }

    fn nodes_mut(&mut self) -> &mut [NodeSlot<Self::Locators, Self::Links>] {
        &mut self.nodes
    }

    fn faces(&self) -> &[Option<GossipFaceRow<Self::Numbers, Self::Debt>>] {
        &self.faces
    }

    fn faces_mut(&mut self) -> &mut [Option<GossipFaceRow<Self::Numbers, Self::Debt>>] {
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
    type Debt = FixedDebt<NODES>;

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

    fn faces(&self) -> &[Option<GossipFaceRow<Self::Numbers, Self::Debt>>] {
        &self.faces
    }

    fn faces_mut(&mut self) -> &mut [Option<GossipFaceRow<Self::Numbers, Self::Debt>>] {
        &mut self.faces
    }
}

/// A node row of [`GrowingGossipStore`].
pub type GrownNodeSlot = NodeSlot<GrownLocators, GrownLinks>;

/// A face row of [`GrowingGossipStore`].
pub type GrownFaceSlot = Option<GossipFaceRow<GrownNumbers, GrownDebt>>;

/// The locators of a node row of [`GrowingGossipStore`]: as many as the node states, each held to
/// the length a locator row of the fixed stores holds, so a node keeps the same locators in either.
#[derive(Default)]
pub struct GrownLocators {
    kept: Vec<String>,
}

impl KeptLocators for GrownLocators {
    fn clear(&mut self) {
        self.kept.clear();
    }

    fn keep(&mut self, locator: &str) -> bool {
        if locator.len() > LOCATOR_BYTES {
            return false;
        }
        self.kept.push(String::from(locator));
        true
    }

    fn get(&self, at: usize) -> Option<&str> {
        self.kept.get(at).map(String::as_str)
    }

    fn with_parts<R>(&self, f: impl FnOnce(&[LocatorParts<'_>]) -> R) -> R {
        let texts: Vec<FrameText<'_>> = self
            .kept
            .iter()
            .map(|kept| FrameText::new(kept.as_str()))
            .collect();
        let parts: Vec<LocatorParts<'_>> = texts
            .iter()
            .map(|locator| LocatorParts {
                // A kept locator is no longer than a receiver decodes (`keep`), which is within
                // the codec's bound, so the text is never the empty one.
                locator: Bounded::new(FrameTextRun::one(locator)).unwrap_or_else(Bounded::empty),
            })
            .collect();
        f(&parts)
    }
}

/// The links of a node row of [`GrowingGossipStore`]: to as many rows as it holds.
#[derive(Default)]
pub struct GrownLinks {
    rows: Vec<usize>,
}

impl LinkedRows for GrownLinks {
    fn insert(&mut self, row: usize) {
        if !self.rows.contains(&row) {
            self.rows.push(row);
        }
    }

    fn remove(&mut self, row: usize) {
        self.rows.retain(|&held| held != row);
    }

    fn clear(&mut self) {
        self.rows.clear();
    }

    fn get(&self, at: usize) -> Option<usize> {
        self.rows.get(at).copied()
    }

    fn with_parts<R>(&self, f: impl FnOnce(&[LinkstateLinkParts]) -> R) -> R {
        let parts: Vec<LinkstateLinkParts> = self
            .rows
            .iter()
            .map(|&row| LinkstateLinkParts { psid: row as u64 })
            .collect();
        f(&parts)
    }
}

/// The numbers of a face row of [`GrowingGossipStore`]: as many as the far end names.
#[derive(Default)]
pub struct GrownNumbers {
    known: Vec<(u64, Zid)>,
}

impl FaceNumbers for GrownNumbers {
    fn set(&mut self, psid: u64, zid: Zid) -> bool {
        match self.known.iter_mut().find(|(held, _)| *held == psid) {
            Some((_, stands_for)) => *stands_for = zid,
            None => self.known.push((psid, zid)),
        }
        true
    }

    fn get(&self, psid: u64) -> Option<Zid> {
        self.known
            .iter()
            .find(|(held, _)| *held == psid)
            .map(|&(_, zid)| zid)
    }
}

/// The debt of a face row of [`GrowingGossipStore`]: a byte of fields for each row up to the last
/// it was ever owed.
#[derive(Default)]
pub struct GrownDebt {
    fields: Vec<u8>,
}

impl FaceDebt for GrownDebt {
    fn owe(&mut self, row: usize, fields: u8) {
        if self.fields.len() <= row {
            self.fields.resize(row + 1, 0);
        }
        if let Some(owed) = self.fields.get_mut(row) {
            *owed |= fields;
        }
    }

    fn owed(&self, row: usize) -> u8 {
        self.fields.get(row).copied().unwrap_or(0)
    }

    fn settle(&mut self, row: usize) {
        if let Some(owed) = self.fields.get_mut(row) {
            *owed = 0;
        }
    }
}

/// A store that grows with what the peers add, as a build that grows with its peers holds its
/// gossip: a node row and a face row are added when none is free, and a node's locators, links and
/// numbers are as many as it states. Nothing is refused for want of a row. The rows it adds are
/// numbered after the ones it holds, as a fixed store numbers its next unused row, so a table over
/// either numbers its nodes alike.
#[derive(Default)]
pub struct GrowingGossipStore {
    nodes: Vec<GrownNodeSlot>,
    faces: Vec<GrownFaceSlot>,
}

impl GrowingGossipStore {
    /// A store of no row, which grows as the table takes them.
    pub fn new() -> Self {
        Self::default()
    }
}

impl GossipStore for GrowingGossipStore {
    type Locators = GrownLocators;
    type Links = GrownLinks;
    type Numbers = GrownNumbers;
    type Debt = GrownDebt;

    fn nodes(&self) -> &[NodeSlot<Self::Locators, Self::Links>] {
        &self.nodes
    }

    fn nodes_mut(&mut self) -> &mut [NodeSlot<Self::Locators, Self::Links>] {
        &mut self.nodes
    }

    fn faces(&self) -> &[Option<GossipFaceRow<Self::Numbers, Self::Debt>>] {
        &self.faces
    }

    fn faces_mut(&mut self) -> &mut [Option<GossipFaceRow<Self::Numbers, Self::Debt>>] {
        &mut self.faces
    }

    fn grow_nodes(&mut self) -> bool {
        self.nodes.push(NodeSlot::Fresh);
        true
    }

    fn grow_faces(&mut self) -> bool {
        self.faces.push(None);
        true
    }
}

/// A dial's record before its body: the body's length.
const DIAL_HEAD: usize = 4;

/// The most bytes a vle writes of a number below 2^16: a row's number, and a count of rows or of
/// locators.
const ROW_VLE: usize = 3;
/// The longest zid an entry carries.
const ZID_BYTES: usize = 16;
/// The longest locator a locator row keeps (`KeptLocators::keep`): the shorter of the longest a
/// locator decodes to and the row's own text.
const LOCATOR_BYTES: usize = if MAX_DECODED_LOCATOR_LEN < LOCATOR_TEXT_BYTES {
    MAX_DECODED_LOCATOR_LEN
} else {
    LOCATOR_TEXT_BYTES
};

/// The most bytes one node's entry takes in a list a table of `nodes` node rows, each keeping
/// `locators` locators, writes: every field carried, the sequence number at its longest, each
/// locator at its longest and a link to every row.
pub const fn longest_entry_bytes(nodes: usize, locators: usize) -> usize {
    entry_bytes(nodes, locators, ROW_VLE)
}

/// [`longest_entry_bytes`] with a row's number and a count each taking `row_vle` bytes.
const fn entry_bytes(nodes: usize, locators: usize, row_vle: usize) -> usize {
    // The options byte, the number, the sequence number, the zid behind its length, the role.
    let head = 1 + row_vle + VLE_LEN + 1 + ZID_BYTES + 1;
    // A locator's length is below 2^14, two bytes of vle.
    let locators = row_vle + locators * (2 + LOCATOR_BYTES);
    let links = row_vle + nodes * row_vle;
    head + locators + links
}

/// The bytes of the span a table of `nodes` node rows, each keeping `locators` locators, is lent
/// ([`Owed`]): a dial of every node, and beside them one list of every node with every field. A
/// dial past it is not made and is counted ([`GossipCounts::dials_unsent`]).
pub const fn owed_span_bytes(nodes: usize, locators: usize) -> usize {
    let dial = DIAL_HEAD + 1 + ZID_BYTES + 1 + locators * (2 + LOCATOR_BYTES);
    nodes * dial + VLE_LEN + nodes * longest_entry_bytes(nodes, locators)
}

/// The bytes a list's entries are first given where the owed bytes grow, for each entry: a list
/// that needs more is written again into twice the room, up to the most it can take.
const GROWN_ENTRY_GUESS: usize = 64;

/// The nodes a table named to dial, read back in the order they were written ([`Self::dials`]), and
/// the room after them, where a list is written to be sent ([`GossipTable::tell`]). They are
/// written into a span the caller lends, of a fixed length, where a dial with no room left is not
/// owed and is counted ([`Self::new`]); or into bytes that grow to hold every one
/// ([`Self::growing`]).
pub struct Owed<'s> {
    room: Room<'s>,
    used: usize,
}

/// Where an [`Owed`] writes its records.
enum Room<'s> {
    /// A span of a fixed length.
    Lent(&'s mut [u8]),
    /// Bytes that grow to hold each record, as long as the records they hold.
    Grown(&'s mut Vec<u8>),
}

impl<'s> Owed<'s> {
    /// No dial, in `span`.
    pub fn new(span: &'s mut [u8]) -> Self {
        Self {
            room: Room::Lent(span),
            used: 0,
        }
    }

    /// The dials an earlier `Owed` wrote in its first `used` bytes, still owed, and room for
    /// more after them in `span`: what a caller that keeps its span between calls owes into.
    fn resume(span: &'s mut [u8], used: usize) -> Self {
        let used = used.min(span.len());
        Self {
            room: Room::Lent(span),
            used,
        }
    }

    /// The dials `bytes` holds, still owed, and the ones owed after them, `bytes` growing to
    /// hold each: nothing is unsent for want of room. `bytes` holds the dials alone once the
    /// `Owed` is let go of.
    pub fn growing(bytes: &'s mut Vec<u8>) -> Self {
        let used = bytes.len();
        Self {
            room: Room::Grown(bytes),
            used,
        }
    }

    /// The bytes the dials owed take, from the span's first.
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
        self.settle();
    }

    /// The dials owed, in the order they were written.
    pub fn dials(&self) -> OwedDials<'_> {
        let bytes: &[u8] = match &self.room {
            Room::Lent(span) => span,
            Room::Grown(bytes) => bytes,
        };
        OwedDials {
            rest: bytes.get(..self.used).unwrap_or(&[]),
        }
    }

    /// The room after the dials owed: the rest of a lent span, or at least `at_least` bytes of
    /// grown ones.
    fn room(&mut self, at_least: usize) -> Option<&mut [u8]> {
        match &mut self.room {
            Room::Lent(span) => span.get_mut(self.used..),
            Room::Grown(bytes) => {
                let want = self.used.checked_add(at_least)?;
                if bytes.len() < want {
                    bytes.resize(want, 0);
                }
                bytes.get_mut(self.used..)
            }
        }
    }

    /// Grown bytes cut back to the dials they hold.
    fn settle(&mut self) {
        if let Room::Grown(bytes) = &mut self.room {
            bytes.truncate(self.used);
        }
    }

    /// `read` handed the list of `count` entries `write` writes after the dials owed, its entries
    /// taking at most `longest` bytes, and the room let go of after: `None` when a lent span has no
    /// room for it or `write` fails. Grown bytes give the entries room by doubling it until `write`
    /// succeeds or the room reaches `longest`, so `write` may be called more than once.
    fn with_list<R>(
        &mut self,
        count: usize,
        longest: usize,
        mut write: impl FnMut(&mut SliceSink<'_>) -> bool,
        read: impl FnOnce(&[u8]) -> R,
    ) -> Option<R> {
        let most = VLE_LEN.saturating_add(longest);
        let grown = matches!(self.room, Room::Grown(_));
        let mut room = if grown {
            most.min(VLE_LEN.saturating_add(count.saturating_mul(GROWN_ENTRY_GUESS)))
        } else {
            most
        };
        let written = loop {
            let written = self.write_list(count, room, &mut write);
            if written.is_some() || !grown || room >= most {
                break written;
            }
            room = room.saturating_mul(2).min(most);
        };
        let read = written.and_then(|len| self.room(len)?.get(..len).map(read));
        self.settle();
        read
    }

    /// One attempt of [`Self::with_list`] in `room` bytes of grown ones: the bytes it wrote.
    fn write_list(
        &mut self,
        count: usize,
        room: usize,
        write: &mut impl FnMut(&mut SliceSink<'_>) -> bool,
    ) -> Option<usize> {
        let room = self.room(room)?;
        let mut prefix = [0u8; VLE_LEN];
        let prefix_len = encode_zint(&mut prefix, count as u64);
        let (count_at, entries) = room.split_at_mut_checked(prefix_len)?;
        count_at.copy_from_slice(prefix.get(..prefix_len)?);
        let mut sink = SliceSink::new(entries);
        write(&mut sink).then(|| prefix_len + sink.position())
    }

    /// Owe a dial of `zid` at the locators `locators` keeps past the first `past`: `false`, with
    /// nothing owed, when a lent span has no room for it.
    fn push_dial<L: KeptLocators>(&mut self, zid: &Zid, locators: &L, past: usize) -> bool {
        let kept = || (past..).map_while(|at| locators.get(at));
        let Ok(count) = u8::try_from(kept().count()) else {
            return false;
        };
        let body_len = 1 + zid.len() + 1 + kept().map(|l| 2 + l.len()).sum::<usize>();
        let Ok(len_field) = u32::try_from(body_len) else {
            return false;
        };
        let Some(record) = self
            .room(DIAL_HEAD + body_len)
            .and_then(|room| room.get_mut(..DIAL_HEAD + body_len))
        else {
            self.settle();
            return false;
        };
        let mut at = 0;
        let mut put = |bytes: &[u8]| {
            if let Some(slot) = record.get_mut(at..at + bytes.len()) {
                slot.copy_from_slice(bytes);
            }
            at += bytes.len();
        };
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
        self.settle();
        true
    }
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

/// The dials of an [`Owed`] span.
#[derive(Clone, Debug)]
pub struct OwedDials<'a> {
    rest: &'a [u8],
}

impl<'a> OwedDials<'a> {
    /// The dials an [`Owed`] wrote in `bytes`, the span's first [`Owed::used`] bytes: what a
    /// caller reads back of a span it kept once it let go of the table.
    pub fn of(bytes: &'a [u8]) -> Self {
        Self { rest: bytes }
    }
}

/// The bytes an [`OwingTable`] keeps between its calls: the dials owed, and the room after them,
/// where a list is written to be sent.
pub trait OwedRoom {
    /// `f` handed the bytes, after the dials owed.
    fn with<R>(&mut self, f: impl FnOnce(&mut Owed<'_>) -> R) -> R;

    /// Whether any dial is owed.
    fn owes(&self) -> bool;

    /// The dials owed.
    fn dials(&self) -> OwedDials<'_>;

    /// No dial is owed any longer.
    fn clear(&mut self);
}

/// The room of a table whose rows a store holds a fixed number of: the dials owed from the first of
/// `B`'s bytes to `used`, and the room after them.
pub struct OwedSpan<B> {
    bytes: B,
    used: usize,
}

impl<B: DerefMut<Target = [u8]>> OwedSpan<B> {
    /// The span over `bytes`, owing nothing.
    pub fn over(bytes: B) -> Self {
        Self { bytes, used: 0 }
    }
}

impl<B: DerefMut<Target = [u8]>> OwedRoom for OwedSpan<B> {
    fn with<R>(&mut self, f: impl FnOnce(&mut Owed<'_>) -> R) -> R {
        let mut owed = Owed::resume(&mut self.bytes, self.used);
        let made = f(&mut owed);
        self.used = owed.used();
        made
    }

    fn owes(&self) -> bool {
        self.used != 0
    }

    fn dials(&self) -> OwedDials<'_> {
        OwedDials::of(self.bytes.get(..self.used).unwrap_or(&[]))
    }

    fn clear(&mut self) {
        self.used = 0;
    }
}

/// The room of a table that grows with its peers: every dial it names is kept until the caller
/// begins it, room is made after them for each list as it is written, and the bytes go back once
/// no dial is owed.
#[derive(Debug, Default)]
pub struct GrownSpan {
    bytes: Vec<u8>,
}

impl OwedRoom for GrownSpan {
    fn with<R>(&mut self, f: impl FnOnce(&mut Owed<'_>) -> R) -> R {
        f(&mut Owed::growing(&mut self.bytes))
    }

    fn owes(&self) -> bool {
        !self.bytes.is_empty()
    }

    fn dials(&self) -> OwedDials<'_> {
        OwedDials::of(&self.bytes)
    }

    fn clear(&mut self) {
        self.bytes = Vec::new();
    }
}

/// A [`GossipTable`] with the room `R` it owes in, for a caller that begins the dials it names in a
/// turn of its own ([`Self::take_dials`]).
pub struct OwingTable<S: GossipStore, R> {
    table: GossipTable<S>,
    /// `None` while the caller begins the dials.
    room: Option<R>,
}

impl<S: GossipStore, R: OwedRoom> OwingTable<S, R> {
    /// `table` owing into `room`.
    pub fn over(table: GossipTable<S>, room: R) -> Self {
        Self {
            table,
            room: Some(room),
        }
    }

    /// The table.
    pub fn table(&self) -> &GossipTable<S> {
        &self.table
    }

    /// The table, for what it is told that names no dial and writes no list.
    pub fn table_mut(&mut self) -> &mut GossipTable<S> {
        &mut self.table
    }

    /// An OAM arrived on `face`, read where its frame lies: a link-state list is taken in
    /// ([`Self::received`]), and any other OAM is not gossip's.
    pub fn inbound(&mut self, face: u64, oam: &OamView<'_>) {
        if let LinkstateOamIn::List(list) = read_linkstate_oam(oam) {
            self.received(face, &list);
        }
    }

    /// A Declare arrived on `face`: whether it is the Final of the question the face was asked behind
    /// what the session declares ([`GossipTable::answered`]); any other is not gossip's. `declared`
    /// says of the question's id whether the session declared more since.
    pub fn declared(
        &mut self,
        face: u64,
        declare: &DeclareView<'_>,
        declared: impl FnOnce(u64) -> bool,
    ) -> bool {
        match (&declare.body, declare.interest_id.as_option()) {
            (DeclareViewVariant::CodecZenohDeclFinal(_), Some(&id)) => {
                self.table.answered(face, id, declared(id))
            }
            _ => false,
        }
    }

    /// A list arrived on `face` ([`GossipTable::received`]). None is read while the caller begins
    /// the dials, which it does under the hold that keeps the table.
    pub fn received(&mut self, face: u64, list: &LinkstateListView<'_>) {
        let table = &mut self.table;
        if let Some(room) = self.room.as_mut() {
            room.with(|owed| table.received(face, list, owed));
        }
    }

    /// Tell the face `face` what it is owed ([`GossipTable::tell`]). While the caller begins the
    /// dials there is no room to write a list in, and what is owed stays owed.
    pub fn tell(&mut self, face: u64, send: impl FnOnce(&[u8]) -> bool) -> bool {
        let table = &mut self.table;
        match self.room.as_mut() {
            Some(room) => room.with(|owed| table.tell(face, owed, send)),
            None => table.owes_list(face),
        }
    }

    /// The dial of the node `zid` ended, `last` of its locators still to be dialled: the node is owed a dial at those. Whether the table holds locators of the node: a
    /// node named by another holder of the lists is not the table's to name.
    pub fn dial_ended(&mut self, zid: &[u8], last: usize) -> bool {
        let table = &mut self.table;
        self.room
            .as_mut()
            .is_some_and(|room| room.with(|owed| table.name_rest(zid, last, owed)))
    }

    /// Whether any node the table named is still to be dialled.
    pub fn owes_dials(&self) -> bool {
        self.room.as_ref().is_some_and(R::owes)
    }

    /// The dials owed, taken for the caller to begin each and give their room back
    /// ([`Self::dials_begun`]): `None` when none is owed.
    pub fn take_dials(&mut self) -> Option<R> {
        self.room.take_if(|room| room.owes())
    }

    /// Each dial of `room` was begun, or needed none.
    pub fn dials_begun(&mut self, mut room: R) {
        room.clear();
        self.room = Some(room);
    }
}

impl<'a> Iterator for OwedDials<'a> {
    type Item = NamedDial<'a>;

    fn next(&mut self) -> Option<NamedDial<'a>> {
        let (len, rest) = self.rest.split_first_chunk::<DIAL_HEAD>()?;
        let (body, rest) = rest.split_at_checked(u32::from_le_bytes(*len) as usize)?;
        self.rest = rest;
        let (&zid_len, body) = body.split_first()?;
        let (zid, body) = body.split_at_checked(usize::from(zid_len))?;
        let (_, locators) = body.split_first()?;
        Some(NamedDial { zid, locators })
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

/// The field bits of a face's debt ([`FaceDebt`]): the entry carries the zid, and the links.
const FIELD_ZID: u8 = 1;
const FIELD_LINKS: u8 = 2;

impl Details {
    /// The fields the entry carries, as a face's debt keeps them.
    fn fields(self) -> u8 {
        match self {
            Details::Full => FIELD_ZID | FIELD_LINKS,
            Details::LinksOnly => FIELD_LINKS,
            Details::ZidOnly => FIELD_ZID,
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
    /// How many faces are still to be told something.
    owing: usize,
}

impl<S: GossipStore> GossipTable<S> {
    /// The rules of a node with `self_zid` and role `whatami` in `store`'s rows, under zenoh's
    /// shipped policy. `None` as [`Self::with_policy`] says.
    pub fn new(store: S, self_zid: &[u8], whatami: WhatAmI) -> Option<Self> {
        Self::with_policy(store, self_zid, whatami, GossipPolicy::shipped(whatami))
    }

    /// [`Self::new`] under a policy a config stated. `None` when `self_zid` is not a zid a node
    /// holds (empty, longer than a zid, or all zero), or when the store has no row for the
    /// session's own node and cannot add one.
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
        if store.nodes().is_empty() {
            store.grow_nodes();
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
            owing: 0,
        })
    }

    /// What the table's bounds refused so far.
    pub fn counts(&self) -> GossipCounts {
        self.counts
    }

    /// The number of the session's own entry as it now stands: another speaker for the node numbers
    /// its lists after it.
    pub fn own_number(&self) -> u64 {
        self.node(SELF_ROW).map_or(0, |own| own.sn)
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
    /// `linkstate` query with, as upstream's admin space writes a region's graph. Single hop: the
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

    /// The row the next node takes: the one let go of last, or else the first never used, or
    /// else one the store adds after its rows.
    fn free_row(&mut self) -> Option<usize> {
        let nodes = self.store.nodes();
        let freed = nodes
            .iter()
            .enumerate()
            .filter_map(|(row, slot)| match slot {
                NodeSlot::Freed(at) => Some((*at, row)),
                _ => None,
            })
            .max();
        let held = freed.map(|(_, row)| row).or_else(|| {
            nodes
                .iter()
                .position(|slot| matches!(slot, NodeSlot::Fresh))
        });
        if held.is_some() {
            return held;
        }
        if !self.store.grow_nodes() {
            return None;
        }
        self.store.nodes().len().checked_sub(1)
    }

    /// The face row a new face takes: the first free, or else one the store adds after its rows.
    fn free_face(&mut self) -> Option<usize> {
        if let Some(at) = self.store.faces().iter().position(Option::is_none) {
            return Some(at);
        }
        if !self.store.grow_faces() {
            return None;
        }
        self.store.faces().len().checked_sub(1)
    }

    fn hold(&mut self, row: usize, node: NodeRow<S::Locators, S::Links>) {
        if let Some(slot) = self.store.nodes_mut().get_mut(row) {
            *slot = NodeSlot::Held(node);
        }
    }

    fn face_row(&self, at: usize) -> Option<&GossipFaceRow<S::Numbers, S::Debt>> {
        self.store.faces().get(at).and_then(Option::as_ref)
    }

    fn face_at(&self, face: u64) -> Option<usize> {
        self.store
            .faces()
            .iter()
            .position(|slot| slot.as_ref().is_some_and(|row| row.face == face))
    }

    fn put_face(&mut self, slot: usize, row: GossipFaceRow<S::Numbers, S::Debt>) {
        if let Some(place) = self.store.faces_mut().get_mut(slot) {
            let before = place.replace(row);
            if before.is_some_and(|before| before.owes) {
                self.owing = self.owing.saturating_sub(1);
            }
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

    /// A face came up: its far end is brought into the table and told, with the faces that hear
    /// of a new link, what upstream's `Gossip::add_link` tells (`zenoh/src/net/protocol/gossip.rs`
    /// @ `pub(crate) fn add_link(`), each face owed what it is to be told ([`Self::tell`]).
    ///
    /// A client's face is not gossip's ([`takes_face_of`]): nothing of it is held and nothing is
    /// owed. A face with no usable zid, or one that is this node's own, is held and not linked: a
    /// node with no identity has nothing to be introduced by.
    ///
    /// A far end with no node row free is held as a face with no zid is, and counted
    /// ([`GossipCounts::neighbours_refused`]); a face with no face row free is not held, and is
    /// counted the same way.
    pub fn face_up(&mut self, face: u64, who: FaceSeen<'_>) {
        if !takes_face_of(who.whatami_wire) {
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
        let slot = match self.face_at(face) {
            Some(slot) => Some(slot),
            None => self.free_face(),
        };
        let Some(slot) = slot else {
            bump(&mut self.counts.neighbours_refused);
            return;
        };
        let mut row = GossipFaceRow {
            face,
            zid: neighbour,
            linked: false,
            told: false,
            whatami,
            south: false,
            numbers: S::Numbers::default(),
            debt: S::Debt::default(),
            owes: false,
            handover: Handover::default(),
            links_wait: false,
            links_missed: false,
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
        if gateway {
            row.handover = self.new_gateway(face, &neighbour);
        }
        // Single hop tells its links to a gateway alone, and the new gateway is told all of them.
        row.links_wait = self.multihop && !gateway && self.links_wait(row.handover);
        let hands_over = gateway && row.handover.owes_question();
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
                self.owe_list(index, |table, each| {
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
                    self.owe_list(index, |_, each| {
                        each(at, Details::ZidOnly) && each(SELF_ROW, Details::LinksOnly)
                    });
                } else {
                    self.owe_list(index, |_, each| each(SELF_ROW, Details::LinksOnly));
                }
                if hands_over {
                    if let Some(Some(row)) = self.store.faces_mut().get_mut(index) {
                        row.links_wait = true;
                    }
                }
            }
        }
    }

    /// Where the link of the face `face` to the gateway `zid`, which has just come up, stands: as
    /// the other link of the session's to the same gateway does, or else last, with nothing to wait
    /// for where the session is linked to no other gateway.
    fn new_gateway(&self, face: u64, zid: &Zid) -> Handover {
        let others = || {
            let rows = self.store.faces().iter().flatten();
            rows.filter(|row| row.face != face)
        };
        let same = others().find(|row| row.zid.as_ref() == Some(zid) && row.handover.link() != 0);
        if let Some(same) = same {
            let mut handover = same.handover;
            handover.ask(0);
            return handover;
        }
        let mut handover = Handover::of_new(Handover::next_link(others().map(|row| row.handover)));
        if others().all(|row| row.handover.link() == 0) {
            handover.hold();
        }
        handover
    }

    /// Whether the session's links are to be left out of the lists of a face that stands at
    /// `handover`.
    fn links_wait(&self, handover: Handover) -> bool {
        let mut faces = self.store.faces().iter().flatten();
        faces.any(|other| handover.waits_for(&other.handover))
    }

    /// Each face whose lists left the session's links out, and wait for no new gateway now, is told
    /// them.
    fn tell_links_that_waited(&mut self) {
        let faces = self.store.faces().iter().flatten();
        let newest = faces.map(|row| row.handover.link()).max().unwrap_or(0);
        let mut missed = false;
        for index in 0..self.store.faces().len() {
            let waited = self
                .face_row(index)
                .is_some_and(|row| row.links_wait && !self.links_wait(row.handover));
            if !waited {
                continue;
            }
            if let Some(Some(row)) = self.store.faces_mut().get_mut(index) {
                row.links_wait = false;
                missed |= core::mem::take(&mut row.links_missed);
                row.handover.tell(newest);
            }
            self.owe_list(index, |_, each| each(SELF_ROW, Details::LinksOnly));
        }
        // The entry that left the links out may have had the number the session's entry has: one
        // that names them under it would be read as nothing new.
        if missed {
            if let Some(own) = self.node_mut(SELF_ROW) {
                own.sn += 1;
            }
        }
    }

    /// The faces of new gateways to be asked whether they hold what the session declares, once each
    /// was told it ([`Self::ask`]).
    pub fn asking_faces(&self) -> impl Iterator<Item = u64> + '_ {
        self.store
            .faces()
            .iter()
            .flatten()
            .filter(|row| row.handover.owes_question())
            .map(|row| row.face)
    }

    /// Whether any face is to be asked ([`Self::asking_faces`]).
    pub fn asks(&self) -> bool {
        self.asking_faces().next().is_some()
    }

    /// Ask the face `face` whether it holds what the session declares, where it is to be asked:
    /// `send` sends the question and answers how it went ([`Asked`]). Called once the face was told
    /// the declarations. Whether the question is owed still.
    pub fn ask(&mut self, face: u64, send: impl FnOnce() -> Asked) -> bool {
        let Some(row) = self
            .face_at(face)
            .and_then(|at| self.store.faces_mut().get_mut(at)?.as_mut())
            .filter(|row| row.handover.owes_question())
        else {
            return false;
        };
        match send() {
            Asked::Under(id) => row.handover.ask(id),
            Asked::Never => {
                row.handover.hold();
                self.tell_links_that_waited();
            }
            Asked::NoRoom => return true,
        }
        false
    }

    /// The Final of the Interest `id` came from the face `face`: whether it answers the question the
    /// face was last asked ([`Self::ask`]). The older gateways are then told of the face's link,
    /// but where the session `declared` more since it asked: the question is owed again.
    pub fn answered(&mut self, face: u64, id: u64, declared: bool) -> bool {
        let answers = self
            .face_at(face)
            .and_then(|at| self.store.faces_mut().get_mut(at)?.as_mut())
            .is_some_and(|row| row.handover.answer(id, declared));
        if answers && !declared {
            self.tell_links_that_waited();
        }
        answers
    }

    /// Where the face `face` stands in a handing over to a new gateway, as a face that is no gateway
    /// where the table holds none.
    pub fn handover(&self, face: u64) -> Handover {
        self.face_at(face)
            .and_then(|at| self.face_row(at))
            .map_or(Handover::default(), |row| row.handover)
    }

    /// Whether a message of the session's own that goes to the faces `goes` keeps is not sent to the
    /// face `face`: one of those is an older gateway's that was not told of its link
    /// ([`Handover::left_out`]).
    pub fn left_out(&self, face: u64, goes: impl Fn(u64) -> bool) -> bool {
        let handover = self.handover(face);
        let mut faces = self.store.faces().iter().flatten();
        faces.any(|other| handover.left_out(&other.handover) && goes(other.face))
    }

    /// Whether any face may be left out ([`Self::left_out`]).
    pub fn hands_over(&self) -> bool {
        let mut faces = self.store.faces().iter().flatten();
        faces.any(|row| self.left_out(row.face, |_| true))
    }

    /// Whether a publication can come to the session by two links: it is linked to a gateway and to
    /// another node beside it.
    pub fn hears_twice(&self) -> bool {
        let up = || self.store.faces().iter().flatten();
        up().any(|row| row.handover.link() != 0) && up().count() > 1
    }

    /// A face went down: it is forgotten, and with it the node at its far end and every node no
    /// link reaches any longer. Nothing is owed: upstream's gossip removes the node and tells
    /// nobody (`Gossip::remove_link`), and a node still reachable another way is told of again the
    /// next time one of its neighbours learns of it.
    pub fn face_down(&mut self, face: u64) {
        let Some(slot) = self.face_at(face) else {
            return;
        };
        let Some(row) = self.store.faces_mut().get_mut(slot).and_then(Option::take) else {
            return;
        };
        if row.owes {
            self.owing = self.owing.saturating_sub(1);
        }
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
        // A new gateway that goes is waited for no more.
        self.tell_links_that_waited();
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
            // The row's next node is another: nothing owed of this one is told under its number.
            for face in self.store.faces_mut().iter_mut().flatten() {
                face.debt.settle(row);
            }
        }
    }

    /// Whether the far end of `face` told this node a list since the face came up, one of no entry
    /// among them: a zenoh router tells a peer that one (`zenoh/src/net/protocol/gossip.rs` @
    /// `.terminate_peer_connector_zid(src);`, reached whatever the list holds).
    pub fn told_by(&self, face: u64) -> bool {
        self.face_at(face)
            .and_then(|at| self.face_row(at))
            .is_some_and(|row| row.told)
    }

    /// `list` arrived on `face`: what it tells is taken in, what that changed is passed on, and
    /// the nodes it makes worth dialling are named in `owed`, read off the list where it lies. A list
    /// from a face that is not linked (one with no zid, or a face the table does not hold) is dropped,
    /// as upstream drops one from a link it does not hold.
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
        row.told = true;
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
                if !self.holds_face_to(row) {
                    self.name_to_dial(row, usize::MAX, owed);
                }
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
            self.owe_list(index, |table, each| table.passed_on(target, source, each));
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

    /// Name the node `zid` to dial at the last `last` of its locators, where the dial at the one
    /// before them ended: upstream goes through all of a node's locators, those after the one that
    /// reached it too (`zenoh/src/net/runtime/orchestrator.rs` @ `for locator in locators {`), and
    /// the session that dials says which of them give a node it holds another link. Nothing is owed
    /// for a node the table's policy does not dial, nor where `last` is 0. Whether the table holds
    /// locators of the node.
    fn name_rest(&mut self, zid: &[u8], last: usize, owed: &mut Owed<'_>) -> bool {
        let row = Zid::try_from(zid).ok().and_then(|zid| self.row_of(&zid));
        let Some(row) = row else {
            return false;
        };
        self.name_to_dial(row, last, owed);
        self.node(row).is_some_and(|node| !node.locators.is_empty())
    }

    /// Whether the table holds a face to the node of `row`.
    fn holds_face_to(&self, row: usize) -> bool {
        self.node(row).is_some_and(|node| {
            let mut faces = self.store.faces().iter().flatten();
            faces.any(|face| face.zid == Some(node.zid))
        })
    }

    /// Name the node of `row` to dial where upstream's gossip does
    /// (`zenoh/src/net/protocol/gossip.rs` @ `if self.autoconnect.should_autoconnect(zid, whatami) {`):
    /// not the session itself, but a node of a role its policy admits that advertises a locator. A
    /// list names none the session holds a face to (`Self::holds_face_to`). It is named at the last
    /// `last` of its locators.
    fn name_to_dial(&mut self, row: usize, last: usize, owed: &mut Owed<'_>) {
        let Some(node) = self.node(row) else {
            return;
        };
        if row == SELF_ROW {
            return;
        }
        let Some(whatami) = node.whatami else {
            return;
        };
        let kept = (0..).map_while(|at| node.locators.get(at)).count();
        let last = last.min(kept);
        if last == 0 || !self.autoconnect.should_autoconnect(node.zid, whatami) {
            return;
        }
        if !owed.push_dial(&node.zid, &node.locators, kept - last) {
            bump(&mut self.counts.dials_unsent);
        }
    }

    /// Owe the face row `at` the entries `select` hands its callback, each a row and the fields it
    /// carries, beside what it is owed already.
    fn owe_list(
        &mut self,
        at: usize,
        select: impl Fn(&Self, &mut dyn FnMut(usize, Details) -> bool) -> bool,
    ) {
        // The debt is out of its row while `select` reads the table.
        let Some(mut debt) = self
            .store
            .faces_mut()
            .get_mut(at)
            .and_then(Option::as_mut)
            .map(|row| core::mem::take(&mut row.debt))
        else {
            return;
        };
        let mut owes = false;
        select(self, &mut |row, details| {
            debt.owe(row, details.fields());
            owes = true;
            true
        });
        if let Some(row) = self.store.faces_mut().get_mut(at).and_then(Option::as_mut) {
            row.debt = debt;
            if owes && !row.owes {
                row.owes = true;
                self.owing += 1;
            }
        }
    }

    /// Whether any face is still to be told something.
    pub fn owes_lists(&self) -> bool {
        self.owing != 0
    }

    /// Whether the face `face` is still to be told something.
    pub fn owes_list(&self, face: u64) -> bool {
        self.owes_lists()
            && self
                .face_at(face)
                .and_then(|at| self.face_row(at))
                .is_some_and(|row| row.owes)
    }

    /// The faces still to be told something.
    pub fn owing_faces(&self) -> impl Iterator<Item = u64> + '_ {
        self.store
            .faces()
            .iter()
            .flatten()
            .filter(|row| row.owes)
            .map(|row| row.face)
    }

    /// Tell the face `face` what it is owed: `send` handed one list of it, written in `room` from
    /// the table as it stands, and answering whether the face took it. What a face did not take it
    /// is owed still, and it is written anew for the next `send`. Whether the face is owed anything
    /// after. A list with no room beside the dials owed waits until they are gone, and one longer
    /// than the whole of `room` is not sent and is counted ([`GossipCounts::lists_unsent`]).
    pub fn tell(
        &mut self,
        face: u64,
        room: &mut Owed<'_>,
        send: impl FnOnce(&[u8]) -> bool,
    ) -> bool {
        let Some(at) = self.face_at(face) else {
            return false;
        };
        let Some(row) = self.face_row(at).filter(|row| row.owes) else {
            return false;
        };
        let own_fields = if row.links_wait { !FIELD_LINKS } else { !0 };
        let entries = || {
            self.held_rows()
                .map(move |node| {
                    let fields = if node == SELF_ROW { own_fields } else { !0 };
                    (node, row.debt.owed(node) & fields)
                })
                .filter(|&(_, fields)| fields != 0)
        };
        let count = entries().count();
        let took = if count == 0 {
            // Every node the face was owed was let go of, or it was owed the session's links alone,
            // which wait.
            Some(true)
        } else {
            let longest = count.saturating_mul(self.entry_bound());
            room.with_list(
                count,
                longest,
                |sink| entries().all(|(node, fields)| self.write_entry(sink, node, fields)),
                send,
            )
        };
        let missed = row.links_wait && row.debt.owed(SELF_ROW) & FIELD_ZID != 0;
        match took {
            Some(true) => {}
            Some(false) => return true,
            None if !room.is_empty() => return true,
            None => bump(&mut self.counts.lists_unsent),
        }
        self.settle_face(at);
        if let Some(Some(row)) = self.store.faces_mut().get_mut(at) {
            row.links_missed |= missed;
        }
        false
    }

    /// No face is told anything it is owed: its session's lists are another's to send.
    pub fn forget_lists(&mut self) {
        for at in 0..self.store.faces().len() {
            self.settle_face(at);
        }
    }

    /// The face row `at` is owed nothing.
    fn settle_face(&mut self, at: usize) {
        if let Some(row) = self.store.faces_mut().get_mut(at).and_then(Option::as_mut) {
            row.debt = S::Debt::default();
            if core::mem::take(&mut row.owes) {
                self.owing = self.owing.saturating_sub(1);
            }
        }
    }

    /// The most bytes an entry of a node the table holds takes: a link to every row, the most
    /// locators a node keeps, and every number at the longest a vle writes.
    fn entry_bound(&self) -> usize {
        let locators = self
            .held_rows()
            .filter_map(|row| self.node(row))
            .map(|node| (0..).map_while(|at| node.locators.get(at)).count())
            .max()
            .unwrap_or(0);
        entry_bytes(self.store.nodes().len(), locators, VLE_LEN)
    }

    /// Write the entry of the node of `row` with `fields` ([`Details::fields`]) into `sink`, as the graph
    /// makes it: numbered by its row, the zid where it is carried, the role, the locators where
    /// the node is the session or a direct neighbour or the policy is multihop, the links where
    /// they are carried, and the gateway bit.
    fn write_entry(&self, sink: &mut SliceSink<'_>, row: usize, fields: u8) -> bool {
        let Some(node) = self.node(row) else {
            return false;
        };
        let (want_zid, want_links) = (fields & FIELD_ZID != 0, fields & FIELD_LINKS != 0);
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

    use sce_forge_runtime::codec::{SceCursor, SceSink, VecSink};

    use crate::gossip::{AutoConnectStrategies, AutoConnectStrategy};

    const WIRE_ROUTER: u8 = 0;
    const WIRE_PEER: u8 = 1;
    const WIRE_CLIENT: u8 = 2;

    /// Rows enough that no bound of the table is met: the fixed store the growing one is held to.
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

    /// The lists, by face, and the dials, in order, a table owes.
    type Said = (BTreeMap<u64, Vec<Entry>>, Vec<(Vec<u8>, Vec<String>)>);

    /// Every list `table` owes, by the face it is for, each face taking its own.
    /// No new gateway is asked anything, as upstream asks none, so none is waited for.
    fn take_lists<S: GossipStore>(table: &mut GossipTable<S>) -> Vec<(u64, Vec<u8>)> {
        let asking: Vec<u64> = table.asking_faces().collect();
        for face in asking {
            assert!(!table.ask(face, || Asked::Never));
        }
        let faces: Vec<u64> = table.owing_faces().collect();
        let mut lists = Vec::new();
        for face in faces {
            let mut bytes = Vec::new();
            let left = table.tell(face, &mut Owed::growing(&mut bytes), |list| {
                lists.push((face, list.to_vec()));
                true
            });
            assert!(!left, "a list a face took is owed no more");
        }
        assert!(!table.owes_lists(), "every face took its list");
        lists
    }

    fn owed_said<S: GossipStore>(table: &mut GossipTable<S>, owed: &Owed<'_>) -> Said {
        let mut lists = BTreeMap::new();
        for (face, list) in take_lists(table) {
            let view = LinkstateListView::decode(&mut SceCursor::new(&list)).expect("a list");
            let mut again = Vec::new();
            let Ok(()) = view.encode(&mut VecSink::new(&mut again));
            assert_eq!(again, list, "the codec's own bytes for the list");
            assert!(lists.insert(face, read(&list)).is_none(), "one list a face");
        }
        (lists, named(owed))
    }

    /// The dials `owed` holds, in order: each node's zid and locators.
    fn named(owed: &Owed<'_>) -> Vec<(Vec<u8>, Vec<String>)> {
        owed.dials()
            .map(|dial| {
                (
                    dial.zid().to_vec(),
                    dial.locators().map(str::to_string).collect(),
                )
            })
            .collect()
    }

    /// A node of a mesh twice: the table over the fixed store and over the growing one, each told
    /// the same events.
    struct Twin {
        id: u8,
        wire: u8,
        fixed: GossipTable<Ample>,
        grown: GossipTable<GrowingGossipStore>,
    }

    /// Twins and the faces between them, every list the tables owe delivered to both twins of the
    /// far end, and what the two owe for each event compared byte for byte.
    struct Twins {
        nodes: Vec<Twin>,
        wires: BTreeMap<(usize, u64), (usize, u64)>,
        next_face: u64,
        compared: usize,
        multihop: bool,
        /// What each node was named to dial, in the order it was named.
        dialled: Vec<(usize, Vec<u8>, Vec<String>)>,
    }

    impl Twins {
        fn new(multihop: bool) -> Self {
            Self {
                nodes: Vec::new(),
                wires: BTreeMap::new(),
                next_face: 0,
                compared: 0,
                multihop,
                dialled: Vec::new(),
            }
        }

        fn node(&mut self, id: u8, wire: u8, locators: &[String]) -> usize {
            let whatami = WhatAmI::from_wire(wire).expect("a role");
            self.node_with(id, wire, locators, policy_of(whatami, self.multihop))
        }

        /// [`Self::node`] under a policy of its own.
        fn node_with(
            &mut self,
            id: u8,
            wire: u8,
            locators: &[String],
            policy: GossipPolicy,
        ) -> usize {
            let whatami = WhatAmI::from_wire(wire).expect("a role");
            let mut fixed =
                GossipTable::with_policy(Ample::new(), &zid(id), whatami, policy).expect("a zid");
            fixed.set_self_locators(locators.iter().map(String::as_str));
            let mut grown =
                GossipTable::with_policy(GrowingGossipStore::new(), &zid(id), whatami, policy)
                    .expect("a zid");
            grown.set_self_locators(locators.iter().map(String::as_str));
            self.nodes.push(Twin {
                id,
                wire,
                fixed,
                grown,
            });
            self.nodes.len() - 1
        }

        /// A link between `a` and `b`, each end on a face of its own, `a`'s face first;
        /// `a_bound` is the bound `a` announces to `b`, and `b_bound` the one `b` announces to
        /// `a`.
        fn link(
            &mut self,
            a: usize,
            b: usize,
            a_bound: Option<Bound>,
            b_bound: Option<Bound>,
        ) -> (u64, u64) {
            let (fa, fb) = (self.next_face, self.next_face + 1);
            self.next_face += 2;
            self.wires.insert((a, fa), (b, fb));
            self.wires.insert((b, fb), (a, fa));
            let who_b = identity(self.nodes[b].id, self.nodes[b].wire, b_bound);
            let who_a = identity(self.nodes[a].id, self.nodes[a].wire, a_bound);
            let mut queue = self.up(a, fa, &who_b);
            queue.extend(self.up(b, fb, &who_a));
            self.pump(queue);
            (fa, fb)
        }

        fn up(&mut self, node: usize, face: u64, who: &FaceIdentity) -> Vec<(usize, u64, Vec<u8>)> {
            let twin = &mut self.nodes[node];
            twin.fixed.face_up(face, who.seen());
            twin.grown.face_up(face, who.seen());
            self.compare(node, &Owed::new(&mut []), &Owed::new(&mut []))
        }

        /// Both ends of the link `a` holds on `face` go down.
        fn down(&mut self, a: usize, face: u64) {
            let (b, far) = self.wires.remove(&(a, face)).expect("a link");
            self.wires.remove(&(b, far));
            for (node, face) in [(a, face), (b, far)] {
                let twin = &mut self.nodes[node];
                twin.fixed.face_down(face);
                twin.grown.face_down(face);
                let rows = |table: &dyn Fn(usize) -> Option<Zid>, count: usize| {
                    (0..count).map(table).collect::<Vec<_>>()
                };
                let fixed = rows(
                    &|row| twin.fixed.node(row).map(|n| n.zid),
                    twin.fixed.store.nodes().len(),
                );
                let grown = rows(
                    &|row| twin.grown.node(row).map(|n| n.zid),
                    twin.grown.store.nodes().len(),
                );
                let held = |rows: &[Option<Zid>]| -> Vec<(usize, Zid)> {
                    rows.iter()
                        .enumerate()
                        .filter_map(|(row, zid)| zid.map(|zid| (row, zid)))
                        .collect()
                };
                assert_eq!(
                    held(&grown),
                    held(&fixed),
                    "node {node} keeps the nodes the fixed store keeps, each in the same row"
                );
            }
        }

        /// What the two twins of `node` owe for one event, compared: the same lists, byte for byte,
        /// and the same dials, and no bound of the fixed store met. The lists, for the far ends.
        fn compare(
            &mut self,
            node: usize,
            fixed: &Owed<'_>,
            grown: &Owed<'_>,
        ) -> Vec<(usize, u64, Vec<u8>)> {
            let twin = &mut self.nodes[node];
            let lists = take_lists(&mut twin.fixed);
            assert_eq!(
                take_lists(&mut twin.grown),
                lists,
                "node {node}: the growing store owes what the fixed one owes"
            );
            let dials = named(fixed);
            assert_eq!(named(grown), dials, "node {node}: and names the same dials");
            assert_eq!(
                twin.fixed.counts(),
                GossipCounts::default(),
                "no bound is met"
            );
            assert_eq!(twin.grown.counts(), GossipCounts::default());
            self.dialled
                .extend(dials.into_iter().map(|(zid, at)| (node, zid, at)));
            self.compared += 1;
            lists
                .into_iter()
                .map(|(face, list)| (node, face, list))
                .collect()
        }

        fn pump(&mut self, mut queue: Vec<(usize, u64, Vec<u8>)>) {
            let mut crossed = 0;
            while let Some((from, face, list)) = queue.pop() {
                crossed += 1;
                assert!(crossed < 5000, "the mesh does not settle");
                let Some(&(to, at)) = self.wires.get(&(from, face)) else {
                    continue;
                };
                let twin = &mut self.nodes[to];
                let mut span = vec![0u8; 1 << 16];
                let mut fixed = Owed::new(&mut span);
                twin.fixed.received(at, &view(&list), &mut fixed);
                let mut bytes = Vec::new();
                let mut grown = Owed::growing(&mut bytes);
                twin.grown.received(at, &view(&list), &mut grown);
                queue.extend(self.compare(to, &fixed, &grown));
            }
        }

        fn dials_of(&self, node: usize) -> Vec<(&[u8], &[String])> {
            self.dialled
                .iter()
                .filter(|(who, _, _)| *who == node)
                .map(|(_, zid, at)| (zid.as_slice(), at.as_slice()))
                .collect()
        }

        /// Whether `node` was named node `other` to dial.
        fn dials(&self, node: usize, other: u8) -> bool {
            self.dials_of(node)
                .iter()
                .any(|(dialled, _)| *dialled == zid(other).as_slice())
        }
    }

    /// The policy a node of the twins runs: the shipped one, multihop or not.
    fn policy_of(whatami: WhatAmI, multihop: bool) -> GossipPolicy {
        GossipPolicy {
            multihop,
            ..GossipPolicy::shipped(whatami)
        }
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
            if held.is_empty() || !pick.is_multiple_of(3) {
                let a = pick % 5;
                let b = (pick / 5) % 5;
                if a != b {
                    let (face, _) = twins.link(a, b, None, None);
                    held.push((a, face));
                }
            } else {
                let (a, face) = held.swap_remove((pick / 3) % held.len());
                twins.down(a, face);
            }
        }
        twins.compared
    }

    /// The two stores are one body of the rules: in meshes of peers and a router linked and
    /// unlinked in seeded orders, parallel links among them, the table over the growing store owes
    /// for each event the records the table over the fixed store owes, byte for byte (each list on
    /// the same face, a node by the same number, each node named to dial in the same order), and
    /// keeps the same nodes in the same rows once a link goes down. Turned red by a growing store
    /// that numbers a row otherwise (a row added where the fixed store reuses a freed one), keeps a
    /// locator the fixed one skips, or writes an entry otherwise.
    #[test]
    fn the_growing_store_answers_what_the_fixed_store_answers_in_seeded_meshes() {
        let mut compared = 0;
        for seed in [0x5eed_0001_u64, 0x5eed_0002, 0x5eed_0003, 0x5eed_0004] {
            compared += seeded_mesh(seed, false);
        }
        assert!(
            compared > 100,
            "CONTROL: the meshes carried lists: {compared}"
        );
    }

    /// Multihop, the two stores answer alike the same way: the nodes an entry's links introduce
    /// take rows in the same order in both. Turned red by a growing store whose rows for the nodes
    /// a link introduces are numbered otherwise, or whose links or numbers differ.
    #[test]
    fn the_growing_store_answers_what_the_fixed_store_answers_in_seeded_multihop_meshes() {
        let seeds = [0x5eed_0001_u64, 0x5eed_0002, 0x5eed_0003, 0x5eed_0004];
        let compared: usize = seeds.iter().map(|&seed| seeded_mesh(seed, true)).sum();
        assert!(
            compared > 100,
            "CONTROL: the meshes carried lists: {compared}"
        );
    }

    /// Where a far end announces itself south, the session's own entry carries its links: to that
    /// gateway in its bootstrap, and in what it is told of each later link. The two stores write
    /// them alike, a hub's gateway hearing of a peer that comes and goes and comes back. Turned red
    /// by a store that writes the session's links where the other writes none.
    #[test]
    fn the_growing_store_answers_what_the_fixed_store_answers_where_a_gateway_hears_links() {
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
        let (face, _) = twins.link(peer, hub, None, None);
        twins.link(router, hub, None, None);
        twins.down(peer, face);
        twins.link(hub, peer, None, None);
        twins.compared
    }

    /// The case gossip exists for. B and C each connect to A and to nothing else: A is the only
    /// node that knows both. Each of B and C is told of the other and where it can be reached, by
    /// A, and is named it to dial, whichever of the two connected first: the one that came first
    /// is introduced by the hub passing on what it learnt, the one that came second by the hub's
    /// bootstrap. Turned red by a bootstrap or a passed-on list that leaves out a neighbour or its
    /// locators.
    #[test]
    fn a_hub_introduces_the_two_peers_that_connected_to_it_in_either_order() {
        for (multihop, b_first) in [(false, true), (false, false), (true, true), (true, false)] {
            let mut twins = Twins::new(multihop);
            let a = twins.node(1, WIRE_PEER, &[locator(1)]);
            let b = twins.node(2, WIRE_PEER, &[locator(2)]);
            let c = twins.node(3, WIRE_PEER, &[locator(3)]);
            if b_first {
                twins.link(b, a, None, None);
                twins.link(c, a, None, None);
            } else {
                twins.link(c, a, None, None);
                twins.link(b, a, None, None);
            }
            let at = |node, other: u8| {
                twins.dials_of(node).iter().any(|(dialled, at)| {
                    *dialled == zid(other).as_slice() && *at == [locator(other)]
                })
            };
            assert!(
                at(b, 3),
                "B dials C where C is ({multihop}, {b_first}): {:?}",
                twins.dials_of(b)
            );
            assert!(
                at(c, 2),
                "C dials B where B is ({multihop}, {b_first}): {:?}",
                twins.dials_of(c)
            );
            assert!(twins.dials_of(a).is_empty(), "the hub holds both already");
        }
    }

    /// A node that said it can be reached nowhere is known and is not dialled: there is nothing to
    /// dial. Turned red by a dial named with no locator.
    #[test]
    fn a_node_with_no_locator_is_not_a_dial_candidate() {
        let mut twins = Twins::new(false);
        let a = twins.node(1, WIRE_PEER, &[locator(1)]);
        let b = twins.node(2, WIRE_PEER, &[locator(2)]);
        let c = twins.node(3, WIRE_PEER, &[]);
        twins.link(b, a, None, None);
        twins.link(c, a, None, None);
        assert!(!twins.dials(b, 3), "B has nowhere to dial C at");
        assert!(twins.dials(c, 2), "C, which can dial, is still told of B");
    }

    /// A router's shipped autoconnect names nobody: it is told of peers and dials none of them,
    /// while a peer is told of the router and dials it. Turned red by a dial past the policy.
    #[test]
    fn a_router_dials_nobody_it_is_told_of() {
        let mut twins = Twins::new(false);
        let a = twins.node(1, WIRE_PEER, &[locator(1)]);
        let r = twins.node(2, WIRE_ROUTER, &[locator(2)]);
        let c = twins.node(3, WIRE_PEER, &[locator(3)]);
        twins.link(r, a, None, None);
        twins.link(c, a, None, None);
        assert!(
            twins.dials_of(r).is_empty(),
            "a router's policy admits no role"
        );
        assert!(
            twins.dials(c, 2),
            "the peer is told of the router and dials it"
        );
    }

    /// A node whose face went down is forgotten, so a new link to it is told as a new one and the
    /// node is named to dial again by whoever learns of it. Turned red by a face down that keeps
    /// the node, so its return is no change.
    #[test]
    fn a_node_whose_face_went_down_is_introduced_again_when_it_returns() {
        let mut twins = Twins::new(false);
        let a = twins.node(1, WIRE_PEER, &[locator(1)]);
        let b = twins.node(2, WIRE_PEER, &[locator(2)]);
        let c = twins.node(3, WIRE_PEER, &[locator(3)]);
        twins.link(b, a, None, None);
        let (face, _) = twins.link(c, a, None, None);
        let before = twins.dials_of(b).len();
        twins.down(c, face);
        twins.link(c, a, None, None);
        assert!(
            twins.dials_of(b).len() > before,
            "B is told of C again when C returns"
        );
    }

    /// A target that excludes the roles a node meets sends them nothing, so a hub with it
    /// introduces no one; an autoconnect that admits nobody dials nobody, and the others still do;
    /// under `greater-zid` only the node whose zid is the greater of two told of each other dials.
    /// Turned red by a list owed to a face outside the target, or a dial past the autoconnect or
    /// its strategy.
    #[test]
    fn a_policy_bounds_whom_a_node_tells_and_dials() {
        let shipped = GossipPolicy::shipped(WhatAmI::Peer);
        let silent = GossipPolicy {
            target: WhatAmIMatcher::empty(),
            ..shipped
        };
        let mut twins = Twins::new(false);
        let a = twins.node_with(1, WIRE_PEER, &[locator(1)], silent);
        let b = twins.node(2, WIRE_PEER, &[locator(2)]);
        let c = twins.node(3, WIRE_PEER, &[locator(3)]);
        twins.link(b, a, None, None);
        twins.link(c, a, None, None);
        assert!(
            !twins.dials(b, 3) && !twins.dials(c, 2),
            "a hub that tells nobody"
        );

        let deaf = GossipPolicy {
            autoconnect: WhatAmIMatcher::empty(),
            ..shipped
        };
        let mut twins = Twins::new(false);
        let a = twins.node(1, WIRE_PEER, &[locator(1)]);
        let b = twins.node_with(2, WIRE_PEER, &[locator(2)], deaf);
        let c = twins.node(3, WIRE_PEER, &[locator(3)]);
        twins.link(b, a, None, None);
        twins.link(c, a, None, None);
        assert!(twins.dials_of(b).is_empty(), "B's policy admits no role");
        assert!(
            twins.dials(c, 2),
            "CONTROL: C, under the shipped policy, still dials B"
        );

        let greater = GossipPolicy {
            strategies: AutoConnectStrategies::Unique(AutoConnectStrategy::GreaterZid),
            ..shipped
        };
        let mut twins = Twins::new(false);
        let a = twins.node(1, WIRE_PEER, &[locator(1)]);
        let b = twins.node_with(2, WIRE_PEER, &[locator(2)], greater);
        let c = twins.node_with(3, WIRE_PEER, &[locator(3)], greater);
        twins.link(b, a, None, None);
        twins.link(c, a, None, None);
        assert!(twins.dials(c, 2), "C (zid 3) is the greater and dials B");
        assert!(
            !twins.dials(b, 3),
            "B (zid 2) is the lesser and does not dial C"
        );

        let routers_only = GossipPolicy {
            target: WhatAmIMatcher::empty().router(),
            ..shipped
        };
        let mut table = GossipTable::with_policy(
            GrowingGossipStore::new(),
            &zid(1),
            WhatAmI::Peer,
            routers_only,
        )
        .expect("a zid");
        table.face_up(1, identity(2, WIRE_PEER, None).seen());
        assert!(!table.owes_lists(), "a peer is not a target");
        table.face_up(2, identity(3, WIRE_ROUTER, None).seen());
        let told: Vec<u64> = table.owing_faces().collect();
        assert_eq!(told, [2], "only the router is told");
    }

    /// A client is a leaf: its face is not held, it is told nothing, a peer that comes up is not
    /// announced to it, and a list it sends is not taken in. A face whose far end is this node, or
    /// has no zid or the zero zid, is held without a link: told nothing, its lists dropped.
    /// Turned red by a table that holds a client's face, or links a face with no usable identity.
    #[test]
    fn a_client_and_a_face_with_no_usable_identity_are_no_neighbours() {
        let empty = [0u8];
        let mut table =
            GossipTable::new(GrowingGossipStore::new(), &zid(1), WhatAmI::Peer).expect("a zid");
        let mut bytes = Vec::new();
        table.face_up(7, identity(9, WIRE_CLIENT, None).seen());
        assert!(
            !table.owes_lists(),
            "a client is sent no topology on coming up"
        );
        assert!(
            table.face_at(7).is_none(),
            "nothing of the client's face is held"
        );
        table.face_up(8, identity(2, WIRE_PEER, None).seen());
        assert_eq!(
            table.owing_faces().collect::<Vec<u64>>(),
            [8],
            "a peer coming up is not announced to the client"
        );
        take_lists(&mut table);
        table.received(7, &view(&empty), &mut Owed::growing(&mut bytes));
        assert!(bytes.is_empty(), "a list from a client is not taken in");
        assert!(!table.owes_lists(), "nor answered");

        let own = zid(1);
        let none = [0u8; 16];
        for who in [hub_seen(&own), FaceSeen::default(), hub_seen(&none)] {
            table.face_up(3, who);
            assert!(!table.owes_lists(), "nothing is told to {who:?}");
            table.received(
                3,
                &view(&hub_bootstrap(&[locator(1)], &[2])),
                &mut Owed::growing(&mut bytes),
            );
            assert!(bytes.is_empty(), "a list on {who:?} is dropped");
            assert!(!table.owes_lists(), "and told to no one");
            assert!(table.face_at(3).is_some(), "CONTROL: the face is held");
            table.face_down(3);
        }
    }

    /// A face reads its OAMs where their frames lie: a topology list is taken in and answered on
    /// the face it came on, and an OAM of another id is not gossip's. Turned red by an inbound that
    /// takes an OAM of another id for a list, or drops a list, or by one of no entry that counts as
    /// none.
    #[test]
    fn a_face_takes_in_topology_lists_and_nothing_else() {
        let list = hub_bootstrap(&[locator(1)], &[2]);
        let table = || {
            let mut table =
                GossipTable::new(GrowingGossipStore::new(), &zid(9), WhatAmI::Peer).expect("a zid");
            table.face_up(5, hub_seen(&zid(1)));
            OwingTable::over(table, GrownSpan::default())
        };
        let mut owing = table();
        assert!(
            !owing.table().told_by(5),
            "the face came up and told nothing yet"
        );
        let mut oam =
            wz_session_core::linkstate_oam::linkstate_oam_owned_of(&list).expect("an OAM");
        let wire = oam.encode_to_vec();
        let read = OamView::decode(&mut SceCursor::new(&wire)).expect("an OAM");
        owing.inbound(5, &read);
        let dials = owing.take_dials().expect("a dial is owed");
        assert!(
            dials.dials().any(|dial| dial.zid() == zid(2)),
            "the list is taken in and node 2 named to dial"
        );
        let held = owing.table();
        assert_eq!(held.node_count(), 3, "CONTROL: this node, the hub and 2");
        assert!(held.told_by(5), "the hub told its list");
        assert!(!held.told_by(6), "a face the table does not hold");

        oam.id += 1;
        let wire = oam.encode_to_vec();
        let other = OamView::decode(&mut SceCursor::new(&wire)).expect("an OAM");
        let mut owing = table();
        take_lists(owing.table_mut());
        owing.inbound(5, &other);
        assert!(!owing.owes_dials(), "an OAM of another id is not gossip's");
        let fresh = owing.table();
        assert!(!fresh.owes_lists(), "and is answered on no face");
        assert_eq!(fresh.node_count(), 2, "this node and the hub alone");
        assert!(!fresh.told_by(5), "nor a list the hub told");

        owing
            .table_mut()
            .received(5, &view(&[0]), &mut Owed::growing(&mut Vec::new()));
        let fresh = owing.table();
        assert!(fresh.told_by(5), "a list of no entry is one it told");
        assert_eq!(fresh.node_count(), 2, "and it names nobody");
    }

    /// A list written after the dials owed is read whole however long, in grown bytes and in a lent
    /// span with the room for it, and its room is let go of: the bytes hold the dials alone. Turned
    /// red by grown bytes that keep a list's room, a list cut short, or one written over a dial.
    #[test]
    fn a_list_is_written_after_the_dials_and_its_room_let_go_of() {
        let long = [0x5au8; 4 * GROWN_ENTRY_GUESS];
        let mut kept = FixedLocators::<1>::default();
        assert!(kept.keep("tcp/1.2.3.4:5"));
        let check = |mut owed: Owed<'_>| {
            assert!(owed.push_dial(&Zid::from_slice(&zid(3)), &kept, 0));
            let used = owed.used();
            let read = owed.with_list(
                1,
                long.len(),
                |sink| sink.write_bytes(&long).is_ok(),
                <[u8]>::to_vec,
            );
            let read = read.expect("room for the list");
            assert_eq!(read[0], 1, "the count");
            assert_eq!(read[1..], long, "every byte");
            assert_eq!(owed.used(), used, "a list is no dial");
            assert_eq!(named(&owed), [(zid(3), vec!["tcp/1.2.3.4:5".to_string()])]);
            used
        };
        let mut bytes = Vec::new();
        let used = check(Owed::growing(&mut bytes));
        assert_eq!(bytes.len(), used, "nothing past the dials");
        check(Owed::new(&mut vec![0u8; 8 * GROWN_ENTRY_GUESS]));
    }

    /// The list a hub (zid 1, reachable at `locator(1)`) tells a new face from node 9, once each
    /// of `neighbours` linked to it and told it where it is reachable.
    fn hub_bootstrap(hub_locators: &[String], neighbours: &[u8]) -> Vec<u8> {
        hub_list(hub_locators, neighbours, false)
    }

    /// [`hub_bootstrap`], every node of it multihop or not, each a table over the growing store.
    fn hub_list(hub_locators: &[String], neighbours: &[u8], multihop: bool) -> Vec<u8> {
        let policy = policy_of(WhatAmI::Peer, multihop);
        let table = |n: u8| {
            GossipTable::with_policy(GrowingGossipStore::new(), &zid(n), WhatAmI::Peer, policy)
                .expect("a zid")
        };
        let mut hub = table(1);
        hub.set_self_locators(hub_locators.iter().map(String::as_str));
        for (face, &n) in (0u64..).zip(neighbours) {
            let mut peer = table(n);
            peer.set_self_locators([locator(n).as_str()]);
            let mut ignored = Vec::new();
            hub.face_up(face, identity(n, WIRE_PEER, None).seen());
            peer.face_up(0, identity(1, WIRE_PEER, None).seen());
            for (_, list) in take_lists(&mut peer) {
                hub.received(face, &view(&list), &mut Owed::growing(&mut ignored));
            }
            take_lists(&mut hub);
        }
        hub.face_up(99, identity(9, WIRE_PEER, None).seen());
        take_lists(&mut hub)
            .into_iter()
            .find_map(|(face, list)| (face == 99).then_some(list))
            .expect("the new face is told")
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
        table.face_up(5, hub_seen(&hub));
        take_lists(&mut table);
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
        let (lists, dials) = owed_said(&mut table, &owed);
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
        table.face_up(1, hub_seen(&two));
        table.face_up(2, hub_seen(&hub));
        let (lists, _) = owed_said(&mut table, &owed);
        assert_eq!(
            lists.keys().copied().collect::<Vec<_>>(),
            [1],
            "CONTROL: the face that found a row is told; the other is not"
        );
        assert_eq!(table.counts().neighbours_refused, 1);
        table.received(2, &view(&list), &mut owed);
        assert!(owed.is_empty(), "a list from the refused face is dropped");
        assert!(!table.owes_lists(), "and told to no one");
        assert_eq!(table.node_count(), 2);

        let mut narrow = table_of::<4, 2, 1>(9);
        narrow.face_up(1, hub_seen(&two));
        narrow.face_up(2, hub_seen(&hub));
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
        table.face_up(5, hub_seen(&hub));
        let (lists, _) = owed_said(&mut table, &owed);
        let own = lists[&5]
            .iter()
            .find(|entry| entry.psid == 0)
            .and_then(|entry| entry.locators.clone());
        assert_eq!(own, Some(vec![locator(9)]), "the kept locator rides");

        let list = hub_bootstrap(&[locator(1), "udp/10.0.0.1:7447".to_string()], &[]);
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

    /// A list longer than the whole span and a dial the span has no room for are not written, and
    /// each is counted; what a list told is still taken in. A list with no room beside the dials
    /// alone is owed still. Turned red by a refusal not counted, by a face owed for ever a list no
    /// span could hold, or by a list dropped because dials were written before it.
    #[test]
    fn what_the_span_has_no_room_for_is_unsent_and_counted() {
        let hub = zid(1);
        let mut table = table_of::<8, 2, 4>(9);
        let mut tight = [0u8; 32];
        table.face_up(5, hub_seen(&hub));
        let mut owed = Owed::new(&mut tight);
        assert!(owed.push_dial(&Zid::from_slice(&zid(3)), &FixedLocators::<1>::default(), 0));
        assert!(
            table.tell(5, &mut owed, |_| true),
            "owed until the dials are gone"
        );
        assert_eq!(table.counts().lists_unsent, 0);
        owed.clear();
        assert!(!table.tell(5, &mut owed, |_| true), "no span will hold it");
        assert!(!table.owes_lists());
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

    /// A zid that is none (all zero, or empty) is refused under either policy and over either
    /// store, and a policy that floods past the next hop is taken. Turned red by a table that
    /// refuses a policy, or takes a zid no node holds.
    #[test]
    fn a_table_refuses_a_zid_that_is_none_under_either_policy() {
        let store = || FixedGossipStore::<4, 2, 4>::new();
        for multihop in [false, true] {
            let policy = policy_of(WhatAmI::Peer, multihop);
            for none in [&[0u8; 16][..], &[]] {
                assert!(GossipTable::with_policy(store(), none, WhatAmI::Peer, policy).is_none());
                assert!(GossipTable::with_policy(
                    GrowingGossipStore::new(),
                    none,
                    WhatAmI::Peer,
                    policy
                )
                .is_none());
            }
            let table = GossipTable::with_policy(store(), &zid(9), WhatAmI::Peer, policy);
            assert_eq!(table.map(|table| table.multihop), Some(multihop));
            let grown =
                GossipTable::with_policy(GrowingGossipStore::new(), &zid(9), WhatAmI::Peer, policy);
            assert_eq!(
                grown.map(|table| table.node_count()),
                Some(1),
                "its own node's row"
            );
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
        table.face_up(5, hub_seen(&hub));
        take_lists(&mut table);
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
        let (_, dials) = owed_said(&mut table, &owed);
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

    /// A face that takes nothing is owed each thing once however often it is told anew, costs no
    /// other face its own, and is told all of it in one list when it takes one, written from the
    /// nodes as they then stand: the newest sequence number, and nothing of a node let go of.
    /// Turned red by a debt cleared before the face took the list, one kept after, one that grows
    /// with the lists, or one that outlives its node.
    #[test]
    fn a_face_that_takes_nothing_is_owed_one_list_of_the_nodes_as_they_stand() {
        fn check<S: GossipStore>(store: S) {
            let mut table = GossipTable::with_policy(
                store,
                &zid(9),
                WhatAmI::Peer,
                policy_of(WhatAmI::Peer, true),
            )
            .expect("a zid");
            let mut bytes = Vec::new();
            table.face_up(1, hub_seen(&zid(1)));
            assert!(
                table.tell(1, &mut Owed::growing(&mut bytes), |_| false),
                "a list not taken is owed"
            );
            for n in [2u8, 3] {
                table.face_up(u64::from(n), identity(n, WIRE_PEER, None).seen());
                assert!(!table.tell(u64::from(n), &mut Owed::growing(&mut bytes), |_| true));
                assert!(
                    table.owing_faces().any(|face| face == 1),
                    "the first face is owed still"
                );
            }
            take_faces_but(&mut table, 1);
            table.face_down(3);
            assert!(table.owes_list(1) && !table.owes_list(2));

            let mut heard = Vec::new();
            assert!(!table.tell(1, &mut Owed::growing(&mut bytes), |list| {
                heard = read(list);
                true
            }));
            let own_sn = table.node(SELF_ROW).expect("its own node").sn;
            let own = heard.iter().find(|entry| entry.zid == Some(zid(9)));
            assert_eq!(own.map(|entry| entry.sn), Some(own_sn), "as it now stands");
            let mut zids: Vec<_> = heard.iter().filter_map(|entry| entry.zid.clone()).collect();
            zids.sort_unstable();
            assert_eq!(zids, [zid(1), zid(2), zid(9)], "each once, and not 3");
            assert!(!table.owes_lists());
            assert!(!table.tell(1, &mut Owed::growing(&mut bytes), |_| {
                panic!("a face owed nothing is sent nothing")
            }));
            assert_eq!(table.counts(), GossipCounts::default());
        }

        fn take_faces_but<S: GossipStore>(table: &mut GossipTable<S>, but: u64) {
            let faces: Vec<u64> = table.owing_faces().filter(|face| *face != but).collect();
            for face in faces {
                assert!(!table.tell(face, &mut Owed::growing(&mut Vec::new()), |_| true));
            }
        }

        check(Ample::new());
        check(GrowingGossipStore::new());
    }

    /// A face that goes down, or comes up again in its place, takes what it was owed with it, and
    /// lists forgotten are owed to no face. Turned red by a table that says it owes a list it has
    /// no face for.
    #[test]
    fn a_face_gone_and_lists_forgotten_leave_nothing_owed() {
        let (one, two) = (zid(1), zid(2));
        let mut table = table_of::<8, 2, 4>(9);
        table.face_up(1, hub_seen(&one));
        assert!(table.owes_lists(), "CONTROL: the bootstrap");
        table.face_down(1);
        assert!(!table.owes_lists(), "gone with its face");

        table.face_up(1, hub_seen(&one));
        table.face_up(1, FaceSeen::default());
        assert!(!table.owes_lists(), "the row's face is another");

        table.face_up(1, hub_seen(&one));
        table.face_up(2, hub_seen(&two));
        table.forget_lists();
        assert!(!table.owes_lists());
        assert_eq!(table.owing_faces().count(), 0);
        table.face_down(1);
        table.face_up(3, hub_seen(&one));
        assert_eq!(
            take_lists(&mut table).len(),
            1,
            "a new face is owed its own"
        );
    }

    /// An older gateway is told of a new one once that answers the question behind the
    /// declarations, or goes, or can be asked nothing: until then its lists name the new node and
    /// leave the session's links out, and the list that names them has a newer number. The new one is
    /// told every link at once. Turned red by a list that names the link before, by one that names it
    /// under the number the face has read, or by an answer that speaks of less than the session
    /// declared taken for the end.
    #[test]
    fn an_older_gateway_is_told_of_a_new_one_once_that_answers() {
        fn check<S: GossipStore>(store: S) {
            let mut table = GossipTable::new(store, &zid(9), WhatAmI::Peer).expect("a zid");
            let up = |table: &mut GossipTable<S>, n: u8, wire| {
                table.face_up(u64::from(n), identity(n, wire, None).seen());
            };
            // The session's own entry of what `face` is told: its number and its links.
            let told = |table: &mut GossipTable<S>, face| {
                let mut said = None;
                let left = table.tell(face, &mut Owed::growing(&mut Vec::new()), |list| {
                    said = Some(read(list));
                    true
                });
                assert!(!left && !table.owes_list(face));
                let own = |entry: &Entry| entry.psid == SELF_ROW as u64;
                let said = said.unwrap_or_default();
                said.into_iter().find(own).map(|own| (own.sn, own.links))
            };
            let links = |told: Option<(u64, Vec<u64>)>| told.map_or(0, |(_, links)| links.len());
            let asking = |table: &GossipTable<S>| table.asking_faces().collect::<Vec<_>>();
            up(&mut table, 4, WIRE_PEER);
            up(&mut table, 1, WIRE_ROUTER);
            assert_eq!(asking(&table), [], "the first gateway takes over from none");
            up(&mut table, 2, WIRE_ROUTER);
            assert_eq!(asking(&table), [2]);
            let left_out = told(&mut table, 1).expect("the bootstrap names the session");
            assert_eq!(left_out.1, [], "and none of its links");
            assert_eq!(
                links(told(&mut table, 2)),
                3,
                "the new gateway is told them all"
            );
            assert!(table.handover(2).left_out(&table.handover(1)));

            assert!(table.ask(2, || Asked::NoRoom), "it is to be asked again");
            assert!(!table.ask(2, || Asked::Under(7)));
            up(&mut table, 5, WIRE_PEER);
            assert_eq!(told(&mut table, 1), None, "a new node and no links");
            assert!(!table.answered(2, 6, false) && !table.answered(1, 7, false));
            assert!(table.answered(2, 7, true), "less than was declared");
            assert!(!table.owes_list(1));
            assert_eq!(asking(&table), [2], "asked again");
            assert!(!table.ask(2, || Asked::Under(8)));
            assert!(table.answered(2, 8, false));
            assert!(!table.handover(2).left_out(&table.handover(1)));
            let (sn, named) = told(&mut table, 1).expect("the links are owed");
            assert_eq!(named.len(), 4);
            assert!(sn > left_out.0, "{sn} is read as new after {}", left_out.0);

            up(&mut table, 3, WIRE_ROUTER);
            assert_eq!(
                (links(told(&mut table, 1)), links(told(&mut table, 2))),
                (0, 0)
            );
            table.face_down(3);
            assert_eq!(
                (links(told(&mut table, 1)), links(told(&mut table, 2))),
                (4, 4)
            );
            up(&mut table, 3, WIRE_ROUTER);
            assert!(!table.ask(3, || Asked::Never));
            assert_eq!(
                (links(told(&mut table, 1)), links(told(&mut table, 2))),
                (5, 5)
            );
        }
        check(Ample::new());
        check(GrowingGossipStore::new());
    }

    /// What a face is owed of a node let go of is not told of the node that takes its row: the
    /// face hears of the second only what it is owed of the second. Turned red by a debt kept under
    /// the number of the row.
    #[test]
    fn what_is_owed_of_a_node_let_go_of_is_told_of_no_other() {
        fn check<S: GossipStore>(store: S) {
            let mut table = GossipTable::new(store, &zid(9), WhatAmI::Peer).expect("a zid");
            table.face_up(1, hub_seen(&zid(1)));
            take_lists(&mut table);
            // Node 3 says where it is, so the hub is owed it.
            let mut third =
                GossipTable::new(GrowingGossipStore::new(), &zid(3), WhatAmI::Peer).expect("a zid");
            third.set_self_locators([locator(3).as_str()]);
            third.face_up(0, identity(9, WIRE_PEER, None).seen());
            table.face_up(3, identity(3, WIRE_PEER, None).seen());
            for (_, list) in take_lists(&mut third) {
                table.received(3, &view(&list), &mut Owed::growing(&mut Vec::new()));
            }
            assert!(table.owes_list(1), "CONTROL: the hub is owed node 3");
            let row = table.row_of(&Zid::from_slice(&zid(3)));
            table.face_down(3);
            let named = hub_bootstrap(&[locator(1)], &[4]);
            table.received(1, &view(&named), &mut Owed::growing(&mut Vec::new()));
            assert_eq!(
                table.row_of(&Zid::from_slice(&zid(4))),
                row,
                "CONTROL: node 4 took its row"
            );
            let told: Vec<Option<Vec<u8>>> = take_lists(&mut table)
                .iter()
                .flat_map(|(_, list)| read(list))
                .map(|entry| entry.zid)
                .collect();
            assert!(!told.contains(&Some(zid(4))), "told of node 4: {told:?}");
        }
        check(Ample::new());
        check(GrowingGossipStore::new());
    }

    /// The dials of a span read back as they were written: zid and locators, in order.
    #[test]
    fn owed_dials_read_back_as_written() {
        let mut span = vec![0u8; 256];
        let mut owed = Owed::new(&mut span);
        let mut kept = FixedLocators::<2>::default();
        assert!(kept.keep("tcp/1.2.3.4:5") && kept.keep("udp/1.2.3.4:5"));
        assert!(owed.push_dial(&Zid::from_slice(&zid(3)), &kept, 0));
        assert!(owed.push_dial(&Zid::from_slice(&zid(4)), &FixedLocators::<2>::default(), 0));
        assert_eq!(
            named(&owed),
            [
                (
                    zid(3),
                    vec!["tcp/1.2.3.4:5".to_string(), "udp/1.2.3.4:5".to_string()]
                ),
                (zid(4), vec![])
            ]
        );
    }

    /// A face comes up, hears a list that names two nodes to dial, and goes down, with every
    /// allocation of the thread refused: the table takes nothing of the heap. Each step answers
    /// `None` where it fails, since a panic under the refusal could not allocate its message.
    /// Turned red, as an aborted test process, by an owned list, an owned message or a vector
    /// anywhere in the three.
    #[test]
    fn a_face_comes_and_goes_with_the_heap_refusing() {
        // One list tells the hub: the bootstrap, and under multihop the two nodes its own list
        // introduced beside it.
        for (multihop, expected) in [(false, (1, 2, 1)), (true, (1, 2, 1))] {
            assert_eq!(
                heap_refusing(multihop),
                Some(expected),
                "multihop {multihop}: only the session's own node once the hub left"
            );
        }
    }

    /// What `a_face_comes_and_goes_with_the_heap_refusing` reads: the lists sent, the
    /// dials named and the nodes held once the face went down.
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
            table.face_up(5, hub_seen(&hub));
            let view = LinkstateListView::decode(&mut SceCursor::new(&list)).ok()?;
            table.received(5, &view, &mut owed);
            let dials = owed.dials().count();
            owed.clear();
            let mut lists = 0;
            if table.tell(5, &mut owed, |_| {
                lists += 1;
                true
            }) {
                return None;
            }
            table.face_down(5);
            Some((lists, dials, table.node_count()))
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
        /// The lists by face, as their bytes, and the dials.
        type Wrote = (Vec<(u64, Vec<u8>)>, Vec<(Vec<u8>, Vec<String>)>);
        fn said<S: GossipStore>(
            table: &mut GossipTable<S>,
            event: impl FnOnce(&mut GossipTable<S>, &mut Owed<'_>),
        ) -> Wrote {
            let mut span = vec![0u8; 4096];
            let mut owed = Owed::new(&mut span);
            event(table, &mut owed);
            (take_lists(table), named(&owed))
        }
        let up_fixed = said(&mut fixed, |table, _| table.face_up(5, hub_seen(&hub)));
        let up_held = said(&mut held, |table, _| table.face_up(5, hub_seen(&hub)));
        assert!(
            !up_fixed.0.is_empty(),
            "CONTROL: the hub is told the session"
        );
        assert_eq!(up_held, up_fixed);
        let heard_fixed = said(&mut fixed, |table, owed| {
            table.received(5, &view(&list), owed)
        });
        let heard_held = said(&mut held, |table, owed| {
            table.received(5, &view(&list), owed)
        });
        assert!(!heard_fixed.1.is_empty(), "CONTROL: a node is dialled");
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

    /// The graph's text of a single-hop table: the session's node and each face's far end in the
    /// order of the faces' ids, numbered from 0, a node two faces reach written once, each labelled
    /// with its zid's zenoh text, as upstream's admin space writes a single-hop \`Gossip\` graph.
    /// Turned red by faces written in the order of their slots, by a far end written twice, or by
    /// a label that is not the zid's zenoh text.
    #[test]
    fn a_single_hop_graph_reads_as_upstreams() {
        let mut table = table_of::<6, 2, 4>(1);
        // Slots fill in the order the faces come; ids are not in that order.
        for (face, n) in [(9, 3), (2, 2), (5, 3), (7, 4)] {
            table.face_up(face, identity(n, WIRE_PEER, None).seen());
        }
        let mut text = String::new();
        table.write_graph(&mut text);
        let mut expected = String::from("graph {\n");
        for (index, n) in [1u8, 2, 3, 4].into_iter().enumerate() {
            let hex = wz_session_core::zid_hex::zid_to_zenoh_hex(&zid(n));
            expected.push_str(&format!("    {index} [ label = \"{hex}\" ]\n"));
        }
        expected.push_str("}\n");
        assert_eq!(text, expected);
    }

    /// A multihop table writes each node once and an edge between each two that link to each
    /// other, costed as the graph costs it, over either store: the hub, the two it linked and this
    /// node, and the hub's three links. Turned red by an edge written for a link only one end
    /// states, by an edge written twice, or by a cost that is not the graph's.
    #[test]
    fn a_multihop_graph_holds_its_nodes_and_edges() {
        let policy = policy_of(WhatAmI::Peer, true);
        let list = hub_list(&[locator(1)], &[2, 3], true);
        let hub = zid(1);
        let mut fixed =
            GossipTable::with_policy(Ample::new(), &zid(9), WhatAmI::Peer, policy).expect("a zid");
        let mut grown =
            GossipTable::with_policy(GrowingGossipStore::new(), &zid(9), WhatAmI::Peer, policy)
                .expect("a zid");
        let mut span = vec![0u8; 8192];
        fixed.face_up(5, hub_seen(&hub));
        fixed.received(5, &view(&list), &mut Owed::new(&mut span));
        let mut bytes = Vec::new();
        grown.face_up(5, hub_seen(&hub));
        grown.received(5, &view(&list), &mut Owed::growing(&mut bytes));
        // Each line without its numbers: a node's label, or an edge's cost.
        let shape = |text: &str| {
            let mut lines: Vec<String> = text
                .lines()
                .filter_map(|line| line.split_once("label").map(|(_, rest)| rest.to_string()))
                .collect();
            lines.sort_unstable();
            lines
        };
        let mut expected: Vec<String> = [9u8, 1, 2, 3]
            .into_iter()
            .map(|n| {
                let hex = wz_session_core::zid_hex::zid_to_zenoh_hex(&zid(n));
                format!(" = \"{hex}\" ]")
            })
            .chain([9u8, 2, 3].into_iter().map(|n| {
                let cost = wz_routing_graph::edge_cost(
                    &Zid::from_slice(&zid(1)),
                    &Zid::from_slice(&zid(n)),
                    wz_routing_graph::LinkEdgeWeight::DEFAULT,
                );
                format!(" = \"{cost:?}\" ]")
            }))
            .collect();
        expected.sort_unstable();
        let mut text = String::new();
        fixed.write_graph(&mut text);
        assert_eq!(shape(&text), expected, "{text}");
        assert_eq!(
            text.matches(" -- ").count(),
            3,
            "the hub to each and to this node: {text}"
        );
        let mut grown_text = String::new();
        grown.write_graph(&mut grown_text);
        assert_eq!(
            grown_text, text,
            "the growing store's graph is the fixed one's"
        );
    }

    /// A span kept between calls is owed into again where its dials end, and they are read back
    /// from its bytes alone, until it is cleared. Turned red by a `resume` that writes over what was
    /// owed, by a `used` that is not where the dials end, or by dials left after a clear.
    #[test]
    fn a_resumed_span_owes_after_its_dials() {
        let mut kept = FixedLocators::<1>::default();
        assert!(kept.keep("tcp/1.2.3.4:5"));
        let mut span = OwedSpan::over(vec![0u8; 256]);
        assert!(!span.owes());
        assert!(span.with(|owed| owed.push_dial(&Zid::from_slice(&zid(2)), &kept, 0)));
        assert!(span.with(|owed| owed.push_dial(&Zid::from_slice(&zid(3)), &kept, 0)));
        let zids: Vec<Vec<u8>> = span.dials().map(|dial| dial.zid().to_vec()).collect();
        assert_eq!(zids, [zid(2), zid(3)]);
        span.clear();
        assert!(!span.owes());
        assert_eq!(span.dials().count(), 0);
        // A dial count past the span is held to the span.
        assert_eq!(Owed::resume(&mut [0u8; 256], 999).used(), 256);
    }

    /// A table owes its dials and writes its lists in one room, of either kind: a list told beside
    /// a dial leaves the dial owed, none is told while the caller begins the dials, and the room
    /// given back owes nothing. Turned red by a list written over the dials, by a `tell` with no
    /// room that settles the face, or by a `dials_begun` that keeps what was begun.
    #[test]
    fn a_tables_dials_and_lists_share_its_room() {
        fn check<R: OwedRoom>(room: R) {
            let policy = GossipPolicy::shipped(WhatAmI::Peer);
            let store = GrowingGossipStore::new();
            let table =
                GossipTable::with_policy(store, &zid(9), WhatAmI::Peer, policy).expect("a zid");
            let mut owing = OwingTable::over(table, room);
            assert!(owing.take_dials().is_none(), "CONTROL: no dial is owed");
            let mut kept = FixedLocators::<1>::default();
            assert!(kept.keep("tcp/1.2.3.4:5"));
            let room = owing.room.as_mut().expect("the room is held");
            assert!(room.with(|owed| owed.push_dial(&Zid::from_slice(&zid(2)), &kept, 0)));
            owing.table_mut().face_up(5, hub_seen(&zid(3)));
            assert!(owing.owes_dials() && owing.table().owes_list(5));

            let taken = owing.take_dials().expect("a dial is owed");
            assert!(owing.tell(5, |_| panic!("no room to write a list in")));
            assert_eq!(taken.dials().count(), 1);
            owing.dials_begun(taken);
            assert!(!owing.owes_dials());

            let room = owing.room.as_mut().expect("the room is back");
            assert!(room.with(|owed| owed.push_dial(&Zid::from_slice(&zid(4)), &kept, 0)));
            let mut told = 0;
            assert!(!owing.tell(5, |list| {
                told = list.len();
                true
            }));
            assert_ne!(told, 0, "the list was written");
            let left = owing.take_dials().expect("the dial is owed still");
            let zids: Vec<Vec<u8>> = left.dials().map(|dial| dial.zid().to_vec()).collect();
            assert_eq!(zids, [zid(4)]);
        }
        check(OwedSpan::over(vec![0u8; 1024]));
        check(GrownSpan::default());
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
            let piece = FrameText::new(&text);
            let locators: Vec<LocatorParts<'_>> = (0..LOCATORS)
                .map(|_| LocatorParts {
                    locator: Bounded::new(FrameTextRun::one(&piece)).expect("a row's text"),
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
        assert!(owed_span_bytes(17, 4) >= VLE_LEN + 17 * longest_entry_bytes(17, 4));
    }
}
