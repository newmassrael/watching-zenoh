// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The record a host with no heap lends its scouting window: the one Hello the window took last,
//! held as the datagram it arrived in, in the bytes it was read into, and read through the codec's
//! view of those bytes.
//!
//! One at a time, whoever scouts: a program's scout hands each Hello over as it is read and reads
//! the next into the same bytes, so nothing bounds how many nodes it hears but its time, and a
//! lookup ends at its first. The datagram is the one bound of a Hello, as it is in zenoh-pico,
//! whose decoder reads every locator the count names
//! (`vendor/zenoh-pico/src/protocol/codec/message.c` @ `*a_loc = _z_locator_array_make(len);`):
//! what a reader does with a locator past what it can hold is the reader's
//! ([`HeldHello::read_each`]).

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

/// Whether a locator of `len` bytes, as a Hello read carries it, is within the `MAX_LOCATOR_LEN`
/// the build's runtime limits state: what a lookup, which keeps the locators it dials in rows of
/// that length, asks of each.
pub fn admits_locator(len: usize) -> bool {
    const LONGEST: Quota = RuntimeLimits::BUILD.max_locator_len();
    // A bound no locator read can pass is compared with none.
    const WIRE_HOLDS: bool = LONGEST.admits(WIRE_LOCATOR_MAX);
    WIRE_HOLDS || LONGEST.admits(len)
}

/// What a window marks of the Hello it took, which lies at the start of the bytes it was read
/// into: its length, and how its chain is read. The bytes are the host's, so the marks hold no
/// borrow of them, and a host reads nothing over a Hello it still wants ([`Self::holds`]).
#[derive(Clone, Copy, Debug)]
pub struct HelloMarks {
    /// The length of the Hello taken, zero for none.
    taken: usize,
    /// The length of the Hello staged for the machine, zero for none.
    staged: usize,
    chains: ScoutingExtRule,
    rules: ChainRules,
}

impl Default for HelloMarks {
    fn default() -> Self {
        Self::new()
    }
}

impl HelloMarks {
    /// Marks of no Hello, whose chains are read as zenoh-pico's scout reads them until the host
    /// asks otherwise ([`Self::read_chains_by`]).
    pub const fn new() -> Self {
        Self {
            taken: 0,
            staged: 0,
            chains: ScoutingExtRule::Refuse,
            rules: ChainRules::PICO,
        }
    }

    /// Read each Hello's chain by `chains`, and judge it by `rules`, from the next Hello staged
    /// on: a host asks it of each window it lends the marks to, `ScoutingExtRule::under` the
    /// session's `scouting-ext-read-past` policy and `ChainRules::under` its `ext-body-rules`
    /// policy.
    pub fn read_chains_by(&mut self, chains: ScoutingExtRule, rules: ChainRules) {
        self.chains = chains;
        self.rules = rules;
    }

    /// Whether a Hello is held.
    pub fn holds(&self) -> bool {
        self.taken != 0
    }

    /// The Hello held, at the start of the `bytes` it was read into.
    pub fn hello<'b>(&self, bytes: &'b [u8]) -> Option<HeldHello<'b>> {
        if !self.holds() {
            return None;
        }
        Some(HeldHello {
            bytes: bytes.get(..self.taken)?,
            chains: self.chains,
            rules: self.rules,
        })
    }

    /// The Hello held, let go of by the marks, and the `bytes` past it, which are the reader's
    /// until the next datagram is read into them.
    pub fn take<'b>(&mut self, bytes: &'b mut [u8]) -> Option<(HeldHello<'b>, &'b mut [u8])> {
        let marks = *self;
        self.taken = 0;
        let (hello, past) = bytes.split_at_mut_checked(marks.taken)?;
        Some((marks.hello(hello)?, past))
    }
}

