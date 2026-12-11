// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The record a host with no heap lends its scouting window: each Hello the window takes kept as
//! the datagram it arrived in, in one arena of bytes, and read through the codec's view of those
//! bytes when it is delivered.
//!
//! zenoh-pico bounds a Hello by its datagram and its heap alone: its decoder reads every locator
//! the count names (`vendor/zenoh-pico/src/protocol/codec/message.c` @
//! `*a_loc = _z_locator_array_make(len);`) and its record copies each
//! (`vendor/zenoh-pico/src/session/scout.c` @
//! `hello->_locators = _z_string_svec_make(locator_count);`). So the table keeps the Hello whole,
//! and bounds only what fixed storage must: how many Hellos and how many bytes it holds, each
//! Hello that does not fit counted ([`HelloTable::refused`]), and, where a reader lends the
//! locators from views of its own, how many it lends and how long each may be, each one not lent
//! counted on its Hello ([`HelloSummary::skipped`]).

use wz_codecs::whatami::WhatAmI;

use crate::bounded::{rows_of, rows_of_mut};
use crate::caps;
use crate::ext_admit::{ChainRules, ScoutingExtRule};
use crate::limits::RuntimeLimits;
use crate::scout_initiator::hello_advances_window;
use crate::session_zid::{SessionZid, ZID_MAX};

use super::read_hello;
use super::window::HelloRecord;

/// The bytes a variable-length integer takes for `value`: seven bits a byte.
const fn vle_bytes(mut value: usize) -> usize {
    let mut bytes: usize = 1;
    while value >= 0x80 {
        value >>= 7;
        bytes = bytes.saturating_add(1);
    }
    bytes
}

/// The wire length of a Hello with a zid of [`ZID_MAX`] bytes and `locators` locators of
/// `locator_len` bytes each: its header, version and role byte, the zid, the count, and each
/// locator with its length.
pub const fn hello_wire_bytes(locators: usize, locator_len: usize) -> usize {
    let locator = vle_bytes(locator_len).saturating_add(locator_len);
    3usize
        .saturating_add(ZID_MAX)
        .saturating_add(vle_bytes(locators))
        .saturating_add(locators.saturating_mul(locator))
}

/// A table's arena: storage, which only the build can size, so its length reads the build's
/// bounds. It holds `MAX_SCOUT_HELLOS` of the largest Hello a window kept whole before it kept
/// bytes, `SCOUT_HELLO_LOCATORS` locators of the build's `MAX_LOCATOR_LEN`, so a window whose
/// every Hello is that large records as many as before. It judges no locator: a reader lends one
/// by the runtime limits' longest ([`TableHello::read`]).
type Arena = [u8; {
    // The bounds named in the length's own block, where a reader of limits sees them size the
    // array and nothing else.
    let locators = caps::SCOUT_HELLO_LOCATORS;
    let locator_len = caps::MAX_LOCATOR_LEN;
    caps::MAX_SCOUT_HELLOS * hello_wire_bytes(locators, locator_len)
}];

/// The bytes of a table's arena.
pub const ARENA_BYTES: usize = core::mem::size_of::<Arena>();

