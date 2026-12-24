// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! One scouting window as one concrete value, and the one loop that pumps it over a host's
//! sockets.
//!
//! The machine is the SCE document's (`sources/session/scouting.scxml`); its actions write plain
//! values the window holds (`WindowActions`): the counts of what each action did. `scout_emit`
//! marks the Scout due, which the window writes from its parameters in the same call. Where the window keeps the Hellos it takes is not the window's: a host
//! hands its record ([`HelloRecord`]) to each call that records, so the window holds no borrow of
//! it, and its actions reach nothing. `record_hello_and_emit` marks the staged Hello taken (its
//! count moves) and the window commits it to the record in the same call. The sockets and the
//! clock are the host's ([`ScoutIo`]); [`ScoutWindow::run`] is the one loop over them, which
//! every blocking host runs, and an asynchronous host pumps the same methods from its own loop.

#[cfg(feature = "scout-rx-verdicts")]
use crate::scout_initiator::{classify_ignored_scout_rx, ScoutRxIgnored};
use crate::scout_params::ScoutParams;
use crate::scout_trace::ScoutTrace;
use crate::scouting::{
    ScoutingActions, ScoutingEvent, ScoutingHelloReceivedRef, ScoutingMachine, ScoutingPolicy,
    ScoutingState,
};

use super::{scout_frame, IgnoredCounts, ScoutFrame, SCOUTING_SESSION_ID};

/// Where a window keeps the Hellos it takes, and, with `scout-rx-verdicts`, what it keeps of the
/// datagrams it does not beyond the counts every window keeps ([`ScoutWindow::ignored_counts`]).
pub trait HelloRecord {
    /// `bytes`, a datagram of the Hello MID, read and staged for the machine's next
    /// `hello.received`: whether it is a Hello the window advances on
    /// ([`crate::scout_initiator::hello_advances_window`]). A datagram that is no Hello stages
    /// nothing.
    ///
    /// The read sits before the machine, not in its action, because that is where zenoh-pico puts
    /// it (`vendor/zenoh-pico/src/session/scout.c` @
    /// `_Z_RETURN_IF_ERR(_z_scouting_message_decode(&message, &scout->_rx_buffer));`): a datagram
    /// that does not decode never reaches the machine, so it can neither be recorded nor end an
    /// exit-on-first window.
    fn stage(&mut self, bytes: &[u8], exit_on_first: bool) -> bool;
    /// The staged Hello recorded after the others: the machine took it. A record with no room for
    /// it counts it.
    fn commit(&mut self);
    /// A datagram whose header names a Hello, read cut short at the end of the room the record
    /// lent for it ([`ScoutWindow::cut`]): a Hello the record had no room for, which a record that
    /// counts those counts.
    fn cut_short(&mut self) {}
    /// Where the next datagram is read in the bytes lent with the record: past the Hellos it
    /// keeps there, each where it was read. A record that keeps none in the bytes a datagram is
    /// read into has each read to their start.
    fn read_from(&self) -> usize {
        0
    }
    /// One datagram the window observed and did not take as a Hello, already counted by the
    /// window.
    #[cfg(feature = "scout-rx-verdicts")]
    fn ignored(&mut self, _why: ScoutRxIgnored) {}
}

/// A host's sockets and clock, as one window reads them: a value of the host's socket type, which
/// an image has one of, under the window's one loop ([`ScoutWindow::run`]).
pub trait ScoutIo {
    /// Write `scout` from every socket that asks: whether at least one sent it, zenoh-pico's rule
    /// (`vendor/zenoh-pico/src/session/scout.c` @ `return sent ? _Z_RES_OK : _Z_ERR_TRANSPORT_TX_FAILED;`).
    fn send(&mut self, scout: &[u8]) -> bool;
    /// Read every datagram that is waiting into `buffer`, handing each to `on_datagram`, and say
    /// whether any was. A socket whose read fails is let go of.
    fn drain(&mut self, buffer: &mut [u8], on_datagram: &mut dyn FnMut(&[u8])) -> bool;
    /// Whether no socket is left to read: a window with none ends.
    fn gone(&self) -> bool;
    /// Wait up to `ms` milliseconds for a datagram, returning at once when one arrives.
    fn wait(&mut self, ms: u32);
    /// The host's clock, in microseconds.
    fn now_us(&self) -> u64;
}

