// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A put of the session's own that its router routes, and the sends of what the router makes of the
//! session's own puts and gets.
//!
//! The router picks the faces and makes each its Push or its Request with its tables read, and the
//! session sends them once the tables are let go of, by the passes of every message it sends itself
//! (`Session::until_room`): a link with no room is waited for with nothing held, within the
//! message's one wait, and the put or the get (`own_get`) is answered by what its links made of it.

use super::*;

use crate::engine::room_wait::{EachPass, SendWait};
#[cfg(any(feature = "link-history-gate", wz_put_narrows))]
use wz_router_core::router_forward::OwnPutTo;
use wz_router_core::router_forward::{OwedMessage, OwnSends, PublishSends};
use wz_session_core::session_actions::{EgressAsk, Probed, RoomAsk};

/// Whose messages the router made: what their sends read of it, and what is told of each link.
#[derive(Clone, Copy)]
pub(super) enum OwedBy<'r, 'a> {
    /// A put's, and its caller's report of its sends.
    Put {
        #[cfg(wz_write_reports)]
        report: Option<&'r link_report::ReportedLegs<'a>>,
        #[cfg(not(wz_write_reports))]
        report: core::marker::PhantomData<&'r &'a ()>,
    },
    /// A get's, whose ledger of its links is told of each.
    #[cfg(feature = "query")]
    Get(&'r GetSend<'a>),
}

#[cfg(wz_write_reports)]
impl<'r, 'a> OwedBy<'r, 'a> {
    /// The caller's report of the sends, where it states one.
    fn report(self) -> Option<&'r link_report::ReportedLegs<'a>> {
        match self {
            Self::Put { report, .. } => report,
            #[cfg(feature = "query")]
            Self::Get(send) => send.report,
        }
    }
}

/// How a put of the session's own goes to the faces through its router, past what its options say.
pub(in crate::engine) struct OwnWay {
    /// Whether it may be dropped, as its session judged it (`Session::drops_put`).
    pub(in crate::engine) droppable: bool,
    /// The one node it is addressed to, by its options or by its publisher's row.
    #[cfg(feature = "publish-target")]
    pub(in crate::engine) node: Option<SessionZid>,
    /// The gates of a publisher whose history gates its links.
    #[cfg(feature = "link-history-gate")]
    pub(in crate::engine) gate: Option<GatedBy>,
}

/// A message of the session's own that the router made for one face, until it left there or its wait
/// is spent.
struct OwedLeg<L: CoopLinks + 'static, C: ClockSource + 'static, Abi: EngineCallbacks> {
    face: CoopFace<L, C, Abi>,
    /// What tells the link the face held as the message was routed from a later one's
    /// (`SessionRow::link_since`).
    link: u64,
    /// The message, `None` once its link took or refused it.
    message: Option<OwedMessage<CoopFace<L, C, Abi>>>,
    /// Whether the link's egress gate admitted it, and had no room for it.
    admitted: bool,
}

