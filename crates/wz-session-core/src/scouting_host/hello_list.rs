// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The record a host with a heap keeps, zenoh's: every Hello a window takes decoded onto the
//! heap, with no bound, the first locator it advertised kept as the dial target, and with
//! `scout-rx-verdicts` every datagram not taken listed with its verdict.

use alloc::string::String;
use alloc::vec::Vec;

use crate::ext_admit::{ChainRules, ScoutingExtRule};
use crate::scout_initiator::hello_advances_window;
#[cfg(feature = "scout-rx-verdicts")]
use crate::scout_initiator::ScoutRxIgnored;

use super::window::HelloRecord;
use super::{decode_scouted_hello_by, ScoutOutcome, ScoutedHello};

/// Every Hello a window took, in ARRIVAL order, and what it discovered.
///
/// zenoh-pico's list is the other way round (its record prepends), so a reader that must match
/// upstream's delivery order reverses on the way out ([`super::deliver_in_upstream_order`]).
#[derive(Debug)]
pub struct HelloList {
    /// Whether the last of `hellos` is staged for the machine's next `hello.received` and not
    /// taken yet: read by no reader of the record until it is, and let go of by the next stage.
    staged: bool,
    /// The first locator a recorded Hello advertised. FIRST-WINS across the record: a later
    /// responder does not re-point a dial target the caller may already have acted on, and a
    /// locator-less Hello never sets it.
    discovered: Option<String>,
    hellos: Vec<ScoutedHello>,
    #[cfg(feature = "scout-rx-verdicts")]
    ignored: Vec<ScoutRxIgnored>,
    /// The rule each Hello's chain is read by and the rules it is judged by
    /// ([`Self::read_chains_by`]): the build's until the host asks, as a reader with no session
    /// reads.
    chains: ScoutingExtRule,
    rules: ChainRules,
}

impl Default for HelloList {
    fn default() -> Self {
        Self {
            staged: false,
            discovered: None,
            hellos: Vec::new(),
            #[cfg(feature = "scout-rx-verdicts")]
            ignored: Vec::new(),
            chains: ScoutingExtRule::BUILD,
            rules: ChainRules::BUILD,
        }
    }
}

impl HelloList {
    /// A record of no Hello and no datagram.
    pub fn new() -> Self {
        Self::default()
    }

    /// Read each Hello's chain by `chains`, and judge it by `rules`, from the next Hello staged
    /// on: a host asks it of the list it hands a session's window, `ScoutingExtRule::under` the
    /// session's `scouting-ext-read-past` policy and `ChainRules::under` its `ext-body-rules`
    /// policy, as a lent table is asked ([`super::hello_table::HelloTable::read_chains_by`]).
    pub fn read_chains_by(&mut self, chains: ScoutingExtRule, rules: ChainRules) {
        self.chains = chains;
        self.rules = rules;
    }

    /// Every Hello recorded, in arrival order, each with its role, zid and every locator. A Hello
    /// with no locator is a peer that answered with no address, not silence.
    pub fn hellos(&self) -> &[ScoutedHello] {
        match self.hellos.split_last() {
            Some((_, taken)) if self.staged => taken,
            _ => &self.hellos,
        }
    }

    /// Every Hello recorded, in arrival order, handed over by the record.
    pub fn into_hellos(mut self) -> Vec<ScoutedHello> {
        self.let_go_of_staged();
        self.hellos
    }

    /// The staged Hello the machine did not take, let go of.
    fn let_go_of_staged(&mut self) {
        if core::mem::take(&mut self.staged) {
            self.hellos.pop();
        }
    }

    /// The first locator a recorded Hello advertised: the dial target.
    pub fn discovered_locator(&self) -> Option<&str> {
        self.discovered.as_deref()
    }

    /// How a window that recorded here ended: the dial target it found, or none.
    pub fn outcome(&self) -> ScoutOutcome {
        match &self.discovered {
            Some(locator) => ScoutOutcome::Discovered(locator.clone()),
            None => ScoutOutcome::TimedOut,
        }
    }

    /// Every datagram a window observed and did not take as a Hello, with its verdict, in arrival
    /// order: recorded as a value, as a log line can be filtered out or reworded.
    #[cfg(feature = "scout-rx-verdicts")]
    pub fn ignored(&self) -> &[ScoutRxIgnored] {
        &self.ignored
    }
}

impl HelloRecord for HelloList {
    fn stage(&mut self, bytes: &[u8], exit_on_first: bool) -> bool {
        self.let_go_of_staged();
        // Staged where it is recorded, so the record keeps each Hello in one place.
        let Some(hello) = decode_scouted_hello_by(bytes, self.chains, self.rules)
            .filter(|hello| hello_advances_window(exit_on_first, hello.locators.len()))
        else {
            return false;
        };
        self.hellos.push(hello);
        self.staged = true;
        true
    }

    fn commit(&mut self) {
        if !core::mem::take(&mut self.staged) {
            return;
        }
        if self.discovered.is_none() {
            self.discovered = self
                .hellos
                .last()
                .and_then(|hello| hello.locators.first().cloned());
        }
    }

    #[cfg(feature = "scout-rx-verdicts")]
    fn ignored(&mut self, why: ScoutRxIgnored) {
        self.ignored.push(why);
    }
}
