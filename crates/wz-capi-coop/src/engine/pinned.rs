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
//! The key is the frame's own literal, or written whole into a buffer of this frame: nothing the
//! sample borrows lies in the face's peer, whose row any hold of the session may reach
//! exclusively while the calls run (an answer to a peer's Interest from another thread, or from a
//! callback that declares). The frame is the pump's, which a close leaves to the read that steps
//! it.

use super::*;
use wz_capi_port::EngineCallbacks;

#[cfg(feature = "liveliness")]
use wz_session_core::bounded::PinRoom;
#[cfg(feature = "liveliness")]
use wz_session_core::declare::liveliness_subscriber::TokenNews;
use wz_session_core::driver_loop::{InPlaceRecord, OwedToProjection};
#[cfg(wz_pushes_apart)]
use wz_session_core::pubsub::{KeptNaming, NotKept};
#[cfg(feature = "queryable")]
use wz_session_core::query::pinned::PinnedQuery;
#[cfg(feature = "queryable")]
use wz_session_core::row_callback::ListenerKind;
use wz_session_core::sample::Sample;
use wz_session_core::session_tables::{PinReach, PinnedFanOut, PinnedSubscribers};
use wz_session_core::wireexpr_resolve::KeyexprRow;

use super::registry::PeerRoom;

