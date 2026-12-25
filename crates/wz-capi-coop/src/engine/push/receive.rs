// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The Pushes a session reads and the ones it delivers to its own subscribers: a Push read where
//! its frame lies handed to each subscriber its key reaches, under the session's lock or with
//! nothing of it held (`wz_pushes_apart`), and a put of the session's own handed to them.

use super::*;
use wz_session_core::driver_loop::{InPlaceRecord, OwedToProjection};
#[cfg(wz_pushes_apart)]
use wz_session_core::pubsub::{KeptNaming, NotKept};
use wz_session_core::sample::Sample;
use wz_session_core::session_tables::PinnedFanOut;
use wz_session_core::wireexpr_resolve::KeyexprRow;

use super::super::pinned::Walk;
use super::super::registry::OnFace;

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

/// What the read of one link keeps for the Pushes it hands with nothing of the session held
/// ([`Session::hand_push_apart`]): its peer's naming and the facts of its face a Push's walk
/// reads, each written by a Push the read handed with the session held
/// ([`Session::hand_lent_push_held`]) and forgotten at every record or event of the link that
/// is no Push ([`Self::forget`]). Only the link's own records write its peer's naming, and the read
/// that keeps this reads them in their order: a face that holds a link of another row beside its
/// own, whose peer may name over either, keeps none (`DirectSink::one_link`).
#[cfg(wz_pushes_apart)]
pub(crate) struct PushApart {
    pub(in crate::engine) naming: KeptNaming,
    pub(in crate::engine) face: Option<FaceKept>,
    /// How many links had joined the face as this was kept (`DirectFace::joins`).
    #[cfg(wz_face_joins)]
    joins: usize,
}

/// What a Push's walk reads of the face its link serves: the class its key gate asks with, the link
/// the rows' sets of links admit, and the node at the link's far end.
#[cfg(wz_pushes_apart)]
#[derive(Clone, Copy)]
pub(in crate::engine) struct FaceKept {
    pub(in crate::engine) class: Option<wz_session_core::key_gate::ClassId>,
    pub(in crate::engine) link: wz_session_core::link_restriction::FaceLink,
    #[cfg(feature = "link-peer")]
    pub(in crate::engine) link_peer: Option<SessionZid>,
}

#[cfg(wz_pushes_apart)]
impl FaceKept {
    /// The walk of the subscribers a Push of the face on `key` reaches.
    pub(in crate::engine) fn fan<'k>(&self, key: &'k str) -> PinnedFanOut<'k> {
        PinnedFanOut::new(key, self.class).through(self.link)
    }
}

#[cfg(wz_pushes_apart)]
impl PushApart {
    /// Nothing kept.
    pub(crate) const fn new() -> Self {
        Self {
            naming: KeptNaming::new(),
            face: None,
            #[cfg(wz_face_joins)]
            joins: 0,
        }
    }

    /// Forget what was kept: a record or event of the link that is no Push may change it.
    pub(in crate::engine) fn forget(&mut self) {
        self.naming.forget();
        self.face = None;
    }

    /// `joins` links have joined the face by now: what was kept before the last of them is
    /// forgotten, the peer having named its keys over it as well.
    #[cfg(wz_face_joins)]
    pub(in crate::engine) fn joined_at(&mut self, joins: usize) {
        if self.joins != joins {
            self.forget();
            self.joins = joins;
        }
    }
}

/// What a pin of the rows the tables told comes to ([`Session::pin_told`]).
#[cfg(all(wz_pushes_apart, wz_push_runs))]
type ToldPin = (bool, Option<usize>);
#[cfg(all(wz_pushes_apart, not(wz_push_runs)))]
type ToldPin = bool;