/// How long the loop waits for a datagram when none has arrived, before it reads its clock again:
/// a few milliseconds, so a window ends close to its budget without spinning, and a Hello that
/// arrives ends the wait at once.
pub const IDLE_WAIT_MS: u32 = 2;

/// The state the machine's actions write: the count of each action, beside the window's parameters.
/// Plain values the window holds with its machine, read through it.
struct WindowActions {
    params: ScoutParams,
    trace: ScoutTrace,
}

impl ScoutingActions for WindowActions {
    // The window performs the machine's duties: `scout_emit` marks the Scout due, which the window
    // writes for the host to send in the same call ([`ScoutWindow::open`]),
    // and `record_hello_and_emit` marks the staged Hello taken, which the window records in the
    // same call ([`ScoutWindow::datagram`]). `emit_scout_timeout` and `diag_scout_tx_failed` are
    // notices that only count.
    const REALIZATION: ::sce_rust_runtime::ActionRealization =
        ::sce_rust_runtime::ActionRealization::Performs;

    fn scout_emit(&mut self) {
        self.trace.scout_emit = self.trace.scout_emit.saturating_add(1);
    }

    fn record_hello_and_emit(&mut self) {
        // Wrapping, not saturating: the window reads a change of this count as the mark.
        self.trace.record_hello = self.trace.record_hello.wrapping_add(1);
    }

    fn emit_scout_timeout(&mut self) {
        self.trace.scout_timeout = self.trace.scout_timeout.saturating_add(1);
    }

    fn diag_scout_tx_failed(&mut self) {
        self.trace.tx_failed = self.trace.tx_failed.saturating_add(1);
    }
}

/// One active-scouting window: the machine over its actions, the counts of the datagrams it did
/// not take, and the time its Scout went out. One type for every host, so an image links one
/// window and one machine.
///
/// ```text
/// let mut window = ScoutWindow::new(params);
/// let scout = window.open();                     // the datagram to send on the group
/// window.sent(now_ms, send(scout));              // the budget runs from here
/// while !window.resolved() {
///     for datagram in receive() { window.datagram(&mut record, &datagram); }
///     window.tick(now_ms());
/// }
/// ```
pub struct ScoutWindow {
    machine: ScoutingMachine<WindowActions>,
    ignored: IgnoredCounts,
    started_ms: u64,
    /// Whether a datagram not taken is read for its verdict ([`Self::read_verdicts`]): every
    /// window of a build with `scout-rx-verdicts` reads them until its host says otherwise, the
    /// pico ABI's under its session's policy of that name. Off, the datagram is counted in one
    /// count, as zenoh-pico names one error.
    #[cfg(feature = "scout-rx-verdicts")]
    verdicts: bool,
}

impl ScoutWindow {
    /// A window over `params`, not yet open.
    // Out of line: `z_scout`, the open's lookup and the scout's window each make one, from one
    // body rather than a copy of the machine's making in each.
    #[inline(never)]
    pub fn new(params: ScoutParams) -> Self {
        Self {
            machine: ScoutingMachine::new(ScoutingPolicy::new_with_checked_session_id(
                SCOUTING_SESSION_ID,
                WindowActions {
                    params,
                    trace: ScoutTrace::default(),
                },
            )),
            ignored: IgnoredCounts::default(),
            started_ms: 0,
            #[cfg(feature = "scout-rx-verdicts")]
            verdicts: true,
        }
    }

    /// Read each datagram the window does not take for its verdict when `verdicts`, and count it
    /// in one count otherwise: the `scout-rx-verdicts` policy of the window's session, which only
    /// a build with the switch can turn on.
    pub fn read_verdicts(&mut self, verdicts: bool) {
        #[cfg(feature = "scout-rx-verdicts")]
        {
            self.verdicts = verdicts;
        }
        #[cfg(not(feature = "scout-rx-verdicts"))]
        debug_assert!(
            !verdicts,
            "a build without scout-rx-verdicts holds the policy off"
        );
    }

    /// Whether the window reads each datagram it does not take for its verdict
    /// ([`Self::read_verdicts`]).
    pub fn reads_verdicts(&self) -> bool {
        #[cfg(feature = "scout-rx-verdicts")]
        {
            self.verdicts
        }
        #[cfg(not(feature = "scout-rx-verdicts"))]
        {
            false
        }
    }