impl<L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks>
    Session<L, C, Abi>
{
    /// Hand the Push `record` of face `face`, lent where its frame lies, under `held`, the hold
    /// the read's dispatch took for it or a group's step is made under, to each subscriber its key
    /// reaches, one call at a time with the session let go of: the sample over the frame, or, for a
    /// Push the lent form does not represent, its owned projection. The hold is let go of before
    /// the first callback, as the subscribers' walk lets it go.
    ///
    /// Where `apart` is named, what this read of the peer's naming and of the face is kept there,
    /// for the Pushes the face's link reads after it with nothing of the session held
    /// ([`Self::hand_push_apart`]). Where `repeats` is, the Push is kept there for the ones that
    /// repeat it (`Self::hand_repeat`).
    // Out of line: the read's two hands of a Push send it through this one body.
    #[inline(never)]
    pub(super) fn hand_lent_push_held(
        &self,
        mut held: LiveCore<'_, L, C, Abi>,
        face: HeldFace,
        record: &InPlaceRecord<'_, '_>,
        #[cfg(wz_pushes_apart)] mut apart: Option<&mut PushApart>,
        #[cfg(wz_push_runs)] repeats: Option<&mut super::repeats::PushRepeats<Abi>>,
    ) {
        let mut room = PeerRoom::default();
        let mut key = KeyexprRow::new_static();
        #[cfg(all(test, feature = "std"))]
        let lookups = held.0.delivery.counts.lookups();
        let push = held.0.hand().lend_push(
            face,
            record,
            &mut room,
            &mut key,
            #[cfg(wz_pushes_apart)]
            apart.as_deref_mut().map(|apart| &mut apart.naming),
        );
        let sample = match push {
            Ok(Some(sample)) => {
                // The payload lies in the buffer the link lent it from: a subscriber that keeps it
                // takes a share of that buffer.
                #[cfg(wz_links_lent)]
                let sample = SampleRef {
                    payload_cell: held.0.payload_cell(sample.payload),
                    ..sample
                };
                Some(sample)
            }
            Ok(None) => None,
            Err(OwedToProjection) => {
                return self.hand_projected_push_held(
                    held,
                    face,
                    record,
                    #[cfg(all(test, feature = "std"))]
                    lookups,
                    #[cfg(wz_pushes_apart)]
                    apart,
                );
            }
        };
        #[cfg(all(test, feature = "std"))]
        held.0.delivery.counts.counted_push(lookups);
        let Some(sample) = sample else {
            return;
        };
        self.hand_sample_held(
            held,
            face,
            sample,
            #[cfg(test)]
            true,
            #[cfg(wz_pushes_apart)]
            apart,
            #[cfg(wz_push_runs)]
            repeats.map(|repeats| (repeats, record)),
        );
    }

    /// Hand the Push `record` of face `face` that the lent form does not represent
    /// ([`OwedToProjection`]) through its owned projection, under `held`, as
    /// [`Self::hand_lent_push_held`] hands a lent one. The projection lies in this body's frame,
    /// which a lent Push's hand never enters, so the read of every Push does not hold room for it.
    #[inline(never)]
    fn hand_projected_push_held(
        &self,
        mut held: LiveCore<'_, L, C, Abi>,
        face: HeldFace,
        record: &InPlaceRecord<'_, '_>,
        #[cfg(all(test, feature = "std"))] lookups: u64,
        #[cfg(wz_pushes_apart)] apart: Option<&mut PushApart>,
    ) {
        let owned: Option<Sample> = held.0.hand().project_push(face, record);
        #[cfg(all(test, feature = "std"))]
        held.0.delivery.counts.counted_push(lookups);
        let Some(owned) = owned else {
            return;
        };
        self.hand_sample_held(
            held,
            face,
            owned.record(),
            #[cfg(test)]
            false,
            #[cfg(wz_pushes_apart)]
            apart,
            #[cfg(wz_push_runs)]
            None,
        );
    }

    /// Hand `sample`, a Push of face `face` read under `held`, to each subscriber its key reaches
    /// ([`Self::pin_and_call`]), stamped where the node's clock stamps, and keep what `apart`
    /// reads of the face: the one tail of a lent Push's hand and of its owned projection's, inlined
    /// into each so neither adds a frame. `lent` says which, for the tests' counts.
    #[inline(always)]
    fn hand_sample_held(
        &self,
        held: LiveCore<'_, L, C, Abi>,
        face: HeldFace,
        sample: SampleRef<'_>,
        #[cfg(test)] lent: bool,
        #[cfg(wz_pushes_apart)] apart: Option<&mut PushApart>,
        #[cfg(wz_push_runs)] repeats: Option<(
            &mut super::repeats::PushRepeats<Abi>,
            &InPlaceRecord<'_, '_>,
        )>,
    ) {
        // A node whose clock stamps takes a received Put's time into its clock, or stamps a bare
        // one, before any subscriber is handed it, as zenoh's node treats a Put it routes
        // (`zenoh/src/net/routing/dispatcher/pubsub.rs` @ `macro_rules! treat_timestamp {`).
        #[cfg(feature = "stamp-received")]
        let stamped;
        #[cfg(feature = "stamp-received")]
        let sample = match self
            .node_clock
            .view()
            .treat_received(sample.kind == SampleKind::Put, sample.timestamp_hint())
        {
            None => return,
            Some(None) => sample,
            Some(Some(stamp)) => {
                stamped = stamp;
                SampleRef {
                    timestamp: Some((stamped.time, stamped.zid_prefix())),
                    plain: false,
                    ..sample
                }
            }
        };
        #[cfg(feature = "link-peer")]
        let sample = SampleRef {
            link_peer: link_peer_of(&held.0.faces, face),
            ..sample
        };
        let class = super::registry::peer_class(&held.0.faces, face);
        let link = super::registry::peer_link(&held.0.faces, face);
        // A Push of a path whose dispatch task runs goes into the path's lane, its callbacks run
        // there. Neither the Pushes after it handed apart from the session's hold nor a kept run
        // reads past the lane: every Push of the path comes here, so none overtakes one waiting.
        #[cfg(feature = "link-dispatch")]
        let dispatched = self.paths.dispatch_of_row(face.at());
        #[cfg(feature = "link-dispatch")]
        if let Some(task) = dispatched {
            let came = super::path_tasks::Came::new(class, link);
            if self.dispatch_sample(task, &sample, came) {
                return;
            }
        }
        #[cfg(all(feature = "link-dispatch", wz_pushes_apart))]
        let apart = match apart {
            Some(apart) if dispatched.is_some() => {
                apart.forget();
                None
            }
            apart => apart,
        };
        #[cfg(all(feature = "link-dispatch", wz_push_runs))]
        let repeats = repeats.filter(|_| dispatched.is_none());
        #[cfg(wz_pushes_apart)]
        if let Some(apart) = apart {
            apart.face = Some(FaceKept {
                class,
                link,
                #[cfg(feature = "link-peer")]
                link_peer: sample.link_peer,
                #[cfg(wz_links_lent)]
                rx_shares: held.0.engine.rx_shares,
            });
        }
        let mut fan = PinnedFanOut::new(sample.keyexpr, class).through(link);
        #[cfg(not(wz_push_runs))]
        let reached = self.pin_and_call(held, Walk::Sample(&sample, &mut fan), false);
        #[cfg(wz_push_runs)]
        let reached = match repeats {
            None => self.pin_and_call(held, Walk::Sample(&sample, &mut fan), false),
            Some((repeats, record)) => {
                let mut held = held;
                let mut walk = Walk::Sample(&sample, &mut fan);
                let mut calls = PinnedSubscribers::<CoopRows<Abi>>::new();
                let whole = self.pin_walk(&mut held, &mut walk, &mut calls);
                self.note_repeat(repeats, &held, record, &sample, &calls, whole);
                drop(held);
                self.call_pinned(&mut calls, whole, walk, false)
            }
        };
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

    /// Hand the Push `record` of a link with nothing of the session held, read over what the
    /// link's read keeps in `apart` of its peer's naming and of its face, which a Push it read
    /// before with the session held kept ([`Self::hand_lent_push_held`]), to each subscriber its
    /// key reaches among the rows the session's tables told (`published`): the sample the hand
    /// with the session held makes, handed through the same calls in the same order
    /// ([`Self::call_pinned`]). A list short of a row, and a key gate that asks something of the
    /// message, leave the pin to the session's hold, which takes it up where the walk stands.
    /// `false`, with nothing handed, for a Push `apart` keeps nothing to read by: the caller
    /// hands it with the session held.
    #[cfg(wz_pushes_apart)]
    pub(super) fn hand_push_apart(
        &self,
        apart: &PushApart,
        record: &InPlaceRecord<'_, '_>,
    ) -> bool {
        let Some(face) = apart.face else {
            return false;
        };
        // A closed session hands the record nothing, as `Session::live` refuses it.
        if self.closed.load(Ordering::Acquire) {
            return true;
        }
        let mut source_info = None;
        let sample = match apart.naming.lend(record, &mut source_info) {
            Ok(Some(sample)) => sample,
            // Nothing to hand anyone, as the hand with the session held finds.
            Ok(None) => return true,
            Err(NotKept) => return false,
        };
        #[cfg(wz_links_lent)]
        let sample = SampleRef {
            payload_cell: super::payload_cell_in(&face.rx_shares, sample.payload),
            ..sample
        };
        // As the hand with the session held stamps it, before any subscriber is handed it.
        #[cfg(feature = "stamp-received")]
        let stamped;
        #[cfg(feature = "stamp-received")]
        let sample = match self
            .node_clock
            .view()
            .treat_received(sample.kind == SampleKind::Put, sample.timestamp_hint())
        {
            None => return true,
            Some(None) => sample,
            Some(Some(stamp)) => {
                stamped = stamp;
                SampleRef {
                    timestamp: Some((stamped.time, stamped.zid_prefix())),
                    plain: false,
                    ..sample
                }
            }
        };
        #[cfg(feature = "link-peer")]
        let sample = SampleRef {
            link_peer: face.link_peer,
            ..sample
        };
        let mut fan = PinnedFanOut::new(sample.keyexpr, face.class).through(face.link);
        let mut calls = PinnedSubscribers::<CoopRows<Abi>>::new();
        let whole = {
            let reading = self.published.read();
            let gate_open = reading.gate_open();
            reading.rows().is_some_and(|rows| {
                fan.pin_published(gate_open, rows, &mut calls, EntityLatched::<Abi>::begin)
                    .unwrap_or(false)
            })
        };
        let reached = self.call_pinned(&mut calls, whole, Walk::Sample(&sample, &mut fan), false);
        #[cfg(test)]
        {
            self.takes.pushes_apart.fetch_add(1, Ordering::Relaxed);
            if reached > 0 {
                self.takes.pinned_samples.fetch_add(1, Ordering::Relaxed);
                self.takes.pinned_lent.fetch_add(1, Ordering::Relaxed);
            }
        }
        #[cfg(not(test))]
        let _ = reached;
        true
    }

    /// A publish's leg to the session's own subscribers, when its destination admits them: each
    /// subscriber whose origin admits the session's own messages is handed it here, inside the put
    /// as zenoh-pico's does (`vendor/zenoh-pico/src/session/subscription.c` @
    /// `_z_trigger_subscriptions_impl`), one row at a time with the session let go of, so a put a
    /// callback makes on its own subscriber's key reaches it at once, at any depth. The number of
    /// subscribers reached. A put whose payload lies in a buffer of shared memory (`shm`) is handed
    /// as the range of the page a receiver of this session views, which a subscriber that keeps
    /// it takes a share of, as a peer's descriptor is handed; a buffer that gives no view is
    /// handed its bytes.
    #[cfg(feature = "local-subscriber")]
    pub(super) fn publish_to_subscribers(
        &self,
        keyexpr: &str,
        payload: &[u8],
        opts: &PublishOptions,
        shm: super::InShm<'_>,
    ) -> Result<usize, FanoutError> {
        if !self.local_subscribers || !opts.allowed_destination.allows_local() {
            return Ok(0);
        }
        let Some(held) = self.live() else {
            return Ok(0);
        };
        // The record lends the put's own key, payload and options: nothing is copied for a
        // subscriber that does not keep the sample.
        #[cfg(feature = "transport-shm")]
        let shm = shm.filter(|_| opts.kind == wz_session_core::sample_kind::SampleKind::Put);
        // A buffer whose put planned no reference for the session's own subscribers had none
        // matching when the put was decided: one declared since is not handed it.
        #[cfg(feature = "transport-shm")]
        if shm.is_some_and(wz_session_core::extshm::ShmSendHandle::planned_out) {
            return Ok(0);
        }
        #[cfg(feature = "transport-shm")]
        let view = shm.and_then(wz_session_core::extshm::ShmSendHandle::receiver_view);
        #[cfg(feature = "transport-shm")]
        let sample = match &view {
            Some(view) => opts.loopback_record_shared(keyexpr, view),
            None => opts.loopback_record(keyexpr, payload),
        };
        #[cfg(not(feature = "transport-shm"))]
        let sample = {
            let _ = shm;
            opts.loopback_record(keyexpr, payload)
        };
        let mut fan = PinnedFanOut::local(keyexpr);
        Ok(self.pin_and_call(held, Walk::Sample(&sample, &mut fan), false))
    }

    /// [`Self::publish_to_subscribers`] of a put whose caller hands its buffer of shared memory over
    /// once the links are done with it: the view the subscribers are handed is made before the
    /// put's handle is given back, which is before any of them is called, so the view is the
    /// buffer's one holder unless its owner kept another, as upstream hands the last of its own
    /// subscribers the put's own payload (`zenoh/src/api/session.rs` @
    /// `if let Some((cb, key_expr)) = last {`). A buffer that gives no view is handed its bytes.
    #[cfg(all(feature = "local-subscriber", feature = "transport-shm"))]
    pub(super) fn publish_handed_to_subscribers(
        &self,
        keyexpr: &str,
        payload: wz_session_core::extshm::ShmSendHandle,
        opts: &PublishOptions,
    ) -> Result<usize, FanoutError> {
        if !self.local_subscribers || !opts.allowed_destination.allows_local() {
            return Ok(0);
        }
        let view = if opts.kind == wz_session_core::sample_kind::SampleKind::Put {
            // A put that planned no reference for them had no subscriber of the session matching
            // when it was decided (`Session::plan_shm_uses`): one declared since is not handed it.
            if payload.planned_out() {
                return Ok(0);
            }
            payload.receiver_view()
        } else {
            None
        };
        let Some(view) = view else {
            return self.publish_to_subscribers(keyexpr, payload.bytes(), opts, None);
        };
        drop(payload);
        let Some(held) = self.live() else {
            return Ok(0);
        };
        let sample = opts.loopback_record_shared(keyexpr, &view);
        let mut fan = PinnedFanOut::local(keyexpr);
        Ok(self.pin_and_call(held, Walk::Sample(&sample, &mut fan), false))
    }

    /// Hand the tokens a lost link's peer declared to the liveliness subscribers, a token at a
    /// time in ascending id, each taken under the session's lock and handed to each row it reaches
    /// once the lock is let go of ([`Self::hand_peer_token`]). A session the loss ended is owed
    /// them too: they are taken whether it is open or closed.
    #[cfg(feature = "liveliness")]
    pub(super) fn hand_lost_tokens(&self) {
        let mut news = TokenNews::default();
        while let Some(leg) = {
            let mut guard = self.lock();
            let core = &mut guard.0;
            let taken = core
                .departed
                .take_lost_token(&core.matching, &mut core.faces, &mut news);
            // Every token handed: the places departed faces kept for theirs go.
            #[cfg(feature = "listen")]
            if taken.is_none() {
                core.let_go_retracted();
            }
            taken
        } {
            self.hand_peer_token(&news, leg, true);
        }
    }

    /// Hand the peer token `news` tells of to each liveliness subscriber it reaches, by the one
    /// pinned walk a sample takes ([`Self::pin_and_call`]): every row it reaches is pinned in one
    /// hold of the session's lock and handed the token after it, so a row a callback declares is
    /// handed the next token and not this one. A closed session pins no row, unless `past_close`:
    /// the retractions of a link whose loss ended the session. `leg` is the place of the face the
    /// token came over, which each row is told it through (`PortLiveliness::hand_through`).
    #[cfg(feature = "liveliness")]
    pub(super) fn hand_peer_token(&self, news: &TokenNews, leg: u64, past_close: bool) {
        let sample = news.sample();
        let mut fan =
            PinnedFanOut::token(sample.keyexpr, news.historical()).through(news.face_link());
        let Some(held) = self.pin_hold(past_close) else {
            return;
        };
        self.pin_and_call(
            held,
            Walk::Token(sample, Some(&mut fan), Some(leg)),
            past_close,
        );
    }

    /// Hand the session's own token `sample` tells of, declared or retracted on this thread, to each
    /// of its own liveliness subscribers it reaches, by the walk a peer's token takes
    /// ([`Self::hand_peer_token`]), behind no link, so every subscriber's links admit it: zenoh's
    /// session hears its own token back from its tables as it hears a peer's
    /// (`zenoh/src/api/session.rs` @ `zenoh_protocol::network::DeclareBody::DeclareToken(m) => {`),
    /// where zenoh-pico's tells its own subscribers nothing, so only a session whose ABI tells
    /// them (`CoopConfig::liveliness_to_self`) tells them. A closed session tells nobody.
    #[cfg(feature = "liveliness-to-self")]
    pub(super) fn hand_own_token(&self, sample: LivelinessSample<'_>) {
        let mut fan = PinnedFanOut::token(sample.keyexpr, false);
        let Some(held) = self.live() else {
            return;
        };
        self.pin_and_call(
            held,
            Walk::Token(sample, Some(&mut fan), Some(registry::OWN_TOKENS_LEG)),
            false,
        );
    }

    /// Hand the tokens the session already knows to the liveliness subscriber `handle` names, the
    /// history its declaration with history is owed, on this thread by one walk of the one
    /// hand-out every sample and token takes ([`Self::pin_and_call`], [`Walk::History`]): each
    /// pin copies the next token's key into the walk's buffer under the session's lock and begins
    /// a call on the row, the lock is let go of and the call made, and the next pin looks from
    /// where the last stood. A session closed meanwhile, or the subscriber undeclared, hands no
    /// more; a row whose last call one of these was is let go of as that call ends.
    #[cfg(feature = "liveliness")]
    pub(super) fn tell_history(&self, handle: LivelinessSubscriberHandle) {
        const {
            assert!(
                wz_session_core::session_tables::PINNED_ROWS > 0,
                "a history's token is handed by a call pinned in the room of every pin"
            );
        }
        let Some(held) = self.live() else {
            return;
        };
        let mut history = HistoryWalk::new(handle);
        self.pin_and_call(held, Walk::History(&mut history), false);
    }

    /// Pin under `held`, into `calls`, the call of the next token `history` owes its subscriber,
    /// the token's key copied into the walk's buffer so no lock is held while it is handed:
    /// whether the history has none left (the subscriber undeclared, or every token handed).
    #[cfg(feature = "liveliness")]
    fn pin_history(
        &self,
        held: &LiveCore<'_, L, C, Abi>,
        history: &mut HistoryWalk,
        calls: &mut PinnedSubscribers<CoopRows<Abi>>,
    ) -> bool {
        let core = &held.0;
        let tables = tables(&core.app);
        let Some(id) = tables
            .liveliness_subscribers()
            .get(history.handle)
            .map(|subscriber| subscriber.id())
        else {
            return true;
        };
        // The session's own tokens follow its peers' where the ABI tells them to it.
        #[cfg(feature = "liveliness-to-self")]
        let next = registry::next_history_or_own_token(
            &core.app,
            &core.faces,
            u64::from(id),
            history.cursor,
            core.engine.config.liveliness_to_self.is_some(),
        );
        #[cfg(not(feature = "liveliness-to-self"))]
        let next =
            registry::next_history_token(&core.app, &core.faces, u64::from(id), history.cursor);
        let Some((at, leg, token_id, text)) = next else {
            return true;
        };
        history.key.clear();
        if history.key.push_str(text).is_err() {
            return true;
        }
        let Some(call) = tables.begin_entity(wz_session_core::session_tables::DeclaredRow::of(
            history.handle,
        )) else {
            return true;
        };
        // The room was emptied by the last hand-out, and holds a call at least.
        if calls.put(call).is_err() {
            return true;
        }
        history.cursor = at;
        history.leg = leg;
        history.token_id = token_id;
        false
    }

    /// Pin under `held` every subscriber `walk`'s fan reaches, a call begun on each, let the lock
    /// go and make the calls in the table's order with what `walk` hands
    /// ([`Self::call_pinned`]): how many subscribers were handed a sample.
    // Out of line: every producer that pins under its own hold (a Push, a put of the session's
    // own, a peer token, a verdict) goes through this one body.
    #[inline(never)]
    pub(super) fn pin_and_call(
        &self,
        mut held: LiveCore<'_, L, C, Abi>,
        mut walk: Walk<'_, '_>,
        past_close: bool,
    ) -> usize {
        let mut calls = PinnedSubscribers::<CoopRows<Abi>>::new();
        let whole = self.pin_walk(&mut held, &mut walk, &mut calls);
        drop(held);
        self.call_pinned(&mut calls, whole, walk, past_close)
    }

    /// Pin under `held`, into `calls`, the rows `walk` reaches from where it stands: the
    /// subscribers its fan reaches, or the queryables its query reaches, each with a hold taken on
    /// the query's Final. Whether the walk reached the table's end; a walk of the rows it names
    /// alone (a routed token's) pins none and has none left, and a history's pins its next token.
    pub(super) fn pin_walk(
        &self,
        held: &mut LiveCore<'_, L, C, Abi>,
        walk: &mut Walk<'_, '_>,
        calls: &mut PinnedSubscribers<CoopRows<Abi>>,
    ) -> bool {
        // A query's queryables each take a hold on its Final as their call begins
        // (`QueryPlane::admit_call`): a row the query is refused at, for want of a row for its
        // Final, and one past the most calls its latch counts are passed.
        #[cfg(feature = "queryable")]
        let asked = match walk {
            Walk::Query(query, from) => Some((from.generation, query.rid())),
            _ => None,
        };
        let reach = match walk {
            Walk::Sample(_, fan) => PinReach::Fan(fan),
            #[cfg(feature = "liveliness")]
            Walk::Token(_, Some(fan), _) => PinReach::Fan(fan),
            #[cfg(feature = "liveliness")]
            Walk::Token(_, None, _) => return true,
            #[cfg(feature = "liveliness")]
            Walk::History(history) => return self.pin_history(held, history, calls),
            #[cfg(feature = "queryable")]
            Walk::Query(query, _) => PinReach::Query(query),
            Walk::Verdict(matching) => PinReach::Verdict {
                now: matching,
                taken: false,
            },
        };
        // One pin for every record, so the one body begins every kind's call.
        tables_mut(&mut held.0.app).pin(reach, calls, |row| {
            #[cfg(feature = "queryable")]
            if row.kind() == ListenerKind::Queries {
                let (generation, rid) = asked?;
                return self
                    .plane
                    .admit_call(generation, rid, || {
                        row.begin().map(super::query::QueryableCall::<Abi>::of)
                    })
                    .map(super::query::QueryableCall::into_row_call);
            }
            row.begin()
        })
    }

    /// Make the calls one pin of the one table of entities began, `calls`, with no lock held, in
    /// the table's order, handing each what `walk` hands: a sample to a subscriber's, a token to
    /// a liveliness subscriber's, a query to a queryable's. How many subscribers were handed a
    /// sample. As zenoh-pico's
    /// delivery takes the subscriptions a key reaches under its lock and calls each of them after
    /// it (`vendor/zenoh-pico/src/session/subscription.c` @ `_z_subscription_get_infos` and
    /// `_z_trigger_subscriptions_impl`), a row a callback declares is handed the next record and
    /// not this one, and one a callback undeclares keeps its slot until its call here ended and is
    /// let go of then with no lock held. A subscriber undeclared meanwhile is still handed the
    /// sample; a liveliness subscriber is not handed the token, as no call follows its
    /// undeclaration (`Session::tell_token`). A callback that closes the session leaves the rows
    /// after its own unhanded, unless `past_close`. A queryable is handed the query whether or
    /// not the session closed meanwhile, as its call let go of the hold its pin took on the
    /// query's Final (`run_queryable`), which hands an undeclared one nothing. `whole` says
    /// whether the pin reached the table's end; a pin that did not is taken up again where it
    /// stopped, by `walk` ([`Self::pin_walk`]).
    ///
    /// The one hand-out of the engine's subscribers and queryables, whatever the source (a Push
    /// read where its frame lies or under a group's hold, its owned projection, a put of the
    /// session's own, a peer's token, a history's replay, a peer's query), as zenoh-pico's
    /// `_z_trigger_subscriptions_impl` is its one: out of line, so each source's frame holds its
    /// own read and no copy of the calls.
    #[inline(never)]
    pub(super) fn call_pinned(
        &self,
        // Borrowed where its pinner made it: the room is never moved, so no copy of the build's
        // length of calls is made on the way (R4800).
        calls: &mut PinnedSubscribers<CoopRows<Abi>>,
        mut whole: bool,
        mut walk: Walk<'_, '_>,
        past_close: bool,
    ) -> usize {
        // Only a lost link's token retractions are handed past the session's end, so a build
        // without liveliness walks no row past it and keeps no such path.
        let past_close = cfg!(feature = "liveliness") && past_close;
        #[cfg(test)]
        self.takes.hand_outs.fetch_add(1, Ordering::Relaxed);
        let mut reached: usize = 0;
        // Judged once here, before the first call, so every subscriber the key reaches reads the
        // one verdict and no frame is judged again as a second frame.
        #[cfg(feature = "sample-verdict")]
        let verdict = match (&walk, &self.sample_judge) {
            (Walk::Sample(sample, _), Some(judge)) => judge.0.judge(sample),
            _ => None,
        };
        // A read a callback makes reads nothing, so no record is handed out inside another's call.
        self.deliveries.hand(|| {
            loop {
                // Pinned in the table's order, and taken in it.
                while let Some(call) = calls.take() {
                    let open = past_close || !self.closed.load(Ordering::Acquire);
                    // SAFETY: the call was begun on its row by the pin, which lies where it began
                    // until this call ended; nothing writes a row's record after it is declared.
                    let entity = unsafe { call.row() };
                    // Each arm reads its kind's record off the row once, and ends the call by the
                    // one end every kind's call shares.
                    let end = match entity.callback() {
                        Listener::Samples(row) => {
                            if let (true, &Walk::Sample(sample, _)) = (open, &walk) {
                                #[cfg(feature = "sample-verdict")]
                                let judged;
                                #[cfg(feature = "sample-verdict")]
                                let sample = match &verdict {
                                    Some(verdict) => {
                                        judged = SampleRef {
                                            verdict: Some(verdict),
                                            ..*sample
                                        };
                                        &judged
                                    }
                                    None => sample,
                                };
                                self.hand_subscriber(entity, row, sample);
                                reached = reached.saturating_add(1);
                            }
                            // SAFETY: the call was begun on its row by the pin and is ended once,
                            // with no lock held.
                            unsafe { super::finish(call) }
                        }
                        #[cfg(feature = "liveliness")]
                        Listener::Tokens(row) => {
                            match (open, &walk) {
                                (true, &Walk::Token(sample, _, leg)) => {
                                    self.tell_token(row, entity.retired(), sample, leg);
                                }
                                (true, Walk::History(history)) => {
                                    let sample = history.sample();
                                    self.tell_token(
                                        row,
                                        entity.retired(),
                                        sample,
                                        Some(history.leg),
                                    );
                                }
                                _ => {}
                            }
                            // SAFETY: as a subscriber's.
                            unsafe { super::finish(call) }
                        }
                        // Only a query's walk pins a queryable's row.
                        #[cfg(feature = "queryable")]
                        Listener::Queries(_) => {
                            let call = super::query::QueryableCall::<Abi>::of(call);
                            if let Walk::Query(query, from) = &walk {
                                let record = query.record();
                                #[cfg(feature = "link-peer")]
                                let record = QueryRef {
                                    link_peer: from.link_peer,
                                    ..record
                                };
                                self.run_queryable(&call, &record, from.generation);
                                #[cfg(test)]
                                self.takes.pinned_queries.fetch_add(1, Ordering::Relaxed);
                            }
                            call.end()
                        }
                        // Only a verdict's walk pins a matching listener's row.
                        Listener::Matching(listener) => {
                            if let Walk::Verdict(matching) = walk {
                                MatchingCallback::tell(&listener.callback().sink, matching);
                            }
                            // SAFETY: as a subscriber's.
                            unsafe { super::finish(call) }
                        }
                        // A token's row begins no call, and a build keeps no call of a kind it
                        // holds no row of.
                        #[allow(unreachable_patterns)]
                        _ => {
                            // SAFETY: as a subscriber's.
                            unsafe { super::finish(call) }
                        }
                    };
                    // A row undeclared while this call ran is let go of as its last call ends.
                    self.entity_call_ended(end);
                }
                if whole {
                    break;
                }
                // Room for a call on every row of a kind the table can hold, so only a table past
                // its build's bound would leave rows to pin again.
                let Some(mut held) = self.pin_hold(past_close) else {
                    break;
                };
                whole = self.pin_walk(&mut held, &mut walk, calls);
            }
        });
        #[cfg(test)]
        self.takes
            .pinned_calls
            .fetch_add(reached, Ordering::Relaxed);
        reached
    }

    /// Hand `sample` to the subscriber `row`, the record of the row `entity` a call was begun on,
    /// with no lock held. A side row is walked through the column its route names, unless
    /// undeclared since, and a row whose callbacks share a machine through that machine. A plain
    /// row is handed the sample whether or not it was undeclared since its call was begun.
    #[inline(always)]
    pub(super) fn hand_subscriber(
        &self,
        entity: &wz_session_core::session_tables::SubscriberCallback<CoopRows<Abi>>,
        row: &SubscriberRow<Abi>,
        sample: &SampleRef<'_>,
    ) {
        #[cfg(feature = "advanced")]
        match row.sink.column_route() {
            Some(route) => {
                if !entity.retired() {
                    wz_capi_port::SessionApi::walk_column(
                        self,
                        route.row,
                        wz_capi_port::column::Entry::Side(route.side, sample),
                    );
                }
            }
            None if row.column().is_some() => {
                self.walk_turn(row, wz_capi_port::column::Entry::Sample(sample));
            }
            None => row.hand(sample),
        }
        #[cfg(not(feature = "advanced"))]
        {
            let _ = entity;
            row.hand(sample);
        }
    }

    /// The session's state for one pin of a walk: as [`Self::live`] hands it, `None` once the
    /// session is closed, or past the session's end when `past_close` (a build without liveliness
    /// hands nothing past it). One hold for every pin, so a walk pins its rows at one place.
    fn pin_hold(&self, past_close: bool) -> Option<LiveCore<'_, L, C, Abi>> {
        if !(cfg!(feature = "liveliness") && past_close) {
            return self.live();
        }
        Some(LiveCore {
            core: core::mem::ManuallyDrop::new(self.lock()),
            #[cfg(wz_send_lock)]
            send: None,
        })
    }
}

