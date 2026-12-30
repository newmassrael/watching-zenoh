// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a session's messages ask of the gateways of its region while it hands over from the older ones
//! to a new one (`wz_router_core::gateway_handover`): which faces a message it sends passes by, and
//! whether what it reads can come to it by two of them.
//!
//! A message the session sends does not go to a new gateway while one it goes to as well is older and
//! was not told of the new one: that one carries it. The older gateway may be told after the message
//! was decided and before it is written there, and then leaves it to the new one. So where the faces
//! are sent a message with nothing of the session held, the faces passed by are looked at again once
//! the others were written: one that is let in by then is sent it. The mark that lets it in is set in
//! the hold that makes the list a debt of the older gateway's face, which no message written there
//! after the hold overtakes, so none is lost. One written there before the list and looked at after
//! the mark is carried by both, which the peers behind them know again (`wz_router_core::heard_again`)
//! and a node beyond the region may hear twice.

#[cfg(feature = "push")]
use super::super::push::put::{PutBy, PutNamed, PutOn};
use super::super::*;
use super::SessionGossip;
use core::sync::atomic::{AtomicBool, Ordering};
#[cfg(feature = "push")]
use wz_router_core::heard_again::OWN;
#[cfg(feature = "push")]
use wz_session_core::{message_name::MessageName, sample::SampleKind, source_info::SourceInfo};

/// What a message asks first, with nothing of the session held.
#[derive(Debug, Default)]
pub(in crate::engine) struct GatewayWords {
    /// Whether some face is to be passed by for an older gateway's.
    hands_over: AtomicBool,
    /// Whether a publication can come by two of the session's links.
    hears_twice: AtomicBool,
}

impl GatewayWords {
    /// Whether a publication can come by two of the session's links, or come back by one.
    #[cfg(feature = "push")]
    pub(in crate::engine) fn hears_twice(&self) -> bool {
        self.hears_twice.load(Ordering::Acquire)
    }
}

/// Whether a message that goes to the faces `goes` keeps passes by the face `face`.
fn passes_by<L, C, Abi>(
    core: &EngineState<L, C, Abi>,
    face: FaceId,
    goes: impl Fn(usize, &FaceLocked<C, L, Abi>) -> bool,
) -> bool
where
    L: CoopLinks + 'static,
    C: ClockSource + 'static,
    Abi: EngineCallbacks,
{
    core.engine.gossip.as_ref().is_some_and(|gossip| {
        gossip.left_out(face, |other| {
            core.faces
                .placed()
                .any(|(at, place)| place.id == other && goes(at, place))
        })
    })
}

/// Whether a put that goes where `reach` takes it, sent under the hold `core`, passes by the face at
/// place `at`.
#[cfg(all(feature = "push", not(any(wz_face_places, wz_send_lock))))]
pub(in crate::engine) fn put_passes_by<L, C, Abi>(
    core: &EngineState<L, C, Abi>,
    reach: &Reach<'_>,
    at: usize,
) -> bool
where
    L: CoopLinks + 'static,
    C: ClockSource + Clone + 'static,
    Abi: EngineCallbacks,
{
    core.faces.face(at).is_some_and(|place| {
        passes_by(core, place.id, |at, other| {
            core.reaches_face(reach, at, other)
        })
    })
}

