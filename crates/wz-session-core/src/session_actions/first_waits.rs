// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The block-first messages a link keeps for its room: one a priority, each waiting with its
//! caller gone on, as upstream's transport gives the first such message of a priority to a
//! background push and has the next one wait `wait_before_drop` for that push to end
//! (`io/zenoh-transport/src/unicast/universal/tx.rs` @
//! `if msg.congestion_control() == CongestionControl::BlockFirst {`).
//!
//! No thread waits here for the message: a send that finds no room leaves it in its priority's
//! place, and whoever next writes on the link offers it again, the link's read as it makes room
//! ([`SessionLinkActions::send_waiting_firsts`]) and every other send. Past its own
//! `wait_before_close` it is sent as a blocking message whose wait was spent.
//!
//! Of the messages of one link a waiting first and the senders beside it take turns: one send
//! that is left the link's room before a first that waits marks it passed over, and the send
//! after it is made behind that first. So neither a sender that keeps the link full nor a caller
//! that keeps a first waiting takes every room the link makes.

use alloc::boxed::Box;
use alloc::vec::Vec;
use core::sync::atomic::Ordering;

use wz_runtime_core::TimeSource;

use super::send_deferral::DeferredSend;
use super::{DispatchStage, Dispatched, LinkState, SessionLinkActions, TxExpiry};
use crate::link::{BoxedLinkDriver, RoomWait, SessionRuntime};
use crate::qos::{CongestionControl, Priority};
use crate::reliability::Reliability;
use crate::runtime_cell::FlagCell;
use crate::send_wire_error::SendWireError;
use crate::transport_tx::OutboundMessage;
use crate::tx_buf::{kept_body, over_vec, WireWriter};

/// A block-first message that waits for its link's room.
struct FirstWait {
    /// The message as its sender's encoder wrote it, and what the dispatch is told of it.
    sent: DeferredSend,
    /// When its wait is spent, on the session's clock in milliseconds.
    until_ms: u64,
    /// Another message left by the link since this one waits.
    passed_over: bool,
}

/// The place of one priority.
#[derive(Default)]
enum FirstPlace {
    #[default]
    Free,
    Waits(Box<FirstWait>),
    /// Its message is being offered to the link, which is done with nothing of the places held.
    Leaves,
}

/// The places of a link's block-first messages, one a priority.
#[derive(Default)]
pub(crate) struct FirstWaits([FirstPlace; Priority::NUM]);

impl FirstWaits {
    fn place(&mut self, priority: Priority) -> &mut FirstPlace {
        priority.of_mut(&mut self.0)
    }

    fn any(&self) -> bool {
        self.0
            .iter()
            .any(|place| !matches!(place, FirstPlace::Free))
    }

    /// The first instant the wait of one of them is spent, `u64::MAX` where none waits.
    fn until_ms(&self) -> u64 {
        let until = |place: &FirstPlace| match place {
            FirstPlace::Waits(first) => first.until_ms,
            FirstPlace::Free | FirstPlace::Leaves => u64::MAX,
        };
        self.0.iter().map(until).min().unwrap_or(u64::MAX)
    }

    /// Take the place of `priority` for a message about to be offered: `false` where another has
    /// it.
    fn claim(&mut self, priority: Priority) -> bool {
        let place = self.place(priority);
        let free = matches!(place, FirstPlace::Free);
        if free {
            *place = FirstPlace::Leaves;
        }
        free
    }

    /// Take the message that waits at `priority` out to be offered, its place kept for it; none
    /// where `passed_over` asks for one another message went before and this one was not.
    fn take(&mut self, priority: Priority, passed_over: bool) -> Option<Box<FirstWait>> {
        let place = self.place(priority);
        match core::mem::replace(place, FirstPlace::Leaves) {
            FirstPlace::Waits(first) if first.passed_over || !passed_over => Some(first),
            other => {
                *place = other;
                None
            }
        }
    }

    /// End the offer `priority`'s place was held for: `first` waits there on, or the place is free.
    /// One let go of meanwhile (`LinkState::drop_firsts`) keeps nothing.
    fn settle(&mut self, priority: Priority, first: Option<Box<FirstWait>>) {
        let place = self.place(priority);
        if matches!(place, FirstPlace::Leaves) {
            *place = first.map_or(FirstPlace::Free, FirstPlace::Waits);
        }
    }

    /// Mark each message that waits as passed over.
    fn pass_over(&mut self) {
        for place in &mut self.0 {
            if let FirstPlace::Waits(first) = place {
                first.passed_over = true;
            }
        }
    }
}