/// What the read of one link keeps for the Pushes it hands with nothing of the session held
/// ([`Session::hand_push_apart`]): its peer's naming and the facts of its face a Push's walk
/// reads, each written by a Push the read handed with the session held
/// ([`Session::hand_lent_push_held`]) and forgotten at every record or event of the link that
/// is no Push ([`Self::forget`]). Only the link's own records write its peer's naming, and the read
/// that keeps this reads them in their order: a face that holds a link of another row beside its
/// own, whose peer may name over either, keeps none (`DirectSink::one_link`).
#[cfg(wz_pushes_apart)]
pub(crate) struct PushApart {
    naming: KeptNaming,
    face: Option<FaceKept>,
}

/// What a Push's walk reads of the face its link serves: the class its key gate asks with, the link
/// the rows' sets of links admit, the node at the link's far end, and the pool of the links'
/// receive buffers its payload lies in.
#[cfg(wz_pushes_apart)]
#[derive(Clone, Copy)]
struct FaceKept {
    class: Option<wz_session_core::key_gate::ClassId>,
    link: wz_session_core::link_restriction::FaceLink,
    #[cfg(feature = "link-peer")]
    link_peer: Option<SessionZid>,
    #[cfg(wz_links_lent)]
    rx_shares: wz_session_core::byte_cells::CountedByteCells<crate::arena::LinkCellFlag>,
}

