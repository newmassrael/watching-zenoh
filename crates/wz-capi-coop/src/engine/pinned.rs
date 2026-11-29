// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The delivery of a sample to the session's subscribers one at a time, in a session whose read
//! steps its one link itself (`direct`): a Push read where its frame lies, and a put of the
//! session's own.
//!
//! The record is read into its sample under the session's lock, and every subscriber its key
//! reaches is pinned there: a call begun on each one's row, the rows as that one hold of the lock
//! finds them, as zenoh-pico's delivery takes the subscriptions a key reaches under its lock
//! (`vendor/zenoh-pico/src/session/subscription.c` @ `_z_subscription_get_infos`). The lock is
//! let go of, and the sample is handed to each callback in the table's order, each call ended with
//! no lock held, so a callback finds the session free; a row undeclared meanwhile keeps its slot
//! until its last call ended, and is then let go of under the lock and dropped after it. A
//! subscriber a callback declares is handed the next sample, not this one. The calls and the key
//! lie in this frame; the tables keep nothing of a delivery under way.
//!
//! The key is not copied: it is the frame's, the face's peer's literal, or a buffer of the face's
//! peer or of this frame. The peer and its buffer are written only by the dispatch of the face's
//! records, which the read makes one at a time and which waits for this walk; a read from a
//! callback reads nothing; and the face's tables are given back only when the face is taken out,
//! which a session of its dial face alone never does, a close from a callback included. The frame
//! is the pump's, which a close leaves to the read that steps it.

use super::*;

#[cfg(feature = "liveliness")]
use wz_session_core::declare::liveliness_subscriber::TokenNews;
use wz_session_core::driver_loop::{InPlaceRecord, OwedToProjection};
use wz_session_core::row_callback::ListenerCall;
use wz_session_core::sample::Sample;
use wz_session_core::session_tables::{PinnedFanOut, PinnedSubscribers};

use super::registry::PeerRoom;

impl<L: CoopLinks + 'static, C: ClockSource + Clone + 'static> CoopEngine<L, C> {
    /// Hand the Push `record` of face `face`, lent where its frame lies, to each subscriber its
    /// key reaches, one call at a time with the session let go of: the sample over the frame, or,
    /// for a Push the lent form does not represent, its owned projection. A closed session hands
    /// nothing.
    pub(super) fn hand_lent_push(&self, face: HeldFace, record: &InPlaceRecord<'_, '_>) {
        let mut room = PeerRoom::default();
        let owned: Option<Sample>;
        let Some(mut held) = self.live() else {
            return;
        };
        #[cfg(all(test, feature = "std"))]
        let lookups = held.0.session.registry.lookups();
        let core = &mut held.0;
        let push =
            core.session
                .registry
                .lend_push(&mut core.transport.links, face, record, &mut room);
        #[cfg(test)]
        let lent = matches!(push, Ok(Some(_)));
        let sample = match push {
            Ok(Some(sample)) => {
                // SAFETY: what the sample borrows outlives the walk below, which holds it no
                // longer than this call: the frame is lent by the pump the read holds through it,
                // `room` stays in this frame, and the face's peer and its buffer are neither
                // written nor let go of while it runs (see the module's docs).
                let sample = unsafe { past_the_lock(sample, record) };
                // The payload lies in the buffer the link lent it from: a subscriber that keeps it
                // takes a share of that buffer.
                #[cfg(not(wz_on_use))]
                let sample = sample.with_payload_cell(held.0.payload_cell(sample.payload));
                Some(sample)
            }
            Ok(None) => None,
            Err(OwedToProjection) => {
                let core = &mut held.0;
                owned = core
                    .session
                    .registry
                    .project_push(&mut core.transport.links, face, record);
                owned.as_ref().map(|projected| SampleRef::of(projected))
            }
        };
        #[cfg(all(test, feature = "std"))]
        held.0.session.registry.counted_push(lookups);
        let Some(sample) = sample else {
            return;
        };
        let class = held
            .0
            .session
            .registry
            .peer_class(&held.0.transport.links, face);
        let mut fan = PinnedFanOut::new(sample.keyexpr, class);
        let reached = self.hand_row_by_row(held, &sample, &mut fan);
        #[cfg(test)]
        if reached > 0 {
            self.takes.pinned_samples.fetch_add(1, Ordering::Relaxed);
            if lent {
                self.takes.pinned_lent.fetch_add(1, Ordering::Relaxed);
            }
        }
        #[cfg(not(test))]
        let _ = reached;
    }