impl<L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks>
    Session<L, C, Abi>
{
    /// What the in-place receive cost the peers of the faces the session holds now
    /// ([`InPlaceFallbacks`](wz_session_core::pubsub::InPlaceFallbacks)): a message whose key,
    /// composed from the peer's declaration and the message's suffix, is past the row a face
    /// composes keys in is refused where it lies and counted there. A face's counts leave with it;
    /// a closed session reports none.
    pub fn in_place_fallbacks(&self) -> wz_session_core::pubsub::InPlaceFallbacks {
        self.live()
            .map_or_else(Default::default, |core| in_place_fallbacks(&core.0.faces))
    }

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
    pub(in crate::engine) fn hand_lent_push_held(
        &self,
        mut held: LiveCore<'_, L, C, Abi>,
        face: HeldFace,
        record: &InPlaceRecord<'_, '_>,
        #[cfg(wz_pushes_apart)] mut apart: Option<&mut PushApart>,
        #[cfg(wz_push_runs)] repeats: Option<&mut super::repeats::PushRepeats<Abi>>,
    ) {
        // Before the sample, which may borrow the stamp it is given.
        #[cfg(feature = "stamp-received")]
        let mut stamp = None;
        let mut key = KeyexprRow::new_static();
        let mut came = (
            None,
            None,
            wz_session_core::link_restriction::FaceLink::UNNAMED,
        );
        #[cfg(all(test, feature = "std"))]
        let lookups = held.0.delivery.counts.lookups();
        let mut push = held.0.hand().lend_push(
            face,
            record,
            &mut key,
            &mut came,
            #[cfg(wz_pushes_apart)]
            apart.as_deref_mut().map(|apart| &mut apart.naming),
        );
        // The sample is worked where the lend wrote it, and handed from there.
        let sample = match &mut push {
            Ok(sample) => sample,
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
        // The payload lies in the buffer the link lent it from: a subscriber that keeps it takes a
        // share of that buffer.
        #[cfg(wz_links_lent)]
        {
            sample.payload_cell = self.rx_shares.cell();
        }
        #[cfg(feature = "stamp-received")]
        if !self.stamp_received(sample, &mut stamp) {
            return;
        }
        let reached = self.hand_sample_held(
            held,
            #[cfg(any(feature = "link-peer", feature = "link-dispatch"))]
            face,
            sample,
            came,
            #[cfg(wz_pushes_apart)]
            apart,
            #[cfg(wz_push_runs)]
            repeats.map(|repeats| (repeats, record)),
        );
        #[cfg(test)]
        if reached > 0 {
            self.takes.pinned_lent.fetch_add(1, Ordering::Relaxed);
        }
        #[cfg(not(test))]
        let _ = reached;
    }

    /// Hand the Push `record` of face `face` that the lent form does not represent
    /// ([`OwedToProjection`]) through its owned projection, under `held`, as
    /// [`Self::hand_lent_push_held`] hands a lent one. The projection lies in this body's frame,
    /// which a lent Push's hand never enters, so the read of every Push does not hold room for it.
    #[inline(never)]
    pub(in crate::engine) fn hand_projected_push_held(
        &self,
        mut held: LiveCore<'_, L, C, Abi>,
        face: HeldFace,
        record: &InPlaceRecord<'_, '_>,
        #[cfg(all(test, feature = "std"))] lookups: u64,
        #[cfg(wz_pushes_apart)] apart: Option<&mut PushApart>,
    ) {
        #[cfg(feature = "stamp-received")]
        let mut stamp = None;
        let mut came = (
            None,
            None,
            wz_session_core::link_restriction::FaceLink::UNNAMED,
        );
        let owned: Option<Sample> = held.0.hand().project_push(face, record, &mut came);
        #[cfg(all(test, feature = "std"))]
        held.0.delivery.counts.counted_push(lookups);
        let Some(owned) = owned else {
            return;
        };
        // The projection's key is resolved apart from the peer's table: no plan is read for it.
        let mut sample = owned.record();
        #[cfg(feature = "stamp-received")]
        if !self.stamp_received(&mut sample, &mut stamp) {
            return;
        }
        self.hand_sample_held(
            held,
            #[cfg(any(feature = "link-peer", feature = "link-dispatch"))]
            face,
            &mut sample,
            came,
            #[cfg(wz_pushes_apart)]
            apart,
            #[cfg(wz_push_runs)]
            None,
        );
    }

    /// Stamp `sample`, a received Push, where the node's clock stamps, before any subscriber is
    /// handed it: a node whose clock stamps takes a received Put's time into its clock, or stamps a
    /// bare one, as zenoh's node treats a Put it routes
    /// (`zenoh/src/net/routing/dispatcher/pubsub.rs` @ `macro_rules! treat_timestamp {`). The stamp
    /// is kept in `stamp`, which the sample borrows, and the sample written where it lies. `false`
    /// where the clock drops the Push.
    #[cfg(feature = "stamp-received")]
    #[inline(always)]
    fn stamp_received<'s>(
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
    /// where its caller made it, and keep what `apart`
    /// reads of the face: the one tail of a lent Push's hand and of its owned projection's, inlined
    /// into each so neither adds a frame. `came` is what the read of the Push found: its key's
    /// delivery plan where the lend read one (`PinnedFanOut::of_peer`), and the class and the link
    /// the face's peer is gated by and heard through, so the face is not looked up again. How many
    /// subscribers it reached.
    #[inline(always)]
    pub(in crate::engine) fn hand_sample_held(
        &self,
        held: LiveCore<'_, L, C, Abi>,
        #[cfg(any(feature = "link-peer", feature = "link-dispatch"))] face: HeldFace,
        sample: &mut SampleRef<'_>,
        came: (
            Option<wz_session_core::session_tables::Planned>,
            Option<wz_session_core::key_gate::ClassId>,
            wz_session_core::link_restriction::FaceLink,
        ),
        #[cfg(wz_pushes_apart)] apart: Option<&mut PushApart>,
        #[cfg(wz_push_runs)] repeats: Option<(
            &mut super::repeats::PushRepeats<Abi>,
            &InPlaceRecord<'_, '_>,
        )>,
    ) -> usize {
        #[cfg(feature = "link-peer")]
        {
            sample.link_peer = link_peer_of(&held.0.faces, face);
        }
        let (plan, class, link) = came;
        // A Push of a path whose dispatch task runs goes into the path's lane, its callbacks run
        // there. Neither the Pushes after it handed apart from the session's hold nor a kept run
        // reads past the lane: every Push of the path comes here, so none overtakes one waiting.
        #[cfg(feature = "link-dispatch")]
        let dispatched = self.paths.dispatch_of_row(face.at());
        #[cfg(feature = "link-dispatch")]
        if let Some(task) = dispatched {
            let came = super::path_tasks::Came::new(class, link);
            if self.dispatch_sample(task, sample, came) {
                return 0;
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
            });
        }
        let mut fan = PinnedFanOut::of_peer(sample.keyexpr, class, plan).through(link);
        let reached = self.pin_and_call(
            held,
            Walk::Sample(sample, &mut fan),
            false,
            #[cfg(wz_push_runs)]
            repeats,
        );
        #[cfg(test)]
        if reached > 0 {
            self.takes.pinned_samples.fetch_add(1, Ordering::Relaxed);
        }
        reached
    }

    /// Hand the Push `record` of a link with nothing of the session held, read over what the
    /// link's read keeps in `apart` of its peer's naming and of its face, which a Push it read
    /// before with the session held kept ([`Self::hand_lent_push_held`]), to each subscriber its
    /// key reaches among the rows the session's tables told (`published`): the sample the hand
    /// with the session held makes, handed through the same calls in the same order
    /// ([`Self::call_pinned`]). A list short of a row, and a key gate that asks something of the
    /// message, leave the pin to the session's hold, which takes it up where the walk stands.
    /// `false`, with nothing handed, for a Push `apart` keeps nothing to read by: the caller
    /// hands it with the session held. Where `repeats` is named, a Push that reached one row alone
    /// is kept there for the ones that repeat it, as [`Self::hand_lent_push_held`] keeps it.
    // Out of line: the sample and the calls it makes lie in its frame, and the record's hand, which
    // calls it, stands under the Push handed with the session held as well.
    #[cfg(wz_pushes_apart)]
    #[inline(never)]
    pub(in crate::engine) fn hand_push_apart(
        &self,
        apart: &PushApart,
        record: &InPlaceRecord<'_, '_>,
        #[cfg(wz_push_runs)] repeats: Option<&mut super::repeats::PushRepeats<Abi>>,
    ) -> bool {
        let Some(face) = apart.face.as_ref() else {
            return false;
        };
        // A closed session hands the record nothing, as `Session::live` refuses it.
        if self.closed.load(Ordering::Acquire) {
            return true;
        }
        // Before the sample, which may borrow it.
        #[cfg(feature = "stamp-received")]
        let mut stamp = None;
        // The sample is worked where the lend wrote it, and handed from there.
        let mut lent = apart.naming.lend(record);
        let sample = match &mut lent {
            Ok(Some(sample)) => sample,
            // Nothing to hand anyone, as the hand with the session held finds.
            Ok(None) => return true,
            Err(NotKept) => return false,
        };
        #[cfg(wz_links_lent)]
        {
            sample.payload_cell = self.rx_shares.cell();
        }
        // As the hand with the session held stamps it, before any subscriber is handed it.
        #[cfg(feature = "stamp-received")]
        if !self.stamp_received(sample, &mut stamp) {
            return true;
        }
        #[cfg(feature = "link-peer")]
        {
            sample.link_peer = face.link_peer;
        }
        let mut fan = face.fan(sample.keyexpr);
        let mut calls = wz_session_core::session_tables::PinnedSubscribers::<CoopRows<Abi>>::new();
        let whole = self.pin_told(&mut fan, &mut calls, EntityLatched::<Abi>::begin);
        #[cfg(wz_push_runs)]
        let (whole, reached_at) = whole;
        #[cfg(wz_push_runs)]
        if let (Some(repeats), true, Some(call), Some(reached_at)) =
            (repeats, whole, calls.only(), reached_at)
        {
            repeats.note(record, sample, call, reached_at);
        }
        let reached = self.call_pinned(
            &mut calls,
            whole,
            &mut Walk::Sample(sample, &mut fan),
            false,
        );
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

    /// Put in `calls` what `begin` answers for each row `fan` reaches among the rows the tables told,
    /// read with nothing of the session held: whether the walk reached the last of them and, for a run
    /// of Pushes to stand on, the count of the rows' moves they were read under where the key gate
    /// asks nothing.
    #[cfg(wz_pushes_apart)]
    #[inline(always)]
    pub(in crate::engine) fn pin_told<T>(
        &self,
        fan: &mut PinnedFanOut<'_>,
        calls: &mut impl wz_session_core::bounded::PinRoom<T>,
        begin: impl FnMut(&EntityLatched<Abi>) -> Option<T>,
    ) -> ToldPin {
        let reading = self.published.read();
        let gate_open = reading.gate_open();
        let whole = reading.rows().is_some_and(|rows| {
            fan.pin_published(gate_open, rows, calls, begin)
                .unwrap_or(false)
        });
        #[cfg(wz_push_runs)]
        let whole = (whole, gate_open.then(|| reading.moves()));
        whole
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
    pub(in crate::engine) fn publish_to_subscribers(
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
        Ok(self.pin_and_hand(held, Walk::Sample(&sample, &mut fan), false))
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
        Ok(self.pin_and_hand(held, Walk::Sample(&sample, &mut fan), false))
    }
}