#[cfg(wz_pushes_apart)]
impl PushApart {
    /// Nothing kept.
    pub(crate) const fn new() -> Self {
        Self {
            naming: KeptNaming::new(),
            face: None,
        }
    }

    /// Forget what was kept: a record or event of the link that is no Push may change it.
    pub(super) fn forget(&mut self) {
        self.naming.forget();
        self.face = None;
    }
}

/// One pinned walk of the one table of entities: what it hands each call it makes, and what it
/// pins the rows after a full room by (`Session::pin_walk`). The record and the walk are
/// the caller's, borrowed for as long as the hand-out runs.
pub(super) enum Walk<'w, 'r> {
    /// A sample, for the subscribers `fan` reaches.
    Sample(&'w SampleRef<'r>, &'w mut PinnedFanOut<'r>),
    /// A token's news, for the liveliness subscribers a fan reaches, or, with none, for the rows
    /// its pinner named alone (a routed token's), with the leg it came through where it came through
    /// one (a face's place, or the session's own tokens'), which each row is told it through.
    #[cfg(feature = "liveliness")]
    Token(
        wz_session_core::declare::liveliness_sample::LivelinessSample<'w>,
        Option<&'w mut PinnedFanOut<'r>>,
        Option<u64>,
    ),
    /// The history a liveliness subscriber's declaration is owed, a token a pin: each pin takes the
    /// next token the session knows into the walk and pins the subscriber's row alone.
    #[cfg(feature = "liveliness")]
    History(&'w mut HistoryWalk),
    /// A peer's query, for the queryables it reaches.
    #[cfg(feature = "queryable")]
    Query(&'w mut PinnedQuery<'r>, QueryFrom),
    /// The verdict a matching listener is owed, for the one listener each pin finds owed one: the
    /// pin writes the verdict here as it begins the listener's call.
    Verdict(bool),
}

/// What a history's walk ([`Walk::History`]) carries from one pin to the next: the subscriber it
/// is owed to, where it stands among the tokens the session knows, and the token its last pin
/// took, whose key is copied here so the call is made with no lock held.
#[cfg(feature = "liveliness")]
pub(super) struct HistoryWalk {
    handle: LivelinessSubscriberHandle,
    cursor: HistoryCursor,
    // Written only as far as each key's bytes, and bounded by a room read as data: no copy of a
    // key is compiled to the build's longest.
    key: wz_session_core::bounded::PlacedText<{ caps::MAX_KEYEXPR_BYTES }>,
    leg: u64,
    token_id: u64,
}

#[cfg(feature = "liveliness")]
impl HistoryWalk {
    /// The history owed to the subscriber `handle` names, before its first token.
    fn new(handle: LivelinessSubscriberHandle) -> Self {
        Self {
            handle,
            cursor: HistoryCursor::default(),
            key: wz_session_core::bounded::PlacedText::new(),
            leg: 0,
            token_id: 0,
        }
    }

    /// The token the last pin took, as its subscriber is told it.
    fn sample(&self) -> LivelinessSample<'_> {
        LivelinessSample {
            kind: LivelinessSampleKind::Put,
            keyexpr: self.key.as_str(),
            token_id: self.token_id,
        }
    }
}

/// What a query's walk reads of the face the query came over, read with the query: the
/// generation it is answered under, and the node at the far end of that face's link.
#[cfg(feature = "queryable")]
#[derive(Clone, Copy)]
pub(super) struct QueryFrom {
    pub(super) generation: u64,
    #[cfg(feature = "link-peer")]
    pub(super) link_peer: Option<SessionZid>,
}
