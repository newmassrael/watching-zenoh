// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The record a host with no heap lends its scouting window: each Hello the window takes kept as
//! the datagram it arrived in, in bytes the host lends, and read through the codec's view of those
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

use crate::caps;
use crate::ext_admit::{ChainRules, ScoutingExtRule};
use crate::limit_binding::Quota;
use crate::limits::RuntimeLimits;
use crate::scout_initiator::hello_advances_window;
use crate::session_zid::{SessionZid, ZID_MAX};

use super::read_hello;
use super::window::HelloRecord;
use super::ScoutingHelloView;

/// The longest locator a Hello read carries: the codec refuses the whole Hello past it, as
/// upstream's, which reads a locator's length in one byte (`sources/codecs/locator.scxml`).
const WIRE_LOCATOR_MAX: usize = 255;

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

/// The most bytes of Hellos a table records: it keeps where each ends in 16 bits. Bytes it is lent
/// past them it leaves alone.
pub const MOST_RECORD_BYTES: usize = 0xFFFF;

/// Where each mark lies in the head of a table's bytes ([`MARKS_BYTES`]): each a native-endian
/// 16-bit word but the count of Hellos refused, which no bound of the table holds and so takes 32.
mod at {
    /// How many Hellos are recorded.
    pub(super) const HELD: usize = 0;
    /// Where the recorded Hellos end and the next begins: the last of [`ENDS`], kept beside them
    /// so the room a window reads into is found without a walk of them.
    pub(super) const END: usize = 2;
    /// The length of the Hello staged after those recorded, zero when none is: one that did not
    /// fit stages nothing, and its commit is counted as refused.
    pub(super) const STAGED: usize = 4;
    pub(super) const REFUSED: usize = 6;
    /// How the table reads a Hello's chain, [`READS_PAST`] and [`BODY_RULES`], and whether it reads
    /// on past the first, [`KEEPS_FIRST`].
    pub(super) const RULES: usize = 10;
    /// Where each recorded Hello ends in the bytes after the marks, `MAX_SCOUT_HELLOS` of them;
    /// the first begins at zero and each other where the one before it ends.
    pub(super) const ENDS: usize = 12;

    /// Whether a Hello's chain is read past an unknown mandatory entry
    /// ([`super::ScoutingExtRule::ReadPast`]) or refused at it, as the host asked for its window
    /// ([`super::HelloTable::read_chains_by`]): refused until it asks, as zenoh-pico's scout
    /// reads it.
    pub(super) const READS_PAST: u8 = 1;
    /// Whether a Hello's chain is judged by C33's rules as well as zenoh-pico's reading
    /// ([`super::ChainRules::BODY`]), as the host asked for its window: by zenoh-pico's alone
    /// until it asks.
    #[cfg(feature = "ext-body-rules")]
    pub(super) const BODY_RULES: u8 = 2;
    /// Whether the record is a lookup's ([`super::FirstHello`]), which reads no datagram after the
    /// Hello it took.
    pub(super) const KEEPS_FIRST: u8 = 4;
}

/// The bytes a table's marks take at the head of the bytes it is lent: where its Hellos end and
/// what it counted, every one zero in a table of none.
pub const MARKS_BYTES: usize = at::ENDS.saturating_add(caps::MAX_SCOUT_HELLOS.saturating_mul(2));

/// The marks of a table, in the head of the bytes it is lent, so the storage a host lends is all a
/// table takes and zeroing it is all a table of none needs.
pub struct Marks<'a> {
    head: &'a mut [u8; MARKS_BYTES],
}