/// The Hellos a window records, in arrival order, as the bytes each arrived in: at most
/// `MAX_SCOUT_HELLOS` of them within [`ARENA_BYTES`]. A Hello the table has no room for is
/// counted and not recorded.
///
/// Every field of an empty table is zero, so a `static` of one ([`Self::new`]) is memory the
/// image reserves and its file holds none of, and one laid in memory a host was handed
/// ([`Self::empty_in`]) is written there as zeroes alone; a window clears the table it is lent
/// ([`Self::clear`]) and writes only the bytes of the Hellos it takes.
pub struct HelloTable {
    bytes: Arena,
    /// Where each recorded Hello ends in `bytes`; the first begins at zero and each other where
    /// the one before it ends.
    ends: [usize; caps::MAX_SCOUT_HELLOS],
    held: usize,
    /// The length of the Hello staged after those recorded, zero when none is: one that did not
    /// fit stages nothing, and its commit is counted as refused.
    staged: usize,
    refused: usize,
    /// Whether a Hello's chain is read past an unknown mandatory entry
    /// ([`ScoutingExtRule::ReadPast`]) or refused at it ([`ScoutingExtRule::Refuse`]), as the
    /// host asked for its window ([`Self::read_chains_by`]): refused until it asks, as zenoh-pico's
    /// scout reads it. A flag, so an empty table stays all zero.
    reads_past: bool,
    /// Whether a Hello's chain is judged by C33's rules as well as zenoh-pico's reading
    /// ([`ChainRules::Body`]), as the host asked for its window ([`Self::read_chains_by`]): by
    /// zenoh-pico's alone until it asks. A flag, so an empty table stays all zero.
    #[cfg(feature = "ext-body-rules")]
    body_rules: bool,
}

impl Default for HelloTable {
    fn default() -> Self {
        Self::new()
    }
}

impl HelloTable {
    /// A table of no Hello, which a `static` can hold.
    pub const fn new() -> Self {
        Self {
            bytes: [0; ARENA_BYTES],
            ends: [0; caps::MAX_SCOUT_HELLOS],
            held: 0,
            staged: 0,
            refused: 0,
            reads_past: false,
            #[cfg(feature = "ext-body-rules")]
            body_rules: false,
        }
    }

    /// A table of no Hello, as [`Self::new`] makes one, written in place at `place` with no copy
    /// of it on any stack: what a host lays in memory it was handed for one window.
    ///
    /// # Safety
    /// `place` is valid for writes of a table and aligned for one; what it held is not dropped.
    pub unsafe fn empty_in(place: core::ptr::NonNull<Self>) {
        // SAFETY: the caller's. Every field is an integer, an array of integers or a flag, each
        // zero in the table `Self::new` makes, so all zero bytes are that table.
        unsafe { place.as_ptr().write_bytes(0, 1) };
    }

    /// Read each Hello's chain by `chains`, and judge it by `rules`, from the next Hello staged
    /// on, and each Hello recorded by them when it is read: a host asks it of each window it lends
    /// the table to, `ScoutingExtRule::under` the session's `scouting-ext-read-past` policy and
    /// `ChainRules::under` its `ext-body-rules` policy. A cleared table keeps them.
    pub fn read_chains_by(&mut self, chains: ScoutingExtRule, rules: ChainRules) {
        self.reads_past = chains == ScoutingExtRule::ReadPast;
        #[cfg(feature = "ext-body-rules")]
        {
            self.body_rules = rules == ChainRules::Body;
        }
        #[cfg(not(feature = "ext-body-rules"))]
        let _ = rules;
    }

    /// The rules each Hello's chain is judged by ([`Self::read_chains_by`]).
    pub fn chain_rules(&self) -> ChainRules {
        #[cfg(feature = "ext-body-rules")]
        if self.body_rules {
            return ChainRules::Body;
        }
        ChainRules::Pico
    }

    /// The rule each Hello's chain is read by ([`Self::read_chains_by`]).
    pub fn chains(&self) -> ScoutingExtRule {
        if self.reads_past {
            ScoutingExtRule::ReadPast
        } else {
            ScoutingExtRule::Refuse
        }
    }

    /// No Hello recorded and none refused, for the next window.
    pub fn clear(&mut self) {
        self.held = 0;
        self.staged = 0;
        self.refused = 0;
    }

    /// The ends of the rows, their count read as data (`bounded::rows_of`): every walk and lookup of them is
    /// one body whatever the build's `MAX_SCOUT_HELLOS`, where the array's own is compiled to it.
    fn ends(&self) -> &[usize] {
        rows_of(&self.ends)
    }

    /// The arena of the rows' bytes, its length read as data, as [`Self::ends`].
    fn bytes(&self) -> &[u8] {
        rows_of(&self.bytes)
    }

