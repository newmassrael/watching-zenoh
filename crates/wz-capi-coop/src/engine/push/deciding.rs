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
    /// links and its destination admit (`wz_session_core::peer_target::Target::unreached`), `own`
    /// the session's own node: a set unreached is sent to none (`Answer::NodesUnreached`), so no
    /// face is sent it before every node is found.
    ///
    /// A put the session's own links carry (`to_links`) is refused here where the session holds
    /// no transport and its policy refuses such a write (`Answer::Unlinked`), read under the take
    /// every put's form makes, so the answer costs no take of its own.
    // Out of line in every build: each take that decides a put calls it, and a call is nothing
    // beside the take of the session it is made under. Where each face's leg is sent apart the
    // four legs that decide a put (a face's, the take of its own and the groups' two) would each
    // carry it whole. Where every face shares the send lock one leg alone calls it
    // (`Self::put_on_faces`), whose body written with it came out larger than the two apart.
    #[inline(never)]
    pub(in crate::engine) fn decide_put<'p>(
        fresh: FreshState<'_, L, C, Abi>,
        put: &PutOn<'p>,
        to_links: bool,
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
        // A put whose filter sends it only to the faces whose peers declared a match
        // (`write-filter-scope = link`) is not planned and not sent from a plan: a match moves with
        // what the peers declare. A row's plan sends to every face, so a publisher limited to a set
        // plans only where a take keeps the put with the faces it reached (`HeldPuts::keep`), which
        // are the set's.
        // A plan names the key by its declaration: it is kept only from a put named so
        // (`Self::keep_plan`), which every face was told (`Self::leg_of`), and forgotten as the
        // links move (`Declarations::publish_verdicts_at`), so a face not told it finds none standing.
        // What a plan stands on counts the session's own subscribers, the queryables none
        // (`PlanInputs`), so a filter that counts queryables plans nothing.
        // What the record is made from, read in one place, so it is written once whichever way the
        // put goes: its facts, its plan while that stands, and whether it plans its way.
        let (facts, planned, plans) = 'found: {
            let plans = match (put.by, row) {
                (PutBy::Bare(..), Some(row))
                    if row.plane() == Plane::Subscribers
                        && key.matching.is_none()
                        && (cfg!(wz_prepared_puts) || link_sets::states_no_set(row.links()))
                        && key.ungated() =>
                {
                    #[cfg(feature = "group")]
                    let groups_left = !groups_of(&core.faces).joins().next().is_some();
                    #[cfg(not(feature = "group"))]
                    let groups_left = true;
                    // A put a take kept (`HeldPuts`) comes to no decision, so the row keeps no
                    // plan beside it.
                    #[cfg(not(wz_prepared_puts))]
                    if groups_left {
                        if let Some(planned) = row.planned_put(key.keyexpr) {
                            let own = match put.by {
                                PutBy::Bare(_, own) => {
                                    own.levels.get().and_then(|levels| levels.plain_params())
                                }
                                _ => None,
                            };
                            break 'found (
                                PutFacts::Plain(own.unwrap_or(planned.params())),
                                Some(planned),
                                false,
                            );
                        }
                    }
                    groups_left
                }
                _ => false,
            };
            // The way the row keeps, read once: what a bare put is sent from, read off the levels
            // the row's facts word keeps.
            let way = row.and_then(|row| row.plain_params());
            let bodied = row
                .and_then(|row| row.plain())
                .is_some_and(|way| way.bodied);
            // A group is no one node's link, and reaches none. A node whose link's gate is closed is
            // not reached now.
            #[cfg(feature = "publish-targets")]
            let unreached =
                |target: wz_session_core::peer_target::Target<'_>,
                 destination: wz_session_core::locality::Locality| {
                    let reach =
                        key.reach_of(Reach::new(statements::of_put(put.links(), key.links), None));
                    target.unreached(own.under(destination), |node| {
                        destination.allows_remote()
                            && core.up_wires_on(reach.to_nodes(node)).next().is_some()
                    })
                };
            let params = match put.by {
                PutBy::Options(opts) => {
                    #[cfg(feature = "publish-targets")]
                    if opts.target_nodes().is_some() {
                        let destination = opts.allowed_destination;
                        if unreached(opts.target(), destination) {
                            return PutGoes::Unsent(Answer::NodesUnreached);
                        }
                    }
                    break 'found (PutFacts::Options(opts), None, false);
                }
                PutBy::Plain(params) => params,
                // The way is read off the levels the row's facts word keeps, which the put rides
                // by: one reading of the entity's facts, which nothing judges twice. One that
                // states levels of its own is plain where the entity's is, and rides by those.
                PutBy::Bare(_, brings) => {
                    // One of a payload alone is not all that an entity whose writes carry more
                    // sends.
                    let whole = brings.body.is_some() || !bodied;
                    let Some(mut rides) = way.filter(|_| whole) else {
                        return PutGoes::Unsent(Answer::NotPlain);
                    };
                    if let Some(levels) = brings.levels.get() {
                        let Some(own) = levels.plain_params() else {
                            return PutGoes::Unsent(Answer::NotPlain);
                        };
                        rides = own;
                    }
                    #[cfg(wz_kept_lists)]
                    if let Some(nodes) = brings.asks.and_then(|asks| asks.nodes()) {
                        let list = wz_session_core::peer_target::Target::Nodes(nodes);
                        if unreached(list, rides.destination) {
                            return PutGoes::Unsent(Answer::NodesUnreached);
                        }
                    }
                    rides
                }
            };
            if !params.destination.allows_remote() {
                return PutGoes::Unsent(Answer::Through(key.keyexpr));
            }
            (PutFacts::Plain(params), None, plans)
        };
        if to_links && crate::engine::refuses_unlinked(core) {
            return PutGoes::Unsent(Answer::Unlinked);
        }
        // The head the plan of a put that plans its way is made of.
        #[cfg(wz_prepared_puts)]
        let head = row
            .filter(|_| plans)
            .and_then(|row| row.plain())
            .and_then(|way| way.head);
        PutGoes::Sent(put.decided(
            key,
            facts,
            #[cfg(wz_prepared_puts)]
            head,
            planned,
            plans,
        ))
    }
}