impl Marks<'_> {
    /// These marks, lent on for as long as the answer lives.
    pub fn lend(&mut self) -> Marks<'_> {
        Marks {
            head: &mut *self.head,
        }
    }

    fn word(&self, at: usize) -> usize {
        self.head
            .get(at..)
            .and_then(<[u8]>::first_chunk::<2>)
            .map_or(0, |word| usize::from(u16::from_ne_bytes(*word)))
    }

    /// Set the word at `at` to `value`, which the table's bounds keep within 16 bits
    /// ([`MOST_RECORD_BYTES`], and `MAX_SCOUT_HELLOS` as `caps` holds it).
    fn set_word(&mut self, at: usize, value: usize) {
        if let Some(word) = self
            .head
            .get_mut(at..)
            .and_then(<[u8]>::first_chunk_mut::<2>)
        {
            *word = u16::try_from(value).unwrap_or(u16::MAX).to_ne_bytes();
        }
    }

    fn held(&self) -> usize {
        self.word(at::HELD)
    }

    fn end(&self) -> usize {
        self.word(at::END)
    }

    fn staged(&self) -> usize {
        self.word(at::STAGED)
    }

    /// Where the `k`th Hello recorded ends; `None` past those recorded.
    fn end_of(&self, k: usize) -> Option<usize> {
        (k < self.held()).then(|| self.word(at::ENDS.saturating_add(k.saturating_mul(2))))
    }

    fn refused(&self) -> usize {
        self.head
            .get(at::REFUSED..)
            .and_then(<[u8]>::first_chunk::<4>)
            .map_or(0, |count| {
                usize::try_from(u32::from_ne_bytes(*count)).unwrap_or(usize::MAX)
            })
    }

    fn count_refused(&mut self) {
        if let Some(count) = self
            .head
            .get_mut(at::REFUSED..)
            .and_then(<[u8]>::first_chunk_mut::<4>)
        {
            *count = u32::from_ne_bytes(*count).saturating_add(1).to_ne_bytes();
        }
    }

    fn rules(&self) -> u8 {
        self.head.get(at::RULES).copied().unwrap_or(0)
    }

    fn chain_rules(&self) -> ChainRules {
        #[cfg(feature = "ext-body-rules")]
        if self.rules() & at::BODY_RULES != 0 {
            return ChainRules::BODY;
        }
        ChainRules::PICO
    }

    fn chains(&self) -> ScoutingExtRule {
        if self.rules() & at::READS_PAST != 0 {
            ScoutingExtRule::ReadPast
        } else {
            ScoutingExtRule::Refuse
        }
    }

    /// Stage `bytes`, which lie after the Hellos recorded when `in_place`, as the Hello the
    /// window takes next: whether it is a Hello the window advances on. One with no row, or not in
    /// place, stages nothing and is counted when the machine takes it.
    fn stage_at(&mut self, bytes: &[u8], exit_on_first: bool, in_place: bool) -> bool {
        self.set_word(at::STAGED, 0);
        let Some(advertised) = advertised_locators(bytes, self.chains(), self.chain_rules()) else {
            return false;
        };
        if !hello_advances_window(exit_on_first, advertised) {
            return false;
        }
        if in_place && self.held() < caps::MAX_SCOUT_HELLOS {
            self.set_word(at::STAGED, bytes.len());
        }
        true
    }
}

/// The marks of a table a window reads each datagram into ([`HelloTable::reading`]): what it
/// stages lies where it was read, after the Hellos recorded.
impl HelloRecord for Marks<'_> {
    fn stage(&mut self, bytes: &[u8], exit_on_first: bool) -> bool {
        self.stage_at(bytes, exit_on_first, true)
    }

    fn commit(&mut self) {
        let (held, staged) = (self.held(), self.staged());
        if staged != 0 && held < caps::MAX_SCOUT_HELLOS {
            let end = self.end().saturating_add(staged);
            self.set_word(at::ENDS.saturating_add(held.saturating_mul(2)), end);
            // A lookup's record has no room for a next one: its next would begin past its bytes.
            let next = if self.rules() & at::KEEPS_FIRST != 0 {
                MOST_RECORD_BYTES
            } else {
                end
            };
            self.set_word(at::END, next);
            self.set_word(at::HELD, held.saturating_add(1));
        } else {
            self.count_refused();
        }
        self.set_word(at::STAGED, 0);
    }

    fn cut_short(&mut self) {
        self.count_refused();
    }

    fn read_from(&self) -> usize {
        self.end()
    }
}