impl<L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks>
    Session<L, C, Abi>
{
    /// Send the session's own `put` on `keyexpr` by `opts` to the faces, through
    /// its `router`, which routes it as a put of its local face: to each face whose peer declared
    /// its key. A payload that lies in a buffer of shared memory is routed as the buffer
    /// (`FaceRouter::publish_shm_own`): each face whose peer reads its protocol is sent its
    /// descriptor, any other its bytes, as the session's own legs send it without the router. The
    /// session's own subscribers are handed it by the session (`Self::own_leg`),
    /// so the router is asked for the faces alone. Answered as
    /// the session's own legs answer it (`Self::routed_answer`), and refused when the router cannot
    /// build it. A put addressed to one node (`OwnWay::node`) is sent to that node's face alone, where
    /// that node declared its key, and one of a publisher whose history gates its links
    /// (`OwnWay::gate`) to the faces its gates admit alone. One made for one link, made again for those
    /// that had no room, or left to a node that stands for a link goes to the faces it would by the
    /// session's own legs (`Self::goes_to`), of those the router picks. One whose caller asks what
    /// became of its sends has each face it is sent to noted in that report, as the session's own legs
    /// note it: its router offers it to each face apart, and makes no send of it, as of one that may be
    /// dropped where the program drives the session (`Self::program_drives`).
    pub(in crate::engine) fn route_own_put(
        &self,
        router: &CoopRouter<L, C, Abi>,
        keyexpr: &str,
        put: &PutOn<'_>,
        opts: &wz_session_core::publish_options::PublishOptions,
        way: &OwnWay,
    ) -> Result<usize, FanoutError> {
        let droppable = way.droppable;
        let wait = put.wait(droppable);
        #[cfg(wz_link_pipeline)]
        wait.goes_first(put.by.block_first());
        let failed = core::cell::Cell::new(None);
        #[cfg(wz_write_reports)]
        let reported = put
            .asks_report()
            .map(crate::engine::link_report::ReportedLegs::new);
        // A program that drives the session makes again what no link took, so it is told of it.
        let told = droppable && self.program_drives();
        #[cfg(wz_write_reports)]
        let apart = told || reported.is_some();
        #[cfg(not(wz_write_reports))]
        let apart = told;
        // One of a run that puts what its program held back is to know which link had no room for it,
        // whether it may be dropped or not.
        #[cfg(all(feature = "replay-cache", wz_owes_answers))]
        let comes_back = self.comes_back();
        #[cfg(all(feature = "replay-cache", wz_owes_answers))]
        let apart = apart || comes_back;
        // One that restates is owed each link that does not take it.
        #[cfg(wz_beats_wait)]
        let apart = apart || put.restates();
        #[cfg(all(feature = "replay-cache", wz_owes_answers))]
        let stood_on = comes_back.then(|| self.answered.stood_on()).flatten();
        #[cfg(all(feature = "replay-cache", wz_owes_answers))]
        let offered = core::cell::Cell::new(DroppedOn::none(0));
        let make = |owed: Vec<OwedMessage<CoopFace<L, C, Abi>>>, _: &mut PublishSends| {
            #[cfg(all(feature = "replay-cache", wz_owes_answers))]
            if comes_back {
                let mut faces = offered.get();
                for push in &owed {
                    faces.insert(push.face.face().row());
                }
                offered.set(faces);
            }
            let by = OwedBy::Put {
                #[cfg(wz_write_reports)]
                report: reported.as_ref(),
                #[cfg(not(wz_write_reports))]
                report: core::marker::PhantomData,
            };
            let run = self.owed_legs(by, owed, &wait);
            failed.set(run.or(failed.get()));
        };
        // The faces the put goes to, where a run that puts or a node that stands for a link has a say.
        // Read at the first face the router picks: its tables are held from there to its last, so each
        // face it picks is up as they are read.
        #[cfg(all(feature = "replay-cache", wz_owes_answers))]
        let named = self
            .answered
            .asks()
            .then(core::cell::OnceCell::<DroppedOn>::new);
        // Those of a periodic job's put, read before the router's tables are: the jobs' rows are the
        // session's.
        #[cfg(wz_beats_wait)]
        let beat = self.beat_faces(put);
        #[cfg(all(test, feature = "std", wz_beats_wait, wz_face_places))]
        self.beat_is_given(put.restates());
        // Asked as the router picks each face.
        #[cfg(any(feature = "link-history-gate", wz_put_narrows))]
        let goes = |to: OwnPutTo| {
            let OwnPutTo::Face(face) = to else {
                #[cfg(all(feature = "replay-cache", wz_owes_answers, feature = "group"))]
                if comes_back {
                    let goes = !self.put_went_before();
                    let joined = self.routes_groups() && self.groups_joined.load(Ordering::Acquire);
                    wait.routed(goes && joined);
                    return goes;
                }
                return true;
            };
            let Ok(at) = usize::try_from(face.0) else {
                return true;
            };
            #[cfg(all(feature = "replay-cache", wz_owes_answers))]
            if let Some(named) = &named {
                let named = named.get_or_init(|| {
                    let mut faces = self.linked_faces();
                    self.narrow_put(put.left_by(), &mut faces);
                    faces
                });
                if !named.contains(at) {
                    return false;
                }
            }
            #[cfg(wz_beats_wait)]
            let beats = beat.as_ref().is_none_or(|goes| goes.contains(at));
            #[cfg(not(wz_beats_wait))]
            let beats = true;
            #[cfg(feature = "link-history-gate")]
            if let Some(gate) = way.gate {
                return beats && self.gate_admits(gate, at);
            }
            beats
        };
        #[cfg(any(feature = "link-history-gate", wz_put_narrows))]
        let asks = false;
        #[cfg(feature = "link-history-gate")]
        let asks = asks || way.gate.is_some();
        #[cfg(all(feature = "replay-cache", wz_owes_answers))]
        let asks = asks || named.is_some();
        #[cfg(wz_beats_wait)]
        let asks = asks || beat.is_some();
        let own = OwnSends {
            #[cfg(feature = "publish-target")]
            to: way.node.as_ref().map(SessionZid::as_slice),
            #[cfg(not(feature = "publish-target"))]
            to: None,
            #[cfg(any(feature = "link-history-gate", wz_put_narrows))]
            goes: asks.then_some(&goes as &dyn Fn(OwnPutTo) -> bool),
            #[cfg(all(
                any(feature = "replay-cache", feature = "ticker"),
                not(any(feature = "link-history-gate", wz_put_narrows))
            ))]
            goes: None,
            make: Some(&make),
            apart,
            unsaid: false,
        };
        let remote = opts.clone().with_locality(Locality::Remote);
        #[cfg(feature = "transport-shm")]
        let buffer = put.shm;
        #[cfg(not(feature = "transport-shm"))]
        let buffer: Option<Infallible> = None;
        let routed = || -> Result<_, FanoutError> {
            let sends = match buffer {
                #[cfg(feature = "transport-shm")]
                Some(buffer) => router
                    .publish_shm_own(keyexpr, buffer.clone(), &remote, &own)
                    .map_err(|_| FanoutError::ExceedsCapacity),
                #[cfg(not(feature = "transport-shm"))]
                Some(buffer) => match buffer {},
                None => router
                    .publish_own(keyexpr, put.payload, &remote, &own)
                    .map_err(|_| FanoutError::ExceedsCapacity),
            }?;
            Ok(self.routed_answer(droppable && !apart, &wait, sends, failed.get()))
        };
        // The router's own sends say whether another link took it, past the wait of those made here.
        let answered = self.judged_at_its_end(&wait, routed)?;
        // One of a run that puts what its program held back comes again for the faces it lacked.
        #[cfg(all(feature = "replay-cache", wz_owes_answers))]
        if comes_back {
            let offered = offered.get();
            if answered.is_ok() && !wait.took() {
                self.answered.none_took_of(&offered);
            }
            // A link the put stood on whose peer wants it no more goes on with no chain of it.
            if let Some(mut left) = stood_on {
                left.narrow(false, |at| !offered.contains(at));
                if !left.is_empty() {
                    self.leave_puts(&left, self.answered.sender());
                }
            }
            return self.answered.settle(answered);
        }
        #[cfg(wz_peer_puts_go_on)]
        let answered = self.past_its_drop(answered, || !droppable || wait.dropped_as_one());
        answered
    }

    /// Send each message of `owed`, those the router made of the put or the get `by` names, on its
    /// face's link, as the session's own legs are sent (`Self::legs_unheld`): each pass asks every
    /// face left for room once, under its send place alone, and the wait between them holds nothing.
    /// What the last one of a put that failed came to, if one did; the rest is told to `wait`, and
    /// what each face made of it to `by`. A get stands on while its request waits
    /// (`Self::hold_for_the_wait`), which its deadline ends.
    #[cold]
    #[inline(never)]
    pub(super) fn owed_legs(
        &self,
        by: OwedBy<'_, '_>,
        owed: Vec<OwedMessage<CoopFace<L, C, Abi>>>,
        wait: &SendWait,
    ) -> Option<FanoutError> {
        let mut legs: Vec<OwedLeg<L, C, Abi>> = owed
            .into_iter()
            .map(|message| OwedLeg {
                face: message.face.clone(),
                link: message.face.face().link_since(),
                message: Some(message),
                admitted: false,
            })
            .collect();
        #[cfg(wz_write_reports)]
        if let Some(report) = by.report() {
            if let Some(core) = self.live() {
                core.0.note_reached(report, &Self::rows_of(&legs));
            }
        }
        let sender = self.chain_sender();
        let mut kept = None;
        // The faces whose link refused the put past its wait.
        #[cfg(wz_counts_refused)]
        let mut refused = DroppedOn::none(0);
        let mut pass = |spent: bool, again: Option<&Again>, no_room: &mut DroppedOn| {
            for leg in &mut legs {
                let at = leg.face.face().row();
                if leg.message.is_none() || again.is_some_and(|again| !again.faces().contains(at)) {
                    continue;
                }
                let keeps = || leg.face.read(|actions| actions.keeps_chain_for(sender));
                if self.passes_over_owing(
                    at,
                    again,
                    false,
                    || self.owed_first(at),
                    || keeps().unwrap_or(false),
                ) {
                    // Nothing was offered the link, so nothing else notes that it took nothing.
                    #[cfg(feature = "query")]
                    if let OwedBy::Get(send) = by {
                        send.not_yet(at);
                    }
                    no_room.insert(at);
                    continue;
                }
                let sent = self.owed_leg(by, leg, spent, again, sender, wait);
                if sent.fate == LegFate::NoRoom {
                    no_room.insert(at);
                }
                #[cfg(wz_counts_refused)]
                if sent.fate == LegFate::Refused {
                    refused.insert(at);
                }
                wait.failed_on(sent.failed);
                kept = sent.failed.or(kept);
            }
            #[cfg(wz_write_reports)]
            if let Some(report) = by.report() {
                let given_up = match by {
                    OwedBy::Put { .. } => spent,
                    #[cfg(feature = "query")]
                    OwedBy::Get(_) => spent || wait.is_over() || self.waits_for_no_room_rarely(),
                };
                report.left_waiting(no_room, given_up);
            }
            kept
        };
        let mut no_room = DroppedOn::none(0);
        let first = pass(false, None, &mut no_room);
        #[cfg(feature = "query")]
        if let OwedBy::Get(send) = by {
            if !no_room.is_empty() {
                self.hold_for_the_wait(send, wait);
            }
        }
        let failed = self.until_room(
            0,
            wait,
            (first, no_room),
            EachPass::new(&mut pass),
            |_, why| {
                // A drop is a put's to count.
                if matches!(by, OwedBy::Put { .. }) {
                    self.count_unsent_drop();
                }
                Some(why)
            },
        );
        #[cfg(wz_counts_refused)]
        self.lost_on(wait, &refused);
        failed
    }

    /// The rows of the faces `legs` go to.
    #[cfg(wz_write_reports)]
    fn rows_of(legs: &[OwedLeg<L, C, Abi>]) -> DroppedOn {
        let mut rows = DroppedOn::none(0);
        for leg in legs {
            rows.insert(leg.face.face().row());
        }
        rows
    }

    /// One pass's send of `leg` under its face's send place, named `sender`'s, whose chain the link
    /// keeps until the next: a send that asks its link for room once, or, the wait `spent`, one that
    /// settles its want as the message's congestion control and the session's expiry policy say.
    fn owed_leg(
        &self,
        by: OwedBy<'_, '_>,
        leg: &mut OwedLeg<L, C, Abi>,
        spent: bool,
        again: Option<&Again>,
        sender: u64,
        wait: &SendWait,
    ) -> LegSent {
        let (ask, room) = match spent {
            // What a link refuses past the wait is counted once the message's passes are done.
            #[cfg(wz_counts_refused)]
            true => (EgressAsk::Qos, RoomAsk::SpentUncounted),
            #[cfg(not(wz_counts_refused))]
            true => (EgressAsk::Qos, RoomAsk::Spent),
            false if leg.admitted => (EgressAsk::Qos, RoomAsk::Tries),
            false => (EgressAsk::Admission, RoomAsk::Tries),
        };
        #[cfg(any(wz_write_reports, feature = "query"))]
        let at = leg.face.face().row();
        let same_link = leg.face.face().link_since() == leg.link;
        let message = leg.message.take().filter(|_| same_link);
        let (kept, admitted) = (&mut leg.message, &mut leg.admitted);
        let sent = message.and_then(|message| {
            leg.face.send_as(sender, |actions| {
                let before = actions.set_room_ask(room);
                // One that comes back is refused where it would be dropped, and its chain kept.
                #[cfg(feature = "replay-cache")]
                let drops = self.comes_back().then(|| actions.set_drops_for_room(false));
                let chain = self.kept_before(again, || actions.kept_chain_sent(sender));
                let (reliable, express, priority) =
                    (message.reliable, message.express, message.priority);
                let send = || {
                    let tried = if spent {
                        Err(Unsent::Chain)
                    } else {
                        actions.try_send_network_message_asked(
                            &message.msg,
                            reliable,
                            express,
                            priority,
                            ask,
                        )
                    };
                    match tried {
                        Ok(()) => {
                            #[cfg(wz_router_transport_shm)]
                            message.shm.commit();
                            Ok(Probed::Sent)
                        }
                        Err(Unsent::NoRoom) => {
                            *kept = Some(message);
                            *admitted = true;
                            Ok(Probed::NoRoom)
                        }
                        Err(Unsent::Failed(error)) => Err(error),
                        // Past its wait, or a chain of a sender that does not come back, which no
                        // link keeps: made as the send that decides it.
                        Err(Unsent::Chain) => match actions.send_network_message_asked(
                            message.msg,
                            reliable,
                            express,
                            priority,
                            EgressAsk::Qos,
                        ) {
                            Ok(()) => {
                                #[cfg(wz_router_transport_shm)]
                                message.shm.commit();
                                Ok(Probed::Sent)
                            }
                            Err(SendWireError::NoRoom) => Ok(Probed::NoRoom),
                            Err(error) => Err(error),
                        },
                    }
                };
                let sent = match by {
                    OwedBy::Put { .. } => {
                        // A drop before this send was another send's.
                        #[cfg(wz_write_reports)]
                        if by.report().is_some() {
                            let _ = actions.take_untold_drop();
                        }
                        let sent = super::push::leg_sent(actions, send(), cfg!(wz_counts_refused));
                        #[cfg(wz_write_reports)]
                        if let Some(report) = by.report() {
                            report.settle_on(at, sent.fate, sent.failed, actions);
                        }
                        sent
                    }
                    #[cfg(feature = "query")]
                    OwedBy::Get(get) => get.routed(at, actions, send),
                };
                // Nobody comes back for what the link keeps of a request its get ended before it left
                // whole.
                #[cfg(wz_request_waits)]
                if matches!(by, OwedBy::Get(_)) && sent.fate == LegFate::NoRoom && wait.is_over() {
                    actions.give_chain(&|kept| kept == sender, 0);
                }
                #[cfg(feature = "replay-cache")]
                if let Some(drops) = drops {
                    actions.set_drops_for_room(drops);
                }
                actions.set_room_ask(before);
                wait.answered(sent.fate, chain, || actions.kept_chain_sent(sender));
                sent
            })
        });
        // A face with no link, or another than the message was routed to: a link gone in the wait is
        // told by the wait (`SendWait::lost`).
        sent.unwrap_or_else(|| {
            #[cfg(feature = "query")]
            if let OwedBy::Get(get) = by {
                <GetSend<'_> as SendTo<C, SinkOf<L>>>::told_no_link(get, at);
                return LegSent::of(None, LegFate::TookNothing);
            }
            #[cfg(wz_write_reports)]
            if let Some(report) = by.report() {
                report.settle(at, link_report::LinkOutcome::Aborted);
            }
            let failed = match again {
                None => super::push::leg_failure(
                    SendWireError::TransportUnavailable,
                    self.answers_unsent(),
                ),
                Some(_) => None,
            };
            LegSent::of(failed, LegFate::TookNothing)
        })
    }

    /// What a put its router routed is answered: what the session's own legs on its faces answer
    /// (`SendWait::answer`), by `wait` and `failed`, what the sends the session made came to, and
    /// `in_route`, what those the router made as it routed did. One whose router does not tell every
    /// link that took it (`untold`), as of one that may be dropped and is not offered to each face
    /// apart, is answered as sent: no one is owed it.
    fn routed_answer(
        &self,
        untold: bool,
        wait: &SendWait,
        in_route: PublishSends,
        failed: Option<FanoutError>,
    ) -> Result<usize, FanoutError> {
        if untold {
            return Ok(0);
        }
        wait.routed(in_route.took);
        let in_route = in_route.failed.and_then(|error| match error {
            SendWireError::NoRoom => Some(FanoutError::NoRoom),
            error => super::push::leg_failure(error, self.answers_unsent()),
        });
        wait.failed_on(in_route);
        wait.answer(failed.or(in_route).map_or(Ok(0), Err))
    }
}