    /// Where the recorded Hellos end, and the next one begins.
    fn recorded_end(&self) -> usize {
        self.held
            .checked_sub(1)
            .and_then(|last| self.ends().get(last))
            .copied()
            .unwrap_or(0)
    }

    /// The `k`th Hello recorded.
    fn entry(&self, k: usize) -> Option<TableHello<'_>> {
        if k >= self.held {
            return None;
        }
        let start = match k.checked_sub(1) {
            Some(before) => *self.ends().get(before)?,
            None => 0,
        };
        let end = *self.ends().get(k)?;
        Some(TableHello {
            bytes: self.bytes().get(start..end)?,
            chains: self.chains(),
            rules: self.chain_rules(),
        })
    }

    /// The Hellos recorded, in arrival order.
    pub fn iter(&self) -> impl DoubleEndedIterator<Item = TableHello<'_>> + '_ {
        (0..self.held).filter_map(|k| self.entry(k))
    }

    /// The first Hello recorded.
    pub fn first(&self) -> Option<TableHello<'_>> {
        self.entry(0)
    }

    /// How many Hellos are recorded.
    pub fn len(&self) -> usize {
        self.held
    }

    /// Whether none is.
    pub fn is_empty(&self) -> bool {
        self.held == 0
    }

    /// How many Hellos the window took and the table had no room for: past `MAX_SCOUT_HELLOS`, or
    /// past the bytes the Hellos before them left.
    pub fn refused(&self) -> usize {
        self.refused
    }

    /// Hand each Hello recorded to `on_hello` in upstream's delivery order, last responder first,
    /// lent where the table keeps it ([`super::deliver_in_upstream_order`] says why the
    /// order is upstream's): the number delivered.
    pub fn deliver_in_upstream_order(&self, mut on_hello: impl FnMut(TableHello<'_>)) -> usize {
        // Walked from the last end down: each Hello begins where the one before it ends, so one
        // pass reads each bound once, where an iterator of entries reversed bounds-checked both.
        let mut ends = self.ends().get(..self.held).unwrap_or_default();
        let (chains, rules) = (self.chains(), self.chain_rules());
        while let Some((&end, before)) = ends.split_last() {
            let start = before.last().copied().unwrap_or(0);
            if let Some(bytes) = self.bytes().get(start..end) {
                on_hello(TableHello {
                    bytes,
                    chains,
                    rules,
                });
            }
            ends = before;
        }
        self.held
    }
}

impl HelloRecord for HelloTable {
    fn stage(&mut self, bytes: &[u8], exit_on_first: bool) -> bool {
        self.staged = 0;
        let Some(advertised) = advertised_locators(bytes, self.chains(), self.chain_rules()) else {
            return false;
        };
        if !hello_advances_window(exit_on_first, advertised) {
            return false;
        }
        // Copied after the Hellos recorded when there is a row and room for it; one that has
        // neither still advances the window, and is counted when the machine takes it.
        let start = self.recorded_end();
        let rows = self.ends().len();
        let arena = rows_of_mut(&mut self.bytes);
        let room = (self.held < rows)
            .then(|| start.checked_add(bytes.len()))
            .flatten()
            .and_then(|end| arena.get_mut(start..end));
        if let Some(room) = room {
            room.copy_from_slice(bytes);
            self.staged = bytes.len();
        }
        true
    }

    fn commit(&mut self) {
        let end = self.recorded_end().saturating_add(self.staged);
        match rows_of_mut(&mut self.ends).get_mut(self.held) {
            Some(slot) if self.staged != 0 => {
                *slot = end;
                self.held = self.held.saturating_add(1);
            }
            _ => self.refused = self.refused.saturating_add(1),
        }
        self.staged = 0;
    }
}

