// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A take of the session made to decide a put ([`Fresh`]), and the decision itself
//! ([`Session::decide_put`]), which reads the session through such a take alone.
//!
//! A write filter's plan stands on what the last hold that moved it left: the hold that moves what
//! a plan stands on forgets it as it lets go (`Declarations::publish_verdicts`). A take that wrote
//! what a plan stands on and then read the plan would read one its own write leaves standing until
//! that let-go. So a put is decided at the start of its take, before anything of the session is
//! read or written under it, and this module holds that by the types: a [`Fresh`] is made only by
//! a take of its own here and hands nothing of the session out but to the decision, which gives
//! the take back once the put is decided ([`Fresh::decide`]). No code outside this module can
//! make one of a take it already holds, so a write and then a decision under one hold does not
//! compile: the write needs the take, and the take is the decision's until it is decided.

use super::*;

/// A take of the session that has read and written nothing of it yet: made only by a take of its
/// own ([`Self::to_publish`], and [`Self::live`] where a put is decided apart from its legs), and
/// read only by the decision ([`Session::decide_put`]).
pub(in crate::engine) struct Fresh<
    'a,
    L: CoopLinks + 'static,
    C: ClockSource + Clone + 'static,
    Abi: EngineCallbacks,
>(LiveCore<'a, L, C, Abi>);

impl<'a, L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks>
    Fresh<'a, L, C, Abi>
{
    /// [`Session::live`], for a put decided before anything else reads it.
    #[inline(always)]
    pub(in crate::engine) fn live(session: &'a Session<L, C, Abi>) -> Option<Self> {
        session.live().map(Self)
    }

    /// [`Session::live_to_publish`], for a put decided before anything else reads it: the take is
    /// made one where it is taken, so the answer is the one that function builds. Where the faces
    /// share a send lock, and where one thread runs the one link, the put holds that first, and
    /// takes the session after it ([`Self::live`]).
    #[cfg(not(any(wz_send_lock, wz_one_link)))]
    #[inline(always)]
    pub(in crate::engine) fn to_publish(
        session: &'a Session<L, C, Abi>,
        droppable: bool,
        leg: Option<usize>,
    ) -> ToPublish<Self> {
        session.live_to_publish(droppable, leg, Self)
    }

    /// The put decided by `decide`, which reads the session's state through this take alone, and
    /// the take handed back with the decision: read and written from there as any take is. The
    /// take is the decision's until it returns, so nothing of the session is read or written
    /// under the take before the put is decided, and a take is decided once.
    #[inline(always)]
    pub(in crate::engine) fn decide<R>(
        self,
        decide: impl FnOnce(FreshState<'_, L, C, Abi>) -> R,
    ) -> (LiveCore<'a, L, C, Abi>, R) {
        let goes = decide(FreshState(&self.0 .0));
        (self.0, goes)
    }
}

/// The session's state as a [`Fresh`] take holds it, lent to the decision alone
/// ([`Fresh::decide`]): one word, passed as the state itself is, and made of nothing but a fresh
/// take.
pub(in crate::engine) struct FreshState<
    'f,
    L: CoopLinks + 'static,
    C: ClockSource + Clone + 'static,
    Abi: EngineCallbacks,
>(&'f EngineState<L, C, Abi>);

impl<L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks>
    Session<L, C, Abi>
{
    /// How the leg of `put` that holds the take `fresh` sends it, its filter's word having let it through
    /// as plain where it is (`Self::way_of`). The filter's row is looked up once, for its plan and
    /// the plain way it keeps, whose head the leg's send writes a plain Put from
    /// (`Publication::head`). A plain put of the row's way on the row's key is written from the
    /// plan while it stands, as what the filter's answer, the key's naming and each link's form of
    /// it are read from has not moved since (`Declarations::publish_verdicts` forgets it once one
    /// has, as the hold that moved it lets go, and `fresh` has read and written nothing of the
    /// session); a group the session joined is sent it the general way, which no plan counts.
    ///
    /// A publish to a set of nodes is judged here, once, by its target over the faces up that its
    /// links and its destination admit (`wz_session_core::peer_target::Target::faces`), `own` the
    /// session's own node: a set unreached is sent to none (`Answer::NodesUnreached`), so no face
    /// is sent it before every node is found.
    // Out of line in every build: each take that decides a put calls it, and a call is nothing
    // beside the take of the session it is made under. Where each face's leg is sent apart the
    // four legs that decide a put (a face's, the take of its own and the groups' two) would each
    // carry it whole; elsewhere the leg that sends a put and the take of its own
    // (`Self::decide_alone`) would carry it twice.
    #[inline(never)]
    pub(in crate::engine) fn decide_put<'p>(
        fresh: FreshState<'_, L, C, Abi>,
        put: &PutOn<'p>,
        #[cfg(feature = "publish-targets")] own: OwnNode<'_>,
    ) -> PutGoes<'p> {
        let core = fresh.0;
        let row = Self::filter_row(core, put.filter());
        // A write of a filter's entity is named by the filter's row; one whose filter the tables
        // hold no more has no entity to name it, and sends nothing.
        let Some(key) = Self::key_of(core, put, row) else {
            return PutGoes::Unsent(Answer::HeldBack);
        };
        // A bare put of the row's way, where no group the session joined is sent it the general
        // way, is sent from the plan while it stands, and plans the way once it is sent otherwise.
        // A plan sends to every face, so a put whose filter sends it only to the faces whose peers
        // declared a match (`write-filter-scope = link`) is not planned and not sent from a plan.
        // A plan sends to every face, too, so a publisher limited to a set is not planned either.
        // What the record is made from, read in one place, so it is written once whichever way the
        // put goes: its facts, the head it is written from, its plan while that stands, and
        // whether it plans its way.
        let (facts, head, planned, plans) = 'found: {
            let plans = match (put.by, row) {
                (PutBy::Plain { given: None, .. }, Some(row))
                    if key.matching.is_none()
                        && link_sets::states_no_set(row.links())
                        && key.ungated() =>
                {
                    #[cfg(feature = "group")]
                    let groups_left = !core.engine.groups.joins().next().is_some();
                    #[cfg(not(feature = "group"))]
                    let groups_left = true;
                    if groups_left {
                        if let Some(planned) = row.planned_put(key.keyexpr) {
                            break 'found (
                                PutFacts::Plain(planned.params()),
                                Some(planned.head()),
                                Some(planned),
                                false,
                            );
                        }
                    }
                    groups_left
                }
                _ => false,
            };
            // The way the row keeps, read once: what a bare put is sent from, and the head any plain
            // Put of the filter's entity is written from, one with options among them.
            let way = row.and_then(|row| row.plain());
            let head = way.and_then(|way| way.head);
            let params = match put.by {
                PutBy::Options(opts) => {
                    #[cfg(feature = "publish-targets")]
                    if opts.target_nodes().is_some() {
                        let reach = Reach::new(statements::of_put(put.links(), key.links), None);
                        let remote = opts.allowed_destination.allows_remote();
                        // A group is no one node's link, and reaches none.
                        // A node whose link's gate is closed is not reached now.
                        #[cfg(feature = "link-history-gate")]
                        let gate = key.gate;
                        let up = || {
                            let up = core
                                .faces
                                .placed()
                                .filter(move |(_, place)| {
                                    remote
                                        && reach.face(place.row)
                                        && place.face.up_wire(place.row).is_some()
                                })
                                .map(|(at, place)| {
                                    let facts = place.face.facts(place.row);
                                    (at, facts.and_then(|facts| facts.peer.as_ref()))
                                });
                            #[cfg(feature = "link-history-gate")]
                            let up = up.filter(move |(_, peer)| {
                                core.engine.history_gates.passes(gate, *peer)
                            });
                            up.map(|(at, peer)| (at, peer.map(SessionZid::as_slice)))
                        };
                        let own = own.under(opts.allowed_destination);
                        if opts.target().faces(own, up, |_| {}).unreached() {
                            return PutGoes::Unsent(Answer::NodesUnreached);
                        }
                    }
                    break 'found (PutFacts::Options(opts), head, None, false);
                }
                PutBy::Plain {
                    given: Some(params),
                    ..
                } => params,
                PutBy::Plain { given: None, rides } => match way {
                    Some(way) => {
                        // The caller states how the put rides from the declaration the way was kept
                        // from: a statement that disagrees would have judged its take by another way.
                        debug_assert_eq!(
                            face_send::droppable(rides.reliable, rides.congestion),
                            face_send::droppable(
                                way.params.reliable,
                                way.params.qos.unwrap_or(QosLevel::DEFAULT).congestion(),
                            ),
                            "a bare put rides as the way its filter's row keeps"
                        );
                        way.params
                    }
                    None => return PutGoes::Unsent(Answer::NotPlain),
                },
            };
            if !params.destination.allows_remote() {
                return PutGoes::Unsent(Answer::Through(key.keyexpr));
            }
            (PutFacts::Plain(params), head, None, plans)
        };
        PutGoes::Sent(put.decided(key, facts, head, planned, plans))
    }
}