impl<L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks>
    Session<L, C, Abi>
{
    /// The gateways the session is linked to changed under the hold `core`, or what they were told:
    /// what its messages ask of them (`GatewayWords`) is told anew.
    pub(super) fn tell_gateways(&self, core: &EngineState<L, C, Abi>) {
        #[cfg(feature = "router")]
        let speaks = core.engine.speaks_on_faces();
        #[cfg(not(feature = "router"))]
        let speaks = true;
        let gossip = core.engine.gossip.as_ref().filter(|_| speaks);
        let hands_over = gossip.is_some_and(SessionGossip::hands_over);
        let hears_twice = gossip.is_some_and(SessionGossip::hears_twice);
        self.gateways
            .hands_over
            .store(hands_over, Ordering::Release);
        let heard_twice = self
            .gateways
            .hears_twice
            .swap(hears_twice, Ordering::AcqRel);
        // A run of Pushes that began before asked nothing of what each is named.
        #[cfg(wz_push_runs)]
        if hears_twice && !heard_twice {
            self.cut_runs();
        }
        #[cfg(not(wz_push_runs))]
        let _ = heard_twice;
    }

    /// Keep the name of `put`, which the session is about to send to its links, where it says one: an
    /// older gateway that has not read yet that the session holds a new one carries back to it what the
    /// new one was sent, and the session knows it for its own.
    #[cfg(feature = "push")]
    #[cold]
    #[inline(never)]
    pub(in crate::engine) fn keep_own_put(&self, put: &PutOn<'_>) {
        let said = match put.by {
            PutBy::Options(opts) => {
                let sample = opts.loopback_record("", put.payload);
                sample.name().map(|name| (sample.kind, name))
            }
            PutBy::Bare(_, own) => own.body.and_then(|body| {
                let stamp = body.timestamp.as_ref();
                let is_put = body.kind == SampleKind::Put;
                let name = MessageName::of(
                    stamp.map(|stamp| (stamp.time, stamp.zid_prefix())),
                    body.source_info.as_ref().map(SourceInfo::view),
                    Some(if is_put { put.payload } else { &[] }),
                )?;
                Some((body.kind, name))
            }),
            PutBy::Plain(_) => None,
        };
        let (Some((kind, name)), Some(mut held)) = (said, self.live()) else {
            return;
        };
        let core = &mut *held.0;
        let keyexpr = match put.named {
            PutNamed::Given { keyexpr, .. } => Some(keyexpr),
            PutNamed::Row(filter) => row_of(filter)
                .and_then(|row| tables(&core.app).kept_write_filter(row))
                .map(|row| row.key()),
        };
        if let (Some(keyexpr), Some(gossip)) = (keyexpr, core.engine.gossip.as_mut()) {
            let _ = gossip
                .heard
                .again(OWN, keyexpr, kind == SampleKind::Put, name);
        }
    }

    /// The faces of `reached` a message passes by now, `None` where it goes to each.
    #[cfg(any(wz_face_places, wz_send_lock))]
    #[inline(always)]
    pub(in crate::engine) fn passed_by(&self, reached: &DroppedOn) -> Option<DroppedOn> {
        if !self.gateways.hands_over.load(Ordering::Acquire) {
            return None;
        }
        self.passed_by_now(reached)
    }

    #[cfg(any(wz_face_places, wz_send_lock))]
    #[cold]
    #[inline(never)]
    fn passed_by_now(&self, reached: &DroppedOn) -> Option<DroppedOn> {
        // A set that names no places cannot be narrowed: the message goes to each of them.
        if reached.is_every() {
            return None;
        }
        let held = self.live()?;
        let core = &held.0;
        self.tell_gateways(core);
        let mut passed = DroppedOn::none(reached.as_of());
        for (at, place) in core.faces.placed() {
            if reached.contains(at) && passes_by(core, place.id, |at, _| reached.contains(at)) {
                passed.insert(at);
            }
        }
        (!passed.is_empty()).then_some(passed)
    }

    /// Send a message to the faces `reached` by `send`, but for `passed`, those it passes by
    /// ([`Self::passed_by`]), and then to each of those that is let in by the time the others were
    /// written. One that is not is handed to `by`. What the first send came to, and the second where
    /// there was one.
    #[cfg(any(wz_face_places, wz_send_lock))]
    #[inline(never)]
    pub(in crate::engine) fn send_handing_over<T>(
        &self,
        reached: &DroppedOn,
        passed: DroppedOn,
        by: impl Fn(usize),
        mut send: impl FnMut(&DroppedOn) -> T,
    ) -> (T, Option<T>) {
        let without = |faces: &DroppedOn, out: &DroppedOn| {
            let mut left = *faces;
            let mut from = 0;
            while let Some(at) = out.next_from(from) {
                from = at.saturating_add(1);
                left.set(at, false);
            }
            left
        };
        let sent = send(&without(reached, &passed));
        let still = self.passed_by_now(reached);
        let still = still.unwrap_or(DroppedOn::none(reached.as_of()));
        let mut from = 0;
        while let Some(at) = still.next_from(from) {
            from = at.saturating_add(1);
            by(at);
        }
        let let_in = without(&passed, &still);
        (sent, (!let_in.is_empty()).then(|| send(&let_in)))
    }
}