/// How many locators the Hello `bytes` advertises, or `None` when it is no Hello a window takes:
/// one that does not read, whose chain `chains` refuses as `rules` judge it, or that names a zid
/// no node has.
fn advertised_locators(bytes: &[u8], chains: ScoutingExtRule, rules: ChainRules) -> Option<usize> {
    let hello = read_hello(bytes, chains, rules)?.body;
    SessionZid::new(hello.zid.into_inner().as_slice()).ok()?;
    Some(
        hello
            .locators
            .as_option()
            .map_or(0, |list| list.inner().len()),
    )
}

/// The storage a lookup keeps the Hello of the node it found in ([`FirstHello`]), which only the
/// build can size, so its length reads the build's bounds: one Hello of `SCOUT_HELLO_LOCATORS`
/// locators of the build's `MAX_LOCATOR_LEN`, the largest a row of a table is sized for. It judges
/// no locator, as a table's arena judges none.
pub type FirstHelloBytes = [u8; {
    // The bounds named in the length's own block, where a reader of limits sees them size the
    // array and nothing else.
    let locators = caps::SCOUT_HELLO_LOCATORS;
    let locator_len = caps::MAX_LOCATOR_LEN;
    hello_wire_bytes(locators, locator_len)
}];

/// The bytes of a lookup's record of one Hello ([`FirstHelloBytes`]).
pub const FIRST_HELLO_BYTES: usize = core::mem::size_of::<FirstHelloBytes>();

/// The record of a window that looks for one node: the first Hello it takes, kept whole where it
/// was read, and none after it read. What a dial walk that looks its node up lends its window, in
/// fixed storage of one Hello which each datagram is read into ([`Self::reading`]): a Hello longer
/// than [`FIRST_HELLO_BYTES`] is read into it by no socket whole and handed to nobody, so a window
/// that ends at its first Hello waits for one it can keep, where a table's would end with nothing
/// kept.
pub struct FirstHello {
    bytes: FirstHelloBytes,
    mark: FirstMark,
}

/// How much of a [`FirstHello`]'s bytes a window took and how it reads them: what a window records
/// in, the bytes it is handed being the record's own.
struct FirstMark {
    /// The length of the Hello kept, zero for none.
    kept: usize,
    /// The length of the Hello staged, zero for none.
    staged: usize,
    chains: ScoutingExtRule,
    rules: ChainRules,
}

impl Default for FirstHello {
    fn default() -> Self {
        Self::new()
    }
}

impl FirstHello {
    /// A record of no Hello, whose chains are read as zenoh-pico's scout reads them until its host
    /// asks otherwise ([`Self::read_chains_by`]).
    pub const fn new() -> Self {
        Self {
            bytes: [0; FIRST_HELLO_BYTES],
            mark: FirstMark {
                kept: 0,
                staged: 0,
                chains: ScoutingExtRule::Refuse,
                rules: ChainRules::Pico,
            },
        }
    }

    /// Read each Hello's chain by `chains` and judge it by `rules`, as a table does
    /// ([`HelloTable::read_chains_by`]). A cleared record keeps them.
    pub fn read_chains_by(&mut self, chains: ScoutingExtRule, rules: ChainRules) {
        self.mark.chains = chains;
        self.mark.rules = rules;
    }

    /// No Hello kept, for the next window.
    pub fn clear(&mut self) {
        self.mark.kept = 0;
        self.mark.staged = 0;
    }

    /// The record a window that ends at its first Hello takes it in, and the bytes it lies in:
    /// each datagram is read to their start and handed to the window from there. No bytes where a
    /// Hello is kept, so nothing is read over it; the reader stops at the Hello the window takes.
    pub fn reading(&mut self) -> (&mut dyn HelloRecord, &mut [u8]) {
        let Self { bytes, mark } = self;
        let room = match mark.kept {
            0 => &mut bytes[..],
            _ => &mut [],
        };
        (mark, room)
    }