impl<R: SessionRuntime> LinkState<R> {
    /// Whether a block-first message waits on this link for its room: one load.
    #[inline]
    pub(crate) fn firsts_wait(&self) -> bool {
        FlagCell::load(&self.firsts_wait, Ordering::Relaxed)
    }

    /// When the wait of one that waits here is first spent, `u64::MAX` where none waits.
    pub(crate) fn firsts_until_ms(&self) -> u64 {
        R::with_own_lock(&self.firsts, |firsts| firsts.until_ms())
    }

    /// Let go of every message that waits here, with the life of the link they were for.
    #[cfg(feature = "session-reconnect")]
    pub(super) fn drop_firsts(&self) {
        self.on_firsts(|firsts| *firsts = FirstWaits::default());
    }

    /// Run `f` on the places and leave the flag as they stand.
    fn on_firsts<U>(&self, f: impl FnOnce(&mut FirstWaits) -> U) -> U {
        R::with_own_lock(&self.firsts, |firsts| {
            let answer = f(firsts);
            FlagCell::store(&self.firsts_wait, firsts.any(), Ordering::Relaxed);
            answer
        })
    }
}

impl<R: SessionRuntime, T: TimeSource> SessionLinkActions<R, T> {
    /// Whether a send at `stage` is to be judged against the messages that wait at the link: a
    /// block-first message, or any made while one waits ([`DispatchStage::unjudged`]).
    #[inline(always)]
    pub(super) fn meets_firsts(&self, stage: DispatchStage, qos: crate::sample::QosLevel) -> bool {
        !R::SENDS_END_IN_CALL
            && (self.link.firsts_wait() || qos.congestion() == CongestionControl::BlockFirst)
            && stage.unjudged()
    }

    /// The send of `message` at `stage` where a block-first message waits at the link, or it is
    /// one itself ([`Self::meets_firsts`]).
    // Out of line: no send of a link with room for its messages comes here.
    #[cold]
    #[inline(never)]
    pub(super) fn dispatch_by_firsts(
        &self,
        stage: DispatchStage,
        message: &OutboundMessage<'_>,
    ) -> Result<Dispatched, SendWireError> {
        if self.waits_as_first(message) {
            return self.dispatch_first(stage, message);
        }
        self.offer_firsts(true);
        let sent = self.dispatch_network_message_in(stage.beside(), message);
        if matches!(sent, Ok(Dispatched::Sent)) {
            self.link.on_firsts(FirstWaits::pass_over);
        }
        self.offer_firsts(false);
        sent
    }

    /// Whether `message` may wait at the link with its caller gone on: block-first and one that may
    /// not be dropped, on a transport that takes it. A lowlatency transport has no block-first
    /// (`io/zenoh-transport/src/unicast/lowlatency/link.rs` @ `pub(super) fn send(`), and a session
    /// whose runtime pushes such messages from a thread of its own
    /// (`Self::install_block_first_handoff`) keeps none.
    fn waits_as_first(&self, message: &OutboundMessage<'_>) -> bool {
        #[cfg(feature = "transport-lowlatency")]
        if self.is_lowlatency() {
            return false;
        }
        message.outbound.qos.congestion() == CongestionControl::BlockFirst
            && !message.outbound.droppable(&self.params.tx_queue)
            && self.sends_open()
            && R::with_mutex_mut(&self.block_first_handoff, |slot| slot.is_none())
    }