    /// Take the subscribers' side of `messages`, the records of a frame of the face `records`
    /// reads that the copying receive decoded, one record at a time in their order: each Push's
    /// sample is handed to each subscriber its key reaches, one call at a time with the session
    /// let go of, each Response's reply, and each alive token answering a pending liveliness get,
    /// is handed to the get it answers in the same way (`replies`), each Request's query to each
    /// queryable it reaches (`queries`), and any other record is taken under the lock as the
    /// frame's dispatch takes it. What the frame's other planes take follows
    /// (`Planes::BesideSubscribers`). A session closed meanwhile takes no record after the one
    /// whose callback closed it.
    pub(super) fn hand_copied_records<X: super::direct::RecordActions>(
        &self,
        records: &super::direct::RecordsLent<'_, X>,
        messages: &[wz_session_core::network_message::NetworkMessage],
        reliable: bool,
    ) {
        let face = records.face;
        let reliability = wz_session_core::sample::Reliability::from_reliable_bool(reliable);
        for message in messages {
            let Some(mut held) = self.live() else {
                return;
            };
            // A Declare is told to the declaration watches by itself, and what it told is handed
            // out before the next message fills their room (`COPIED_TAKES`); the frame's other
            // planes take the rest of it below.
            #[cfg(any(
                feature = "remote-declaration-watch",
                feature = "declarations-synced-event"
            ))]
            if let wz_session_core::network_message::NetworkMessage::Declare(_) = message {
                let core = &mut held.0;
                core.session.registry.dispatch_declare_message(
                    &mut core.transport.links,
                    face,
                    message,
                    || records.answer.record_peer(),
                );
                drop(held);
                self.deliver();
                let Some(again) = self.live() else {
                    return;
                };
                held = again;
            }
            // A peer's reply is the get's it answers, handed to its callback as a lent one is
            // (`replies`); the subscribers' side has nothing to take of it.
            #[cfg(feature = "query")]
            if let wz_session_core::network_message::NetworkMessage::Response(response) = message {
                let core = &mut held.0;
                let taken =
                    core.session
                        .registry
                        .take_reply(&mut core.transport.links, face, response);
                if let Some(reply) = taken {
                    self.hand_reply(held, face, &reply);
                }
                continue;
            }
            // A peer's query is handed to the queryables it reaches as a lent one is (`queries`),
            // and owes its Final after; the queries' plane takes none of the frame's.
            #[cfg(feature = "queryable")]
            if let wz_session_core::network_message::NetworkMessage::Request(request) = message {
                self.hand_owned_query(held, records, request);
                continue;
            }
            // An alive token answering a pending liveliness get is that get's alone, handed to
            // its callback as a reply is.
            #[cfg(feature = "liveliness-get")]
            if let wz_session_core::network_message::NetworkMessage::Declare(declare) = message {
                let mut room = wz_session_core::wireexpr_resolve::KeyexprRow::new_static();
                let core = &mut held.0;
                let claimed = core.session.registry.claim_token(
                    &mut core.transport.links,
                    face,
                    declare,
                    &mut room,
                );
                if let Some(interest_id) = claimed {
                    let key = wz_session_core::wireexpr_resolve::KeyexprOut::as_str(&room);
                    self.hand_token(held, face, interest_id, key);
                    continue;
                }
            }
            // A peer's token is handed to the liveliness subscribers it reaches as a lent one is
            // (`tokens`); the tokens' plane keeps only the marks that end their histories.
            #[cfg(feature = "liveliness")]
            if let wz_session_core::network_message::NetworkMessage::Declare(declare) = message {
                let mut news = TokenNews::default();
                let core = &mut held.0;
                let taken = core.session.registry.take_owned_token(
                    &mut core.transport.links,
                    face,
                    declare,
                    &mut news,
                );
                if taken {
                    drop(held);
                    self.hand_peer_token(&news, false);
                    continue;
                }
            }
            let core = &mut held.0;
            let Some(owned) = core.session.registry.take_subscriber_record(
                &mut core.transport.links,
                face,
                message,
                reliability,
            ) else {
                continue;
            };
            let sample = SampleRef::of(&owned);
            let class = held
                .0
                .session
                .registry
                .peer_class(&held.0.transport.links, face);
            let mut fan = PinnedFanOut::new(sample.keyexpr, class);
            let reached = self.hand_row_by_row(held, &sample, &mut fan);
            #[cfg(test)]
            if reached > 0 {
                self.takes.pinned_samples.fetch_add(1, Ordering::Relaxed);
            }
            #[cfg(not(test))]
            let _ = reached;
        }
    }

    /// A publish's leg to the session's own subscribers, when its destination admits them: each
    /// subscriber whose origin admits the session's own messages is handed it here, inside the put
    /// as zenoh-pico's does (`vendor/zenoh-pico/src/session/subscription.c` @
    /// `_z_trigger_subscriptions_impl`), one row at a time with the session let go of, so a put a
    /// callback makes on its own subscriber's key reaches it at once, at any depth. The number of
    /// subscribers reached.
    #[cfg(feature = "local-subscriber")]
    pub(super) fn publish_to_subscribers(
        &self,
        keyexpr: &str,
        payload: &[u8],
        opts: &PublishOptions,
    ) -> Result<usize, FanoutError> {
        if !opts.allowed_destination.allows_local() {
            return Ok(0);
        }
        let Some(held) = self.live() else {
            return Ok(0);
        };
        let sample = opts.loopback_sample(keyexpr, payload);
        let mut fan = PinnedFanOut::local(keyexpr);
        Ok(self.hand_row_by_row(held, &SampleRef::of(&sample), &mut fan))
    }

    /// Hand the tokens a lost link's peer declared to the liveliness subscribers, a token at a
    /// time in ascending id, each taken under the session's lock and handed to each row it reaches
    /// once the lock is let go of ([`Self::hand_peer_token`]). A session the loss ended is owed
    /// them too: they are taken whether it is open or closed.
    #[cfg(feature = "liveliness")]
    pub(super) fn hand_lost_tokens(&self) {
        let mut news = TokenNews::default();
        while {
            let mut guard = self.core.lock();
            let core = &mut guard.0;
            core.session
                .registry
                .take_lost_token(&mut core.transport.links, &mut news)
        } {
            self.hand_peer_token(&news, true);
        }
    }

    /// Hand the peer token `news` tells of to each liveliness subscriber it reaches, by the one
    /// pinned walk a sample takes ([`Self::hand_pinned`]): every row it reaches is pinned in one
    /// hold of the session's lock and handed the token after it, so a row a callback declares is
    /// handed the next token and not this one. A closed session pins no row, unless `past_close`:
    /// the retractions of a link whose loss ended the session.
    #[cfg(feature = "liveliness")]
    pub(super) fn hand_peer_token(&self, news: &TokenNews, past_close: bool) {
        let sample = news.sample();
        let mut fan = PinnedFanOut::token(sample.keyexpr, news.historical());
        let mut calls = PinnedSubscribers::<CoopRows>::new_static();
        let Some(mut held) = self.pin_hold(past_close) else {
            return;
        };
        let whole = tables_mut(&mut held.0.session.registry).pin_subscribers(&mut fan, &mut calls);
        drop(held);
        self.hand_pinned(calls, whole, Handed::Token(sample), &mut fan, past_close);
    }

    /// Hand `sample` to each subscriber `fan` reaches, one call at a time with the session let go
    /// of: how many were handed it. Every row it reaches is pinned under `held`, a call begun on
    /// each, and the calls are made after the lock in the table's order ([`Self::hand_pinned`]).
    fn hand_row_by_row(
        &self,
        mut held: LiveCore<'_, L, C>,
        sample: &SampleRef<'_>,
        fan: &mut PinnedFanOut<'_>,
    ) -> usize {
        let mut calls = PinnedSubscribers::<CoopRows>::new_static();
        let whole = tables_mut(&mut held.0.session.registry).pin_subscribers(fan, &mut calls);
        drop(held);
        self.hand_pinned(calls, whole, Handed::Sample(sample), fan, false)
    }

    /// Make the calls one pin of the subscribers' one table began, `calls`, with no lock held, in
    /// the table's order, handing each what `handed` names: a sample to a subscriber's, a token to
    /// a liveliness subscriber's. How many subscribers were handed a sample. As zenoh-pico's
    /// delivery takes the subscriptions a key reaches under its lock and calls each of them after
    /// it (`vendor/zenoh-pico/src/session/subscription.c` @ `_z_subscription_get_infos` and
    /// `_z_trigger_subscriptions_impl`), a row a callback declares is handed the next record and
    /// not this one, and one a callback undeclares keeps its slot until its call here ended and is
    /// let go of then with no lock held. A subscriber undeclared meanwhile is still handed the
    /// sample; a liveliness subscriber is not handed the token, as no call follows its
    /// undeclaration (`LivelinessCall::hand`). A callback that closes the session leaves the rows
    /// after its own unhanded, unless `past_close`. `whole` says whether the pin reached the
    /// table's end; a pin that did not is taken up again where it stopped.
    fn hand_pinned(
        &self,
        mut calls: PinnedSubscribers<CoopRows>,
        mut whole: bool,
        handed: Handed<'_, '_>,
        fan: &mut PinnedFanOut<'_>,
        past_close: bool,
    ) -> usize {
        // Only a lost link's token retractions are handed past the session's end, so a build
        // without liveliness walks no row past it and keeps no such path.
        let past_close = cfg!(feature = "liveliness") && past_close;
        let mut reached: usize = 0;
        let mut drained = false;
        // A read a callback makes reads nothing, so no record is handed out inside another's call.
        self.deliveries.within(|_| {
            loop {
                // Pinned in the table's order, and taken from the back.
                calls.reverse();
                while let Some(call) = calls.pop() {
                    let open = past_close || !self.closed.load(Ordering::Acquire);
                    drained |= match call {
                        ListenerCall::Samples(call) => {
                            let call = SubscriberCall::new(call);
                            if let (true, Handed::Sample(sample)) = (open, handed) {
                                call.hand_pinned(sample);
                                reached = reached.saturating_add(1);
                            }
                            call.end()
                        }
                        #[cfg(feature = "liveliness")]
                        ListenerCall::Tokens(call) => {
                            let call = LivelinessCall::new(call);
                            if let (true, Handed::Token(sample)) = (open, handed) {
                                call.hand(sample);
                            }
                            call.end()
                        }
                        #[cfg(not(feature = "liveliness"))]
                        ListenerCall::Tokens(call) => match call {},
                        // A token's row begins no call.
                        ListenerCall::Token(call) => match call {},
                        // A fan reaches no queryable's row: a call of one is ended unmade.
                        call @ ListenerCall::Queries(_) => {
                            // SAFETY: the call was begun on its row by the pin and is ended once.
                            unsafe {
                                <wz_session_core::session_tables::SubscriberCallback<CoopRows> as RowCallback>::end(call)
                            }
                        }
                    };
                }
                if whole {
                    break;
                }
                // Room for a call on every row of a kind the table can hold, so only a table past
                // its build's bound would leave rows to pin again.
                let Some(mut held) = self.pin_hold(past_close) else {
                    break;
                };
                whole = tables_mut(&mut held.0.session.registry).pin_subscribers(fan, &mut calls);
            }
            if drained {
                self.let_go_of_drained_rows(DeclaredTable::Subscribers);
            }
        });
        reached
    }

    /// The session's state for one pin of a walk: as [`Self::live`] hands it, `None` once the
    /// session is closed, or past the session's end when `past_close` (a build without liveliness
    /// hands nothing past it). One hold for every pin, so a walk pins its rows at one place.
    fn pin_hold(&self, past_close: bool) -> Option<LiveCore<'_, L, C>> {
        if !(cfg!(feature = "liveliness") && past_close) {
            return self.live();
        }
        Some(LiveCore {
            core: core::mem::ManuallyDrop::new(self.core.lock()),
        })
    }
}

/// What one pinned walk hands each call it makes: a sample to a subscriber's, or a peer token's
/// news to a liveliness subscriber's.
#[derive(Clone, Copy)]
enum Handed<'h, 's> {
    /// A sample, for the subscribers.
    Sample(&'h SampleRef<'s>),
    /// A token's news, for the liveliness subscribers.
    #[cfg(feature = "liveliness")]
    Token(wz_session_core::declare::liveliness_sample::LivelinessSample<'h>),
}

/// `sample`, read under the session's lock, held past it for as long as the read lends `_frame`.
///
/// # Safety
///
/// Nothing the sample borrows is written or let go of while the result is held.
unsafe fn past_the_lock<'r>(
    sample: SampleRef<'_>,
    _frame: &'r InPlaceRecord<'_, '_>,
) -> SampleRef<'r> {
    // SAFETY: the two types differ in their lifetime alone, so they are laid out alike; what the
    // result borrows is the caller's to keep where it lies.
    unsafe { core::mem::transmute::<SampleRef<'_>, SampleRef<'r>>(sample) }
}