/// The Hellos a window records, in arrival order, as the bytes each arrived in, in bytes its host
/// lends for the window: at most `MAX_SCOUT_HELLOS` of them, as many as the bytes hold. A Hello
/// the table has no room for is counted and not recorded.
///
/// The table's marks lie in the head of the bytes ([`MARKS_BYTES`]), and a window reads each
/// datagram into the bytes after the Hellos recorded ([`Self::reading`]), so a Hello it takes is
/// recorded where it was read and the bytes are all the storage a window's Hellos take: zenoh-pico
/// keeps the same list on its heap, a Hello at a time. A datagram longer than the bytes left is read
/// cut short, and one that names a Hello is counted as one the table had no room for.
pub struct HelloTable<'a> {
    marks: Marks<'a>,
    bytes: &'a mut [u8],
}

impl<'a> HelloTable<'a> {
    /// A table of no Hello over `bytes`, its marks in their first [`MARKS_BYTES`] and its Hellos
    /// in at most [`MOST_RECORD_BYTES`] after them, whose chains are read as zenoh-pico's scout
    /// reads them until its host asks otherwise ([`Self::read_chains_by`]). `None` for bytes too
    /// short to hold the marks.
    pub fn over(bytes: &'a mut [u8]) -> Option<Self> {
        let (head, rest) = bytes.split_first_chunk_mut::<MARKS_BYTES>()?;
        head.fill(0);
        let held = rest.len().min(MOST_RECORD_BYTES);
        Some(Self {
            marks: Marks { head },
            bytes: rest.get_mut(..held)?,
        })
    }

    /// Read each Hello's chain by `chains`, and judge it by `rules`, from the next Hello staged
    /// on, and each Hello recorded by them when it is read: a host asks it of each window it lends
    /// the table to, `ScoutingExtRule::under` the session's `scouting-ext-read-past` policy and
    /// `ChainRules::under` its `ext-body-rules` policy. A cleared table keeps them.
    pub fn read_chains_by(&mut self, chains: ScoutingExtRule, rules: ChainRules) {
        let mut flags = 0;
        if chains == ScoutingExtRule::ReadPast {
            flags |= at::READS_PAST;
        }
        #[cfg(feature = "ext-body-rules")]
        if rules.adds_body_rules() {
            flags |= at::BODY_RULES;
        }
        #[cfg(not(feature = "ext-body-rules"))]
        let _ = rules;
        if let Some(byte) = self.marks.head.get_mut(at::RULES) {
            *byte = flags | (*byte & at::KEEPS_FIRST);
        }
    }

    /// The rules each Hello's chain is judged by ([`Self::read_chains_by`]).
    pub fn chain_rules(&self) -> ChainRules {
        self.marks.chain_rules()
    }

    /// The rule each Hello's chain is read by ([`Self::read_chains_by`]).
    pub fn chains(&self) -> ScoutingExtRule {
        self.marks.chains()
    }

    /// No Hello recorded and none refused, for the next window.
    pub fn clear(&mut self) {
        if let Some(counts) = self.marks.head.get_mut(..at::RULES) {
            counts.fill(0);
        }
    }