/// The marks of the bytes a window reads each datagram into, from their start: what it stages lies
/// where it was read.
impl HelloRecord for HelloMarks {
    fn stage(&mut self, bytes: &[u8], exit_on_first: bool) -> bool {
        let advances = advertised_locators(bytes, self.chains, self.rules)
            .is_some_and(|advertised| hello_advances_window(exit_on_first, advertised));
        self.staged = if advances { bytes.len() } else { 0 };
        advances
    }

    fn commit(&mut self) {
        self.taken = core::mem::take(&mut self.staged);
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
/// locators of the build's `MAX_LOCATOR_LEN`, the largest whose every locator a lookup dials.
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
/// fixed storage of one Hello which each datagram is read into (`Self::reading`): a Hello longer
/// than [`FIRST_HELLO_BYTES`] is read into it by no socket whole and handed to nobody, so a window
/// that ends at its first Hello waits for one it can keep.
pub struct FirstHello {
    marks: HelloMarks,
    bytes: FirstHelloBytes,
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
            marks: HelloMarks::new(),
            bytes: [0; FIRST_HELLO_BYTES],
        }
    }

    /// Read each Hello's chain by `chains` and judge it by `rules`
    /// ([`HelloMarks::read_chains_by`]).
    pub fn read_chains_by(&mut self, chains: ScoutingExtRule, rules: ChainRules) {
        self.marks.read_chains_by(chains, rules);
    }

    /// The marks a window takes its Hello into, and the bytes each datagram is read into until
    /// they hold one.
    pub fn reading(&mut self) -> (&mut HelloMarks, &mut [u8]) {
        (&mut self.marks, &mut self.bytes)
    }

    /// The Hello kept, lent where the record keeps it; `None` before a window took one.
    pub fn hello(&self) -> Option<HeldHello<'_>> {
        self.marks.hello(&self.bytes)
    }
}

/// One Hello a window took, lent where it was read.
#[derive(Clone, Copy, Debug)]
pub struct HeldHello<'a> {
    bytes: &'a [u8],
    /// The rule the marks staged it by, which reads it again.
    chains: ScoutingExtRule,
    /// The rules the marks judged its chain by, which judge it again.
    rules: ChainRules,
}

/// What a Hello held says beside its locators, read by [`HeldHello::read_each`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HelloSummary<'a> {
    /// Protocol version byte, verbatim from the wire.
    pub version: u8,
    /// The peer's role.
    pub whatami: WhatAmI,
    /// The peer's zid, as the Hello carries it where it was read: one that names a node, as a
    /// window takes no other ([`HelloRecord::stage`]).
    pub zid: &'a [u8],
    /// How many locators the Hello advertises.
    pub locators: usize,
}

impl<'a> HeldHello<'a> {
    /// The Hello read, its locators past the first `from` handed to `lend` in wire order, each
    /// whole as a view of the bytes it was read into, until `lend` answers that it takes no more.
    /// `None` for bytes that no longer read as the Hello the window took, which it never holds.
    ///
    /// Out of line: every reader of a Hello held (a delivery, an open dialling the node it found)
    /// calls the one read.
    #[inline(never)]
    pub fn read_each(
        self,
        from: usize,
        lend: &mut dyn FnMut(&'a str) -> bool,
    ) -> Option<HelloSummary<'a>> {
        let mut hello = ScoutingHelloView::default();
        let whatami = read_hello(self.bytes, self.chains, self.rules, &mut hello)?;
        let hello = &hello.body;
        // Lent, not checked again: `stage` took the Hello only when its zid names a node.
        let zid: &'a [u8] = hello.zid.into_inner().as_slice();
        let mut locators: usize = 0;
        if let Some(list) = hello.locators.as_option() {
            let list = list.inner();
            locators = list.len();
            for entry in list.iter().skip(from) {
                if !lend(entry.locator.into_inner().as_str()) {
                    break;
                }
            }
        }
        Some(HelloSummary {
            version: hello.version,
            whatami,
            zid,
            locators,
        })
    }

    /// The Hello's bytes, as it arrived.
    pub fn bytes(self) -> &'a [u8] {
        self.bytes
    }
}

#[cfg(test)]
mod tests;
