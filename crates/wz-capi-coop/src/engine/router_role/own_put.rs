// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A put of the session's own that its router routes.
//!
//! The router picks the faces and makes each its Push with its tables read, and the session sends
//! them once the tables are let go of, by the passes of every put it sends itself
//! (`Session::until_room`): a link with no room is waited for with nothing held, within the put's
//! one wait, and the put is answered by what its links made of it.

use super::*;

use crate::engine::room_wait::{EachPass, SendWait};
use wz_router_core::router_forward::{OwedPush, OwnSends, PublishSends};
use wz_session_core::session_actions::{EgressAsk, Probed, RoomAsk};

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

/// A Push of the session's put that the router made for one face, until it left there or its wait is
/// spent.
struct OwedLeg<L: CoopLinks + 'static, C: ClockSource + 'static, Abi: EngineCallbacks> {
    face: CoopFace<L, C, Abi>,
    /// What tells the link the face held as the put was routed from a later one's
    /// (`SessionRow::link_since`).
    link: u64,
    /// The Push, `None` once its link took or refused it.
    push: Option<OwedPush<CoopFace<L, C, Abi>>>,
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
    /// session's own subscribers are handed it by the session (`Self::publish_to_subscribers`),
    /// so the router is asked for the faces alone. Answered as
    /// the session's own legs answer it (`Self::routed_answer`), and refused when the router cannot
    /// build it. A put addressed to one node (`OwnWay::node`) is sent to that node's face alone, where
    /// that node declared its key, and one of a publisher whose history gates its links
    /// (`OwnWay::gate`) to the faces its gates admit alone. One whose caller
    /// asks what became of its sends has each face it is sent to noted in that report, as the
    /// session's own legs note it: its router offers it to each face apart, and makes no send of it,
    /// as of one that may be dropped where the program drives the session (`Self::program_drives`).
    pub(in crate::engine) fn route_own_put(
        &self,
        router: &CoopRouter<L, C, Abi>,
        keyexpr: &str,
        put: &PutOn<'_>,
        opts: &wz_session_core::publish_options::PublishOptions,
        way: &OwnWay,
    ) -> Result<usize, FanoutError> {
        let droppable = way.droppable;
        let wait = SendWait::of(droppable).carrying(put.carries());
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
        let make = |owed: Vec<OwedPush<CoopFace<L, C, Abi>>>, _: &mut PublishSends| {
            let run = self.owed_legs(
                put,
                owed,
                &wait,
                #[cfg(wz_write_reports)]
                reported.as_ref(),
            );
            failed.set(run.or(failed.get()));
        };
        // Asked as the router picks each face.
        #[cfg(feature = "link-history-gate")]
        let goes = way.gate.map(|gate| {
            move |face: RouterFaceId| {
                usize::try_from(face.0).map_or(true, |at| self.gate_admits(gate, at))
            }
        });
        let own = OwnSends {
            #[cfg(feature = "publish-target")]
            to: way.node.as_ref().map(SessionZid::as_slice),
            #[cfg(not(feature = "publish-target"))]
            to: None,
            #[cfg(feature = "link-history-gate")]
            goes: goes
                .as_ref()
                .map(|goes| goes as &dyn Fn(RouterFaceId) -> bool),
            make: Some(&make),
            apart,
        };
        let remote = opts.clone().with_locality(Locality::Remote);
        #[cfg(feature = "transport-shm")]
        let buffer = put.shm;
        #[cfg(not(feature = "transport-shm"))]
        let buffer: Option<Infallible> = None;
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
        let answered = self.routed_answer(droppable && !apart, &wait, sends, failed.get());
        // One of a run that puts what its program held back comes again for the faces it lacked.
        #[cfg(all(feature = "replay-cache", wz_owes_answers))]
        if self.comes_back() {
            return self.answered.settle(answered);
        }
        #[cfg(wz_peer_puts_go_on)]
        let answered = self.past_its_drop(droppable, answered, || wait.dropped_as_one());
        answered
    }