    /// The Hello kept, lent where the record keeps it; `None` before a window took one.
    pub fn hello(&self) -> Option<TableHello<'_>> {
        let mark = &self.mark;
        if mark.kept == 0 {
            return None;
        }
        Some(TableHello {
            bytes: self.bytes.get(..mark.kept)?,
            chains: mark.chains,
            rules: mark.rules,
        })
    }
}

impl HelloRecord for FirstMark {
    fn stage(&mut self, bytes: &[u8], exit_on_first: bool) -> bool {
        self.staged = 0;
        let Some(advertised) = advertised_locators(bytes, self.chains, self.rules) else {
            return false;
        };
        if !hello_advances_window(exit_on_first, advertised) {
            return false;
        }
        self.staged = bytes.len();
        true
    }

    fn commit(&mut self) {
        self.kept = self.staged;
        self.staged = 0;
    }
}

/// One Hello a table recorded, lent where the table keeps it.
#[derive(Clone, Copy, Debug)]
pub struct TableHello<'a> {
    bytes: &'a [u8],
    /// The rule the table staged it by, which reads it again.
    chains: ScoutingExtRule,
    /// The rules the table judged its chain by, which judge it again.
    rules: ChainRules,
}

/// What a recorded Hello says, read by [`TableHello::read`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HelloSummary<'a> {
    /// Protocol version byte, verbatim from the wire.
    pub version: u8,
    /// The peer's role, `None` for bits no role maps to.
    pub whatami: Option<WhatAmI>,
    /// The peer's zid, as the Hello carries it where the table keeps it: one that names a node,
    /// as a table takes no other ([`HelloRecord::stage`]).
    pub zid: &'a [u8],
    /// How many locators were lent.
    pub kept: usize,
    /// How many locators the Hello advertised and were not lent: past the reader's views, or
    /// longer than the `MAX_LOCATOR_LEN` the build's runtime limits state.
    pub skipped: usize,
}

impl<'a> TableHello<'a> {
    /// The Hello read ([`Self::read_each`]), the locators it lends written into `views`, as many
    /// as they hold.
    pub fn read(self, views: &mut [&'a str]) -> Option<HelloSummary<'a>> {
        self.read_each(views.len(), &mut |at, text| {
            if let Some(view) = views.get_mut(at) {
                *view = text;
            }
        })
    }

    /// The Hello read, its locators handed to `lend` in wire order, each with how many were handed
    /// before it, as views of the bytes the table keeps: each at most the `MAX_LOCATOR_LEN` the
    /// build's runtime limits state, `most` of them, and each other one skipped, never cut short,
    /// and counted. `None` for bytes that no longer read as the Hello the window took, which a
    /// table never holds.
    ///
    /// Out of line: every reader of a recorded Hello (a delivery, an open dialling the node it
    /// found) calls the one read.
    #[inline(never)]
    pub fn read_each(
        self,
        most: usize,
        lend: &mut dyn FnMut(usize, &'a str),
    ) -> Option<HelloSummary<'a>> {
        let hello = read_hello(self.bytes, self.chains, self.rules)?.body;
        // Lent, not checked again: `stage` took the Hello only when its zid names a node.
        let zid: &'a [u8] = hello.zid.into_inner().as_slice();
        let locator_len = RuntimeLimits::BUILD.max_locator_len_held();
        let mut kept: usize = 0;
        let mut skipped: usize = 0;
        if let Some(list) = hello.locators.as_option() {
            for entry in list.inner().iter() {
                let text: &'a str = entry.locator.into_inner().as_str();
                if kept < most && locator_len.admits(text.len()) {
                    lend(kept, text);
                    kept = kept.saturating_add(1);
                } else {
                    skipped = skipped.saturating_add(1);
                }
            }
        }
        Some(HelloSummary {
            version: hello.version,
            whatami: WhatAmI::from_wire(hello.cbyte),
            zid,
            kept,
            skipped,
        })
    }

    /// The Hello's bytes, as it arrived.
    pub fn bytes(self) -> &'a [u8] {
        self.bytes
    }
}

#[cfg(test)]
mod tests;