    /// Send the block-first `message` at `stage`: left with the link where it has room, and in
    /// its priority's place where it has none, its caller answered as one whose message was sent
    /// either way. Where another has that place the message waits `wait_before_drop` for it, in the
    /// call where the runtime's links wait there and otherwise as its sender comes back, and is a
    /// congestion drop past that.
    fn dispatch_first(
        &self,
        stage: DispatchStage,
        message: &OutboundMessage<'_>,
    ) -> Result<Dispatched, SendWireError> {
        let conduit = message.outbound.conduit;
        let place = message.outbound.qos.priority();
        self.offer_firsts(false);
        let claims = || self.link.on_firsts(|firsts| firsts.claim(place));
        if !claims() {
            if stage.probes() {
                return Ok(Dispatched::NoRoom);
            }
            if !stage.has(DispatchStage::WAITED) && R::LINKS_WAIT_FOR_ROOM {
                self.wait_for_first(message);
                self.offer_firsts(false);
            }
            if !claims() {
                return self.drop_first(message);
            }
        }
        let offered =
            self.dispatch_network_message_in(DispatchStage::PROBE.of_first(place), message);
        let kept = match offered {
            Ok(Dispatched::Sent) => Ok(None),
            Ok(_) => {
                let mut body = Vec::with_capacity(message.outbound.size);
                over_vec(&mut body, |out| message.body.call(out)).map(|_| {
                    Some(DeferredSend {
                        conduit,
                        qos: message.outbound.qos,
                        count: message.count,
                        body,
                    })
                })
            }
            Err(error) => {
                self.link.on_firsts(|firsts| firsts.settle(place, None));
                return Err(error);
            }
        };
        let kept = match kept {
            Ok(kept) => kept,
            Err(refused) => {
                self.link.on_firsts(|firsts| firsts.settle(place, None));
                return Err(refused.into());
            }
        };
        let waits = kept.is_some();
        let until_ms = self
            .clock
            .now_monotonic_ms()
            .saturating_add(self.close_wait_us().div_ceil(1_000));
        self.link.on_firsts(|firsts| {
            if !waits {
                firsts.pass_over();
            }
            let first = kept.map(|sent| {
                Box::new(FirstWait {
                    sent,
                    until_ms,
                    passed_over: false,
                })
            });
            firsts.settle(place, first);
        });
        if waits {
            self.link.lower_due(until_ms);
            // A writer of the link that made room since the message was offered found none waiting.
            self.offer_firsts(false);
        }
        Ok(Dispatched::Sent)
    }

    /// Wait in the call for the link's room, which the message in `message`'s place waits for too,
    /// for `wait_before_drop`.
    fn wait_for_first(&self, message: &OutboundMessage<'_>) {
        let conduit = message.outbound.conduit;
        let class = Reliability::from_reliable_bool(conduit.reliable);
        let priority = self.conduit_priority(conduit.priority);
        let wait_us = self.params.tx_queue.wait_before_drop_us;
        self.route().with_conduit_link(class, priority, |link| {
            if let Some(driver) = link.hold() {
                let _ = driver.wait_for_room_for(class, priority, RoomWait::Block { wait_us });
            }
        });
    }

    /// Answer the block-first `message`, whose place another kept for the whole of its wait, as a
    /// message dropped for congestion.
    fn drop_first(&self, message: &OutboundMessage<'_>) -> Result<Dispatched, SendWireError> {
        let conduit = message.outbound.conduit;
        let _reliability = Reliability::from_reliable_bool(conduit.reliable);
        let _priority = self.conduit_priority(conduit.priority);
        let _route = self.route();
        #[cfg(feature = "transport-stats")]
        self.observe_payload(
            crate::stats_registry::StatsDirection::Tx,
            _priority,
            message.count.class(),
        );
        answer_no_room!(
            self,
            _route,
            _reliability,
            _priority,
            message.count,
            asked: false,
            lane_held: false,
            of_group: false,
            droppable: true,
            told: message.told,
            messages: 1,
            sender_counts: false,
        )
    }

    /// Offer the link the block-first messages that wait for its room, the most urgent first: what
    /// a step of the link's read does once the link may have made some.
    #[inline]
    pub(crate) fn send_waiting_firsts(&self) {
        if self.link.firsts_wait() {
            self.offer_firsts(false);
        }
    }

    /// Offer the link each message that waits, or where `passed_over` each another message went
    /// before. One the link has no room for waits on; one whose wait is spent is sent as a
    /// blocking message past its wait is, which the session's expiry policy settles. No failure
    /// has a caller to be told, as upstream's background push has none.
    #[cold]
    #[inline(never)]
    fn offer_firsts(&self, passed_over: bool) {
        if !self.link.firsts_wait() {
            return;
        }
        let now_ms = self.clock.now_monotonic_ms();
        for byte in 0..Priority::NUM as u8 {
            let place = Priority::from_wire(byte);
            let taken = |firsts: &mut FirstWaits| firsts.take(place, passed_over);
            let Some(first) = self.link.on_firsts(taken) else {
                continue;
            };
            let spent = now_ms >= first.until_ms;
            let stage = if spent {
                DispatchStage::SPENT
            } else {
                DispatchStage::PROBE
            };
            let sent = {
                let body = kept_body(&first.sent.body);
                let message = first.sent.message(WireWriter::new(&body));
                self.dispatch_network_message_in(stage.of_first(place), &message)
            };
            let waits = !spent && matches!(sent, Ok(answer) if answer != Dispatched::Sent);
            self.link
                .on_firsts(|firsts| firsts.settle(place, waits.then_some(first)));
        }
    }
}