    /// When the window's budget ends, on the clock its Scout was sent by ([`Self::sent`]), in
    /// milliseconds.
    pub fn ends_ms(&self) -> u64 {
        self.started_ms.saturating_add(self.params().timeout_ms)
    }

    /// The window's parameters.
    pub fn params(&self) -> &ScoutParams {
        &self.machine.actions().params
    }

    /// Open the window: start the machine and answer the Scout datagram it asks for, which the host
    /// sends on the group. `None` where it asks for none or the Scout fits no frame (neither of
    /// which happens); the host then reports the send as failed, so the machine returns to `Idle`.
    pub fn open(&mut self) -> Option<ScoutFrame> {
        self.machine
            .initialize()
            .unwrap_or_else(|never| match never {});
        // Idle -> Sending: `scout_emit` fires on the entering transition and marks the Scout due.
        let due = self.machine.actions().trace.scout_emit;
        self.machine
            .process_event(ScoutingEvent::SessionOpenRequested);
        let actions = self.machine.actions();
        (actions.trace.scout_emit != due)
            .then(|| scout_frame(&actions.params))
            .flatten()
    }

    /// The Scout was sent, or was not, at `now_ms` of the host's clock, from which the budget
    /// runs: `Sending -> AwaitingHello` when it was, `Sending -> Idle` when it was not.
    pub fn sent(&mut self, now_ms: u64, sent: bool) {
        self.started_ms = now_ms;
        self.machine.process_event(if sent {
            ScoutingEvent::ScoutTxDone
        } else {
            ScoutingEvent::LinkTxFailed
        });
    }

    /// Hand the window one datagram that arrived on the group, recording a Hello it takes in
    /// `record`.
    ///
    /// Only a Hello the record stages advances the machine. The window's own Scout looped back
    /// (`IP_MULTICAST_LOOP`), a Hello that does not decode and, for an exit-on-first window, a
    /// Hello advertising no address ([`crate::scout_initiator::hello_advances_window`]) do not:
    /// zenoh-pico keeps searching past each. The verdict is taken at one place, so every datagram
    /// lands in exactly one of the record's Hellos (recorded, or counted as refused) and the
    /// ignored counts.
    pub fn datagram<R: HelloRecord + ?Sized>(&mut self, record: &mut R, bytes: &[u8]) {
        let exit_on_first = self.params().exit_on_first;
        let advanced = if names_hello(bytes) {
            let staged = record.stage(bytes, exit_on_first);
            if staged {
                let marked = self.machine.actions().trace.record_hello;
                // The mode rides the event: the generated machine has no datamodel, so its two
                // `hello.received` arms guard on this typed field.
                self.machine
                    .process_hello_received_with(ScoutingHelloReceivedRef {
                        exit_on_first: u8::from(exit_on_first),
                    });
                if self.machine.actions().trace.record_hello != marked {
                    record.commit();
                }
            }
            staged
        } else {
            false
        };
        if !advanced {
            self.not_taken(record, bytes);
        }
    }

    /// Hand the window `head`, all a socket read of a datagram longer than the room `record` lent
    /// for it: one whose header names a Hello is counted by the record as a Hello it had no room
    /// for ([`HelloRecord::cut_short`]), and none advances the window, as zenoh-pico's decoder
    /// takes nothing from a datagram read cut short.
    pub fn cut<R: HelloRecord + ?Sized>(&mut self, record: &mut R, head: &[u8]) {
        if names_hello(head) {
            record.cut_short();
        }
    }