    /// The `k`th Hello recorded.
    fn entry(&self, k: usize) -> Option<TableHello<'_>> {
        let end = self.marks.end_of(k)?;
        let start = match k.checked_sub(1) {
            Some(before) => self.marks.end_of(before)?,
            None => 0,
        };
        Some(TableHello {
            bytes: self.bytes.get(start..end)?,
            chains: self.chains(),
            rules: self.chain_rules(),
        })
    }

    /// The Hellos recorded, in arrival order.
    pub fn iter(&self) -> impl DoubleEndedIterator<Item = TableHello<'_>> + '_ {
        (0..self.marks.held()).filter_map(|k| self.entry(k))
    }

    /// The first Hello recorded.
    pub fn first(&self) -> Option<TableHello<'_>> {
        self.entry(0)
    }

    /// The first Hello recorded, lent for as long as the table's bytes are.
    fn into_first(self) -> Option<TableHello<'a>> {
        let end = self.marks.end_of(0)?;
        let (chains, rules) = (self.chains(), self.chain_rules());
        let bytes: &'a [u8] = self.bytes;
        Some(TableHello {
            bytes: bytes.get(..end)?,
            chains,
            rules,
        })
    }

    /// How many Hellos are recorded.
    pub fn len(&self) -> usize {
        self.marks.held()
    }

    /// Whether none is.
    pub fn is_empty(&self) -> bool {
        self.marks.held() == 0
    }

    /// How many Hellos the window took and the table had no room for: past `MAX_SCOUT_HELLOS`, or
    /// past the bytes the Hellos before them left.
    pub fn refused(&self) -> usize {
        self.marks.refused()
    }

    /// The record a window takes Hellos into, and the bytes it records them in, which each
    /// datagram is read into past the Hellos recorded ([`HelloRecord::read_from`]): a Hello the
    /// window takes is recorded there, where it was read.
    pub fn reading(&mut self) -> (Marks<'_>, &mut [u8]) {
        (self.marks.lend(), &mut *self.bytes)
    }

    /// Hand each Hello recorded to `on_hello` in upstream's delivery order, last responder first,
    /// lent where the table keeps it ([`super::deliver_in_upstream_order`] says why the
    /// order is upstream's): the number delivered.
    pub fn deliver_in_upstream_order(&self, mut on_hello: impl FnMut(TableHello<'_>)) -> usize {
        // Walked from the last down: each Hello ends where the one after it begins, so one pass
        // reads each bound once.
        let (chains, rules) = (self.chains(), self.chain_rules());
        let held = self.marks.held();
        let mut end = self.marks.end();
        let mut k = held;
        while let Some(this) = k.checked_sub(1) {
            let start = this
                .checked_sub(1)
                .and_then(|before| self.marks.end_of(before))
                .unwrap_or(0);
            if let Some(bytes) = self.bytes.get(start..end) {
                on_hello(TableHello {
                    bytes,
                    chains,
                    rules,
                });
            }
            end = start;
            k = this;
        }
        held
    }
}

/// A table handed bytes read elsewhere copies them after the Hellos recorded, when they fit.
impl HelloRecord for HelloTable<'_> {
    fn stage(&mut self, bytes: &[u8], exit_on_first: bool) -> bool {
        let start = self.marks.end();
        let room = start
            .checked_add(bytes.len())
            .and_then(|end| self.bytes.get_mut(start..end));
        let in_place = match room {
            Some(room) => {
                room.copy_from_slice(bytes);
                true
            }
            None => false,
        };
        self.marks.stage_at(bytes, exit_on_first, in_place)
    }

    fn commit(&mut self) {
        self.marks.commit();
    }

    fn cut_short(&mut self) {
        self.marks.cut_short();
    }
}