    /// Send each Push of `owed`, those the router made of `put`, on its face's link, as the
    /// session's own legs are sent (`Self::legs_unheld`): each pass asks every face left for room
    /// once, under its send place alone, and the wait between them holds nothing. What the last one
    /// that failed came to, if one did; the rest is told to `wait`, and each face's to `report`.
    #[cold]
    #[inline(never)]
    fn owed_legs(
        &self,
        put: &PutOn<'_>,
        owed: Vec<OwedPush<CoopFace<L, C, Abi>>>,
        wait: &SendWait,
        #[cfg(wz_write_reports)] report: Option<&link_report::ReportedLegs<'_>>,
    ) -> Option<FanoutError> {
        #[cfg(not(all(feature = "replay-cache", wz_owes_answers)))]
        let _ = put;
        let mut legs: Vec<OwedLeg<L, C, Abi>> = owed
            .into_iter()
            .map(|push| OwedLeg {
                face: push.face.clone(),
                link: push.face.face().link_since(),
                push: Some(push),
                admitted: false,
            })
            .collect();
        #[cfg(all(feature = "replay-cache", wz_owes_answers))]
        if self.answered.asks() {
            let mut reached = Self::rows_of(&legs);
            self.narrow_put(put.left_by(), &mut reached);
            legs.retain(|leg| reached.contains(leg.face.face().row()));
        }
        #[cfg(wz_write_reports)]
        if let Some(report) = report {
            if let Some(core) = self.live() {
                core.0.note_reached(report, &Self::rows_of(&legs));
            }
        }
        let sender = self.chain_sender();
        let mut kept = None;
        let mut pass = |spent: bool, again: Option<&Again>, no_room: &mut DroppedOn| {
            for leg in &mut legs {
                let at = leg.face.face().row();
                if leg.push.is_none() || again.is_some_and(|again| !again.faces().contains(at)) {
                    continue;
                }
                let keeps = || leg.face.read(|actions| actions.keeps_chain_for(sender));
                if self.passes_over_owing(
                    at,
                    again,
                    || self.owed_first(at),
                    || keeps().unwrap_or(false),
                ) {
                    no_room.insert(at);
                    continue;
                }
                let sent = self.owed_leg(
                    leg,
                    spent,
                    again,
                    sender,
                    wait,
                    #[cfg(wz_write_reports)]
                    report,
                );
                if sent.fate == LegFate::NoRoom {
                    no_room.insert(at);
                }
                wait.failed_on(sent.failed);
                kept = sent.failed.or(kept);
            }
            #[cfg(wz_write_reports)]
            if let Some(report) = report {
                report.left_waiting(no_room, spent);
            }
            kept
        };
        let mut no_room = DroppedOn::none(0);
        let first = pass(false, None, &mut no_room);
        self.until_room(
            0,
            wait,
            (first, no_room),
            EachPass::new(&mut pass),
            |_, why| {
                self.count_unsent_drop();
                Some(why)
            },
        )
    }

    /// The rows of the faces `legs` go to.
    #[cfg(any(wz_write_reports, all(feature = "replay-cache", wz_owes_answers)))]
    fn rows_of(legs: &[OwedLeg<L, C, Abi>]) -> DroppedOn {
        let mut rows = DroppedOn::none(0);
        for leg in legs {
            rows.insert(leg.face.face().row());
        }
        rows
    }

    /// One pass's send of `leg` under its face's send place, named `sender`'s, whose chain the link
    /// keeps until the next: a send that asks its link for room once, or, the wait `spent`, one that
    /// settles its want as the put's congestion control and the session's expiry policy say.
    fn owed_leg(
        &self,
        leg: &mut OwedLeg<L, C, Abi>,
        spent: bool,
        again: Option<&Again>,
        sender: u64,
        wait: &SendWait,
        #[cfg(wz_write_reports)] report: Option<&link_report::ReportedLegs<'_>>,
    ) -> LegSent {
        let (ask, room) = match spent {
            true => (EgressAsk::Qos, RoomAsk::Spent),
            false if leg.admitted => (EgressAsk::Qos, RoomAsk::Tries),
            false => (EgressAsk::Admission, RoomAsk::Tries),
        };
        #[cfg(wz_write_reports)]
        let at = leg.face.face().row();
        let same_link = leg.face.face().link_since() == leg.link;
        let sent = leg.push.take().filter(|_| same_link).and_then(|push| {
            leg.face.send_as(sender, |actions| {
                // A drop before this send was another send's.
                #[cfg(wz_write_reports)]
                if report.is_some() {
                    let _ = actions.take_untold_drop();
                }
                let before = actions.set_room_ask(room);
                // One that comes back is refused where it would be dropped, and its chain kept.
                #[cfg(feature = "replay-cache")]
                let drops = self.comes_back().then(|| actions.set_drops_for_room(false));
                let chain = self.kept_before(again, || actions.kept_chain_sent(sender));
                let (reliable, express, priority) = (push.reliable, push.express, push.priority);
                let tried = if spent {
                    Err(Unsent::Chain)
                } else {
                    actions
                        .try_send_network_message_asked(&push.msg, reliable, express, priority, ask)
                };
                let sent = match tried {
                    Ok(()) => {
                        #[cfg(wz_router_transport_shm)]
                        push.shm.commit();
                        Ok(Probed::Sent)
                    }
                    Err(Unsent::NoRoom) => {
                        leg.push = Some(push);
                        leg.admitted = true;
                        Ok(Probed::NoRoom)
                    }
                    Err(Unsent::Failed(error)) => Err(error),
                    // Past its wait, or a chain of a sender that does not come back, which no link
                    // keeps: made as the send that decides it.
                    Err(Unsent::Chain) => match actions.send_network_message_asked(
                        push.msg,
                        reliable,
                        express,
                        priority,
                        EgressAsk::Qos,
                    ) {
                        Ok(()) => {
                            #[cfg(wz_router_transport_shm)]
                            push.shm.commit();
                            Ok(Probed::Sent)
                        }
                        Err(SendWireError::NoRoom) => Ok(Probed::NoRoom),
                        Err(error) => Err(error),
                    },
                };
                #[cfg(feature = "replay-cache")]
                if let Some(drops) = drops {
                    actions.set_drops_for_room(drops);
                }
                actions.set_room_ask(before);
                // The link counts what it lost past the wait itself.
                let sent = super::push::leg_sent(actions, sent, false);
                #[cfg(wz_write_reports)]
                if let Some(report) = report {
                    report.settle_on(at, sent.fate, sent.failed, actions);
                }
                wait.answered(sent.fate, chain, || actions.kept_chain_sent(sender));
                sent
            })
        });
        // A face with no link, or another than the put was routed to: a link gone in the wait is
        // told by the wait (`SendWait::lost`).
        sent.unwrap_or_else(|| {
            #[cfg(wz_write_reports)]
            if let Some(report) = report {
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