    /// Count one datagram the window did not take, under its verdict with `scout-rx-verdicts`
    /// where the window reads them, and in one count otherwise,
    /// said at the severity the verdict means here: our own Scout, another node's and a peer with
    /// no address are ordinary on a group, a datagram that does not decode or names no scouting
    /// message is not.
    #[cfg(feature = "scout-rx-verdicts")]
    fn not_taken<R: HelloRecord + ?Sized>(&mut self, record: &mut R, bytes: &[u8]) {
        if !self.verdicts {
            self.ignored.count_one();
            return;
        }
        let why = classify_ignored_scout_rx(self.params().zid.as_deref().unwrap_or(&[]), bytes);
        match &why {
            ScoutRxIgnored::Undecodable => {
                crate::diag_warn!("scouting window: received malformed message; ignored")
            }
            ScoutRxIgnored::UnknownMid { mid } => {
                crate::diag_warn!(
                    "scouting window: received unexpected message (mid {mid:#04x}); ignored"
                )
            }
            ScoutRxIgnored::SelfEcho => {
                crate::diag_debug!("scouting window: our own Scout, looped back; ignored")
            }
            ScoutRxIgnored::ForeignScout => {
                crate::diag_debug!("scouting window: another node's Scout; ignored")
            }
            ScoutRxIgnored::LocatorlessHello => {
                crate::diag_debug!(
                    "scouting window: a Hello advertising no locator; still searching"
                )
            }
        }
        self.ignored.count(&why);
        record.ignored(why);
    }

    /// Count one datagram the window did not take, in the one count a window keeps without the
    /// verdicts.
    #[cfg(not(feature = "scout-rx-verdicts"))]
    fn not_taken<R: HelloRecord + ?Sized>(&mut self, _record: &mut R, _bytes: &[u8]) {
        self.ignored.count_one();
    }

    /// The host's clock reads `now_ms`: once the budget ([`ScoutParams::timeout_ms`]) has
    /// elapsed since the Scout went out, the timeout is raised (`AwaitingHello -> Idle`). Only
    /// `AwaitingHello` takes the event, so a tick in any other state does nothing.
    pub fn tick(&mut self, now_ms: u64) {
        if now_ms.saturating_sub(self.started_ms) >= self.params().timeout_ms
            && self.state() == ScoutingState::AwaitingHello
        {
            self.machine.process_event(ScoutingEvent::ScoutTimerElapsed);
        }
    }

    /// Whether the window is over: the machine is back in `Idle`, because a Hello ended it, its
    /// budget elapsed, or the Scout could not be sent.
    pub fn resolved(&self) -> bool {
        self.state() == ScoutingState::Idle
    }

    /// The machine's state.
    pub fn state(&self) -> ScoutingState {
        self.machine.get_current_state()
    }

    /// How many times each of the machine's actions ran.
    pub fn trace(&self) -> ScoutTrace {
        self.machine.actions().trace.clone_via_copy()
    }

    /// How many datagrams the window observed and did not take as a Hello, by verdict with
    /// `scout-rx-verdicts`.
    pub fn ignored_counts(&self) -> IgnoredCounts {
        self.ignored
    }

    /// Run the window over `io` until it resolves, reading each datagram into `buffer` and
    /// recording the Hellos it takes in `record`: the Scout sent once, every datagram that
    /// arrives read, the clock read after each round of reads and the sockets waited on when
    /// nothing arrived, as zenoh-pico's scout loops until its budget
    /// (`vendor/zenoh-pico/src/session/scout.c` @ `while (z_clock_elapsed_ms(&start) < timeout) {`).
    ///
    /// A host with no socket has no window: nothing is sent and nothing recorded, as zenoh-pico's
    /// scout ends with no link. A window whose last socket is let go of ends with what it has.
    pub fn run<R: HelloRecord + ?Sized>(
        &mut self,
        io: &mut dyn ScoutIo,
        record: &mut R,
        buffer: &mut [u8],
    ) {
        if io.gone() {
            return;
        }
        let sent = self.open().is_some_and(|scout| io.send(&scout));
        // The budget is the least time the window stays open, so the start is read rounded UP to
        // the millisecond and each tick rounded down: a start rounded down closed the window up to
        // a millisecond inside its budget.
        self.sent(io.now_us().div_ceil(1000), sent);
        while !self.resolved() {
            let any = io.drain(buffer, &mut |datagram| {
                // A datagram read after the window ended is no answer to it.
                if !self.resolved() {
                    self.datagram(record, datagram);
                }
            });
            self.tick(io.now_us() / 1000);
            if self.resolved() || io.gone() {
                break;
            }
            if !any {
                io.wait(IDLE_WAIT_MS);
            }
        }
    }
}

/// Whether `bytes` begin with the header of a Hello: the scouting message the window takes.
fn names_hello(bytes: &[u8]) -> bool {
    bytes.first().map(|h| h & 0x1f) == Some(wz_codecs::wire_const::S_MID_HELLO)
}

#[cfg(test)]
mod tests;