/// How many locators the Hello `bytes` advertises, or `None` when it is no Hello a window takes:
/// one that does not read, whose chain `chains` refuses as `rules` judge it, or that names no role
/// or a zid no node has.
fn advertised_locators(bytes: &[u8], chains: ScoutingExtRule, rules: ChainRules) -> Option<usize> {
    let mut hello = ScoutingHelloView::default();
    read_hello(bytes, chains, rules, &mut hello)?;
    let hello = &hello.body;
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
/// locators of the build's `MAX_LOCATOR_LEN`, the largest whose every locator a reader lends. It
/// judges no locator, as a table's bytes judge none.
pub type FirstHelloBytes = [u8; {
    // The bounds named in the length's own block, where a reader of limits sees them size the
    // array and nothing else.
    let locators = caps::SCOUT_HELLO_LOCATORS;
    let locator_len = caps::MAX_LOCATOR_LEN;
    hello_wire_bytes(locators, locator_len)
}];

/// The bytes of a lookup's record of one Hello ([`FirstHelloBytes`]).
pub const FIRST_HELLO_BYTES: usize = core::mem::size_of::<FirstHelloBytes>();

/// The bytes a test's table records in: `MAX_SCOUT_HELLOS` of the largest Hello whose every
/// locator a reader lends, so a window of Hellos that large is bound by the count.
#[cfg(test)]
pub(crate) const TEST_TABLE_BYTES: usize = MARKS_BYTES + caps::MAX_SCOUT_HELLOS * FIRST_HELLO_BYTES;

/// The record of a window that looks for one node: the first Hello it takes, kept whole where it
/// was read, and none after it read. What a dial walk that looks its node up lends its window, in
/// fixed storage of one Hello which each datagram is read into (`Self::reading`): a Hello longer
/// than [`FIRST_HELLO_BYTES`] is read into it by no socket whole and handed to nobody, so a window
/// that ends at its first Hello waits for one it can keep, where a table's would end with nothing
/// kept.
///
/// It is a table's marks and bytes of its own ([`Self::table`]), so a lookup and a program's scout
/// stage and commit a Hello in one body.
pub struct FirstHello {
    marks: [u8; MARKS_BYTES],
    bytes: FirstHelloBytes,
}

// The record ends where its one Hello's bytes do, within what a table's marks count.
const _: () = assert!(FIRST_HELLO_BYTES < MOST_RECORD_BYTES);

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
            marks: [0; MARKS_BYTES],
            bytes: [0; FIRST_HELLO_BYTES],
        }
    }

    /// The record as the table it is, whose next datagram is read into the record's bytes until it
    /// took one Hello and nowhere after it ([`HelloTable::reading`],
    /// [`HelloRecord::read_from`]), so nothing is read over the Hello kept.
    pub fn table(&mut self) -> HelloTable<'_> {
        if let Some(rules) = self.marks.get_mut(at::RULES) {
            *rules |= at::KEEPS_FIRST;
        }
        HelloTable {
            marks: Marks {
                head: &mut self.marks,
            },
            bytes: &mut self.bytes,
        }
    }

    /// Read each Hello's chain by `chains` and judge it by `rules`, as a table does
    /// ([`HelloTable::read_chains_by`]). A cleared record keeps them.
    pub fn read_chains_by(&mut self, chains: ScoutingExtRule, rules: ChainRules) {
        self.table().read_chains_by(chains, rules);
    }

    /// No Hello kept, for the next window.
    pub fn clear(&mut self) {
        self.table().clear();
    }

    /// The Hello kept, lent where the record keeps it; `None` before a window took one.
    pub fn hello(&mut self) -> Option<TableHello<'_>> {
        self.table().into_first()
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
    /// The peer's role.
    pub whatami: WhatAmI,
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
        let mut hello = ScoutingHelloView::default();
        let whatami = read_hello(self.bytes, self.chains, self.rules, &mut hello)?;
        let hello = &hello.body;
        // Lent, not checked again: `stage` took the Hello only when its zid names a node.
        let zid: &'a [u8] = hello.zid.into_inner().as_slice();
        const LONGEST: Quota = RuntimeLimits::BUILD.max_locator_len();
        // A bound no locator read can pass is compared with none.
        const WIRE_HOLDS: bool = LONGEST.admits(WIRE_LOCATOR_MAX);
        let mut kept: usize = 0;
        let mut skipped: usize = 0;
        if let Some(list) = hello.locators.as_option() {
            for entry in list.inner().iter() {
                let text: &'a str = entry.locator.into_inner().as_str();
                if kept < most && (WIRE_HOLDS || LONGEST.admits(text.len())) {
                    lend(kept, text);
                    kept = kept.saturating_add(1);
                } else {
                    skipped = skipped.saturating_add(1);
                }
            }
        }
        Some(HelloSummary {
            version: hello.version,
            whatami,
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
