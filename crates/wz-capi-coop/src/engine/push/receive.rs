// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The Pushes a session reads and the ones it delivers to its own subscribers: a Push read where
//! its frame lies handed to each subscriber its key reaches, under the session's lock or with
//! nothing of it held (`wz_pushes_apart`), and a put of the session's own handed to them.

use super::*;
use wz_session_core::driver_loop::{InPlaceRecord, OwedToProjection};
use wz_session_core::sample::Sample;
use wz_session_core::session_tables::PinnedFanOut;
use wz_session_core::wireexpr_resolve::{KeyexprRow, COMPOSES_LONG_KEYS};

use super::super::direct::{RecordActions, RecordsLent};
use super::super::pinned::Walk;
use super::super::registry::{LongKeyRead, OnFace, PushCame, NOTHING_CAME};

/// What became of a Push a face's read handed: done with, or to be handed again under another hold, as
/// the number it names its key by showed the list that names it. Nothing in a build whose sessions hold
/// no such list.
#[must_use]
pub(in crate::engine) struct PushHanded(#[cfg(feature = "shared-key-ids")] bool);

impl PushHanded {
    const DONE: Self = Self(
        #[cfg(feature = "shared-key-ids")]
        false,
    );
    #[cfg(feature = "shared-key-ids")]
    const AGAIN: Self = Self(true);

    /// Whether its read is to hand it again.
    #[inline(always)]
    pub(in crate::engine) fn hands_again(self) -> bool {
        #[cfg(feature = "shared-key-ids")]
        {
            self.0
        }
        #[cfg(not(feature = "shared-key-ids"))]
        {
            false
        }
    }
}

/// What the in-place receive cost the peers of every face `faces` holds, summed: among it each key
/// past the row a face composes keys in, refused where it lay.
pub(in crate::engine) fn in_place_fallbacks(
    faces: &impl FaceSets,
) -> wz_session_core::pubsub::InPlaceFallbacks {
    let mut sum = wz_session_core::pubsub::InPlaceFallbacks::default();
    faces.each(OnFace::new(&mut |_, face| {
        sum = core::mem::take(&mut sum).plus(face.peer.subscribers().in_place_fallbacks());
    }));
    sum
}

impl<L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks>
    Session<L, C, Abi>
{
    /// What the in-place receive cost the peers of the faces the session holds now
    /// ([`InPlaceFallbacks`](wz_session_core::pubsub::InPlaceFallbacks)): a message whose key,
    /// composed from the peer's declaration and the message's suffix, is past the row a face
    /// composes keys in is counted there and handed another way (`Self::hand_lent_push_held`).
    /// A face's counts leave with it; a closed session reports none.
    pub fn in_place_fallbacks(&self) -> wz_session_core::pubsub::InPlaceFallbacks {
        self.live()
            .map_or_else(Default::default, |core| in_place_fallbacks(&core.0.faces))
    }

    /// Hand the Push `record` of face `face`, lent where its frame lies, under `held`, the hold
    /// the read's dispatch took for it or a group's step is made under, to each subscriber its key
    /// reaches, one call at a time with the session let go of: the sample over the frame, or, for a
    /// Push the lent form does not represent, its owned projection. The hold is let go of before
    /// the first callback, as the subscribers' walk lets it go. A Push whose key is past the row of
    /// this frame is handed under it as the session's key arena holds it
    /// ([`Self::hand_long_push_held`]).
    ///
    /// Whether it is to be handed again, nobody having been handed it ([`PushHanded`]).
    // Out of line: the read's two hands of a Push send it through this one body.
    #[inline(never)]
    pub(in crate::engine) fn hand_lent_push_held<X: RecordActions>(
        &self,
        mut held: LiveCore<'_, L, C, Abi>,
        // Where its caller keeps the face, and what its records are answered through: by value the face
        // is one argument past the registers', which each caller's frame, under every callback, holds a
        // place for.
        records: &RecordsLent<'_, X, Abi>,
        record: &InPlaceRecord<'_, '_>,
    ) -> PushHanded {
        let face = records.face;
        // Before the sample, which may borrow the stamp it is given.
        #[cfg(feature = "stamp-received")]
        let mut stamp = None;
        let mut row = KeyexprRow::new_static();
        let mut came = NOTHING_CAME;
        #[cfg(all(test, feature = "std"))]
        let lookups = held.0.delivery.counts.lookups();
        let mut push = held
            .0
            .hand()
            .lend_push(face, record, (&mut row).into(), &mut came);
        // The sample is worked where the lend wrote it, and handed from there.
        let sample = match &mut push {
            Ok(sample) => sample,
            Err(OwedToProjection) => {
                if COMPOSES_LONG_KEYS {
                    return self.hand_long_push_held(held, records, record);
                }
                return self.hand_projected_push_held(
                    held,
                    records,
                    record,
                    #[cfg(all(test, feature = "std"))]
                    lookups,
                );
            }
        };
        #[cfg(all(test, feature = "std"))]
        held.0.delivery.counts.counted_push(lookups);
        let Some(sample) = sample else {
            return self.push_unread(held, records, record);
        };
        // The payload lies in the buffer the link lent it from: a subscriber that keeps it takes a
        // share of that buffer.
        #[cfg(wz_links_lent)]
        {
            sample.payload_cell = self.rx_shares.cell();
        }
        #[cfg(feature = "gossip")]
        if held.0.engine.heard_again(face.id(), sample) {
            return PushHanded::DONE;
        }
        #[cfg(feature = "stamp-received")]
        if !self.stamp_received(sample, &mut stamp) {
            return PushHanded::DONE;
        }
        let reached = self.hand_sample_held(
            held,
            #[cfg(any(wz_samples_say_peer, feature = "link-dispatch", wz_two_ways))]
            face,
            sample,
            &came,
            #[cfg(any(wz_two_ways, wz_members_told))]
            record,
        );
        #[cfg(test)]
        if reached > 0 {
            self.takes.pinned_lent.fetch_add(1, Ordering::Relaxed);
        }
        #[cfg(not(test))]
        let _ = reached;
        PushHanded::DONE
    }

    /// [`Self::hand_lent_push_held`] of a Push the lent form does not represent, in a build with no
    /// owned projection to hand it through: one whose key is past the row that body composes keys in
    /// is handed by it again, its key said whole where the session's key arena holds it; one whose key
    /// that has no room for, or that it does not represent for another reason, goes to nobody, which
    /// is told.
    #[cold]
    #[inline(never)]
    fn hand_long_push_held<X: RecordActions>(
        &self,
        mut held: LiveCore<'_, L, C, Abi>,
        records: &RecordsLent<'_, X, Abi>,
        record: &InPlaceRecord<'_, '_>,
    ) -> PushHanded {
        let face = records.face;
        let Some(parts) = record.push_key() else {
            return PushHanded::DONE;
        };
        let sender = record.sender();
        match held.0.hand().long_key(face, sender, &parts) {
            LongKeyRead::Long(key) => {
                let mut handed = PushHanded::DONE;
                let left = self.hand_under_key(
                    held,
                    key,
                    record,
                    KeyedHand::new(&mut |held, named| {
                        handed = self.hand_lent_push_held(held, records, named);
                    }),
                );
                if let Some(held) = left {
                    return self.push_unreadable(held, face);
                }
                handed
            }
            LongKeyRead::NoRoom { len } => {
                super::super::dropped::tell(
                    &mut held.0,
                    face,
                    // The group's walk knows the member, not this hand: the group alone is named.
                    #[cfg(wz_group_senders)]
                    None,
                    wz_session_core::dropped::Dropped::KeyLength(len),
                );
                PushHanded::DONE
            }
            LongKeyRead::Short => self.push_unreadable(held, face),
            LongKeyRead::Unnamed => {
                #[cfg(feature = "shared-key-ids")]
                if records.shows_list(&mut held.0, &parts, record.reliable()) {
                    return PushHanded::AGAIN;
                }
                if !self.key_unread(&mut held.0, face, sender, &parts) {
                    return self.push_unreadable(held, face);
                }
                PushHanded::DONE
            }
        }
    }

    /// A Push of face `face`, read under `held` on a key the session knows, was handed to nobody for
    /// what it says, which the build does not read (a value in shared memory it does not map): told
    /// as one dropped.
    #[cold]
    #[inline(never)]
    fn push_unreadable(&self, mut held: LiveCore<'_, L, C, Abi>, face: HeldFace) -> PushHanded {
        super::super::dropped::tell(
            &mut held.0,
            face,
            // As in `Self::hand_long_push_held`.
            #[cfg(wz_group_senders)]
            None,
            wz_session_core::dropped::Dropped::Unread,
        );
        PushHanded::DONE
    }

    /// Hand the Push `record` of face `face` that the lent form does not represent
    /// ([`OwedToProjection`]) through its owned projection, under `held`, as
    /// [`Self::hand_lent_push_held`] hands a lent one. The projection lies in this body's frame,
    /// which a lent Push's hand never enters, so the read of every Push does not hold room for it.
    #[inline(never)]
    pub(in crate::engine) fn hand_projected_push_held<X: RecordActions>(
        &self,
        mut held: LiveCore<'_, L, C, Abi>,
        records: &RecordsLent<'_, X, Abi>,
        record: &InPlaceRecord<'_, '_>,
        #[cfg(all(test, feature = "std"))] lookups: u64,
    ) -> PushHanded {
        let face = records.face;
        #[cfg(feature = "stamp-received")]
        let mut stamp = None;
        let mut came = NOTHING_CAME;
        let owned: Option<Sample> = held.0.hand().project_push(face, record, &mut came);
        #[cfg(all(test, feature = "std"))]
        held.0.delivery.counts.counted_push(lookups);
        let Some(owned) = owned else {
            return self.push_unread(held, records, record);
        };
        // The projection's key is resolved apart from the peer's table: no plan is read for it.
        let mut sample = owned.record();
        // Nothing of this body reads the payload once the walk made its last call.
        #[cfg(feature = "transport-shm")]
        {
            sample.last_call = wz_session_core::sink::LastCall::ToCome;
        }
        #[cfg(feature = "gossip")]
        if held.0.engine.heard_again(face.id(), &sample) {
            return PushHanded::DONE;
        }
        #[cfg(feature = "stamp-received")]
        if !self.stamp_received(&mut sample, &mut stamp) {
            return PushHanded::DONE;
        }
        self.hand_sample_held(
            held,
            #[cfg(any(wz_samples_say_peer, feature = "link-dispatch", wz_two_ways))]
            face,
            &mut sample,
            &came,
            #[cfg(any(wz_two_ways, wz_members_told))]
            record,
        );
        PushHanded::DONE
    }

    /// The Push `record` of the face `records` are of was handed to nobody, read under `held`: it is to
    /// be handed again where the number it names its key by showed the session's dictionary
    /// (`RecordsLent::shows_list`), and what its key was named by is told otherwise, where that is why
    /// ([`Session::key_unread`]).
    #[cold]
    #[inline(never)]
    fn push_unread<X: RecordActions>(
        &self,
        mut held: LiveCore<'_, L, C, Abi>,
        records: &RecordsLent<'_, X, Abi>,
        record: &InPlaceRecord<'_, '_>,
    ) -> PushHanded {
        if let Some(parts) = record.push_key() {
            #[cfg(feature = "shared-key-ids")]
            if records.shows_list(&mut held.0, &parts, record.reliable()) {
                return PushHanded::AGAIN;
            }
            self.key_unread(&mut held.0, records.face, record.sender(), &parts);
        }
        PushHanded::DONE
    }

    /// Stamp `sample`, a received Push, where the node's clock stamps, before any subscriber is
    /// handed it: a node whose clock stamps takes a received Put's time into its clock, or stamps a
    /// bare one, as zenoh's node treats a Put it routes
    /// (`zenoh/src/net/routing/dispatcher/pubsub.rs` @ `macro_rules! treat_timestamp {`). The stamp
    /// is kept in `stamp`, which the sample borrows, and the sample written where it lies. `false`
    /// where the clock drops the Push.
    #[cfg(feature = "stamp-received")]
    #[inline(always)]
    pub(super) fn stamp_received<'s>(
        &self,
        sample: &mut SampleRef<'s>,
        stamp: &'s mut Option<wz_session_core::sample::TimestampHint>,
    ) -> bool {
        match self
            .node_clock
            .view()
            .treat_received(sample.kind == SampleKind::Put, sample.timestamp_hint())
        {
            None => false,
            Some(None) => true,
            Some(Some(fresh)) => {
                let stamped: &'s wz_session_core::sample::TimestampHint = stamp.insert(fresh);
                sample.timestamp = Some((stamped.time, stamped.zid_prefix()));
                sample.plain = false;
                true
            }
        }
    }

    /// Hand `sample`, a Push of face `face` read under `held`, to each subscriber its key reaches
    /// ([`Self::pin_and_call`]), stamped by its caller (`Self::stamp_received`) and written
    /// where its caller made it: the one tail of a lent Push's hand and of its owned projection's, inlined
    /// into each so neither adds a frame. `came` is what the read of the Push found: its key's
    /// delivery plan where the lend read one (`PinnedFanOut::of_peer`), and the class and the link
    /// the face's peer is gated by and heard through, so the face is not looked up again. A Push whose
    /// `record` has a number reaches no subscriber handed it already as it came the other way
    /// (`two_ways`). How many subscribers it reached.
    #[inline(always)]
    pub(in crate::engine) fn hand_sample_held(
        &self,
        held: LiveCore<'_, L, C, Abi>,
        #[cfg(any(wz_samples_say_peer, feature = "link-dispatch", wz_two_ways))] face: HeldFace,
        sample: &mut SampleRef<'_>,
        came: &PushCame,
        #[cfg(any(wz_two_ways, wz_members_told))] record: &InPlaceRecord<'_, '_>,
    ) -> usize {
        #[cfg(wz_samples_say_peer)]
        {
            sample.link_peer = link_told_of(&held.0, face);
            // A group's read: no one node is at the end of its face.
            #[cfg(wz_members_told)]
            if sample.link_peer.is_none() && record.sender() != 0 {
                let nodes = held.0.engine.get_room.nodes_came();
                sample.link_peer = group_at(&held.0.faces, face.at())
                    .and_then(|group| group.teller(record.sender(), nodes));
            }
        }
        #[cfg(wz_two_ways)]
        let way = super::two_ways::Way::of(&held.0, record).map(|way| (face.at(), way));
        #[cfg(all(test, wz_two_ways))]
        if way.is_some() {
            self.takes.numbers_read.fetch_add(1, Ordering::Relaxed);
        }
        // A Push of a path whose dispatch task runs goes into the path's lane, its callbacks run
        // there. None is known by its bytes past the lane (`DirectSink::reads_repeats`): every Push of
        // the path comes here, so none overtakes one waiting.
        #[cfg(feature = "link-dispatch")]
        if let Some(task) = self.paths.dispatch_of_row(face.at()) {
            let left = self.dispatch_sample(
                task,
                sample,
                came,
                #[cfg(wz_two_ways)]
                way,
            );
            if left {
                return 0;
            }
        }
        let &(plan, class, link) = came;
        let mut fan = PinnedFanOut::of_peer(sample.keyexpr, class, plan).through(link);
        #[cfg(wz_two_ways)]
        let mut held = held;
        #[cfg(wz_two_ways)]
        let _runs;
        #[cfg(wz_two_ways)]
        if let Some(way) = way {
            _runs = self.handed_once(&mut held, &mut fan, way);
        }
        let reached = self.pin_and_call(held, Walk::Sample(sample, &mut fan), false);
        #[cfg(test)]
        if reached > 0 {
            self.takes.pinned_samples.fetch_add(1, Ordering::Relaxed);
        }
        reached
    }

    /// Put in `calls` a call begun on each row `fan` reaches among the rows the tables told, read with
    /// nothing of the session held: whether the walk reached the last of them, one a key gate asks
    /// something of being left for the session's hold to take up ([`Self::call_pinned`]).
    #[cfg(wz_pushes_apart)]
    #[inline(always)]
    pub(in crate::engine) fn pin_told(
        &self,
        fan: &mut PinnedFanOut<'_>,
        calls: &mut wz_session_core::session_tables::PinnedSubscribers<CoopRows<Abi>>,
    ) -> bool {
        let reading = self.published.read();
        fan.pin_published(
            reading.gate_open(),
            reading.rows(),
            calls,
            EntityLatched::<Abi>::begin,
        )
        .unwrap_or(false)
    }

    /// A publish's leg to the session's own subscribers, when its destination admits them: each
    /// subscriber whose origin admits the session's own messages is handed it here, inside the put
    /// as zenoh-pico's does (`vendor/zenoh-pico/src/session/subscription.c` @
    /// `_z_trigger_subscriptions_impl`), one row at a time with the session let go of, so a put a
    /// callback makes on its own subscriber's key reaches it at once, at any depth. The number of
    /// subscribers reached. A put whose payload lies in a buffer of shared memory gives them the
    /// buffer (`Self::publish_handed_to_subscribers`).
    #[cfg(feature = "local-subscriber")]
    #[inline(always)]
    pub(in crate::engine) fn publish_to_subscribers(
        &self,
        keyexpr: &str,
        payload: &[u8],
        opts: &PublishOptions,
        #[cfg(wz_session_turns)] drops: crate::engine::room_wait::Drops<'_>,
    ) -> Result<usize, FanoutError> {
        if !self.local_subscribers || !opts.allowed_destination.allows_local() {
            return Ok(0);
        }
        self.hand_to_subscribers(
            keyexpr,
            payload,
            opts,
            #[cfg(wz_session_turns)]
            drops,
            #[cfg(feature = "transport-shm")]
            None,
        )
    }

    /// What a put of `opts` came to at the session's own subscribers, which its close let go of
    /// first: nothing more than it came to at the links, and for one meant for them alone, nothing
    /// sent. No room for it on a thread inside a call the session's links make into the program,
    /// which hands it to none.
    #[cfg(feature = "local-subscriber")]
    #[cold]
    fn taken_by_none(&self, opts: &PublishOptions) -> Result<usize, FanoutError> {
        if self.is_in_program_call() {
            Err(FanoutError::NoRoom)
        } else if opts.allowed_destination.allows_remote() {
            Ok(0)
        } else {
            self.closed_put()
        }
    }

    /// What a put of `opts` that may be dropped came to at the session's own subscribers, the session
    /// held for the whole of its one wait: handed to none of them and counted lost once, whether one
    /// wanted it or not, as which do is read under the session alone. One meant for them alone is told
    /// as a drop is, and one its links were asked as they answered it.
    #[cfg(all(feature = "local-subscriber", wz_session_turns))]
    #[cold]
    #[inline(never)]
    fn kept_from_own(&self, opts: &PublishOptions) -> Result<usize, FanoutError> {
        self.count_kept_out(1);
        if opts.allowed_destination.allows_remote() || !self.tells_drop() {
            return Ok(0);
        }
        Err(FanoutError::HeldConduit)
    }

    /// [`Self::publish_to_subscribers`] once the session and the put's destination admit them.
    /// `given` is what the subscribers alone hold of the buffer the payload lies in: each that keeps
    /// the sample takes a share of it, as of a peer's descriptor, and nothing here reads the payload
    /// once the walk made its last call.
    // Out of line: the record is in no frame of the put while its links send, which is the put's
    // deepest reach of the stack.
    #[cfg(feature = "local-subscriber")]
    #[inline(never)]
    fn hand_to_subscribers(
        &self,
        keyexpr: &str,
        payload: &[u8],
        opts: &PublishOptions,
        #[cfg(wz_session_turns)] drops: crate::engine::room_wait::Drops<'_>,
        #[cfg(feature = "transport-shm")] given: Option<&wz_session_core::link::RxBytes>,
    ) -> Result<usize, FanoutError> {
        #[cfg(not(wz_session_turns))]
        let Some(held) = self.live() else {
            return self.taken_by_none(opts);
        };
        #[cfg(wz_session_turns)]
        let held = match self.live_in_turn(drops) {
            Ok(held) => held,
            Err(crate::engine::room_wait::NoTake::Closed) => return self.taken_by_none(opts),
            Err(crate::engine::room_wait::NoTake::Held) => return self.kept_from_own(opts),
        };
        // The record lends the put's own key, payload and options: nothing is copied for a
        // subscriber that does not keep the sample.
        #[cfg(feature = "transport-shm")]
        let sample = match given {
            Some(view) => wz_session_core::sink::SampleRef {
                last_call: wz_session_core::sink::LastCall::ToCome,
                ..opts.loopback_record_shared(keyexpr, view)
            },
            None => opts.loopback_record(keyexpr, payload),
        };
        #[cfg(not(feature = "transport-shm"))]
        let sample = opts.loopback_record(keyexpr, payload);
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
    pub(in crate::engine) fn publish_handed_to_subscribers(
        &self,
        keyexpr: &str,
        payload: wz_session_core::extshm::ShmSendHandle,
        opts: &PublishOptions,
        #[cfg(wz_session_turns)] drops: crate::engine::room_wait::Drops<'_>,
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
            return self.hand_to_subscribers(
                keyexpr,
                payload.bytes(),
                opts,
                #[cfg(wz_session_turns)]
                drops,
                None,
            );
        };
        drop(payload);
        self.hand_to_subscribers(
            keyexpr,
            &view,
            opts,
            #[cfg(wz_session_turns)]
            drops,
            Some(&view),
        )
    }
}
