// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The put pipeline: a publish from the session's entries to each link's leg, the forms its legs
//! are sent in (a retry, the all-or-none form, a set of nodes) and the puts handed to the session
//! to send.

use super::*;
#[cfg(feature = "replay-cache")]
use crate::engine::answered::PutBegins;
#[cfg(all(feature = "replay-cache", wz_owes_answers))]
use crate::engine::answered::{chain_of, PutTold};
#[cfg(all(
    wz_face_places,
    wz_send_waits,
    feature = "group",
    feature = "multicast-beside-unicast"
))]
use crate::engine::direct::GroupsBehind;
#[cfg(wz_session_turns)]
use crate::engine::room_wait::NoTake;
#[cfg(all(feature = "replay-cache", wz_owes_answers))]
use wz_session_core::after_answer::LinkRun;
#[cfg(wz_promises)]
use wz_session_core::atomic_tx::{LegRoom, Rooms};
use wz_session_core::byte_run::RunRef;
#[cfg(any(wz_face_places, wz_prepared_group_puts))]
use wz_session_core::publish_options::KeptBody;
use wz_session_core::publish_options::{KeptOwn, WriteBody, WriteOwn};
#[cfg(wz_prepared_puts)]
use wz_session_core::session_actions::{HeadPut, KeptKey, KeptPut};
#[cfg(any(wz_prepared_group_puts, wz_promises))]
use wz_session_core::session_tables::Presence;

/// Whether this build keeps a bare put a take sent to every group for the bare puts after it
/// (`prepared-group-puts`): where it keeps none, the facts a take would keep it by take no byte,
/// and the code that would keep, read or send it is not in the build.
#[cfg(all(wz_prepared_group_puts, feature = "prepared-group-puts"))]
type GroupPutsKept = wz_session_core::session_tables::Present;
#[cfg(all(wz_prepared_group_puts, not(feature = "prepared-group-puts")))]
type GroupPutsKept = wz_session_core::session_tables::Absent;

/// One publish as its leg to the links sends it (`Session::fan_out`): its key as its caller named
/// it, which each link's leg is named from (`Session::leg_of`), and what every leg sends.
pub(in crate::engine) struct Publication<'a> {
    pub(in crate::engine) keyexpr: &'a str,
    pub(in crate::engine) wire: PutWire<'a>,
    pub(in crate::engine) body: PutBody<'a>,
}

/// What every leg of one put sends and how it rides, read from the put's options or from its plain
/// way (`Session::put_leg`): one record, which each link's leg borrows (`LinkLeg::put`) beside the
/// key it names, so no leg copies it.
pub(in crate::engine) struct PutBody<'a> {
    pub(in crate::engine) payload: &'a [u8],
    pub(in crate::engine) kind: SampleKind,
    /// The record's own metadata: a plain put's QoS alone, or whatever its options carry, so the
    /// record borrows nothing of the frame that decided it.
    pub(in crate::engine) meta: PushMetadata<'a>,
    pub(in crate::engine) send: wz_session_core::session_actions::SendAs,
    /// The buffer the payload lies in ([`PutOn::shm`]).
    pub(in crate::engine) shm: InShm<'a>,
    /// The faces and groups the publish is sent to (`filter_scope`): those of its set of links,
    /// and under `write-filter-scope = link` those its write filter sends it to. Where each face's
    /// leg is sent apart, the take that decides a put marks those faces
    /// (`Session::put_on_faces`), and no publication carries it.
    #[cfg(not(wz_face_places))]
    pub(in crate::engine) reach: Reach<'a>,
}

/// What a put is sent by (`Session::put_on_links`).
#[derive(Clone, Copy)]
pub(in crate::engine) enum PutBy<'a> {
    /// The options its caller gave, which say before the session is taken whether the put may be
    /// dropped and on which priority it waits for room.
    Options(&'a PublishOptions<'a>),
    /// A plain Put, which brings nothing of its own, sent from the facts its caller gave.
    Plain(PlainPutParams),
    /// A write of a publisher that brings what `WriteOwn` holds and nothing else of its own, none of
    /// it for a put that rides by its entity's levels with its payload alone, sent from the way its
    /// write filter's row keeps, which is read under the session's lock, and riding by those levels
    /// or as the row's facts word keeps, read before anything is taken. Where the session does not send it plain, nothing is
    /// sent, and its caller sends it with options (`FilteredPut::NotPlain`).
    Bare(
        &'a wz_session_core::session_tables::FilterFacts,
        WriteOwn<'a>,
    ),
}

/// The metadata of a plain put sent with `qos`: with `body`, what it brings after its key.
pub(in crate::engine) fn plain_metadata<'a>(
    body: Option<&'a WriteBody<'a>>,
    qos: Option<QosLevel>,
) -> PushMetadata<'a> {
    match body {
        Some(body) => body.metadata(qos),
        None => PushMetadata {
            qos,
            ..PushMetadata::default()
        },
    }
}

impl<'a> PutBy<'a> {
    /// What a plain put brings after its key, sent the plain way with it; `None` for a put of its
    /// payload alone, and for one by options, which state their own.
    pub(in crate::engine) fn body(&self) -> Option<&'a WriteBody<'a>> {
        match *self {
            Self::Bare(_, own) => own.body,
            Self::Options(_) | Self::Plain(_) => None,
        }
    }

    /// Whether the put states the all-or-none form, which this build carries out.
    #[cfg(any(all(wz_face_places, feature = "group"), wz_two_ways, wz_one_link))]
    fn reaches_all_or_none(&self) -> bool {
        #[cfg(wz_atomic_tx)]
        {
            matches!(self, Self::Options(opts) if opts.atomic_tx)
        }
        #[cfg(not(wz_atomic_tx))]
        {
            false
        }
    }

    /// Whether the put goes to every face and group it reaches or to none: in the all-or-none form,
    /// or to every node of a set.
    #[cfg(any(wz_two_ways, wz_one_link))]
    fn goes_to_all_or_none(&self) -> bool {
        #[cfg(feature = "publish-targets")]
        if matches!(self, Self::Options(opts) if opts.target_nodes().is_some_and(|nodes| nodes.all_or_none()))
        {
            return true;
        }
        self.reaches_all_or_none()
    }

    /// How the put rides, which decides whether it may be dropped on a link with no room
    /// (`Session::drops`): its reliability and its congestion control, judged before anything is
    /// taken, by its options or by the levels a plain one rides with. A message with no QoS of its
    /// own is sent with the default's, as the send reads it.
    pub(in crate::engine) fn rides(&self) -> (bool, wz_session_core::qos::CongestionControl) {
        match *self {
            Self::Options(opts) => (
                opts.reliable_bool(),
                opts.qos.unwrap_or(QosLevel::DEFAULT).congestion(),
            ),
            Self::Plain(params) => Self::plain_rides(&params),
            Self::Bare(facts, own) => Self::bare_rides(facts, own.levels),
        }
    }

    /// Whether the put is block-first: one of its priority waits for a link's room with its caller
    /// gone on (`SendWait::goes_first`).
    #[cfg(all(
        wz_link_pipeline,
        wz_send_waits,
        any(wz_dial_alone, feature = "router"),
        not(wz_one_link)
    ))]
    pub(in crate::engine) fn block_first(&self) -> bool {
        self.rides().1 == wz_session_core::qos::CongestionControl::BlockFirst
    }

    /// [`Self::rides`] of a plain put sent from `params`.
    #[inline(always)]
    fn plain_rides(params: &PlainPutParams) -> (bool, wz_session_core::qos::CongestionControl) {
        (
            params.send.reliable,
            params.qos.unwrap_or(QosLevel::DEFAULT).congestion(),
        )
    }

    /// [`Self::rides`] of a bare put, by its `own` levels where it states them and by those its
    /// entity's `facts` keep now where it states none.
    #[inline(always)]
    fn bare_rides(
        facts: &wz_session_core::session_tables::FilterFacts,
        own: wz_session_core::qos::OwnLevels,
    ) -> (bool, wz_session_core::qos::CongestionControl) {
        let levels = own.get().unwrap_or_else(|| facts.levels());
        (
            levels.reliability == wz_session_core::sample::Reliability::Reliable,
            levels.congestion_control,
        )
    }

    /// Whether the put goes to the nodes of its list that are reached, each whatever becomes of
    /// the others (`TargetNodes::reached`): its retry goes on past a face that failed.
    #[cfg(all(
        feature = "publish-reached-targets",
        feature = "admission-retry",
        feature = "listen"
    ))]
    pub(in crate::engine) fn listed(&self) -> bool {
        matches!(*self, Self::Options(opts)
            if opts.target_nodes().is_some_and(|nodes| !nodes.all_or_none()))
    }
}

/// How a put's key is named (`PutOn`): by its caller, or by its write filter's row.
#[derive(Clone, Copy)]
pub(in crate::engine) enum PutNamed<'a> {
    /// A publish no publisher made (`wz_capi_port::SessionApi::publish_on_wire_all`): its key, and how its
    /// sender names it, the declaration each link names it by where it can.
    Given { keyexpr: &'a str, wire: &'a WireKey },
    /// A write of the entity whose write filter this is: the filter's row keeps the entity's key
    /// and the declaration its wire names, read under the take that reads the row
    /// (`Session::key_of`).
    Row(FilterId),
}

/// A put's key as a take resolved it (`Session::key_of`): its text and its wire form, the
/// caller's or the one the filter's row names.
pub(in crate::engine) struct PutKey<'p> {
    pub(in crate::engine) keyexpr: &'p str,
    pub(in crate::engine) wire: PutWire<'p>,
    /// The links its publisher is limited to, as the filter's row keeps them
    /// (`wz_capi_port::SessionApi::limit_write_filter_links`), which a put that states no set of its own goes
    /// by (`link_sets::of_put`): every link for a put no filter names.
    pub(in crate::engine) links: RowLinks,
    /// The one node its publisher is addressed to, as the filter's row keeps it, which a put that
    /// names no node of its own goes to alone (`Reach::of_row`): `None` for every node, and for a put no filter names.
    pub(in crate::engine) node: Option<SessionZid>,
    /// What its publisher's gates read as the put was decided (`link-history-gate`), kept in
    /// their own table beside the filter's row: `None` for a publisher no gate holds, and for a
    /// put no filter names.
    #[cfg(feature = "link-history-gate")]
    pub(in crate::engine) gate: Option<crate::engine::history_gates::GatedBy>,
}

impl PutKey<'_> {
    /// `reach`, the faces and groups a put of this key goes to, narrowed by its publisher's gates.
    #[inline(always)]
    pub(in crate::engine) fn reach_of<'k>(&self, reach: Reach<'k>) -> Reach<'k> {
        #[cfg(feature = "link-history-gate")]
        {
            reach.gated(self.gate)
        }
        #[cfg(not(feature = "link-history-gate"))]
        {
            reach
        }
    }

    /// Whether no gate holds a put of this key: a gated publisher's put is sent from no plan,
    /// which goes to every face. Always in a build that gates none.
    #[inline(always)]
    pub(in crate::engine) fn ungated(&self) -> bool {
        #[cfg(feature = "link-history-gate")]
        {
            self.gate.is_none()
        }
        #[cfg(not(feature = "link-history-gate"))]
        {
            true
        }
    }
}

/// A put's wire form: the caller's, or made of the declaration its filter's row holds.
pub(in crate::engine) enum PutWire<'p> {
    Given(&'p WireKey),
    Row(WireKey),
}

impl PutWire<'_> {
    /// The wire form, whichever owns it.
    pub(in crate::engine) fn get(&self) -> &WireKey {
        match self {
            Self::Given(wire) => wire,
            Self::Row(wire) => wire,
        }
    }
}

/// One put of the session as its sender hands it (`Session::put_on_links`).
#[derive(Clone, Copy)]
pub(in crate::engine) struct PutOn<'a> {
    /// How its key is named, and by which write filter, if any.
    pub(in crate::engine) named: PutNamed<'a>,
    pub(in crate::engine) payload: &'a [u8],
    pub(in crate::engine) by: PutBy<'a>,
    /// The buffer the payload lies in, which each link whose peer reads it is sent the descriptor
    /// of.
    pub(in crate::engine) shm: InShm<'a>,
    /// Where the put's caller hands the session's own subscribers its buffer of shared memory, which
    /// it can once nothing borrows it for the links any more (`Session::publish_shm_on_wire_all`):
    /// what `Session::put_once` leaves there when that leg is owed. `None` for a put that hands its
    /// bytes to them itself.
    #[cfg(all(feature = "transport-shm", feature = "local-subscriber"))]
    pub(in crate::engine) own: Option<&'a core::cell::Cell<Option<AtLinks>>>,
}

/// What a put whose own leg is owed came to at the links.
#[cfg(all(feature = "transport-shm", feature = "local-subscriber"))]
pub(in crate::engine) struct AtLinks {
    sent: usize,
    /// Whether the put may be dropped, so its own leg goes on from its one wait.
    #[cfg(wz_session_turns)]
    droppable: bool,
    /// What the put is told where no subscriber of the session took it either.
    unsent: Option<FanoutError>,
}

impl<'a> PutOn<'a> {
    /// The put's one wait for its links' room, which every pass of its legs spends.
    #[cfg(all(any(wz_send_waits, wz_send_legs), not(wz_one_link)))]
    #[inline(always)]
    pub(in crate::engine) fn wait(&self, droppable: bool) -> SendWait {
        let wait = SendWait::of(droppable);
        #[cfg(not(wz_send_lock))]
        let wait = wait.carrying(self.carries());
        #[cfg(wz_beats_wait)]
        let wait = wait.restating(self.restates());
        wait
    }

    /// Whether the put restates the present, as it says itself.
    #[cfg(wz_beats_wait)]
    #[inline(always)]
    pub(in crate::engine) fn restates(&self) -> bool {
        matches!(self.by, PutBy::Options(opts) if opts.restates)
    }

    /// The bytes the put carries, its payload and its attachment.
    #[cfg(not(any(wz_send_lock, wz_one_link)))]
    pub(in crate::engine) fn carries(&self) -> usize {
        let attachment = match self.by {
            PutBy::Options(opts) => opts.attachment,
            PutBy::Bare(..) => self.by.body().and_then(|body| body.attachment),
            PutBy::Plain(_) => None,
        };
        self.payload
            .len()
            .saturating_add(attachment.map_or(0, <[u8]>::len))
    }

    /// The caller's report of the put's sends, link by link, to be noted as the put is decided and
    /// sent by the legs it is kept by (`ReportedLegs::new`); `None` for a plain put and for options
    /// that state none.
    #[cfg(wz_write_reports)]
    pub(in crate::engine) fn asks_report(
        &self,
    ) -> Option<wz_session_core::link_report::ReportRef<'a>> {
        match self.by {
            PutBy::Options(opts) => opts.link_report,
            #[cfg(wz_kept_reports)]
            PutBy::Bare(_, own) => own.asks.and_then(|asks| asks.link_report()),
            #[cfg(not(wz_kept_reports))]
            PutBy::Bare(..) => None,
            PutBy::Plain(_) => None,
        }
    }

    /// The write filter of the publisher whose put this is; `None` for a publish no publisher
    /// made, which no filter holds back.
    pub(in crate::engine) fn filter(&self) -> Option<FilterId> {
        match self.named {
            PutNamed::Given { .. } => None,
            PutNamed::Row(filter) => Some(filter),
        }
    }

    /// The write filter by which a run that stands for a link tells the puts that go there alone
    /// (`LinkRun::puts`): none of a put left to the nodes, which is for the links none of them stands
    /// for, whichever run it is made in.
    #[cfg(feature = "replay-cache")]
    fn link_runs_filter(&self) -> Option<FilterId> {
        #[cfg(wz_owes_answers)]
        if self.left_by().is_some() {
            return None;
        }
        self.filter()
    }

    /// What the put passes over the links by that nodes keep it for: the put it is where it is left to
    /// them (`WriteAsks::left_to_nodes`), `None` for every other put, which goes to those links as to
    /// any.
    #[cfg(all(feature = "replay-cache", wz_owes_answers))]
    pub(in crate::engine) fn left_by(&self) -> Option<wz_capi_port::LeftPut> {
        match self.by {
            PutBy::Options(opts) => opts.left_to_nodes,
            PutBy::Bare(_, own) => own.asks.and_then(|asks| asks.left_to_nodes()),
            PutBy::Plain(_) => None,
        }
    }

    /// The links the put may be sent on: the set its options state, every link for a plain put,
    /// which states none.
    pub(in crate::engine) fn links(&self) -> RowLinks {
        match self.by {
            PutBy::Options(opts) => link_sets::of_set(statements::of_publish(opts)),
            PutBy::Plain(_) | PutBy::Bare(..) => RowLinks::ANY,
        }
    }

    /// The faces and groups the put goes to, `links`, `matching` and `node`, its filter's row's
    /// node, as its caller read them: of a put addressed to one node, by its options or by its
    /// filter's row, that node's face alone.
    pub(in crate::engine) fn reach<'k>(
        &self,
        links: RowLinks,
        matching: Option<FilterMatch<'k>>,
        node: Option<SessionZid>,
    ) -> Reach<'k>
    where
        'a: 'k,
    {
        let reach = Reach::new(links, matching).of_row(node);
        match self.by {
            PutBy::Options(opts) => reach.of_publish(opts),
            #[cfg(wz_kept_lists)]
            PutBy::Bare(_, own) => match own.asks.and_then(|asks| asks.nodes()) {
                Some(nodes) => reach.to_nodes(nodes),
                None => reach,
            },
            #[cfg(not(wz_kept_lists))]
            PutBy::Bare(..) => reach,
            PutBy::Plain(_) => reach,
        }
    }

    /// Where the put says it may go: `None` for a bare put of its filter's entity, which goes where
    /// the entity does.
    #[inline(always)]
    pub(in crate::engine) fn destination(&self) -> Option<Locality> {
        match self.by {
            PutBy::Options(opts) => Some(opts.allowed_destination),
            PutBy::Plain(params) => Some(params.destination),
            PutBy::Bare(..) => None,
        }
    }

    /// The record of this put, which its take decided to send on `key` from `facts` to the faces
    /// `matching` asks (`Session::put_match`): `planned` the
    /// plan that names its key while it stands, and `plans` whether it plans its way
    /// (`Session::decide_put`). It is made in `record`, where every leg reads it.
    #[inline(always)]
    pub(in crate::engine) fn decided<'t>(
        &self,
        record: &'t mut Option<Publication<'a>>,
        key: PutKey<'a>,
        matching: Option<FilterMatch<'a>>,
        facts: PutFacts<'a>,
        planned: Option<wz_session_core::session_tables::PlannedPut<'a>>,
        plans: bool,
    ) -> Decided<'a, 't> {
        let (kind, meta, send) = match facts {
            // A plain put carries its QoS and, of a publication's, what its body brings, and rides
            // as its facts say, whether its plan writes it or its key is named.
            PutFacts::Plain(params) => (
                self.by.body().map_or(SampleKind::Put, |body| body.kind),
                plain_metadata(self.by.body(), params.qos),
                params.send,
            ),
            PutFacts::Options(opts) => {
                let meta = opts.push_metadata();
                let send = wz_session_core::session_actions::SendAs {
                    reliable: opts.reliable_bool(),
                    express: meta.is_express(),
                    priority: opts.priority_band(),
                };
                (opts.kind, meta, send)
            }
        };
        // A planned put names no set and no node: it reaches every face, as its plan was made for,
        // a filter addressed to a node or limited to a set keeping no plan.
        let reach = match planned {
            Some(_) => self.reach(self.links(), None, None),
            None => key.reach_of(self.reach(
                statements::of_put(self.links(), key.links),
                matching,
                key.node,
            )),
        };
        Decided {
            put: record.insert(Publication {
                keyexpr: key.keyexpr,
                wire: key.wire,
                body: PutBody {
                    payload: self.payload,
                    kind,
                    meta,
                    send,
                    shm: self.shm,
                    #[cfg(not(wz_face_places))]
                    reach,
                },
            }),
            #[cfg(not(wz_prepared_puts))]
            planned,
            plans,
            #[cfg(wz_face_places)]
            reach,
        }
    }
}

/// What the first leg of a put that held the session answered of it ([`Asked`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::engine) enum Answer<'p> {
    /// Sent, on this key, as that take read it (its caller's, or its write filter's row's): the
    /// legs after it send it too, and ask nothing again, and the session's own subscribers are
    /// handed it on that key.
    Through(&'p str),
    /// Of an entity the tables hold no more, which nothing names the key of
    /// (`FanoutError::EntityGone`): nothing is sent.
    Gone,
    /// Not plain on this node (`FilteredPut::NotPlain`): nothing is sent, and the caller takes
    /// the general publish.
    NotPlain,
    /// Dropped before any take could ask its filter or name its key (`Session::dropped_answer`):
    /// answered as its drop, and handed to none of the session's own subscribers.
    #[cfg(not(wz_one_link))]
    Dropped,
    /// Addressed to a set of nodes one of which no face it may use reached when its take decided
    /// it, or to a list of which none was
    /// (`wz_session_core::peer_target::Target::unreached`): sent to no face and handed to none
    /// of the session's own subscribers, answered as `StatementNotHonoured::NodesUnreached`.
    #[cfg(feature = "publish-targets")]
    NodesUnreached,
    /// Made while the session held no transport (`Session::has_transport`), under
    /// `send-without-link = refuse`: sent to no link and handed to none of the session's own
    /// subscribers, as zenoh-pico delivers locally only a put its transport took, and answered
    /// as the link lost (`FanoutError::LinkLost`).
    Unlinked,
    /// Made inside a call the session's links make into the program (`Session::shut`): sent to no
    /// link and handed to none of the session's own subscribers, answered as no room for it.
    #[cfg(feature = "app-transport")]
    InCall,
    /// Not as its take decided it: nothing of the put is any peer's, and it is made again, to be
    /// decided as the session stands now. Begun while the session's own links carried its puts and
    /// decided once a router speaks for it on its faces (`Session::become_node`), which then sends
    /// it; or every link its take found was lost before one took it (`Session::unless_lost`).
    #[cfg(any(feature = "router", wz_puts_let_go))]
    Again,
    /// Made on a session closed by then: sent to no link and handed to none of the session's own
    /// subscribers, answered as `Session::closed_put` says.
    Closed,
}

/// What a put's first leg that held the session answered (`Session::decide_put`): the key it
/// went on, or that it went nowhere, so the legs after it send as that one was answered and none
/// takes the session for an answer of its own. Whether its filter holds it back, and whether a
/// plain put is plain on this node, its filter's word said before any leg
/// (`Session::way_of`), as zenoh-pico's put reads its filter once before it writes
/// (`vendor/zenoh-pico/src/api/api.c` @ `!_z_write_filter_active(&pub->_filter)`). Where each
/// face's leg is sent apart, the one take of the faces decides a put whole and hands its answer
/// back (`Session::put_on_faces`), so no leg asks.
#[cfg(not(any(wz_face_places, wz_send_lock, wz_one_link)))]
pub(in crate::engine) struct Asked<'p> {
    pub(in crate::engine) answer: core::cell::Cell<Option<Answer<'p>>>,
    /// Whether a link the put reaches was up under the take that let it through.
    #[cfg(any(wz_puts_let_go, wz_peer_puts_go_on))]
    found_link: core::cell::Cell<bool>,
}

#[cfg(not(any(wz_face_places, wz_send_lock, wz_one_link)))]
impl<'p> Asked<'p> {
    /// A put no leg answered yet.
    pub(in crate::engine) fn new() -> Self {
        Self {
            answer: core::cell::Cell::new(None),
            #[cfg(any(wz_puts_let_go, wz_peer_puts_go_on))]
            found_link: core::cell::Cell::new(false),
        }
    }

    /// Whether no leg answered yet: the one that holds the session now decides.
    pub(in crate::engine) fn first(&self) -> bool {
        self.answer.get().is_none()
    }

    /// Whether an earlier leg answered that nothing is sent: this leg sends nothing, and takes
    /// nothing to learn it.
    pub(in crate::engine) fn stops(&self) -> bool {
        let answer = self.answer.get();
        #[cfg(feature = "publish-targets")]
        if matches!(answer, Some(Answer::NodesUnreached)) {
            return true;
        }
        #[cfg(feature = "app-transport")]
        if matches!(answer, Some(Answer::InCall)) {
            return true;
        }
        matches!(
            answer,
            Some(
                Answer::Gone
                    | Answer::NotPlain
                    | Answer::Dropped
                    | Answer::Unlinked
                    | Answer::Closed
            )
        )
    }

    /// Answer the put, when no leg did before: a later leg that finds otherwise (its filter's row
    /// gone meanwhile) changes nothing of what the faces before it were sent.
    pub(in crate::engine) fn answer_first(&self, answer: Answer<'p>) {
        if self.first() {
            self.answer.set(Some(answer));
        }
    }

    /// The put is made again where it was let through and a link its take found was lost before one
    /// took it (`Answer::Again`), `lost` being asked of no other.
    #[cfg(wz_puts_let_go)]
    pub(in crate::engine) fn again_if(&self, lost: impl FnOnce() -> bool) {
        if self.found_link.get() && matches!(self.answer.get(), Some(Answer::Through(_))) && lost()
        {
            self.answer.set(Some(Answer::Again));
        }
    }

    /// Whether the put was no link's of its own to drop: a leg answered it dropped, or none it reaches
    /// was up.
    #[cfg(wz_peer_puts_go_on)]
    fn dropped_as_one(&self) -> bool {
        !self.found_link.get() || !matches!(self.answer.get(), Some(Answer::Through(_)))
    }

    /// The put's answer: an earlier leg's, or else `decide`'s, which answers it from here on.
    pub(in crate::engine) fn answer_or(&self, decide: impl FnOnce() -> Answer<'p>) -> Answer<'p> {
        if let Some(answer) = self.answer.get() {
            return answer;
        }
        let answer = decide();
        self.answer_first(answer);
        answer
    }
}

/// How the leg of a put that holds the session sends it (`Session::decide_put`).
// A value of one put's decision, made and read on the sender's stack: clippy weighs what the sent
// variant says of the put's reach as a large difference from an answer.
// Boxing the sent variant would take the heap once per put, which the engine's sends never do.
#[allow(clippy::large_enum_variant)]
pub(in crate::engine) enum PutGoes<'r, 't> {
    /// Sent, as [`Decided`] says: its record made once, whichever way the put rides and whatever
    /// names its key.
    Sent(Decided<'r, 't>),
    /// Not sent, and answered so; a plain put whose destination admits no peer is answered as
    /// sent, to none.
    Unsent(Answer<'r>),
}

/// A put the leg that holds the session sends (`PutGoes::Sent`): its one record, which every leg
/// borrows, and the two facts of the decision no leg reads.
pub(in crate::engine) struct Decided<'r, 't> {
    /// The record, a put's largest value: made in the frame its legs are sent from (`'t`), and moved
    /// nowhere from there.
    pub(in crate::engine) put: &'t mut Publication<'r>,
    /// The plan the put is written from while it stands: its key as the plan names it, no link
    /// asked again. `None` for a put whose key is named in the session's tables; a build that
    /// keeps the put itself (`HeldPuts`) reads no plan.
    #[cfg(not(wz_prepared_puts))]
    pub(in crate::engine) planned: Option<wz_session_core::session_tables::PlannedPut<'r>>,
    /// Whether a bare put of its filter's way found no plan, and plans the way
    /// (`Session::keep_plan`).
    pub(in crate::engine) plans: bool,
    /// The faces and groups the put goes to, which the take that decides it marks where each
    /// face's leg is sent apart (`Session::put_on_faces`), and no record carries.
    #[cfg(wz_face_places)]
    pub(in crate::engine) reach: Reach<'r>,
}

/// What the take of a put whose legs are each sent apart leaves to be done once the session is let
/// go of (`Session::take_put`): all its sends need, and nothing it was decided in. Its record, and the
/// faces and the groups it goes to, lie in the sender's frame (`'t`), and this names them there.
#[cfg(wz_face_places)]
enum LeftToSend<'p, 't> {
    /// Nothing: the put is answered so.
    Settled(Option<Answer<'p>>, Result<usize, FanoutError>),
    /// The put's sends to the groups' rows alone, those named or every one.
    #[cfg(feature = "group")]
    ToGroups(&'t Publication<'p>, Option<&'t filter_scope::GroupPlaces>),
    /// The put's legs to its faces, and to the groups beside them.
    ToFaces(&'t Publication<'p>, FacesToSend<'t>),
}

/// Where a put that goes to faces goes, as its take read it ([`LeftToSend::ToFaces`]).
#[cfg(wz_face_places)]
struct FacesToSend<'t> {
    /// What each face is sent, its key as the session's tables name it to every one.
    leg: LinkLeg<'t>,
    /// The faces, those that are up.
    reached: &'t DroppedOn,
    /// The groups, `None` for every one.
    #[cfg(all(
        feature = "group",
        any(wz_atomic_tx, feature = "multicast-beside-unicast")
    ))]
    groups_to: Option<&'t filter_scope::GroupPlaces>,
    /// Whether the groups are sent the put at all.
    #[cfg(all(feature = "group", feature = "multicast-beside-unicast"))]
    joins_groups: bool,
}

/// What a decided put's record is made from (`PutOn::decided`): the facts of a plain Put, its
/// plan's, its filter's way's or its caller's, or the options of a put that brings them.
#[derive(Clone, Copy)]
pub(in crate::engine) enum PutFacts<'p> {
    Plain(PlainPutParams),
    Options(&'p PublishOptions<'p>),
}

/// What every pass of a put's legs sent with nothing held reads (`Session::legs_unheld`): made
/// once in the frame of the put's passes and lent to each pass and to each face's leg; copied for
/// the passes of the wait alone (`Session::legs_until_room`), which few puts make.
#[cfg(wz_face_places)]
#[derive(Clone, Copy)]
struct UnheldLegs<'l, 'a> {
    leg: Leg<'l, 'a>,
    /// The leg's report, looked up once for all its faces.
    #[cfg(wz_write_reports)]
    report: Option<&'l link_report::ReportedLegs<'l>>,
    reached: &'l DroppedOn,
    wait: &'l SendWait,
    sender: u64,
    droppable: bool,
}

#[cfg(all(wz_face_places, wz_write_reports))]
impl UnheldLegs<'_, '_> {
    /// The face at place `at` took no send of the put, which its report is told as `outcome`.
    // Out of line: a face a put reached holds its link still, but for a few.
    #[cold]
    #[inline(never)]
    fn settles(&self, at: usize, outcome: link_report::LinkOutcome) {
        if let Some(report) = self.report {
            report.settle(at, outcome);
        }
    }
}

/// The leg a pass of a put sends each face it walks (`Session::unheld_pass`): the put's legs, how
/// they are sent and the passes before it, each face found with no room put in the set the walk
/// lends it. Sent in the pass's own frame (`Session::leg_on_link`), where a closure's call would
/// be left out of line.
#[cfg(wz_face_places)]
struct PassLeg<
    'p,
    'l,
    'a,
    L: CoopLinks + 'static,
    C: ClockSource + Clone + 'static,
    Abi: EngineCallbacks,
> {
    session: &'p Session<L, C, Abi>,
    legs: &'p UnheldLegs<'l, 'a>,
    how: FaceSend,
    again: Option<&'p Again>,
}

#[cfg(wz_face_places)]
impl<L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks>
    direct::FaceLeg<C, SinkOf<L>, DroppedOn> for PassLeg<'_, '_, '_, L, C, Abi>
{
    #[inline(always)]
    fn send(&mut self, tx: LinkTxOf<'_, C, L>, no_room: &mut DroppedOn) -> Option<FanoutError> {
        self.session
            .leg_on_link(self.legs, self.how, self.again, tx, no_room)
    }

    #[cfg(wz_lays_puts)]
    #[inline(always)]
    fn lays_at(&mut self, at: usize) -> Result<(), direct::LegUnplaced> {
        self.session.lay_put(self.legs, at)
    }

    #[cfg(wz_lays_puts)]
    fn has_begun(&self) -> bool {
        self.legs.wait.has_begun()
    }

    // Inlined, as the two after it are: what they call is out of line by itself, and a call handed
    // the leg would have every pass write it to the frame.
    #[cfg(wz_write_reports)]
    #[inline(always)]
    fn no_link(&mut self, at: usize) {
        self.legs.settles(at, link_report::LinkOutcome::Aborted);
    }

    #[cfg(any(wz_write_reports, wz_beats_wait))]
    #[inline(always)]
    fn dropped_at(&mut self, at: usize) {
        #[cfg(wz_write_reports)]
        self.legs.settles(at, link_report::LinkOutcome::Dropped);
        #[cfg(wz_beats_wait)]
        if self.legs.wait.restates() {
            self.session.beat_dropped_at(at);
        }
    }

    #[cfg(wz_drops_whole)]
    #[inline(always)]
    fn dropped_as_one(&mut self) {
        self.session.drop_as_one(self.legs);
    }
}

/// The offer a pass of a put that states an admission retry makes each face it walks
/// (`Session::retry_on_faces`): what each link made of it is noted in `passes`, a face that had no room
/// put in the set the walk lends it, the faces the next pass offers the leg to, and what the last leg
/// that failed came to in `outcome`, a drop told on a face (`FanoutError::HeldConduit`) only where no
/// other failed.
#[cfg(all(feature = "admission-retry", wz_face_places, feature = "listen"))]
struct OfferedLeg<'p, 'a> {
    leg: &'p LinkLeg<'a>,
    wait: &'p SendWait,
    ask: EgressAsk,
    passes: &'p mut RetryPasses,
    outcome: Result<usize, FanoutError>,
}

#[cfg(all(feature = "admission-retry", wz_face_places, feature = "listen"))]
impl OfferedLeg<'_, '_> {
    /// A leg failed with `error`: a face's failure outweighs a drop told on another face, which is that
    /// face's alone.
    fn failed_with(&mut self, error: FanoutError) {
        if error != FanoutError::HeldConduit || self.outcome.is_ok() {
            self.outcome = Err(error);
        }
    }
}

#[cfg(all(feature = "admission-retry", wz_face_places, feature = "listen"))]
impl<C: ClockSource + 'static, D: ?Sized + DynSink> direct::FaceLeg<C, D, DroppedOn>
    for OfferedLeg<'_, '_>
{
    fn send(
        &mut self,
        tx: direct::FaceTx<'_, C, D>,
        no_room: &mut DroppedOn,
    ) -> Option<FanoutError> {
        let at = tx.leg_place().unwrap_or(0);
        let (sent, made) = match tx.alone_wire() {
            Some(alone) => {
                let (sent, made) = self.leg.offer_to(&alone.actions, self.ask);
                if made == Some(Offered::Took) {
                    self.wait.answered(LegFate::Took, None, || None);
                }
                #[cfg(feature = "link-facts")]
                if made.is_none() {
                    self.wait.met();
                }
                self.wait.failed_on(sent.err());
                (sent, made)
            }
            None => (Ok(0), None),
        };
        #[cfg(all(wz_write_reports, feature = "publish-reached-targets"))]
        self.leg.settle_offer(at, made, sent.err());
        if let Some(made) = made {
            self.passes.note(made);
            if made == Offered::NoRoom {
                no_room.insert(at);
            }
        }
        if let Err(error) = sent {
            self.failed_with(error);
        }
        None
    }

    #[cfg(all(wz_write_reports, feature = "publish-reached-targets"))]
    fn no_link(&mut self, at: usize) {
        if let Some(report) = self.leg.report {
            report.settle(at, link_report::LinkOutcome::Aborted);
        }
    }

    /// Dropped behind another holder of its place, on a link that stands.
    fn dropped_at(&mut self, at: usize) {
        if self.ask == EgressAsk::Qos {
            self.wait.settled();
        }
        #[cfg(not(all(wz_write_reports, feature = "publish-reached-targets")))]
        let _ = at;
        #[cfg(all(wz_write_reports, feature = "publish-reached-targets"))]
        if let Some(report) = self.leg.report {
            report.settle(at, link_report::LinkOutcome::Dropped);
        }
    }
}

/// One put as each of the session's links is sent it ([`Session::send_on_links`]): the key as
/// the session's tables name it, and how it rides.
#[repr(C)]
pub(in crate::engine) struct LinkLeg<'a> {
    /// The caller's report of the put's sends, link by link, which each face's send of the leg
    /// settles by the face's place (`ReportedLegs::settle_on`); `None` for a put that states none.
    /// First, as in a kept put (`KeptBeside::report`): a leg's is read without asking which it is.
    #[cfg(wz_write_reports)]
    pub(in crate::engine) report: Option<&'a link_report::ReportedLegs<'a>>,
    /// What the put sends, the one record every leg of it borrows.
    pub(in crate::engine) put: &'a PutBody<'a>,
    pub(in crate::engine) named: NamedKey<'a>,
    /// Whether every link names the key as `named` does, by the head's declaration alone, which
    /// a put's plan found standing (`Session::put_leg`): no link is
    /// asked how it names the key.
    pub(in crate::engine) planned: bool,
}

/// What the take of a put hands the send of it to every face (`Session::fan_out_unheld`), read under
/// the session's lock with the put decided.
#[cfg(not(any(wz_face_places, wz_send_lock, wz_dial_alone)))]
pub(in crate::engine) struct TakenLeg<'l, 'p> {
    /// The leg the take made, which the first pass sends; `None` for an empty key.
    leg: Option<LinkLeg<'p>>,
    /// The bare put that plans its way as the leg is sent.
    plan: Option<&'l PutOn<'l>>,
    /// The faces the put goes to, where those are not all it reaches (`Session::put_goes_to`).
    #[cfg(wz_put_narrows)]
    to: Option<&'l DroppedOn>,
}

/// What a put that states an admission retry is offered to its links by, on every pass of it
/// (`Session::retry_on_links`): read once, with the put decided.
#[cfg(all(feature = "admission-retry", feature = "listen", not(wz_face_places)))]
pub(in crate::engine) struct Retried<'r> {
    /// The passes it states.
    retry: AdmissionRetry,
    /// The faces the put goes to, where those are not all it reaches (`Session::put_goes_to`).
    #[cfg(wz_put_narrows)]
    to: Option<&'r DroppedOn>,
    /// Whether the put goes on past a face that failed, as one sent to a list of nodes does.
    #[cfg(feature = "publish-reached-targets")]
    listed: bool,
    /// The put's report, which the first pass notes its faces in.
    #[cfg(all(wz_write_reports, feature = "publish-reached-targets"))]
    reported: Option<&'r link_report::ReportedLegs<'r>>,
    /// A build whose retried put states its passes alone borrows nothing.
    #[cfg(not(any(
        wz_put_narrows,
        all(wz_write_reports, feature = "publish-reached-targets")
    )))]
    borrows: core::marker::PhantomData<&'r ()>,
}

/// A leg holds the put by reference, its key and its report by reference, and nothing of the put
/// by value.
const _: () = assert!(
    core::mem::size_of::<LinkLeg<'static>>()
        <= core::mem::size_of::<NamedKey<'static>>()
            + (if cfg!(wz_write_reports) { 3 } else { 2 }) * core::mem::size_of::<usize>()
);

/// What a leg answers its walk fits in a register, so it is handed back by value through every body
/// between the send and the put's door and never written to a frame on the way.
#[cfg(wz_face_places)]
const _: () = assert!(
    core::mem::size_of::<(Option<FanoutError>, LegFate)>() <= core::mem::size_of::<usize>()
);

#[cfg(all(wz_atomic_tx, feature = "group"))]
impl<'p> LinkLeg<'p> {
    /// The leg as a group is sent it, `put` in place of what the leg sends, its key as `names`
    /// names it to the group (`GroupTx::leg_key`).
    #[cfg(all(wz_atomic_tx, feature = "group"))]
    pub(in crate::engine) fn to_group(
        &self,
        put: &'p PutBody<'p>,
        names: impl FnOnce(NamedKey<'p>) -> NamedKey<'p>,
    ) -> LinkLeg<'p> {
        LinkLeg {
            put,
            named: names(self.named),
            planned: true,
            #[cfg(wz_write_reports)]
            report: None,
        }
    }
}

/// [`PutOn::left_by`] of a write asked of its entity's plan.
#[cfg(all(wz_prepared_puts, feature = "replay-cache"))]
fn kept_left_by(own: &KeptOwn<'_>) -> Option<wz_capi_port::LeftPut> {
    own.asks.and_then(|asks| asks.left_to_nodes())
}

/// What the legs of a kept put read beside it (`KeptPut::beside`): its caller's report of its
/// sends, as `LinkLeg::report`.
#[cfg(all(wz_prepared_puts, wz_write_reports))]
type KeptReport<'l> = Option<&'l link_report::ReportedLegs<'l>>;
#[cfg(all(wz_prepared_puts, not(wz_write_reports), not(wz_keeps_puts)))]
type KeptReport<'l> = core::marker::PhantomData<&'l ()>;

/// [`KeptReport`], and the whole text of the put's key, which a leg kept for the end of a link's
/// declarations is written under (`Session::keep_put`): the head names its key by an id alone.
#[cfg(wz_keeps_puts)]
#[derive(Clone, Copy)]
#[repr(C)]
pub(in crate::engine) struct KeptBeside<'l> {
    #[cfg(wz_write_reports)]
    report: KeptReport<'l>,
    text: &'l str,
}
#[cfg(all(wz_prepared_puts, not(wz_keeps_puts)))]
type KeptBeside<'l> = KeptReport<'l>;

/// Both legs hold their report at one place.
#[cfg(all(wz_keeps_puts, wz_write_reports))]
const _: () = assert!(
    core::mem::offset_of!(LinkLeg<'static>, report) == 0
        && core::mem::offset_of!(KeptPut<'static, KeptBeside<'static>>, beside) == 0
        && core::mem::offset_of!(KeptBeside<'static>, report) == 0
);

/// The leg each face of a put is sent: a take's, which each link writes as its parts say, or a
/// kept put's, the one message made of what its take kept.
#[derive(Clone, Copy)]
pub(in crate::engine) enum Leg<'l, 'a> {
    Taken(&'l LinkLeg<'a>),
    #[cfg(wz_prepared_puts)]
    Kept(&'l KeptPut<'a, KeptBeside<'l>>),
}

/// A leg is handed down in two registers.
const _: () =
    assert!(core::mem::size_of::<Leg<'static, 'static>>() <= 2 * core::mem::size_of::<usize>());

impl PutBody<'_> {
    /// Whether the put is block-first: one of its priority waits for a link's room with its caller
    /// gone on (`SendWait::goes_first`).
    #[cfg(all(wz_link_pipeline, wz_send_waits, not(wz_dial_alone)))]
    #[inline(always)]
    fn block_first(&self) -> bool {
        (self.meta.qos).is_some_and(|qos| {
            qos.congestion() == wz_session_core::qos::CongestionControl::BlockFirst
        })
    }
}

impl<'l, 'a> Leg<'l, 'a> {
    /// Whether the put is block-first ([`PutBody::block_first`]).
    #[cfg(all(wz_link_pipeline, wz_send_waits, any(wz_face_places, wz_send_lock)))]
    #[inline(always)]
    fn block_first(self) -> bool {
        match self {
            Self::Taken(leg) => leg.put.block_first(),
            #[cfg(wz_prepared_puts)]
            Self::Kept(put) => put.block_first(),
        }
    }

    /// Send the leg over the link of `actions`, as `how` says it is sent
    /// ([`Session::send_on_links`]), under the name `sender` where it names one
    /// (`Session::chain_sender`); one that names none is made under the name its caller set,
    /// if any.
    // Inlined where each face keeps its place: a leg is sent there from the pass alone
    // (`Session::send_alone`), so the pass is the link half's one frame.
    #[cfg_attr(wz_face_places, inline(always))]
    pub(in crate::engine) fn send_to<C: ClockSource + 'static, D: ?Sized + DynSink>(
        self,
        actions: &LinkActions<C, D>,
        how: FaceSend,
        sender: u64,
    ) -> LegSent {
        // One send in either case: two would each inline the whole of it.
        let named = (sender != 0).then(|| actions.set_chain_sender(sender));
        // One that comes back is refused where it would be dropped, and its chain kept.
        #[cfg(feature = "replay-cache")]
        let drops = crate::engine::room_wait::names_one_back(sender)
            .then(|| actions.set_drops_for_room(false));
        let sent = match self {
            Self::Taken(leg) => leg.send_as(actions, how),
            // The one message every leg of a kept put hands its link, written from the head as its
            // take kept it.
            #[cfg(wz_prepared_puts)]
            Self::Kept(put) => {
                let sent = actions.send_kept(put, push_ask(how));
                // A kept head is one every link writes, so none hands the put back.
                debug_assert!(sent.is_some(), "a link hands back a head it kept");
                let sent = sent.map_or(LegSent::of(None, LegFate::TookNothing), |sent| {
                    leg_sent(actions, sent, counts_refused_itself(how))
                });
                #[cfg(test)]
                let sent = LegSent {
                    planned: sent.fate == LegFate::Took,
                    ..sent
                };
                sent
            }
        };
        #[cfg(feature = "replay-cache")]
        if let Some(drops) = drops {
            actions.set_drops_for_room(drops);
        }
        if let Some(named) = named {
            actions.set_chain_sender(named);
        }
        sent
    }

    /// The report the leg settles its faces in, `None` for a put that states none.
    #[cfg(wz_write_reports)]
    #[inline(always)]
    fn report(self) -> Option<&'l link_report::ReportedLegs<'l>> {
        match self {
            Self::Taken(leg) => leg.report,
            #[cfg(wz_keeps_puts)]
            Self::Kept(put) => put.beside.report,
            #[cfg(all(wz_prepared_puts, not(wz_keeps_puts)))]
            Self::Kept(put) => put.beside,
        }
    }

    /// The leg written as a link would be sent it, its key named whole, into the bytes `room` hands
    /// (`session_actions::write_put`): `None` where there are none, and where the build writes no
    /// publication of its form.
    #[cfg(wz_put_rings)]
    pub(in crate::engine) fn write_whole<'o>(
        self,
        room: impl FnOnce(usize) -> Option<&'o mut [u8]>,
    ) -> Option<wz_session_core::session_actions::WrittenPut> {
        match self {
            Self::Taken(leg) => {
                let parts = wz_session_core::session_actions::PushParts {
                    kind: leg.put.kind,
                    value: RunRef::of(leg.put.payload),
                    meta: &leg.put.meta,
                };
                wz_session_core::session_actions::write_put(leg.named, parts, leg.put.send, room)
            }
            Self::Kept(put) => {
                wz_session_core::session_actions::write_kept_put(put.beside.text, put, room)
            }
        }
    }

    /// The priority the leg rides at.
    #[cfg(wz_put_rings)]
    fn priority(self) -> wz_session_core::qos::Priority {
        match self {
            Self::Taken(leg) => leg.put.send.priority,
            Self::Kept(put) => put.priority(),
        }
    }

    /// The put passes by the face at place `at`, a new gateway's: an older one carries it, and
    /// nothing is sent there.
    #[cfg(all(feature = "gossip", any(wz_face_places, wz_send_lock)))]
    fn passed_by(self, at: usize) {
        #[cfg(wz_write_reports)]
        if let Some(report) = self.report() {
            report.settle(at, link_report::LinkOutcome::NoRoute);
        }
        #[cfg(not(wz_write_reports))]
        let _ = at;
    }
}

#[cfg(wz_send_lock)]
impl<C: ClockSource + 'static, D: ?Sized + DynSink> LegAfterTake<C, D> for Leg<'_, '_> {
    #[cfg(not(wz_write_reports))]
    fn send_on(
        &self,
        _at: usize,
        actions: &LinkActions<C, D>,
        how: FaceSend,
        sender: u64,
    ) -> LegSent {
        self.send_to(actions, how, sender)
    }

    /// Sent, and settled in the put's report by the face's place where it states one.
    #[cfg(wz_write_reports)]
    fn send_on(
        &self,
        at: usize,
        actions: &LinkActions<C, D>,
        how: FaceSend,
        sender: u64,
    ) -> LegSent {
        // A drop before this send was another send's.
        if self.report().is_some() {
            let _ = actions.take_untold_drop();
        }
        let sent = self.send_to(actions, how, sender);
        if let Some(report) = self.report() {
            report.settle_on(at, sent.fate, sent.failed, actions);
        }
        sent
    }

    #[cfg(wz_write_reports)]
    fn on_no_link(&self, at: usize) {
        if let Some(report) = self.report() {
            report.settle(at, link_report::LinkOutcome::Aborted);
        }
    }

    #[cfg(all(wz_write_reports, wz_send_waits))]
    fn left_waiting(&self, on: &DroppedOn, given_up: bool) {
        if let Some(report) = self.report() {
            report.left_waiting(on, given_up);
        }
    }
}

#[cfg(wz_write_reports)]
impl link_report::ReportedLegs<'_> {
    /// Settle the face at place `at` in the put's report as what the link of `actions` made of
    /// its send, which came to `fate` and answered `outcome`: a send whose link's sends are closed
    /// once it returns was cut off by the link's end (`link_report::LinkOutcome::Aborted`), as a
    /// get's leg is read, and any other as [`Self::settle_fate`]. The
    /// send found them open, or it took nothing; so the link ended within the call that sent the
    /// put, whether it took nothing of it or took it into a batch its end then dropped or left
    /// unwritten, and its reaching the peer is not known. One whose own wait for room was spent is
    /// dropped though the link ends for it (`link_report::of_closed`), and so is one its queue profile
    /// tells no caller of, whatever it answered: its caller forgot the drops before the send
    /// (`SessionLinkActions::take_untold_drop`). A send left to wait for room is not settled here.
    // Out of line: few puts state a report, and each send of a leg would hold a copy of this.
    #[cold]
    #[inline(never)]
    pub(in crate::engine) fn settle_on<C: ClockSource + 'static, D: ?Sized + DynSink>(
        &self,
        at: usize,
        fate: LegFate,
        failed: Option<FanoutError>,
        actions: &LinkActions<C, D>,
    ) {
        if actions.take_untold_drop() {
            self.settle(at, link_report::LinkOutcome::Dropped);
        } else if !matches!(
            (fate, failed),
            (LegFate::NoRoom, _) | (_, Some(FanoutError::Expired))
        ) && !actions.sends_open()
        {
            self.settle(at, link_report::of_closed(actions, fate == LegFate::Took));
        } else {
            self.settle_fate(at, fate, failed);
        }
    }

    /// Settle the face at place `at` in the put's report as what its link made of the send
    /// (`fate`) and what the send answered the put (`outcome`) say. A send its link had no room
    /// for settles nothing: its pass waits for that room, and the face stays noted as dropped
    /// should the wait be spent.
    fn settle_fate(&self, at: usize, fate: LegFate, failed: Option<FanoutError>) {
        if fate != LegFate::NoRoom {
            self.settle(at, link_report::of_leg(fate == LegFate::Took, failed));
        }
    }
}

impl LinkLeg<'_> {
    /// Settle the face at place `at` in the put's report as what its link made of an offer
    /// (`Self::offer_to`), `offered` and what it answered the put: an offer its link had no room
    /// for leaves the face noted as dropped, which a further pass may settle.
    #[cfg(all(
        wz_write_reports,
        feature = "publish-reached-targets",
        feature = "admission-retry",
        feature = "listen"
    ))]
    fn settle_offer(&self, at: usize, offered: Option<Offered>, failed: Option<FanoutError>) {
        let fate = match offered {
            Some(Offered::Took) => LegFate::Took,
            Some(Offered::NoRoom) => LegFate::NoRoom,
            None => LegFate::TookNothing,
        };
        if let Some(report) = self.report {
            report.settle_fate(at, fate, failed);
        }
    }

    /// The key the link of `actions` names the put by and the parts its Push is written from.
    /// Each link names the key as its own key-wire form says; a planned put's key was named on
    /// every link when it was planned. Which form the link writes the Push in (as a plain Put, as a
    /// publication with its fields) is its session's to read from the parts, into the slot its link
    /// lends, unless the session or the build leaves it to the owned send.
    pub(in crate::engine) fn push_on<'k, C: ClockSource + 'static, D: ?Sized + DynSink>(
        &'k self,
        actions: &LinkActions<C, D>,
    ) -> (
        NamedKey<'k>,
        wz_session_core::session_actions::PushParts<'k>,
    ) {
        let key = if self.planned {
            self.named
        } else {
            put_key_on_link(actions, self.named)
        };
        let parts = wz_session_core::session_actions::PushParts {
            kind: self.put.kind,
            value: wz_session_core::byte_run::RunRef::of(self.put.payload),
            meta: &self.put.meta,
        };
        (key, parts)
    }

    /// Offer the put to the link of `actions` without waiting for room of any kind
    /// (`SessionLinkActions::offer_push_qos`), a pass of a put that states an admission retry
    /// (`Session::retry_on_faces`): what the send means for the publish ([`leg_failure`]) and
    /// what the link made of the offer, `None` for a link that failed or refused it. A put the
    /// link does not take from its parts is offered as the owned message the put's own send would
    /// send ([`Self::offer_owned`]). A chain of fragments longer than the link's queue, which no
    /// send that may not wait begins, is refused on the link ([`FanoutError::RetriedChain`]):
    /// sending it as the put's own send would wait for room, the wait the retry replaces. The
    /// link's egress gate is asked as `ask` says: whether the put leaves on its first pass, and
    /// on a later one, which offers it only to a link that admitted it and had no room, its QoS
    /// alone.
    #[cfg(all(feature = "admission-retry", feature = "listen"))]
    pub(in crate::engine) fn offer_to<C: ClockSource + 'static, D: ?Sized + DynSink>(
        &self,
        actions: &LinkActions<C, D>,
        ask: EgressAsk,
    ) -> (Result<usize, FanoutError>, Option<Offered>) {
        #[cfg(feature = "transport-shm")]
        if let Some(offered) = self
            .put
            .shm
            .and_then(|buffer| self.offer_shm(actions, buffer, ask))
        {
            return offered;
        }
        let (key, parts) = self.push_on(actions);
        match actions.offer_push_qos(key, parts, self.put.send, ask) {
            Some(sent) => offered(actions, sent),
            None => self.offer_owned(actions, key, ask),
        }
    }

    /// [`Self::offer_to`] for a put its link does not take from its parts (a kind or metadata a
    /// build without the lent publication writes only as the owned message, a session that
    /// rewrites the keys it originates): the owned message offered without waiting
    /// (`SessionLinkActions::send_owned_put`), each pass building it again: the
    /// message is not kept past an offer the link had no room for.
    #[cfg(all(feature = "admission-retry", feature = "listen"))]
    pub(in crate::engine) fn offer_owned<C: ClockSource + 'static, D: ?Sized + DynSink>(
        &self,
        actions: &LinkActions<C, D>,
        key: NamedKey<'_>,
        ask: EgressAsk,
    ) -> (Result<usize, FanoutError>, Option<Offered>) {
        let sent = (self.owned_push(actions, key))
            .and_then(|msg| self.send_owned(actions, &msg, PushAsk::Offer(ask)));
        match sent {
            Ok(sent) => offered(actions, sent),
            Err(refused) => (Err(refused), None),
        }
    }

    /// `msg`, the owned Push of the put (`Self::owned_push`, `Self::shm_push`), asked of the link
    /// of `actions` as `how` says, as the put's parts are (`SessionLinkActions::send_put`): what the
    /// link answered. Refused for a message that is no Push, which no put builds.
    pub(in crate::engine) fn send_owned<C: ClockSource + 'static, D: ?Sized + DynSink>(
        &self,
        actions: &LinkActions<C, D>,
        msg: &NetworkMessage,
        how: PushAsk,
    ) -> Result<Result<Probed, SendWireError>, FanoutError> {
        match msg {
            NetworkMessage::Push(push) => Ok(actions.send_owned_put(push, self.put.send, how)),
            _ => Err(FanoutError::ExceedsCapacity),
        }
    }

    /// The owned Push of the put on `key`, the message the link of `actions` is sent where it
    /// does not take the put from its parts, under the session's routing namespace, which the
    /// owned send does not apply (`SessionLinkActions::namespace_egress`). A build none of whose
    /// sends declines the parts links no owned builder, and answers the refusal of a put no face
    /// could carry.
    pub(in crate::engine) fn owned_push<C: ClockSource + 'static, D: ?Sized + DynSink>(
        &self,
        actions: &LinkActions<C, D>,
        key: NamedKey<'_>,
    ) -> Result<NetworkMessage, FanoutError> {
        if !lent_push::LENT_PUBLICATION_MAY_DECLINE {
            return Err(FanoutError::ExceedsCapacity);
        }
        let PutBody {
            payload,
            kind,
            ref meta,
            ..
        } = *self.put;
        let suffix = key.wire().suffix();
        let push = match (kind, key.wire().id()) {
            (SampleKind::Put, 0) => {
                push_build::build_push_literal_with_meta(key.text(), payload, meta)
            }
            (SampleKind::Del, 0) => push_build::build_push_del_literal_with_meta(key.text(), meta),
            (SampleKind::Put, mapping_id) => {
                push_build::build_push_aliased_with_meta(mapping_id, suffix, payload, meta)
            }
            (SampleKind::Del, mapping_id) => {
                push_build::build_push_del_aliased_with_meta(mapping_id, suffix, meta)
            }
        };
        let msg = push
            .map(|push| NetworkMessage::Push(Box::new(push)))
            .map_err(|_| FanoutError::ExceedsCapacity)?;
        // A key the namespace would take past the protocol's bound is a put no face could carry.
        #[cfg(feature = "routing-namespace")]
        let msg = {
            let mut msg = msg;
            actions
                .namespace_egress(&mut msg)
                .map_err(|_| FanoutError::ExceedsCapacity)?;
            msg
        };
        #[cfg(not(feature = "routing-namespace"))]
        let _ = actions;
        Ok(msg)
    }

    /// What the link of `actions`, the face at place `at`, answers a pass of a put sent under
    /// promises (`Session::promise_faces`, `Session::promise_links`): the link's egress gate is asked
    /// of the put's Push as `verdicts` says, and the link then for room for the whole frame chain of
    /// the Push as the gate left it, on the band it names, without waiting
    /// (`SessionLinkActions::promise_push`). The Push is written from the put's parts once every
    /// face promised (`Self::send_promised_on`), so a promise keeps no copy of it; where the link
    /// takes it as an owned message, the promise holds that message (`Self::promise_owned_on`): the
    /// descriptor of the buffer the payload lies in where the link's peer reads it
    /// (`Self::shm_push`), and the Push of a session that declines the parts. A face its gate
    /// refuses, or whose link cannot send at all, takes no part; the promise of one that had room
    /// is kept in `promises`. Asked under the name the put's sends are made under
    /// (`atomic::Promises::sender`): a link whose ring does not take the whole chain promises a put
    /// that comes back for the rest the room of its first frame
    /// (`SessionLinkActions::promise_frames`). Refused for a Push no face could carry, and for any
    /// refusal of the gate's but a link that cannot send.
    #[cfg(wz_promises)]
    pub(in crate::engine) fn promise_on<C: ClockSource + 'static, D: ?Sized + DynSink>(
        &self,
        actions: &LinkActions<C, D>,
        at: usize,
        verdicts: &mut atomic::Verdicts,
        promises: &mut atomic::Promises,
    ) -> Result<LegRoom, FanoutError> {
        self.promise_to(actions, at, verdicts, promises, false)
    }

    /// [`Self::promise_on`], the link of `actions` a group's where `to_group`: the put is sent as
    /// the descriptor of its buffer wherever it holds one, no one member being asked
    /// (`GroupTx::promise_put` leaves the buffer out for a group that shares no memory).
    #[cfg(wz_promises)]
    pub(in crate::engine) fn promise_to<C: ClockSource + 'static, D: ?Sized + DynSink>(
        &self,
        actions: &LinkActions<C, D>,
        at: usize,
        verdicts: &mut atomic::Verdicts,
        promises: &mut atomic::Promises,
        to_group: bool,
    ) -> Result<LegRoom, FanoutError> {
        let named = actions.set_chain_sender(promises.sender());
        let room = self.promise_named_on(actions, at, verdicts, promises, to_group);
        actions.set_chain_sender(named);
        room
    }

    /// [`Self::promise_to`] under the name the link's sends are made under.
    #[cfg(wz_promises)]
    fn promise_named_on<C: ClockSource + 'static, D: ?Sized + DynSink>(
        &self,
        actions: &LinkActions<C, D>,
        at: usize,
        verdicts: &mut atomic::Verdicts,
        promises: &mut atomic::Promises,
        to_group: bool,
    ) -> Result<LegRoom, FanoutError> {
        #[cfg(not(feature = "transport-shm"))]
        let _ = to_group;
        use wz_session_core::session_actions::PushPromise;
        let Some(ask) = verdicts.ask_at(at) else {
            return Ok(LegRoom::Absent);
        };
        #[cfg(feature = "transport-shm")]
        if let Some(built) = self
            .put
            .shm
            .filter(|buffer| to_group || actions.shm_admits(buffer.protocol()))
            .and_then(|buffer| self.shm_message(actions, buffer))
        {
            let ShmMessage { msg, reservation } = built?;
            let owned = (msg, atomic::HeldShm::of(reservation));
            return self.promise_owned_on(actions, at, ask, owned, verdicts, promises);
        }
        let (key, parts) = self.push_on(actions);
        let Some(answer) = actions.promise_push(key, parts, self.put.send, ask) else {
            let owned = (self.owned_push(actions, key)?, atomic::HeldShm::default());
            return self.promise_owned_on(actions, at, ask, owned, verdicts, promises);
        };
        verdicts.note(at, !matches!(answer, Ok(PushPromise::Refused)));
        match answer {
            Ok(PushPromise::Held(room)) => {
                Ok(kept(promises.keep(at, atomic::Promised::Parts(room))))
            }
            Ok(PushPromise::NoRoom) => Ok(LegRoom::NoRoom),
            Ok(PushPromise::Refused) => Ok(LegRoom::Absent),
            // Read as the send to this face would read it: a link that cannot send takes no part,
            // and a Push no link could carry ends the publish.
            Err(error) => leg_failure_on(actions, error).map_or(Ok(LegRoom::Absent), Err),
        }
    }

    /// [`Self::promise_on`] for a put the link of `actions` is sent as the owned message `msg`, with
    /// the reference `shm` it names: judged by the link's egress gate as `ask` says
    /// (`SessionLinkActions::egress_judged_for_room`), and the message as the gate left it kept in
    /// the promise.
    #[cfg(wz_promises)]
    fn promise_owned_on<C: ClockSource + 'static, D: ?Sized + DynSink>(
        &self,
        actions: &LinkActions<C, D>,
        at: usize,
        ask: EgressAsk,
        (msg, shm): (NetworkMessage, atomic::HeldShm),
        verdicts: &mut atomic::Verdicts,
        promises: &mut atomic::Promises,
    ) -> Result<LegRoom, FanoutError> {
        let wz_session_core::session_actions::SendAs {
            reliable,
            express,
            priority,
        } = self.put.send;
        let judged = actions.egress_judged_for_room(msg, reliable, express, priority, ask);
        let (msg, express, priority) = match judged {
            Ok(Some(judged)) => {
                verdicts.note(at, true);
                judged
            }
            Ok(None) => {
                verdicts.note(at, false);
                return Ok(LegRoom::Absent);
            }
            // Read as the send to this face would read it: a link that cannot send takes no part,
            // and any other refusal ends the publish.
            Err(error) => return leg_failure_on(actions, error).map_or(Ok(LegRoom::Absent), Err),
        };
        let promised = actions
            .wire_frames_of(&msg, reliable)
            .and_then(|frames| actions.promise_frames(reliable, priority, frames));
        Ok(match promised {
            Ok(Some(room)) => atomic::Promised::owned(atomic::OwnedPush {
                msg,
                express,
                priority,
                room,
                shm,
            })
            .map_or(LegRoom::Absent, |promised| {
                kept(promises.keep(at, promised))
            }),
            Ok(None) => LegRoom::NoRoom,
            // A link that cannot send at all owes the put nothing.
            Err(_) => LegRoom::Absent,
        })
    }

    /// Send the put's Push over the link of `actions` under `promised`, what the link promised for
    /// it (`Self::promise_on`), made under the name `sender`: no frame the room covers asks for
    /// any, and `LegFate::NoRoom` leaves the rest of a chain its link keeps, which this same send
    /// goes on with once the link has room. The reference of shared memory the Push names is the
    /// link's to keep once the link took the Push, and given back otherwise.
    #[cfg(wz_promises)]
    fn send_promised_on<C: ClockSource + 'static, D: ?Sized + DynSink>(
        &self,
        actions: &LinkActions<C, D>,
        promised: &mut atomic::Promised,
        sender: u64,
    ) -> LegSent {
        let named = actions.set_chain_sender(sender);
        let sent = match promised {
            atomic::Promised::Parts(room) => {
                let (key, parts) = self.push_on(actions);
                actions.send_promised_push(key, parts, room)
            }
            atomic::Promised::Owned(owned) => {
                let owned = <atomic::OwnedPushes as Presence>::read_mut(owned);
                match &owned.msg {
                    NetworkMessage::Push(push) => {
                        let sent = actions.send_promised_message(
                            push,
                            self.put.send.reliable,
                            owned.express,
                            owned.priority,
                            &mut owned.room,
                        );
                        if let Ok(Probed::Sent) = sent {
                            core::mem::take(&mut owned.shm).sent();
                        }
                        Some(sent)
                    }
                    // A put's message is a Push (`Self::owned_push`, `Self::shm_push`).
                    _ => None,
                }
            }
        };
        actions.set_chain_sender(named);
        match sent {
            None => LegSent::of(Some(FanoutError::ExceedsCapacity), LegFate::TookNothing),
            Some(Ok(Probed::Chain)) => LegSent::of(None, LegFate::NoRoom),
            Some(sent) => leg_sent(actions, sent, false),
        }
    }

    /// Send the put under the promise `promises` keep of the face at place `at`, whose link is
    /// `actions`, in the pass `pass` of its sends, and put that face in `rest`, its promise kept,
    /// where its link has more of the put to take. In a pass that comes back for the rest of a
    /// chain, a link nothing of the put left on for the whole of a wait that is spent is lost and
    /// closed, and the place of a link lost since holds nothing an owned message was made for. What
    /// the send came to for the put, `Ok(0)` for a face that keeps no promise.
    ///
    /// The link of `actions` is a group's where `to_group`: a message closes no group, so the chain
    /// a group's link kept for the whole of a wait that is spent is cut there, which its members
    /// read as a message dropped on its way, and the put is answered as one whose wait ran out
    /// (`FanoutError::Expired`).
    #[cfg(wz_promises)]
    pub(in crate::engine) fn send_under_promise_at<
        C: ClockSource + 'static,
        D: ?Sized + DynSink,
    >(
        &self,
        actions: &LinkActions<C, D>,
        at: usize,
        promises: &mut atomic::Promises,
        pass: &PromisedPass<'_>,
        rest: &mut DroppedOn,
        to_group: bool,
    ) -> Result<usize, FanoutError> {
        let sender = promises.sender();
        let Some(promised) = promises.held_mut(at) else {
            return Ok(0);
        };
        let kept = actions.kept_chain_sent(sender);
        let lost = !(pass.first || to_group)
            && kept.is_none()
            && matches!(promised, atomic::Promised::Owned(_));
        let mut outcome = Ok(0);
        if !lost {
            #[cfg(all(wz_atomic_tx, feature = "group"))]
            if to_group {
                promised.on_group(pass.spent);
            }
            let sent = self.send_promised_on(actions, promised, sender);
            pass.wait
                .answered(sent.fate, kept, || actions.kept_chain_sent(sender));
            if sent.fate == LegFate::NoRoom {
                if !pass.spent {
                    rest.insert(at);
                    return Ok(0);
                }
                if !to_group {
                    actions.request_congestion_close();
                }
            }
            outcome = if to_group && sent.fate == LegFate::NoRoom {
                #[cfg(feature = "call-cause")]
                actions.note_unsent(crate::engine::room_wait::cause_of_unsent(
                    FanoutError::Expired,
                ));
                Err(FanoutError::Expired)
            } else {
                sent.failed.map_or(Ok(0), Err)
            };
            pass.wait.failed_on(outcome.err());
        }
        promises.give_back_at(at);
        outcome
    }

    /// The owned Push of the put on the link of `actions` as the descriptor of `buffer`, the buffer
    /// its payload lies in, beside the reference the descriptor carries for the peer: `None` for a
    /// deletion and a link whose peer does not read the buffer's protocol, which are sent the
    /// bytes; refused for a Push that does not build. The reference is taken before the Push is
    /// built and is the link's to keep (`ShmReservation::commit`) only once the link took the
    /// Push: a reservation dropped any other way gives it back. The owned send carries it, inside
    /// the link's shared-memory transaction, which the lent forms of a Push do not open, as
    /// upstream maps every Push its transport schedules
    /// (`io/zenoh-transport/src/unicast/universal/tx.rs` @
    /// `crate::common::shm::interop::map_zmsg_to_partner(`).
    #[cfg(feature = "transport-shm")]
    pub(in crate::engine) fn shm_push<C: ClockSource + 'static, D: ?Sized + DynSink>(
        &self,
        actions: &LinkActions<C, D>,
        buffer: &wz_session_core::extshm::ShmSendHandle,
    ) -> Option<Result<ShmMessage, FanoutError>> {
        if !actions.shm_admits(buffer.protocol()) {
            return None;
        }
        self.shm_message(actions, buffer)
    }

    /// [`Self::shm_push`] on a link whose peer reads the buffer's protocol, or on a group's, whose
    /// members are not asked.
    #[cfg(feature = "transport-shm")]
    fn shm_message<C: ClockSource + 'static, D: ?Sized + DynSink>(
        &self,
        actions: &LinkActions<C, D>,
        buffer: &wz_session_core::extshm::ShmSendHandle,
    ) -> Option<Result<ShmMessage, FanoutError>> {
        if self.put.kind != SampleKind::Put {
            return None;
        }
        let key = if self.planned {
            self.named
        } else {
            put_key_on_link(actions, self.named)
        };
        let reservation = buffer.reserve_for_receiver();
        let descriptor = reservation.descriptor();
        let push = match key.wire().id() {
            0 => push_build::build_push_shm_literal(key.text(), &descriptor, &self.put.meta),
            mapping_id => push_build::build_push_shm_aliased(
                mapping_id,
                key.wire().suffix(),
                &descriptor,
                &self.put.meta,
            ),
        };
        let Ok(push) = push else {
            return Some(Err(FanoutError::ExceedsCapacity));
        };
        let msg = NetworkMessage::Push(Box::new(push));
        // A key the namespace would take past the protocol's bound is a put no face could carry.
        #[cfg(feature = "routing-namespace")]
        let msg = {
            let mut msg = msg;
            if actions.namespace_egress(&mut msg).is_err() {
                return Some(Err(FanoutError::ExceedsCapacity));
            }
            msg
        };
        Some(Ok(ShmMessage { msg, reservation }))
    }

    /// The put sent over the link of `actions` as the descriptor of `buffer` (`Self::shm_push`),
    /// as `how` says it is sent: `None` where the link is sent the bytes.
    #[cfg(feature = "transport-shm")]
    pub(in crate::engine) fn send_shm_to<C: ClockSource + 'static, D: ?Sized + DynSink>(
        &self,
        actions: &LinkActions<C, D>,
        how: FaceSend,
        buffer: &wz_session_core::extshm::ShmSendHandle,
    ) -> Option<LegSent> {
        let sent = self.shm_push(actions, buffer)?.and_then(|message| {
            let ShmMessage { msg, reservation } = message;
            let sent = self.send_owned(actions, &msg, push_ask(how))?;
            if sent == Ok(Probed::Sent) {
                reservation.commit();
            }
            Ok(sent)
        });
        Some(match sent {
            Ok(sent) => leg_sent(actions, sent, counts_refused_itself(how)),
            Err(refused) => LegSent::of(Some(refused), LegFate::TookNothing),
        })
    }

    /// [`Self::offer_to`] of the put as the descriptor of `buffer` (`Self::shm_push`), offered
    /// without waiting for room as the bytes are: `None` where the link is offered the bytes. A
    /// retried put is mapped as any other Push its transport schedules: upstream maps the
    /// message, not the way it waits for room.
    #[cfg(all(
        feature = "transport-shm",
        feature = "admission-retry",
        feature = "listen"
    ))]
    pub(in crate::engine) fn offer_shm<C: ClockSource + 'static, D: ?Sized + DynSink>(
        &self,
        actions: &LinkActions<C, D>,
        buffer: &wz_session_core::extshm::ShmSendHandle,
        ask: EgressAsk,
    ) -> Option<(Result<usize, FanoutError>, Option<Offered>)> {
        let sent = self.shm_push(actions, buffer)?.and_then(|message| {
            let ShmMessage { msg, reservation } = message;
            let sent = self.send_owned(actions, &msg, PushAsk::Offer(ask))?;
            if sent == Ok(Probed::Sent) {
                reservation.commit();
            }
            Ok(sent)
        });
        Some(match sent {
            Ok(sent) => offered(actions, sent),
            Err(refused) => (Err(refused), None),
        })
    }

    /// [`Leg::send_to`] of a take's leg under the name the link's sends are made under. A link that does not
    /// take the plain form (one that rewrites the keys the session originates) is sent the owned
    /// message in its place.
    // Out of line: the session's sends are inlined into this one body, and each caller pays only
    // the call and the name set around it. One thread's one link has one caller, and so has the
    // send lock's one walk of a put's faces where every send ends in its call (`write_face`).
    #[cfg_attr(not(any(wz_one_link, all(wz_send_lock, wz_in_place))), inline(never))]
    pub(in crate::engine) fn send_as<C: ClockSource + 'static, D: ?Sized + DynSink>(
        &self,
        actions: &LinkActions<C, D>,
        how: FaceSend,
    ) -> LegSent {
        let PutBody {
            payload: _,
            kind: _,
            meta: _,
            send,
            shm,
            #[cfg(not(wz_face_places))]
                reach: _,
        } = *self.put;
        #[cfg(feature = "transport-shm")]
        if let Some(sent) = shm.and_then(|buffer| self.send_shm_to(actions, how, buffer)) {
            return sent;
        }
        #[cfg(not(feature = "transport-shm"))]
        let _ = shm;
        let (key, parts) = self.push_on(actions);
        if let Some(sent) = actions.send_put(key, parts, send, push_ask(how)) {
            return leg_sent(actions, sent, counts_refused_itself(how));
        }
        let sent = (self.owned_push(actions, key))
            .and_then(|msg| self.send_owned(actions, &msg, push_ask(how)));
        match sent {
            Ok(sent) => leg_sent(actions, sent, counts_refused_itself(how)),
            Err(refused) => LegSent::of(Some(refused), LegFate::TookNothing),
        }
    }
}

/// Send `leg` to the peer of the face whose record holds `wire`, as `how` says: through the
/// held face's wire in `tx` where `wire` lies in the face whose place the caller holds, taken
/// before the session's lock (`Session::on_faces`), and by a
/// try of the face's place otherwise ([`publish_on`]), its room waited for in its call for
/// `left_us` at most where that is some (`SessionLinkActions::with_wait_left`). `None` while the
/// face's place holds no wire, or is not lent. A build that sends each face's leg alone sends no put under the session.
#[cfg(not(any(wz_face_places, wz_send_lock, wz_one_link)))]
#[inline(always)]
pub(in crate::engine) fn publish_through<
    L: CoopLinks + 'static,
    C: ClockSource + 'static,
    Abi: EngineCallbacks,
>(
    wire: &direct::DirectWire<'_, L, C, Abi>,
    tx: LinkTxOf<'_, C, L>,
    leg: &LinkLeg<'_>,
    how: FaceSend,
    sender: u64,
    left_us: Option<u64>,
) -> Option<LegSent> {
    match tx.held_wire(wire) {
        Some(held) => held.map(|held| {
            (held.actions).with_wait_left(left_us, || {
                Leg::Taken(leg).send_to(&held.actions, how, sender)
            })
        }),
        None => publish_on(wire, leg, how, sender, left_us),
    }
}

/// Send `leg` over the link `wire` holds as `how` says, the link's session lent as [`send_on`]
/// lends it. `None` while the link is not lent.
#[cfg(not(any(wz_face_places, wz_send_lock, wz_one_link)))]
pub(in crate::engine) fn publish_on<C: ClockSource + 'static, D: ?Sized + DynSink>(
    wire: &impl LendsSession<Session = LinkSession<C, D>>,
    leg: &LinkLeg<'_>,
    how: FaceSend,
    sender: u64,
    left_us: Option<u64>,
) -> Option<LegSent> {
    let lent = wire.try_session(|session| {
        (session.actions).with_wait_left(left_us, || {
            Leg::Taken(leg).send_to(&session.actions, how, sender)
        })
    });
    found_held(&lent);
    match lent {
        Lend::Lent(sent) => Some(sent),
        Lend::Held | Lend::Empty => None,
    }
}

impl<L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks>
    Session<L, C, Abi>
{
    /// Give the put `goes` decided a number where it goes both on a link that is up and to a group,
    /// so a node that hears it both ways hands it to its program once (`two_ways`). A put that goes
    /// one way alone, one of every face or of none, and one of a session that keeps no numbers are
    /// written as they were decided. Read under the take that decided the put.
    #[cfg(wz_two_ways)]
    #[inline(never)]
    fn number_both_ways(
        &self,
        core: &EngineState<L, C, Abi>,
        put: &PutOn<'_>,
        goes: &mut PutGoes<'_, '_>,
    ) {
        let Some(ways) = core.engine.two_ways.as_deref() else {
            return;
        };
        let PutGoes::Sent(decided) = goes else {
            return;
        };
        if put.by.goes_to_all_or_none() {
            return;
        }
        #[cfg(wz_face_places)]
        let reach = &decided.reach;
        #[cfg(not(wz_face_places))]
        let reach = &decided.put.body.reach;
        if core
            .groups_reached(reach)
            .is_none_or(|groups| !groups.is_empty())
            && core.up_wires_on(*reach).next().is_some()
        {
            decided.put.body.meta.way_number = Some(ways.number());
        }
    }

    /// Whether a put sent `by` is dropped on a link with no room for it ([`Self::drops`]).
    fn drops_put(&self, by: &PutBy<'_>) -> bool {
        let (reliable, congestion) = by.rides();
        // Counted once the levels are read, so what waits for the count changes them after.
        #[cfg(test)]
        self.takes.rides.fetch_add(1, Ordering::SeqCst);
        self.drops(reliable, congestion)
    }

    /// Whether a bare put judged `droppable` before what it is sent from was read rides otherwise
    /// now: another thread changed its entity's settings in between, so it would wait by the old
    /// ones and say the new. Its caller answers it not plain, and its door makes it again of the
    /// settings as they stand. A put that states how it rides never does.
    ///
    /// Asked in the builds whose ABI changes a live entity's settings, which keep what it changes
    /// with the entity's filter's row (`filter-room`, [`Session::change_write_filter`]), and in
    /// this crate's tests, which change them in each of its forms. A put of any other build is
    /// judged once, as a kept put of every build is where each face has a place of its own
    /// ([`Self::kept_drops`]).
    #[cfg(all(any(test, feature = "filter-room"), not(wz_one_link)))]
    #[inline(always)]
    fn rides_anew(&self, put: &PutOn<'_>, droppable: bool) -> bool {
        match put.by {
            PutBy::Bare(facts, own)
                if own.levels.bits().is_none() && <CoopForm as ThreadForm>::OTHER_THREADS =>
            {
                let (reliable, congestion) = PutBy::bare_rides(facts, own.levels);
                self.drops(reliable, congestion) != droppable
            }
            _ => false,
        }
    }

    /// The way a write sent as a take kept its entity's rides by where it states `levels` of its
    /// own, on the plan its entity's levels made; `None` in it for one that rides as it was kept, so
    /// a change of its entity's settings since is of the write after it. `None` for levels that are
    /// not a plain put's.
    #[cfg(wz_prepared_puts)]
    #[inline(always)]
    fn own_way(levels: wz_session_core::qos::OwnLevels) -> Option<Option<PlainPutParams>> {
        match levels.bits() {
            Some(bits) => QosLevels::plain_params_in(bits).map(Some),
            None => Some(None),
        }
    }

    /// Whether a put sent as `kept` keeps it, riding by its `own` way where it states one
    /// (`Self::own_way`), may be dropped on a link with no room for it (`Self::drops`): judged by
    /// what is sent.
    #[cfg(all(
        wz_prepared_puts,
        any(
            wz_face_places,
            test,
            feature = "filter-room",
            all(wz_prepared_group_puts, wz_send_lock, wz_groups_in_turn)
        )
    ))]
    #[inline(always)]
    fn kept_drops(&self, kept: &Kept, own: Option<PlainPutParams>) -> bool {
        let (reliable, congestion) = match own {
            Some(way) => PutBy::plain_rides(&way),
            None => kept.rides(),
        };
        self.drops(reliable, congestion)
    }

    /// Count a put of `filter`'s entity, which that write filter held back, and answer it so. Nothing else says that a
    /// put was sent nowhere, as its caller is answered `Z_OK` as zenoh-pico's put is
    /// (`vendor/zenoh-pico/src/api/api.c` @ `!_z_write_filter_active(&pub->_filter)`), so a line is
    /// written at the first and at each doubling of the count: a filter that stays closed is seen,
    /// and a publisher that keeps writing does not flood the log. A note and not a warning: a
    /// filter holds a write back whenever no subscriber is declared, which is its work. One the close
    /// overtook is told the close (`FanoutError::SessionClosed`): the word read may be one the close
    /// wrote as it took the peers' declarations out.
    // Out of line and cold: a put let through takes none of it.
    #[cold]
    #[inline(never)]
    pub(in crate::engine) fn count_held_back(&self, filter: Option<FilterId>) -> FilteredPut {
        if self.is_closing() {
            return FilteredPut::Sent(Err(FanoutError::SessionClosed));
        }
        let so_far = self
            .held_back_puts
            .fetch_add(1, Ordering::Relaxed)
            .wrapping_add(1);
        // Only a publisher's put is held back, so the filter is named; by its number, as the
        // log takes no `Debug` form of an absent one.
        if let Some(filter) = filter.filter(|_| so_far.is_power_of_two()) {
            wz_session_core::diag_info!(
                "publish: a put of write filter {filter} was held back, as no peer declared what \
                 it counts; {so_far} held back so far"
            );
        }
        FilteredPut::Suppressed
    }

    /// How `put` goes as its write filter's word says (`FilterVerdicts::way`): read with nothing
    /// of the session taken, as the session's last hold published it (`Declarations::publish_verdicts`),
    /// as zenoh-pico's put reads its filter before it tries its transmit lock
    /// (`vendor/zenoh-pico/src/api/api.c` @ `!_z_write_filter_active(&pub->_filter)`). `None` for
    /// a put no filter names, a filter with no word, whose first put has it judged
    /// ([`Self::way_judged_first`]), and a closed session, whose put a take answers.
    pub(in crate::engine) fn way_of(&self, put: &PutOn<'_>) -> Option<PutWay> {
        #[cfg(test)]
        self.takes.ways.fetch_add(1, Ordering::Relaxed);
        if self.shut().is_some() {
            return None;
        }
        let brings = match put.by {
            PutBy::Options(opts) => PutBrings::Options(opts.allowed_destination),
            PutBy::Plain(params) => PutBrings::Facts(params.destination),
            PutBy::Bare(..) => PutBrings::Nothing,
        };
        self.verdicts.way(row_of(put.filter()?)?, brings)
    }

    /// [`Self::way_of`] of `put`, whose filter has no word, once the filter was judged
    /// ([`Self::judged_first`]). A session no link of which came up yet still writes no word, so
    /// its puts go on to the take that refuses them. A put that may be dropped (`droppable`) and
    /// finds the session held is judged by none: what it brings of its own then goes the general
    /// way, which hands it to the session's own subscribers whatever its filter would say.
    // Out of line: a filter's first put alone comes here.
    #[cold]
    #[inline(never)]
    fn way_judged_first(&self, put: &PutOn<'_>, droppable: bool) -> Option<PutWay> {
        if self.judged_first(row_of(put.filter()?)?, !droppable) {
            return self.way_of(put);
        }
        match put.by {
            PutBy::Options(_) => None,
            PutBy::Plain(_) | PutBy::Bare(..) => Some(PutWay::NotPlain),
        }
    }

    /// Have the write filter `filter`, which has no word, judged, as its declaration left to the
    /// first that asks (`Declarations::judge_first`): `false` where another holds the session and
    /// the caller does not wait for it (`waits`). A closed session judges none and is answered
    /// `true`, as what is asked of it next says so.
    #[cold]
    #[inline(never)]
    fn judged_first(&self, filter: WriteFilterHandle, waits: bool) -> bool {
        let core = if waits {
            self.live().map(LiveCore::into_guard)
        } else {
            match self.try_lock() {
                Some(core) => Some(core),
                None => return false,
            }
        };
        // A close that took the session first is seen under it, as `Self::live` sees it.
        if let Some(core) = core.filter(|_| self.shut().is_none()) {
            core.0.judge_first(self.published(), filter);
        }
        true
    }

    /// The plain way a dropped plain put is handed to the next holder by (`Self::hand_off`): the
    /// one its caller gave, or for a put that brings nothing of its own the one its write filter
    /// keeps, read with nothing of the session taken as the session's last hold wrote it
    /// (`Declarations::publish_verdicts`). `None` for a put by options, and for a filter that keeps no
    /// plain way, whose bare put is not plain here whether or not the session is held, or keeps
    /// one whose put waits for room: its entity's settings were changed since the put was dropped.
    #[cfg(all(wz_one_lock, any(feature = "listen", feature = "group")))]
    pub(in crate::engine) fn dropped_way(&self, put: &PutOn<'_>) -> Option<PlainPutParams> {
        match put.by {
            PutBy::Options(_) => None,
            PutBy::Plain(params) => Some(params),
            // One that states levels of its own is dropped by those, where its row keeps a way.
            PutBy::Bare(_, own) => self
                .ways
                .plain_way(row_of(put.filter()?)?)
                .and_then(|way| {
                    own.levels
                        .bits()
                        .map_or(Some(way), QosLevels::plain_params_in)
                })
                .filter(|way| {
                    let (reliable, congestion) = PutBy::plain_rides(way);
                    self.drops(reliable, congestion)
                }),
        }
    }

    /// One put of the session, the body every put goes through: a publish with options
    /// (`wz_capi_port::SessionApi::publish_on_wire_all`, `wz_capi_port::SessionApi::publish_filtered`) and a plain put
    /// through a write filter (`wz_capi_port::SessionApi::publish_filtered` with none,
    /// `wz_capi_port::SessionApi::put_plain_filtered`), sent to the peers the session's faces reach, then to
    /// its own subscribers, as zenoh-pico's `_z_write` sends one put over its transmit path.
    /// Where each face's leg is sent apart, one take of the session answers the put, reads the
    /// faces it goes to and writes each group's row (`Self::put_on_faces`); elsewhere each face's leg (`Self::put_leg`) takes the session in its turn and the
    /// first that holds it answers the put (`Asked`). A put no leg held the session for is
    /// answered here, by a take of its own. A link that is down skips it, as a send over it would.
    ///
    /// `Suppressed` with nothing sent when the put's filter holds it back, `NotPlain` with
    /// nothing sent for a plain put this node does not send plain (no plain way kept, or a
    /// subscriber of the session that wants it), for the caller to send it the general way.
    #[inline(always)]
    pub(in crate::engine) fn put_on_links(&self, put: &PutOn<'_>) -> FilteredPut {
        self.put_in_its_run(
            #[cfg(feature = "replay-cache")]
            || put.link_runs_filter(),
            || {
                #[cfg(wz_session_turns)]
                let began = crate::engine::room_wait::DropWait::new();
                let made = self.put_once(
                    put,
                    #[cfg(wz_session_turns)]
                    &began,
                );
                #[cfg(wz_beats_wait)]
                let made = self.told_of_a_pass(put, made);
                made
            },
        )
    }

    /// `make` one put, its leg to the session's own subscribers with it, as the run the calling
    /// thread is in has it made, if it is in one: `filter` is the put's (`PutOn::link_runs_filter`).
    #[inline(always)]
    fn put_in_its_run(
        &self,
        #[cfg(feature = "replay-cache")] filter: impl FnOnce() -> Option<FilterId>,
        make: impl FnOnce() -> FilteredPut,
    ) -> FilteredPut {
        #[cfg(feature = "replay-cache")]
        match self.answered.begin_put(
            filter,
            #[cfg(wz_owes_answers)]
            &|| self.a_link_up(),
        ) {
            PutBegins::Ordinary => {}
            PutBegins::OfRun => return self.put_of_a_run(make),
            #[cfg(wz_owes_answers)]
            PutBegins::Behind => return FilteredPut::Sent(Err(FanoutError::NotBegun)),
        }
        let put = make();
        #[cfg(wz_close_bounds_sends)]
        let put = match put {
            FilteredPut::Sent(Err(error)) => FilteredPut::Sent(Err(self.told_of_the_close(error))),
            put => put,
        };
        put
    }

    /// `error`, what a put failed by, or the session's close where that began and the put reached no
    /// link: the link it waited in gave up by what was left of the close (`Session::close`), before
    /// the session's stage may say it closed.
    // Out of line, and asked of a failure alone: a put its links took is answered as it was.
    #[cfg(wz_close_bounds_sends)]
    #[cold]
    #[inline(never)]
    fn told_of_the_close(&self, error: FanoutError) -> FanoutError {
        match error {
            FanoutError::LinkLost | FanoutError::Expired if self.is_closing() => {
                FanoutError::SessionClosed
            }
            error => error,
        }
    }

    /// The put `make` makes, one of a run that puts what its program held back for an answer
    /// (`answered::Answered::run`), sent where the run stands for the link its query came by to that
    /// link alone (`answered::Answered::narrow`).
    #[cfg(feature = "replay-cache")]
    #[cold]
    #[inline(never)]
    fn put_of_a_run(&self, make: impl FnOnce() -> FilteredPut) -> FilteredPut {
        #[cfg(wz_owes_answers)]
        let link = self.answered.link_here();
        #[cfg(wz_owes_answers)]
        let put = if link.is_none_or(|run| self.run_link_stands(run)) {
            make()
        } else {
            FilteredPut::Sent(Err(FanoutError::LinkLost))
        };
        #[cfg(not(wz_owes_answers))]
        let put = make();
        self.answered.leave_put();
        // Its door makes it again by its options.
        if put == FilteredPut::NotPlain {
            return put;
        }
        #[cfg(wz_owes_answers)]
        let put = match link.map_or_else(
            || self.end_put_of_a_run(&put),
            |run| self.end_put_to_link(run, &put),
        ) {
            Some(told) => FilteredPut::Sent(told.map(|()| 0)),
            None => put,
        };
        put
    }

    /// What the caller of `put`, one of a run that puts to every link, is told once it ended.
    #[cfg(all(feature = "replay-cache", wz_owes_answers))]
    #[inline(always)]
    fn end_put_of_a_run(&self, put: &FilteredPut) -> PutTold {
        if let FilteredPut::Sent(sent) = put {
            let up = *sent != Ok(0) || self.told_link_up();
            return self.answered.end_put(sent, up);
        }
        let (lost, faces) = (self.answered).drop_put(|faces| self.puts_links_went(faces));
        if let Some(faces) = faces {
            self.leave_puts(&faces, crate::engine::room_wait::COMES_BACK);
        }
        lost.then_some(Err(FanoutError::LinkLost))
    }

    /// What the caller of `put`, one made for the link `run` stands for alone, is told once it ended.
    #[cfg(all(feature = "replay-cache", wz_owes_answers))]
    #[inline(always)]
    fn end_put_to_link(&self, run: &LinkRun, put: &FilteredPut) -> PutTold {
        let sent = if let FilteredPut::Sent(sent) = put {
            sent.is_ok()
        } else {
            run.misses();
            true
        };
        let told = if run.lacked() {
            Some(Err(FanoutError::ComesBack))
        } else if !(self.run_link_stands(run) && self.link_sends(run.at().0)) {
            // A link that ended under the put took it into nothing its peer reads, though a session
            // that passes such a link over says it went.
            Some(Err(FanoutError::LinkLost))
        } else {
            if sent {
                run.made();
            }
            None
        };
        // Not sent now, it goes on with no chain a run before began of it.
        if run.take_chain() {
            let (faces, sender) = chain_of(run);
            self.leave_puts(&faces, sender);
        }
        told
    }

    /// Whether the link `run` stands for stands still.
    // Out of line: asked before the put is made and after.
    #[cfg(all(feature = "replay-cache", wz_owes_answers))]
    #[cold]
    #[inline(never)]
    fn run_link_stands(&self, run: &LinkRun) -> bool {
        let (place, generation) = run.at();
        !run.is_last() && self.stands_for(place, generation)
    }

    /// Nothing took the put under way, though no link refused it: told to the run whose put it is
    /// (`answered::Answered::untaken`). A session that joined a group sent it there.
    #[cfg(all(feature = "replay-cache", wz_owes_answers, wz_puts_let_go))]
    #[cold]
    #[inline(never)]
    fn none_took(&self) {
        #[cfg(feature = "group")]
        if self.joins_groups && self.groups_joined.load(Ordering::Acquire) {
            return;
        }
        if self.comes_back() {
            self.answered.untaken();
        }
    }

    /// Whether the put under way is made again by a run that puts and a link or a group took it
    /// before, or is made for one link: it is no group's.
    #[cfg(any(
        all(wz_puts_let_go, not(any(wz_face_places, wz_send_lock))),
        all(
            feature = "group",
            any(
                wz_face_places,
                wz_atomic_tx,
                all(
                    feature = "multicast-beside-unicast",
                    any(wz_send_lock, all(feature = "admission-retry", feature = "listen"))
                ),
                all(
                    feature = "replay-cache",
                    wz_owes_answers,
                    any(
                        feature = "router",
                        all(feature = "multicast-beside-unicast", wz_send_waits)
                    )
                )
            )
        )
    ))]
    pub(in crate::engine) fn put_went_before(&self) -> bool {
        #[cfg(all(feature = "replay-cache", wz_owes_answers))]
        {
            self.comes_back() && self.answered.took_before()
        }
        #[cfg(not(all(feature = "replay-cache", wz_owes_answers)))]
        {
            false
        }
    }

    /// [`Self::put_on_links`] once. The put's one wait, which each take of the session it makes, and
    /// each wait for a place or for room, goes on from, is `began`, one made again's too.
    // Out of line: the doors' three entries send through this one body.
    #[inline(never)]
    fn put_once(
        &self,
        put: &PutOn<'_>,
        #[cfg(wz_session_turns)] began: &crate::engine::room_wait::DropWait,
    ) -> FilteredPut {
        // The router sends the session's puts to its faces from the options it is handed
        // (`Self::route_own_put`), so a plain put is sent the general way, as the router node of
        // the tokio engine answers one.
        // Read once for the whole put: a session may become a node beside it, and a put that asked
        // again after its take would go by the links and by the router, or by neither. The take
        // that decides the put asks whether it still holds (`Answer::Again`).
        #[cfg(feature = "router")]
        let router = self.router();
        #[cfg(feature = "router")]
        if matches!(put.by, PutBy::Plain(_) | PutBy::Bare(..)) && router.is_some() {
            return FilteredPut::NotPlain;
        }
        // What a bare put asks of its faces and this build's bare way does not carry out is stated in
        // options, which carry it out or are refused by name.
        if let PutBy::Bare(_, own) = put.by {
            if own.asks.is_some_and(|asks| !statements::carries_asks(asks)) {
                return FilteredPut::NotPlain;
            }
        }
        // Whether the put is dropped where it would wait: judged once, by how its caller says it
        // rides, before anything it would wait for is taken (`Self::drops`). A bare put reaches here
        // where no plan of its faces stood for it (`Self::publish_kept`), so this reads none.
        let droppable = self.drops_put(&put.by);
        // One that restates stands back from a link behind another send and is owed it, rather than
        // dropped there: the legs of the forms whose faces hold a place of their own say so
        // (`FaceLeg::dropped_at`), and those of the forms that share a lock are no droppable put's.
        #[cfg(all(wz_beats_wait, any(wz_one_lock, wz_send_lock)))]
        let droppable = droppable && !put.restates();
        // This engine reserves no frame, offers one without waiting only where the build and the
        // arm carry a retry out and the session's policy admits one, and honours a set of links
        // only where the build keeps sets and the session's policy admits one, so a publish that
        // states what it does not carry out is refused by name before anything is sent, to a
        // link or to a subscriber of the session: a refusal of the call, whatever its filter
        // answers.
        if let PutBy::Options(opts) = put.by {
            // A statement the session could not be asked about within the put's wait is not known to
            // be refused, and the put is dropped as at any other take.
            #[cfg(wz_session_turns)]
            let unasked = core::cell::Cell::new(false);
            let admitted = |admits: PolicyAdmits| {
                #[cfg(wz_session_turns)]
                let core = match self.live_in_turn(droppable.then_some(began)) {
                    Err(NoTake::Held) => {
                        unasked.set(true);
                        None
                    }
                    took => took.ok(),
                };
                #[cfg(not(wz_session_turns))]
                let core = self.live();
                core.is_none_or(|core| admits(&core.0.engine.policy))
            };
            if let Err(refused) = statements::refused_of_publish(
                opts,
                || self.refuses_links_as(admitted),
                || self.refuses_retry(admitted),
                || self.refuses_atomic(admitted),
            ) {
                return FilteredPut::Sent(Err(refused.into()));
            }
            #[cfg(wz_session_turns)]
            if unasked.get() {
                return FilteredPut::Sent(self.kept_out_put(self.tells_drop()).1);
            }
            // A router speaks for the session on its faces by routes to one node, and sends a set
            // of nodes nowhere.
            #[cfg(all(feature = "publish-targets", feature = "router"))]
            if opts.target_nodes().is_some() && router.is_some() {
                return FilteredPut::Sent(Err(
                    wz_capi_port::StatementNotHonoured::TargetNodes.into()
                ));
            }
            // Its router sends the session's publishes to the groups it holds by its own routes,
            // noting no group a report could name; the session sends them to the faces itself.
            #[cfg(all(feature = "link-report", feature = "router", feature = "group"))]
            if router.is_some() && self.routes_groups() && opts.report_refused(false) {
                return FilteredPut::Sent(Err(
                    wz_capi_port::StatementNotHonoured::LinkReport.into()
                ));
            }
            // Nor does it widen a publish to one node beyond its routes: a group sent a copy
            // beside the router's would hand the node the publish twice.
            #[cfg(all(feature = "publish-fallback", feature = "router"))]
            if opts.node_fallback() != wz_session_core::peer_target::NodeFallback::Nothing
                && router.is_some()
            {
                return FilteredPut::Sent(Err(
                    wz_capi_port::StatementNotHonoured::TargetPeer.into()
                ));
            }
        }
        // Each face's place is taken before the session, as every send on it takes them; one that
        // may be dropped is not held behind another holder of a face's place (`direct`), nor behind
        // a holder of the session.
        // The put's way, read once in its filter's word with nothing taken: a put its filter holds
        // back, or a plain put not plain on this session, is answered here, and no take asks
        // again. A filter nothing asked for its verdict yet is judged for its first put. A row the
        // word names no more is left to the take, which finds it gone.
        let way = match self.way_of(put) {
            None if put.filter().is_some() => self.way_judged_first(put, droppable),
            way => way,
        };
        match way {
            Some(PutWay::HeldBack) => return self.count_held_back(put.filter()),
            Some(PutWay::NotPlain) => return FilteredPut::NotPlain,
            Some(PutWay::Goes) | None => {}
        }
        let remote = match put.by {
            PutBy::Options(opts) => {
                opts.allowed_destination.allows_remote()
                    && opts.target().takes_links(self.zid.padded())
            }
            PutBy::Plain(params) => params.destination.allows_remote(),
            PutBy::Bare(..) => true,
        };
        // Before any link is written: a gateway may carry it back before the last is.
        #[cfg(feature = "gossip")]
        if remote && self.gateways.hears_twice() {
            self.keep_own_put(put);
        }
        #[cfg(all(
            feature = "replay-cache",
            wz_owes_answers,
            any(wz_dial_alone, wz_one_link)
        ))]
        let remote = remote && !(self.answered.asks() && self.passes_dial_over(put));
        #[cfg(all(wz_beats_wait, any(wz_dial_alone, wz_one_link)))]
        let remote = remote && !self.beat_passes_dial(put);
        // Where each face's leg is sent apart, or every face shares the session's send lock, the
        // one take that decides the put answers it and reads the faces and groups it goes to
        // (`Self::put_on_faces`). Under the send lock that take decides every put of an open
        // session, one that goes to no peer too; where the legs are sent apart, a put it did not
        // decide (no face or group it may reach, or dropped before it) is answered by a take of its
        // own. A put let through is answered with the key its take named it on, which the session's
        // own subscribers are handed it on after the legs, so one put reads its filter's row once.
        #[cfg(wz_send_lock)]
        let (answer, sent) = {
            let (decided, sent) = self.put_on_faces(
                put,
                droppable,
                #[cfg(wz_session_turns)]
                began,
                remote,
            );
            (decided.unwrap_or_else(|| self.closed_answer()), sent)
        };
        #[cfg(wz_face_places)]
        let (answer, sent) = {
            let (decided, sent) = if remote {
                self.put_on_faces(
                    put,
                    droppable,
                    #[cfg(wz_session_turns)]
                    began,
                    #[cfg(feature = "router")]
                    router.is_some(),
                )
            } else {
                (None, Ok(0))
            };
            // The faces of a session a router speaks for ask it for no transport: the router sends
            // the put by its routes.
            #[cfg(feature = "router")]
            let to_links = remote && router.is_none();
            #[cfg(not(feature = "router"))]
            let to_links = remote;
            #[cfg(wz_session_turns)]
            let decided = match decided {
                Some(answer) => (answer, sent),
                None => match self.decide_in_turn(put, to_links, droppable.then_some(began)) {
                    Some(answer) => (answer, sent),
                    None => self.kept_out_put(self.tells_drop()),
                },
            };
            #[cfg(not(wz_session_turns))]
            let decided = (
                decided.unwrap_or_else(|| self.decide_alone(put, to_links)),
                sent,
            );
            decided
        };
        // Where the faces share the session's lock or the dial role's face is the only face, the
        // first leg that holds the session answers the put for the legs after it (`Asked`), and the
        // one leg reaches the groups' rows too (`Self::put_on_group_rows_held`).
        #[cfg(not(any(wz_face_places, wz_send_lock, wz_one_link)))]
        let (answer, sent) = {
            let asked = Asked::new();
            #[cfg(not(wz_dial_alone))]
            let wait = put.wait(droppable);
            let sent = if remote {
                self.put_legs(
                    put,
                    &asked,
                    droppable,
                    #[cfg(not(wz_dial_alone))]
                    &wait,
                )
            } else {
                Ok(0)
            };
            // Told of a drop on a face only where no face's link took the put
            // (`SendWait::answer`).
            #[cfg(not(wz_dial_alone))]
            let sent = wait.answer(sent);
            #[cfg(wz_dial_alone)]
            let sent = sent.map_err(|error| {
                if self.closed_under(error) {
                    FanoutError::SessionClosed
                } else {
                    error
                }
            });
            // As `Self::lost_first` reads it, off the session's links: they are the ones the put's
            // legs walk here, each lent under the session's lock.
            #[cfg(wz_puts_let_go)]
            asked.again_if(|| {
                if let Err(error) = sent {
                    return self.closed_under(error);
                }
                if wait.took() || self.put_went_before() {
                    return false;
                }
                let lost = self.closed_meanwhile() || self.none_stands(|_, _| true);
                #[cfg(all(feature = "replay-cache", wz_owes_answers))]
                if !lost {
                    self.none_took();
                }
                lost
            });
            #[cfg(wz_peer_puts_go_on)]
            let sent = self.past_its_drop(sent, || !droppable || asked.dropped_as_one());
            (asked.answer_or(|| self.decide_alone(put, remote)), sent)
        };
        // Where one thread sends on the dial role's one face, one take decides every put, one that
        // reaches no peer too, and sends it there.
        #[cfg(wz_one_link)]
        let (answer, sent) = self.put_on_dial(put, droppable, remote);
        #[cfg(wz_one_link)]
        let sent = self.past_its_drop(sent, || !droppable || put.by.goes_to_all_or_none());
        // A put that comes back for a link is told so, and handed to no subscriber of the session
        // before it went.
        #[cfg(all(feature = "replay-cache", wz_owes_answers))]
        let sent = if self.comes_back() {
            self.answered.settle(sent)
        } else {
            sent
        };
        // The key a put let through was named on is read where the session's own subscribers are
        // handed it.
        #[cfg(feature = "local-subscriber")]
        let keyexpr = match answer {
            Answer::Gone => return FilteredPut::Sent(Err(FanoutError::EntityGone)),
            Answer::NotPlain => return FilteredPut::NotPlain,
            #[cfg(not(wz_one_link))]
            Answer::Dropped => return FilteredPut::Sent(sent),
            #[cfg(feature = "publish-targets")]
            Answer::NodesUnreached => return self.nodes_unreached(put),
            Answer::Unlinked => return self.unlinked(),
            Answer::Closed => return FilteredPut::Sent(self.closed_put()),
            #[cfg(feature = "app-transport")]
            Answer::InCall => return FilteredPut::Sent(Err(FanoutError::NoRoom)),
            // Made again no oftener than what decided it moves: a session turns into a node once, and
            // a put loses only links its take found up.
            #[cfg(any(feature = "router", wz_puts_let_go))]
            Answer::Again => {
                return self.put_once(
                    put,
                    #[cfg(wz_session_turns)]
                    began,
                )
            }
            Answer::Through(keyexpr) => keyexpr,
        };
        #[cfg(not(feature = "local-subscriber"))]
        match answer {
            Answer::Gone => return FilteredPut::Sent(Err(FanoutError::EntityGone)),
            Answer::NotPlain => return FilteredPut::NotPlain,
            #[cfg(not(wz_one_link))]
            Answer::Dropped => return FilteredPut::Sent(sent),
            #[cfg(feature = "publish-targets")]
            Answer::NodesUnreached => return self.nodes_unreached(put),
            Answer::Unlinked => return self.unlinked(),
            Answer::Closed => return FilteredPut::Sent(self.closed_put()),
            #[cfg(feature = "app-transport")]
            Answer::InCall => return FilteredPut::Sent(Err(FanoutError::NoRoom)),
            #[cfg(any(feature = "router", wz_puts_let_go))]
            Answer::Again => {
                return self.put_once(
                    put,
                    #[cfg(wz_session_turns)]
                    began,
                )
            }
            Answer::Through(_) => {}
        }
        // The faces' leg of a put the router speaks for the session on, which no face's leg above
        // sent (`Self::put_on_faces`). One a group beside it failed goes on to the faces where it
        // goes on to the session's own subscribers, and is answered by that failure.
        #[cfg(feature = "router")]
        let sent = match (remote, answer, put.by, router) {
            (true, Answer::Through(keyexpr), PutBy::Options(opts), Some(router))
                if self.goes_past(sent) =>
            {
                // A node the put's options name is the one it goes to; otherwise its publisher's,
                // read by a take of its own, which a session that routes nothing is not asked.
                #[cfg(feature = "publish-target")]
                let node = opts.target_peer.or_else(|| self.row_node(put.filter()));
                // The gates its publisher's put reads are the ones the session's own way reads:
                // the filter's whose row names the put, or the publisher's its options name.
                #[cfg(feature = "link-history-gate")]
                let Some(gate) = self.gate_of(put.filter(), opts.publisher) else {
                    return FilteredPut::Sent(Err(FanoutError::EntityGone));
                };
                let routed = self.route_own_put(
                    router,
                    keyexpr,
                    put,
                    opts,
                    &crate::engine::router_role::OwnWay {
                        droppable,
                        #[cfg(feature = "publish-target")]
                        node,
                        #[cfg(feature = "link-history-gate")]
                        gate,
                    },
                );
                sent.and_then(|sent| routed.map(|_| sent))
            }
            _ => sent,
        };
        // A put no link took that goes on to the session's own subscribers (`Self::hands_on`) is
        // told unsent where none of them took it either.
        #[cfg(feature = "local-subscriber")]
        let (sent, unsent) = match sent {
            Ok(sent) => (sent, None),
            // One some links took is the session's own subscribers' as one every link took is,
            // and told all the same.
            Err(error) if error.is_in_part() || self.hands_on(error) => (0, Some(error)),
            Err(error) => return FilteredPut::Sent(Err(error)),
        };
        #[cfg(not(feature = "local-subscriber"))]
        let sent = match sent {
            Ok(sent) => sent,
            Err(error) => return FilteredPut::Sent(Err(error)),
        };
        // The session's own subscribers after the link, and nothing local when the link refused
        // it; a plain put one of them wants was answered `NotPlain` for the general publish. A put
        // addressed to one node is that node's alone, and no subscriber of the session's; one
        // addressed to a set is the session's own only where the set names it.
        #[cfg(feature = "local-subscriber")]
        let sent = match put.by {
            PutBy::Options(opts) if opts.target().takes_own(self.zid.padded()) => {
                #[cfg(feature = "transport-shm")]
                if let Some(owed) = put.own {
                    owed.set(Some(AtLinks {
                        sent,
                        unsent,
                        #[cfg(wz_session_turns)]
                        droppable,
                    }));
                    return FilteredPut::Sent(Ok(sent));
                }
                match self.own_leg(|| {
                    self.publish_to_subscribers(
                        keyexpr,
                        put.payload,
                        opts,
                        #[cfg(wz_session_turns)]
                        droppable.then_some(began),
                    )
                }) {
                    Ok(more) => sent.saturating_add(more),
                    Err(error) => return FilteredPut::Sent(Err(error)),
                }
            }
            PutBy::Options(_) | PutBy::Plain(_) | PutBy::Bare(..) => sent,
        };
        #[cfg(feature = "local-subscriber")]
        {
            Self::told_past_own(sent, unsent)
        }
        #[cfg(not(feature = "local-subscriber"))]
        {
            FilteredPut::Sent(Ok(sent))
        }
    }

    /// `hand` the session's own subscribers a put: how many it reached, none of them for a put made
    /// for one link, and no put they make of the run the put is one of.
    #[cfg(feature = "local-subscriber")]
    #[inline(always)]
    fn own_leg(
        &self,
        hand: impl FnOnce() -> Result<usize, FanoutError>,
    ) -> Result<usize, FanoutError> {
        #[cfg(feature = "replay-cache")]
        {
            self.answered.outside_put(hand).unwrap_or(Ok(0))
        }
        #[cfg(not(feature = "replay-cache"))]
        {
            hand()
        }
    }

    /// What a put that reached `sent` in all is told, `unsent` being what its links came to where none
    /// of them took it, or some did not.
    #[cfg(feature = "local-subscriber")]
    #[inline(always)]
    fn told_past_own(sent: usize, unsent: Option<FanoutError>) -> FilteredPut {
        if let Some(unsent) = unsent.filter(|unsent| sent == 0 || unsent.is_in_part()) {
            return FilteredPut::Sent(Err(unsent));
        }
        #[cfg(feature = "call-cause")]
        if unsent.is_some() {
            wz_session_core::write_failure::forget();
        }
        FilteredPut::Sent(Ok(sent))
    }

    /// Whether `put` goes past the dial role's one link: a node stands for that link, or the run whose
    /// put it is stands for another (`answered::Answered::narrow`).
    #[cfg(all(
        feature = "replay-cache",
        wz_owes_answers,
        any(wz_dial_alone, wz_one_link)
    ))]
    #[cold]
    #[inline(never)]
    fn passes_dial_over(&self, put: &PutOn<'_>) -> bool {
        let mut reached = DroppedOn::none(0);
        reached.insert(0);
        self.narrow_put(put.left_by(), &mut reached);
        reached.is_empty()
    }

    /// Bring `reached`, the faces `put` reaches, down to those it goes to where a run that puts or
    /// one that stands for a link has a say (`Self::narrow_put`), or a periodic job makes it
    /// (`Self::beat_passes`): whether it goes to each of them, as the puts after it do, which are
    /// planned by it. Under the hold `core` is.
    #[cfg(any(wz_face_places, wz_send_lock))]
    #[inline(always)]
    pub(in crate::engine) fn goes_to(
        &self,
        core: &EngineState<L, C, Abi>,
        put: &PutOn<'_>,
        reached: &mut DroppedOn,
    ) -> bool {
        #[cfg(wz_beats_wait)]
        let every = !self.beat_passes(core, put, reached);
        #[cfg(not(wz_beats_wait))]
        let every = true;
        #[cfg(all(feature = "replay-cache", wz_owes_answers))]
        if self.answered.asks() {
            let goes = self.narrow_put(put.left_by(), reached);
            return every && goes == super::super::answered::Goes::ToAll;
        }
        let _ = (core, put, reached);
        every
    }

    /// The faces `put` goes to where those are not all it reaches, read under the hold `core` is
    /// (`Self::goes_to`).
    #[cfg(all(
        wz_put_narrows,
        not(any(wz_face_places, wz_send_lock, wz_dial_alone, wz_one_link))
    ))]
    #[inline(always)]
    fn put_goes_to(&self, core: &EngineState<L, C, Abi>, put: &PutOn<'_>) -> Option<DroppedOn> {
        #[cfg(feature = "replay-cache")]
        let asks = self.answered.asks();
        #[cfg(not(feature = "replay-cache"))]
        let asks = false;
        #[cfg(wz_beats_wait)]
        let beats = put.restates();
        #[cfg(not(wz_beats_wait))]
        let beats = false;
        if asks || beats {
            self.put_narrowed(core, put, asks)
        } else {
            None
        }
    }

    /// [`Self::put_goes_to`] of a put the nodes are asked of, where `asks`, or one that restates.
    #[cfg(all(
        wz_put_narrows,
        not(any(wz_face_places, wz_send_lock, wz_dial_alone, wz_one_link))
    ))]
    #[cold]
    #[inline(never)]
    fn put_narrowed(
        &self,
        core: &EngineState<L, C, Abi>,
        put: &PutOn<'_>,
        asks: bool,
    ) -> Option<DroppedOn> {
        let mut faces = DroppedOn::none(0);
        for at in 0..core.faces.placed().count() {
            faces.insert(at);
        }
        #[cfg(wz_beats_wait)]
        let passes = self.beat_passes(core, put, &mut faces);
        #[cfg(not(wz_beats_wait))]
        let passes = false;
        #[cfg(feature = "replay-cache")]
        let passes = {
            use super::super::answered::Goes;
            let to_all = |goes| matches!(goes, Goes::ToAll | Goes::Held);
            passes || (asks && !to_all(self.narrow_put(put.left_by(), &mut faces)))
        };
        #[cfg(not(feature = "replay-cache"))]
        let _ = asks;
        passes.then_some(faces)
    }

    /// Whether a put no link took, `error` being what its links came to, goes on to the session's
    /// own subscribers, as one no link is up for does: one whose retry was spent with no link
    /// having room for it, and, under `send-without-link = accept`, one a link failed
    /// (`of_a_link`), as zenoh's put hands its own subscribers what it wrote to no
    /// link (`zenoh/src/api/session.rs` @ `let has_local_callbacks = !callbacks.is_empty();`).
    /// Under `refuse` that one is told its failure and handed to none of them, as zenoh-pico's put
    /// delivers locally only once its remote send succeeded
    /// (`vendor/zenoh-pico/src/net/primitives.c` @
    /// `if (ret == _Z_RES_OK && _z_locality_allows_local(allowed_destination)) {`). Asked with
    /// nothing of the session taken: the put may have been dropped behind its holder.
    #[cfg(feature = "local-subscriber")]
    fn hands_on(&self, error: FanoutError) -> bool {
        #[cfg(all(feature = "admission-retry", feature = "listen"))]
        if error == FanoutError::RetrySpent {
            return true;
        }
        crate::engine::room_wait::of_a_link(&Err(error)) && self.accepts_unlinked()
    }

    /// What a put its links' legs came to `sent` on is answered, one of a peer that may be dropped past
    /// the want of room of every link it reached: sent, as zenoh-pico's peer answers, which writes each peer of
    /// its transport and reads none of their writes
    /// (`vendor/zenoh-pico/src/transport/common/tx.c` @
    /// `_z_link_send_wbuf(ztc->_link, &ztc->_wbuf, &curr_peer->_socket);`), and so handed to the
    /// session's own subscribers. Each of those links counted it lost. A client is told, as
    /// zenoh-pico's is of its one socket's write, and a peer under the `peer-drop-told` policy; so is
    /// the program that drives the session (`Self::program_drives`), which makes the put again and
    /// goes on with a chain its link cut.
    /// `told` answers whether its caller is told of the drop all the same: of a put that may not be
    /// dropped, and of one dropped with no link of its own asked, which nothing else tells of: so is
    /// one its groups alone were there for, as zenoh-pico's, whose send on a group answers its
    /// transmit lock and its socket
    /// (`vendor/zenoh-pico/src/transport/common/tx.c` @
    /// `_z_transport_tx_send_n_msg(&zn->_tp._transport._multicast._common, z_msg, reliability, cong_ctrl, NULL);`).
    /// It is asked of such a put alone, so one its links took keeps nothing for it across its sends.
    #[cfg(wz_peer_puts_go_on)]
    #[inline(always)]
    pub(in crate::engine) fn past_its_drop(
        &self,
        sent: Result<usize, FanoutError>,
        told: impl FnOnce() -> bool,
    ) -> Result<usize, FanoutError> {
        match sent {
            Err(FanoutError::HeldConduit) if !told() => self.goes_on_past_a_drop(),
            sent => sent,
        }
    }

    /// [`Self::past_its_drop`] of a put its links dropped, by whose session it is.
    #[cfg(wz_peer_puts_go_on)]
    #[cold]
    #[inline(never)]
    fn goes_on_past_a_drop(&self) -> Result<usize, FanoutError> {
        if self.tells_drops() {
            return Err(FanoutError::HeldConduit);
        }
        #[cfg(feature = "call-cause")]
        wz_session_core::write_failure::forget();
        Ok(0)
    }

    /// Whether a put its groups answered `sent` goes on past them: one none of them failed, and one
    /// that goes on to the session's own subscribers all the same.
    #[cfg(feature = "router")]
    fn goes_past(&self, sent: Result<usize, FanoutError>) -> bool {
        #[cfg(feature = "local-subscriber")]
        {
            sent.err()
                .is_none_or(|error| error.is_in_part() || self.hands_on(error))
        }
        #[cfg(not(feature = "local-subscriber"))]
        {
            sent.is_ok()
        }
    }

    /// Whether the session's own subscribers are handed a put no link took
    /// (`send-without-link = accept`): never in a build whose domain leaves `accept` out.
    #[cfg(feature = "local-subscriber")]
    #[inline(always)]
    fn accepts_unlinked(&self) -> bool {
        wz_session_core::policy::SendWithoutLink::MAY_ACCEPT_UNLINKED && !self.answers_unsent()
    }

    /// The answer to `put`, addressed to a set of nodes one of which its take found no face to reach,
    /// or to a list of which it found none: sent to none, and counted where it names a node.
    #[cfg(feature = "publish-targets")]
    #[cold]
    #[inline(never)]
    fn nodes_unreached(&self, put: &PutOn<'_>) -> FilteredPut {
        let named = match put.by {
            PutBy::Options(opts) => opts.target_nodes(),
            #[cfg(wz_kept_lists)]
            PutBy::Bare(_, own) => own.asks.and_then(|asks| asks.nodes()),
            _ => None,
        };
        if named.is_none_or(|nodes| !nodes.nodes().is_empty()) {
            self.count_unreached();
        }
        FilteredPut::Sent(Err(
            wz_capi_port::StatementNotHonoured::NodesUnreached.into()
        ))
    }

    /// Count a write addressed to a node no link reaches, which goes to nobody, and tell the log at the
    /// first and at each doubling of the count: its caller is answered `Z_OK`, and only one that
    /// hands a report is told more. A warning: the program named who was to have it.
    /// Nothing in a build without `publish-target`, which addresses no write.
    #[cold]
    #[inline(never)]
    pub fn count_unreached(&self) {
        #[cfg(feature = "publish-target")]
        if let Some(so_far) = self.unreached_puts.count() {
            wz_session_core::diag_warn!(
                "publish: a write addressed to a node no link reaches went to nobody; {so_far} so far"
            );
        }
    }

    /// The answer to a put refused for want of a transport (`Answer::Unlinked`): its link lost,
    /// and counted where the program drives the session (`Self::take_writes_not_sent`).
    fn unlinked(&self) -> FilteredPut {
        #[cfg(feature = "call-cause")]
        self.note_last_end();
        self.count_unsent_write();
        FilteredPut::Sent(Err(FanoutError::LinkLost))
    }

    /// The answer to `put`, dropped before any take (`ToPublish::DroppedOn`), its filter's word
    /// letting it through (`Self::way_of`): a take now would wait behind the very send
    /// it was dropped for, as zenoh-pico's put that its held transmit lock drops is answered by
    /// that drop. One its caller names is answered
    /// on that key, as a take answers it; one its write filter names is answered dropped and handed
    /// to none of the session's own subscribers, as zenoh-pico delivers locally only a put its
    /// transport took (`vendor/zenoh-pico/src/net/primitives.c` @
    /// `if (ret == _Z_RES_OK && _z_locality_allows_local(allowed_destination)) {`). Where the
    /// session hands them a put no link took (`Self::accepts_unlinked`), a take of its own reads the
    /// key they are handed it on, as their delivery takes the session after; a plain put asks none,
    /// being plain only where none of them wants it.
    ///
    /// Never asked of a put that waits for its turn on the session (`Self::kept_out_put`).
    #[cfg(not(any(wz_one_link, wz_session_turns)))]
    pub(in crate::engine) fn dropped_answer<'p>(&self, put: &PutOn<'p>) -> Answer<'p> {
        match (put.named, put.by) {
            (PutNamed::Given { keyexpr, .. }, _) => Answer::Through(keyexpr),
            #[cfg(feature = "local-subscriber")]
            (PutNamed::Row(_), PutBy::Options(_)) if self.accepts_unlinked() => {
                self.decide_alone(put, false)
            }
            (PutNamed::Row(_), _) => Answer::Dropped,
        }
    }

    /// What a droppable put comes to whose turn on the session, or on the send lock its faces share,
    /// did not come within its one wait (`Self::live_in_turn`, `Self::send_to_publish`): dropped
    /// before anything was decided of it, `told` its caller and counted lost once. None of the
    /// session's own subscribers is handed it, as their table lies under the session's lock, which
    /// would be another wait.
    #[cfg(wz_session_turns)]
    #[cold]
    #[inline(never)]
    fn kept_out_put<'p>(&self, told: bool) -> (Answer<'p>, Result<usize, FanoutError>) {
        self.count_unsent_drop();
        self.count_kept_out(1);
        let sent = if told {
            Err(FanoutError::HeldConduit)
        } else {
            Ok(0)
        };
        (Answer::Dropped, sent)
    }

    /// The answer to a put on a closed session, which sent nothing of it. One inside a call the
    /// session's links make into the program is answered as that call is, whatever became of the
    /// session.
    #[cold]
    pub(in crate::engine) fn closed_answer<'p>(&self) -> Answer<'p> {
        #[cfg(feature = "app-transport")]
        if self.is_in_program_call() {
            return Answer::InCall;
        }
        Answer::Closed
    }

    /// What a put on a closed session is told: its end, as a put its door finds closed is. One that
    /// ended with its last link, closed by nobody, takes the put where it takes any message no link
    /// sent (`Self::answers_unsent`).
    #[cold]
    pub(in crate::engine) fn closed_put(&self) -> Result<usize, FanoutError> {
        let told = self.is_closing();
        #[cfg(wz_answers_unsent)]
        let told = told || self.answers_unsent();
        if told {
            Err(FanoutError::SessionClosed)
        } else {
            Ok(0)
        }
    }

    /// The answer to `put` where no take that sends it decided it (no link took it, its
    /// destination admits no peer, or it was dropped before) or a leg waits for its link's room
    /// before it takes the session: read now by a take of its own, nothing sent
    /// (`Self::decide_put`), a closed session's as [`Self::closed_answer`] says. One that goes
    /// `to_links`, the session's own, is refused there where it holds no transport. Where one
    /// thread sends on the dial role's one face, the put's one leg decides every put
    /// (`Self::put_legs`).
    // Out of line: a put whose take decided it takes none of this.
    #[cfg(all(
        not(any(wz_one_link, wz_session_turns)),
        any(not(wz_send_lock), feature = "local-subscriber")
    ))]
    #[inline(never)]
    pub(in crate::engine) fn decide_alone<'p>(
        &self,
        put: &PutOn<'p>,
        to_links: bool,
    ) -> Answer<'p> {
        if let Some(answer) = self.decided_untaken(put, to_links) {
            return answer;
        }
        match Fresh::live(self) {
            Some(fresh) => self.decided_by(&fresh, put, to_links),
            None => self.closed_answer(),
        }
    }

    /// `Self::decide_alone` of a put whose one wait before a drop is `drops`: its take waits for the
    /// session within that, and `None` is the put that another thread held it from.
    #[cfg(all(wz_session_turns, wz_face_places))]
    #[inline(never)]
    fn decide_in_turn<'p>(
        &self,
        put: &PutOn<'p>,
        to_links: bool,
        drops: crate::engine::room_wait::Drops<'_>,
    ) -> Option<Answer<'p>> {
        if let Some(answer) = self.decided_untaken(put, to_links) {
            return Some(answer);
        }
        match Fresh::in_turn(self, drops) {
            Ok(fresh) => Some(self.decided_by(&fresh, put, to_links)),
            Err(NoTake::Closed) => Some(self.closed_answer()),
            Err(NoTake::Held) => None,
        }
    }

    /// The answer to `put` no take is made for: one of no publisher, whose session judges neither its
    /// target nor its transport.
    #[cfg(all(
        not(wz_one_link),
        any(
            wz_face_places,
            all(
                not(wz_session_turns),
                any(not(wz_send_lock), feature = "local-subscriber")
            )
        )
    ))]
    #[inline(always)]
    fn decided_untaken<'p>(&self, put: &PutOn<'p>, to_links: bool) -> Option<Answer<'p>> {
        let given = match put.named {
            PutNamed::Given { keyexpr, .. } => Some(keyexpr),
            PutNamed::Row(_) => None,
        };
        // A publish to a set of nodes is judged by its target under a take, whoever made it.
        #[cfg(feature = "publish-targets")]
        let judged = matches!(put.by, PutBy::Options(opts) if opts.target_nodes().is_some());
        #[cfg(not(feature = "publish-targets"))]
        let judged = false;
        // So is one its links are to carry, by the session's transport, in a build whose sessions
        // may refuse a write for want of one.
        let judged =
            judged || (to_links && wz_session_core::policy::SendWithoutLink::MAY_REFUSE_UNLINKED);
        // A publish no publisher made has no filter to ask, and takes nothing to learn it.
        if let (Some(keyexpr), PutBy::Options(_), false) = (given, put.by, judged) {
            return Some(if self.shut().is_some() {
                self.closed_answer()
            } else {
                Answer::Through(keyexpr)
            });
        }
        None
    }

    /// The answer to `put` by what the take `fresh` is reads, nothing sent.
    #[cfg(all(
        not(wz_one_link),
        any(
            wz_face_places,
            all(
                not(wz_session_turns),
                any(not(wz_send_lock), feature = "local-subscriber")
            )
        )
    ))]
    #[inline(always)]
    fn decided_by<'p>(
        &self,
        fresh: &Fresh<'_, L, C, Abi>,
        put: &PutOn<'p>,
        to_links: bool,
    ) -> Answer<'p> {
        let mut record = None;
        // Held until the answer is returned, as the take it was decided under.
        let goes = fresh.decide(|state| {
            #[cfg(feature = "router")]
            if to_links && self.router().is_some() {
                return PutGoes::Unsent(Answer::Again);
            }
            Self::decide_put(
                state,
                put,
                &mut record,
                to_links,
                #[cfg(feature = "publish-targets")]
                self.own_node(),
            )
        });
        match goes {
            PutGoes::Unsent(answer) => answer,
            PutGoes::Sent(sent) => Answer::Through(sent.put.keyexpr),
        }
    }

    /// The key `put` is named by and its wire form, read under the take `core` is, `row` its
    /// filter's row as the take looked it up: the caller's, or, for a write of a filter's entity,
    /// the key the row keeps and the declaration it holds that names the whole key, the literal
    /// where it holds none, as the entity was declared with them. `None` for a filter the tables hold no more.
    #[inline(always)]
    pub(in crate::engine) fn key_of<'p>(
        core: &EngineState<L, C, Abi>,
        put: &PutOn<'p>,
        row: Option<
            &wz_session_core::session_tables::WriteFilterRow<
                <RowPolicy as wz_session_core::bounded::Storage>::Key,
            >,
        >,
    ) -> Option<PutKey<'p>> {
        match put.named {
            PutNamed::Given { keyexpr, wire } => Some(PutKey {
                keyexpr,
                // A key the program named by a declaration the session holds back still goes
                // whole, to the links and the groups alike (`declared-key-announce`).
                wire: match sent_wire(tables(&core.app), wire) {
                    Some(wire) => PutWire::Given(wire),
                    None => PutWire::Row(WireKey::literal()),
                },
                links: RowLinks::ANY,
                node: None,
                #[cfg(feature = "link-history-gate")]
                gate: match put.by {
                    PutBy::Options(opts) => match opts.publisher {
                        Some(filter) => Self::gates_of_publisher(core, filter)?,
                        None => None,
                    },
                    PutBy::Plain(_) | PutBy::Bare(..) => None,
                },
            }),
            PutNamed::Row(filter) => {
                // SAFETY: the filter stands across its entity's put: its entity's owner, the one
                // that retracts it, cannot while the put runs (`Self::row_key`).
                let key = unsafe { Self::row_key(core, row?) };
                Some(Self::gated_key(core, key, filter))
            }
        }
    }

    /// The key the write filter's `row` keeps for its entity and its wire form: the declaration
    /// the row holds that names the whole key, the literal where it holds none, as the entity was
    /// declared with them.
    ///
    /// # Safety
    /// The filter stands for `'p`: the key's text lies in the session's key arena, unmoved while
    /// the row does, and is read past the take `core` is. The filter's entity is the one that
    /// retracts it, by its owner's undeclaration, which cannot run while one of the entity's own
    /// puts does: a C program that undeclares a publisher on one thread while it puts on the same
    /// publisher on another already breaks the ABI's contract, which reads the handle the
    /// undeclaration lets go of.
    #[inline(always)]
    pub(in crate::engine) unsafe fn row_key<'p>(
        core: &EngineState<L, C, Abi>,
        row: &wz_session_core::session_tables::WriteFilterRow<
            <RowPolicy as wz_session_core::bounded::Storage>::Key,
        >,
    ) -> PutKey<'p> {
        // SAFETY: the caller's.
        let keyexpr: &'p str = unsafe { &*core::ptr::from_ref::<str>(row.key()) };
        let declared = row
            .own()
            .and_then(|own| Some((own, tables(&core.app).keyexpr(own)?.id())));
        let wire = match declared {
            Some((own, id)) => WireKey::aliased_tail(id, 0).at_row(Some(own)),
            None => WireKey::literal(),
        };
        PutKey {
            keyexpr,
            wire: PutWire::Row(wire),
            links: row.links(),
            node: row.node(),
            // Read by the caller, who holds the filter's id (`Self::gated_key`).
            #[cfg(feature = "link-history-gate")]
            gate: None,
        }
    }

    /// What the faces' peers are asked on `keyexpr`, the key of a put whose write filter's row is
    /// `row` and that says it may go to `destination` (`FilterMatch::under`), a put no filter names
    /// among them; `None` where the put goes to every face and every group.
    #[inline(always)]
    pub(in crate::engine) fn put_match<'p>(
        core: &EngineState<L, C, Abi>,
        row: Option<
            &wz_session_core::session_tables::WriteFilterRow<
                <RowPolicy as wz_session_core::bounded::Storage>::Key,
            >,
        >,
        keyexpr: &'p str,
        destination: Option<Locality>,
    ) -> Option<FilterMatch<'p>> {
        match row {
            Some(row) => Self::row_match(core, row, keyexpr, destination),
            None => Self::match_on(core, Plane::Subscribers, keyexpr, || None),
        }
    }

    /// What the gates of the publisher holding write filter `filter` read now, for a put that lends
    /// its own key and names the publisher (`PublishOptions::publisher`). `None` for a filter the
    /// tables hold no more: its publisher went with its session, and its gate with it, so the put
    /// is sent nowhere.
    #[cfg(feature = "link-history-gate")]
    pub(in crate::engine) fn gates_of_publisher(
        core: &EngineState<L, C, Abi>,
        filter: FilterId,
    ) -> Option<Option<crate::engine::history_gates::GatedBy>> {
        tables(&core.app).kept_write_filter(row_of(filter)?)?;
        Some(
            core.engine
                .history_gates
                .gated_by(row_of(filter), || core.engine.now_us()),
        )
    }

    /// `key`, read off write filter `filter`'s row under the take `core` is, with what its
    /// publisher's gates read now, in their own table: as it is in a build that gates none.
    #[inline(always)]
    pub(in crate::engine) fn gated_key<'p>(
        core: &EngineState<L, C, Abi>,
        key: PutKey<'p>,
        filter: FilterId,
    ) -> PutKey<'p> {
        #[cfg(feature = "link-history-gate")]
        {
            PutKey {
                gate: core
                    .engine
                    .history_gates
                    .gated_by(row_of(filter), || core.engine.now_us()),
                ..key
            }
        }
        #[cfg(not(feature = "link-history-gate"))]
        {
            let _ = (core, filter);
            key
        }
    }

    /// `put` where one thread runs the dial role's one face (`Self::put_on_links`), in one body
    /// under that face's place and one take of the session, as zenoh-pico's put on one link writes
    /// its transport: decided whether or not it is `remote` (`Self::decide_put`), and sent where
    /// it is, from its plan, its plain way or its options. Nothing else holds the place or the
    /// session, so nothing is tried, and the link is asked for room as `Self::on_dial` names. The
    /// answer to the put, with what its send came to.
    #[cfg(wz_one_link)]
    fn put_on_dial<'p>(
        &self,
        put: &PutOn<'p>,
        droppable: bool,
        remote: bool,
    ) -> (Answer<'p>, Result<usize, FanoutError>) {
        let Ok(held) = self.place_for_door(self.direct.dial()) else {
            return (self.closed_answer(), Ok(0));
        };
        let ((answer, sent), refused) = self.on_dial(held, droppable, |tx: LinkTxOf<'_, C, L>| {
            let Some(fresh) = Fresh::live(self) else {
                return (self.closed_answer(), Ok(0));
            };
            let mut record = None;
            let goes = fresh.decide(|state| {
                Self::decide_put(
                    state,
                    put,
                    &mut record,
                    remote,
                    #[cfg(feature = "publish-targets")]
                    self.own_node(),
                )
            });
            let core = fresh.taken();
            let decided = match &goes {
                PutGoes::Unsent(answer) => return (*answer, Ok(0)),
                PutGoes::Sent(decided) => decided,
            };
            // Read where the decision wrote it: the record is a put's largest value.
            let Decided {
                put: publication,
                planned,
                plans,
            } = decided;
            let answer = Answer::Through(publication.keyexpr);
            if !remote {
                return (answer, Ok(0));
            }
            // Named in the session's tables by this leg alone, a plain put that reaches a face up
            // is counted for the tests, as the face places' leg counts one.
            #[cfg(all(test, feature = "std"))]
            if planned.is_some() {
                self.takes.plans.fetch_add(1, Ordering::Relaxed);
            } else if matches!(put.by, PutBy::Plain(_) | PutBy::Bare(..))
                && core.0.up_wires_at().next().is_some()
            {
                self.takes.namings.fetch_add(1, Ordering::Relaxed);
            }
            // What the link is owed of the declarations leaves before the put, written before the
            // key is named so the put names what the link was told (`Self::leg_of`); a build that
            // tells each change as it is made owes it nothing.
            #[cfg(not(wz_told_at_once))]
            let core = {
                let mut core = core;
                self.write_told_under(&mut core.0, tx);
                core
            };
            // The plan's own leg while the plan stands, else the key named now; an empty key names
            // nothing a link carries.
            let leg = match planned {
                Some(planned) => LinkLeg {
                    put: &publication.body,
                    named: planned.key(),
                    planned: true,
                    #[cfg(wz_write_reports)]
                    report: None,
                },
                None => match Self::leg_of(&core.0, publication) {
                    Some(leg) => leg,
                    None => return (answer, Err(FanoutError::ExceedsCapacity)),
                },
            };
            // A bare put that found no plan plans its way.
            if *plans {
                self.keep_plan(&core.0, put, leg.named, tx);
            }
            // The link is sent the put while the session's record of it is up, as every form sends
            // only the faces that are.
            let up = Self::up_alone(&core.0, leg.put.reach);
            #[cfg(feature = "transport-shm")]
            self.plan_shm_uses(
                &core.0,
                put,
                publication.keyexpr,
                publication.body.kind,
                up.then_some(0).into_iter(),
            );
            let Some(alone) = tx.alone_wire().filter(|_| up) else {
                return (answer, Ok(0));
            };
            let sent = Leg::Taken(&leg).send_to(&alone.actions, FaceSend::Send, 0);
            debug_assert_ne!(
                sent.fate,
                LegFate::NoRoom,
                "a link that waits for its room in place has room or refuses the send"
            );
            #[cfg(test)]
            {
                self.takes.place_tries.fetch_add(1, Ordering::Relaxed);
                self.takes
                    .planned
                    .fetch_add(usize::from(sent.planned), Ordering::Relaxed);
            }
            (answer, sent.failed.map_or(Ok(0), Err))
        });
        // A face with no room for a sender that waits for none (`Self::waits_for_no_room`) drops
        // the put, or refuses one that may not be dropped.
        let sent = if !refused {
            sent
        } else {
            self.count_unsent_drop();
            #[cfg(all(feature = "replay-cache", wz_owes_answers))]
            if self.comes_back() {
                self.answered.lacks_dial();
            }
            if droppable {
                self.dropped_for_room()
            } else {
                Err(FanoutError::NoRoom)
            }
        };
        (answer, sent)
    }

    /// What a leg of `put` answers when the put was dropped before anything of the session was
    /// taken: behind a send that holds the session (`ToPublish::DroppedOn`), or at the one face's
    /// place another send holds (`direct`), `told` when its caller is told (the pico profile).
    /// Its filter's word let it through before any leg (`Self::way_of`); a leg after the first
    /// sends as the first answered. Where the session's other faces are owed
    /// the put (the one-lock form with faces of its own), it is handed to the next holder of the session
    /// (`Self::send_handed_now`), by its options or by the plain way it rides, which makes options
    /// of the same put; a bare put of a filter that keeps no plain way is not plain here, and is
    /// answered so before anything of it is dropped or counted, its caller's put by options being
    /// the one that is. One whose faces taken are all links nodes keep it for is dropped nowhere: it is
    /// answered as sent, and not counted. Otherwise it is the one drop counted, and answered as its drop.
    #[cfg(not(any(wz_face_places, wz_send_lock, wz_one_link)))]
    pub(in crate::engine) fn dropped_leg<'p>(
        &self,
        put: &PutOn<'p>,
        asked: &Asked<'p>,
        told: bool,
        #[cfg(all(wz_one_lock, any(feature = "listen", feature = "group")))] faces: DroppedOn,
    ) -> Result<usize, FanoutError> {
        #[cfg(all(
            feature = "replay-cache",
            wz_owes_answers,
            wz_one_lock,
            any(feature = "listen", feature = "group")
        ))]
        let (faces, dropped) = self.past_the_nodes(put, faces);
        #[cfg(not(all(
            feature = "replay-cache",
            wz_owes_answers,
            wz_one_lock,
            any(feature = "listen", feature = "group")
        )))]
        let dropped = true;
        // A put kept for the faces it was not dropped on is theirs to receive, and its caller is
        // answered as for a put another face's link took (`SendWait::answer`); one those faces
        // lose before it is sent is dropped there, as any put a face loses.
        #[cfg(all(wz_one_lock, any(feature = "listen", feature = "group")))]
        let kept = {
            let plain;
            let opts = match put.by {
                PutBy::Options(opts) => opts,
                PutBy::Plain(_) | PutBy::Bare(..) => match self.dropped_way(put) {
                    Some(params) => {
                        let mut opts = params.options();
                        if let Some(body) = put.by.body() {
                            body.clone().lay_under(&mut opts);
                        }
                        plain = opts;
                        &plain
                    }
                    None => {
                        asked.answer_first(Answer::NotPlain);
                        return Ok(0);
                    }
                },
            };
            // A put of the all-or-none form dropped on a face is dropped on every face: the holder
            // it were handed to would send it to the faces it was not dropped on.
            #[cfg(wz_atomic_tx)]
            let handed = !opts.atomic_tx;
            #[cfg(not(wz_atomic_tx))]
            let handed = true;
            // A put is kept only for a face that holds a place it is owed on: one dropped on every
            // face, or on each face that holds a place, is kept for none, and its caller is told
            // as of a put the held session dropped.
            let owed = self.rooms.owes_any(&faces);
            handed
                && self.hand_off(
                    Self::handed_key(put),
                    Self::handed_payload(put),
                    opts,
                    faces,
                )
                && owed
        };
        #[cfg(not(all(wz_one_lock, any(feature = "listen", feature = "group"))))]
        let kept = false;
        if dropped {
            self.count_unsent_drop();
        }
        asked.answer_first(self.dropped_answer(put));
        if told && dropped && !kept {
            Err(FanoutError::HeldConduit)
        } else {
            Ok(0)
        }
    }

    /// `faces`, those `put` was dropped on, with each face added whose link a node keeps the put for
    /// (`Self::narrow_put`), and whether it was dropped on one it goes to. The holder it is handed to
    /// passes them all over, asking the nodes nothing: who sends a put to a link is decided as the put is
    /// made, and a node let go of since kept it still.
    #[cfg(all(
        feature = "replay-cache",
        wz_owes_answers,
        wz_one_lock,
        any(feature = "listen", feature = "group")
    ))]
    fn past_the_nodes(&self, put: &PutOn<'_>, mut faces: DroppedOn) -> (DroppedOn, bool) {
        if !self.answered.asks() {
            return (faces, true);
        }
        let places = 0..crate::arena::MAX_FACE_SETS;
        let mut goes = DroppedOn::none(0);
        places.clone().for_each(|at| goes.insert(at));
        self.narrow_put(put.left_by(), &mut goes);
        let dropped = places
            .clone()
            .any(|at| faces.contains(at) && goes.contains(at));
        places
            .filter(|&at| !goes.contains(at))
            .for_each(|at| faces.insert(at));
        (faces, dropped)
    }

    /// `put`'s legs where the faces share the session's lock or the dial role's face is the only
    /// face (`Self::put_on_links`), each through `Self::put_leg`. Where the dial role's face is
    /// the only face, a put waits for its face's room as every send that waits does, with nothing
    /// held, within its own wait (`Self::on_dial_unheld`); elsewhere within `wait`, the put's.
    /// Where one thread sends on that face, `Self::put_on_dial` sends the put instead.
    #[cfg(not(any(wz_face_places, wz_send_lock, wz_one_link)))]
    pub(in crate::engine) fn put_legs<'p>(
        &self,
        put: &PutOn<'p>,
        asked: &Asked<'p>,
        droppable: bool,
        #[cfg(not(wz_dial_alone))] wait: &SendWait,
    ) -> Result<usize, FanoutError> {
        // A put dropped at a face's place another send holds, before anything of the session is
        // taken, is answered as one dropped behind the session. The one-lock form holds no place
        // apart from the session's lock and asks this never.
        let dropped = |told| {
            self.dropped_leg(
                put,
                asked,
                told,
                // Named as every face: no place of a face was read for it.
                #[cfg(all(wz_one_lock, any(feature = "listen", feature = "group")))]
                self.rooms.dropped_on(usize::MAX),
            )
        };
        // Where the dial role's face is the only face, every put waits for its room with nothing
        // held, by passes of the face's place (`Self::on_dial_unheld`).
        #[cfg(wz_dial_alone)]
        {
            let wait = put.wait(droppable);
            #[cfg(all(wz_link_pipeline, wz_send_waits))]
            wait.goes_first(put.by.block_first());
            self.on_dial_unheld(
                &wait,
                |tx: LinkTxOf<'_, C, L>, first_pass| self.put_leg(put, asked, tx, first_pass),
                dropped,
            )
        }
        // Elsewhere the leg's own passes wait for it (`Self::fan_out_unheld`).
        #[cfg(not(wz_dial_alone))]
        {
            self.on_faces(
                droppable,
                |tx: LinkTxOf<'_, C, L>| self.put_leg(put, asked, tx, wait),
                dropped,
            )
        }
    }

    /// `put`'s leg through `tx`, what the caller holds of the one link (`Self::put_on_links`):
    /// the session taken as the put's options say, the put answered by the first leg that holds
    /// it (`Self::decide_put`), and sent from its plan, from its plain way or from its options,
    /// by passes that wait for room with the session let go of (`Self::fan_out_unheld`). A
    /// droppable put is dropped behind a holder of the session on its `first_pass` alone, which
    /// is every leg's where the leg's own passes wait for room (`wait`). A build that sends each
    /// face's leg apart, or every face under the session's send lock, decides a put once for its
    /// faces instead (`Self::put_on_faces`).
    #[cfg(not(any(wz_face_places, wz_send_lock, wz_one_link)))]
    #[inline(always)]
    pub(in crate::engine) fn put_leg<'p>(
        &self,
        put: &PutOn<'p>,
        asked: &Asked<'p>,
        tx: LinkTxOf<'_, C, L>,
        #[cfg(wz_dial_alone)] first_pass: bool,
        #[cfg(not(wz_dial_alone))] wait: &SendWait,
    ) -> Result<usize, FanoutError> {
        if asked.stops() {
            return Ok(0);
        }
        #[cfg(not(wz_dial_alone))]
        let first_pass = true;
        let droppable = self.drops_put(&put.by);
        let leg = tx.leg_place();
        // Dropped behind a holder of the session on its first pass alone: a pass after it is of a
        // put that waits for its room, which takes the session as a blocking put does.
        let fresh = match Fresh::to_publish(
            self,
            droppable && first_pass,
            leg,
            #[cfg(wz_held_turns)]
            wait.began(),
        ) {
            ToPublish::Live(fresh) => fresh,
            ToPublish::Closed => {
                asked.answer_first(self.closed_answer());
                return Ok(0);
            }
            ToPublish::DroppedOn {
                #[cfg(all(wz_one_lock, any(feature = "listen", feature = "group")))]
                faces,
                told,
                ..
            } => {
                return self.dropped_leg(
                    put,
                    asked,
                    told,
                    #[cfg(all(wz_one_lock, any(feature = "listen", feature = "group")))]
                    faces,
                );
            }
        };
        // The first leg alone plans the put's way: a leg after it that found no plan was sent as
        // the first was named, and asks the links nothing again.
        let first = asked.first();
        let mut record = None;
        #[cfg_attr(not(wz_two_ways), allow(unused_mut))]
        let mut goes = fresh.decide(|state| {
            // A leg after the first is of a put answered already, which no door makes again.
            #[cfg(any(test, feature = "filter-room"))]
            if first && self.rides_anew(put, droppable) {
                return PutGoes::Unsent(Answer::NotPlain);
            }
            Self::decide_put(
                state,
                put,
                &mut record,
                true,
                #[cfg(feature = "publish-targets")]
                self.own_node(),
            )
        });
        let core = fresh.taken();
        #[cfg(wz_two_ways)]
        if first {
            self.number_both_ways(&core.0, put, &mut goes);
        }
        let decided = match &goes {
            PutGoes::Unsent(answer) => {
                // The one leg of the dial role's one face is decided anew on each pass, and one whose
                // link was lost as it waited for room is answered as it is found then, nothing of it
                // sent.
                #[cfg(wz_dial_alone)]
                asked.answer.set(Some(*answer));
                #[cfg(not(wz_dial_alone))]
                asked.answer_first(*answer);
                return Ok(0);
            }
            PutGoes::Sent(decided) => decided,
        };
        // Named in the session's tables by a face's leg alone (`publish_through`), a plain put that
        // reaches a face up is counted for the tests, as the face places' leg counts one.
        #[cfg(all(test, feature = "std"))]
        let plain_named = matches!(put.by, PutBy::Plain(_) | PutBy::Bare(..))
            && decided.planned.is_none()
            && core.0.up_wires_at().next().is_some();
        // Read where the decision wrote it: the record is a put's largest value.
        let Decided {
            put: publication,
            planned,
            plans,
        } = decided;
        let keyexpr = publication.keyexpr;
        #[cfg(all(wz_put_narrows, not(wz_dial_alone)))]
        let to = &self.put_goes_to(&core.0, put);
        #[cfg(any(wz_puts_let_go, wz_peer_puts_go_on))]
        asked
            .found_link
            .set(core.0.up_wires_on(publication.body.reach).next().is_some());
        // A put addressed to a list of nodes goes on as any put does, to the faces of those
        // reached; one addressed to a set goes to the face of every node of the set under its
        // promise of room, or to none (`Self::nodes_on_links`).
        #[cfg(all(feature = "publish-targets", wz_promises))]
        if let PutBy::Options(opts) = put.by {
            if opts.target_nodes().is_some_and(|nodes| nodes.all_or_none()) {
                let pass = self.nodes_on_links(
                    core,
                    publication,
                    #[cfg(wz_put_narrows)]
                    to.as_ref(),
                    droppable,
                    wait,
                );
                let (answer, sent) = self.nodes_answer(pass, droppable, keyexpr, wait);
                asked.answer_first(answer);
                return sent;
            }
        }
        // A put that states the all-or-none form or an admission retry is sent by passes of its
        // own (`Self::atomic_on_links`, `Self::retry_on_links`), each naming its key in the
        // session's tables.
        #[cfg(any(wz_atomic_tx, all(feature = "admission-retry", feature = "listen")))]
        if let PutBy::Options(opts) = put.by {
            #[cfg(wz_atomic_tx)]
            if opts.atomic_tx {
                let sent = self.atomic_on_links(
                    core,
                    publication,
                    #[cfg(wz_put_narrows)]
                    to.as_ref(),
                    opts.admission_retry,
                    wait,
                );
                let (answer, sent) = match sent {
                    Ok(Some(sent)) => (Answer::Through(keyexpr), Ok(sent)),
                    // Sent to no face, and so handed to no subscriber of the session.
                    Ok(None) => (Answer::Dropped, atomic::unsent(opts.admission_retry)),
                    Err(error) => (Answer::Through(keyexpr), Err(error)),
                };
                asked.answer_first(answer);
                return sent;
            }
            #[cfg(all(feature = "admission-retry", feature = "listen"))]
            if let Some(retry) = opts.admission_retry {
                asked.answer_first(Answer::Through(keyexpr));
                let retried = Retried {
                    retry,
                    #[cfg(wz_put_narrows)]
                    to: to.as_ref(),
                    #[cfg(feature = "publish-reached-targets")]
                    listed: put.by.listed(),
                    #[cfg(not(wz_put_narrows))]
                    borrows: core::marker::PhantomData,
                };
                return self.retry_on_links(core, publication, retried, wait);
            }
        }
        asked.answer_first(Answer::Through(keyexpr));
        #[cfg(all(test, feature = "std"))]
        if planned.is_some() {
            self.takes.plans.fetch_add(1, Ordering::Relaxed);
        } else if plain_named {
            self.takes.namings.fetch_add(1, Ordering::Relaxed);
        }
        // What the faces are owed of the declarations leaves before the put, written before the
        // key is named so the put names what every face was told (`Self::leg_of`); a build that
        // tells each change as it is made owes them nothing.
        #[cfg(all(not(wz_plans), not(wz_told_at_once)))]
        let core = {
            let mut core = core;
            self.write_told_under(&mut core.0, tx);
            core
        };
        // One leg whichever way the put was named, and one send of it: the plan's own leg while the
        // plan stands, else the key named now, whose first bare put with no plan plans its way
        // as it is sent. The plan is what this path reads, never a second path beside it. An
        // empty key names nothing a link carries.
        let leg = match planned {
            Some(planned) => Some(LinkLeg {
                put: &publication.body,
                named: planned.key(),
                planned: true,
                #[cfg(wz_write_reports)]
                report: None,
            }),
            None => Self::leg_of(&core.0, publication),
        };
        let plan = (*plans && first).then_some(put);
        // The first pass walks the faces this take finds up and reached, and each pass after it
        // some of those alone (`Self::send_on_links`), so what is counted here no leg exceeds.
        #[cfg(feature = "transport-shm")]
        if leg.is_some() {
            let reach = publication.body.reach;
            self.plan_shm_uses(
                &core.0,
                put,
                keyexpr,
                publication.body.kind,
                core.0.up_wires_on(reach).map(|(at, _)| at),
                #[cfg(feature = "group")]
                Some(core.0.groups_reached(&reach)),
            );
        }
        // A blocking leg that holds its face alone is sent with that face's send place held and
        // nothing of the session, as zenoh-pico's blocking put sends under its transmit lock
        // alone: every wait of its send for the link's room (each fragment's of a chain) would
        // otherwise hold up every other face's leg and the read. A bare put is judged by how its
        // caller says it rides, so it is sent so too.
        if !droppable && <CoopForm as ThreadForm>::OTHER_THREADS {
            if let Some(alone) = tx.alone_wire() {
                return self.publish_alone(core, publication, leg, alone, tx, plan);
            }
        }
        // A put whose faces are sent under the session's lock waits for their room with the
        // session let go of (`Self::fan_out_unheld`), as zenoh-pico's put waits for its socket
        // with nothing of the session held, within its own wait, a droppable one's
        // `wait_before_drop`: its first pass sends this leg, and each after it the key named
        // afresh.
        #[cfg(not(wz_dial_alone))]
        {
            self.fan_out_unheld(
                core,
                publication,
                TakenLeg {
                    leg,
                    plan,
                    #[cfg(wz_put_narrows)]
                    to: to.as_ref(),
                },
                tx,
                wait,
            )
        }
        // Where the dial role's face is the only face, the put is sent under the session's lock
        // within a pass its caller makes with the face's place held (`Self::on_dial_unheld`),
        // which names how the link is asked for room.
        #[cfg(wz_dial_alone)]
        {
            // Marked as the holder for as long as it holds the session: a droppable publish
            // that finds it held between this one's sends tries the session again, where one
            // behind what is not a publish waits for it.
            let publishing = SendingOn::enter(&self.sending_on, Holder::Publish);
            let outcome = match &leg {
                Some(leg) => self.send_on_dial(&core.0, leg, tx),
                None => Err(FanoutError::ExceedsCapacity),
            };
            if let (Some(filtered), Some(leg)) = (plan, &leg) {
                self.keep_plan(&core.0, filtered, leg.named, tx);
            }
            drop(publishing);
            drop(core);
            outcome
        }
    }

    /// What a write sent as `kept` keeps it is made of: the head its take kept, the key that head
    /// names, and how it rides, by its own `way` where the write states one (`Self::own_way`).
    /// `None` for a put of the groups, which keeps no head.
    ///
    /// # Safety
    /// As for `Kept::named`: the filter stands across its entity's put.
    #[cfg(wz_prepared_puts)]
    #[inline(always)]
    unsafe fn kept_parts<'k>(
        kept: &Kept,
        way: Option<PlainPutParams>,
    ) -> Option<(
        KeptKey<'k>,
        lent_push::KeptHead,
        wz_session_core::session_actions::SendAs,
    )> {
        let head = kept.head()?;
        // SAFETY: the caller's contract.
        let named = KeptKey::of(|| unsafe { kept.named() })?;
        Some(match way {
            None => (named, head, kept.send()),
            Some(way) => (named, head.riding(way.qos), way.send),
        })
    }

    /// `put`'s legs sent as a take kept them (`HeldPuts`), with nothing of the session taken but the
    /// place each leg is sent under: its key, head and facts what that take wrote, copied out of
    /// their slot under no lock, its faces those it reached, sent as a take's legs are
    /// (`Self::send_prepared`), as zenoh-pico's put takes no lock but its transmit lock. A put of
    /// a session that sends it to its groups alone is sent them so (`Self::put_prepared_group`),
    /// its one kept put read once whichever of the two it is. What a kept put stands on, a row's way
    /// and node and the verdicts, moves only under the session's lock, whose hold forgets every one
    /// before it lets go (`Declarations::publish_verdicts`), so a put that reads one is sent as a
    /// take begun then would have sent it. `None` where none stands (`Self::keep_plan`); a take
    /// sends it.
    #[cfg(wz_face_places)]
    #[inline(always)]
    fn put_prepared(
        &self,
        filter: FilterId,
        payload: RunRef<'_>,
        own: KeptOwn<'_>,
        #[cfg(wz_kept_asks)] asked: Option<&direct::KeptAsks<'_>>,
        #[cfg(feature = "group")] joins_groups: bool,
    ) -> Option<Result<usize, FanoutError>> {
        #[cfg(feature = "group")]
        if joins_groups {
            // A write that asks something of its faces is the take's to answer for the groups.
            #[cfg(wz_kept_asks)]
            if asked.is_some() {
                return None;
            }
            if !self.puts_to_groups_alone() {
                return None;
            }
            return self.put_prepared_group(filter, payload, own);
        }
        let filter = row_of(filter)?;
        // A prepared put is forgotten only as a hold lets go, so a put on a thread that held the
        // session would read one kept before a write of that same hold standing. The session's lock
        // is not reentrant and no callback runs under it, so none does.
        debug_assert_ne!(
            wz_platform::sync::SessionHeld::held_on_this_thread(core::ptr::from_ref(self).cast()),
            Some(true),
            "a prepared put is read on a thread that holds its session"
        );
        // A plan stands for the session's life: none is read once its close began or it ended, so
        // a put that reads one was taken before the close, as one past the door's reading of the
        // session is (`Self::life`).
        if self.is_closing() || self.shut().is_some() {
            return None;
        }
        let (kept, reached) = self.prepared.read(filter, own.body.is_some())?;
        let reached = &reached;
        #[cfg(wz_kept_asks)]
        let mut narrowed = None;
        let way = Self::own_way(own.levels)?;
        let droppable = self.kept_drops(&kept, way);
        // SAFETY: the filter stands across its entity's put, as a take's read of its key relies on
        // (`Self::row_key`): its owner, the one that lets it go, cannot while the put runs.
        let (named, head, rides) = unsafe { Self::kept_parts(&kept, way) }?;
        // Asked once nothing is left that would hand the write to a take, which notes its report
        // anew.
        #[cfg(wz_kept_asks)]
        let reached = self.ask_of_kept(asked, reached, &mut narrowed)?;
        #[cfg(not(wz_keeps_puts))]
        let beside = Self::kept_report(
            #[cfg(wz_kept_asks)]
            asked,
        );
        #[cfg(wz_keeps_puts)]
        let beside = KeptBeside {
            #[cfg(wz_write_reports)]
            report: Self::kept_report(
                #[cfg(wz_kept_asks)]
                asked,
            ),
            // SAFETY: as for the key above: the filter stands across its entity's put.
            text: unsafe { kept.text() },
        };
        let put = HeadPut::of(head, payload);
        let whole = put.saying(own.body);
        let put = KeptPut::of(named, &put, &whole, rides, beside);
        let beside = match own.body {
            Some(KeptBody::Said(body)) => body.attachment.map_or(0, <[u8]>::len),
            Some(KeptBody::Laid(laid)) => laid.len(),
            None => 0,
        };
        let carries = payload.len().saturating_add(beside);
        let sent = self.send_prepared(Leg::Kept(&put), reached, droppable, carries)?;
        #[cfg(test)]
        {
            #[cfg(feature = "std")]
            self.takes.plans.fetch_add(1, Ordering::Relaxed);
            self.takes.prepared.fetch_add(1, Ordering::Relaxed);
        }
        Some(sent)
    }

    /// The faces a write sent from its plan goes to: those `reached`, where it asks nothing of
    /// them, and else a copy of them in `narrowed`, brought down to those it names and each noted in
    /// its report, which its legs then settle (`Session::narrow_kept`). `None`, with nothing noted,
    /// where the take is to answer.
    #[cfg(wz_kept_asks)]
    #[inline(always)]
    fn ask_of_kept<'r>(
        &self,
        asked: Option<&direct::KeptAsks<'_>>,
        reached: &'r DroppedOn,
        narrowed: &'r mut Option<DroppedOn>,
    ) -> Option<&'r DroppedOn> {
        let Some(asked) = asked else {
            return Some(reached);
        };
        let narrowed = narrowed.insert(*reached);
        self.narrow_kept(asked, narrowed).then_some(&*narrowed)
    }

    /// What the legs of a write sent from its plan read beside it: the report it asks, if any.
    #[cfg(all(wz_prepared_puts, any(wz_write_reports, not(wz_keeps_puts))))]
    #[inline(always)]
    fn kept_report<'l>(
        #[cfg(wz_kept_asks)] asked: Option<&'l direct::KeptAsks<'l>>,
    ) -> KeptReport<'l> {
        #[cfg(wz_kept_reports)]
        {
            asked.and_then(direct::KeptAsks::report)
        }
        #[cfg(not(wz_kept_reports))]
        {
            #[cfg(wz_kept_asks)]
            let _ = asked;
            KeptReport::default()
        }
    }

    /// The legs of a prepared put (`Self::put_prepared`) where each face's leg is sent apart: each
    /// face of `reached` with its own send place held, dropped once its wait is spent as the
    /// take's put is (`Self::put_on_faces`), by the take's own passes (`Self::legs_unheld`), whose
    /// walk of a set of one face is one turn. `None` where every link it was to go on was lost first
    /// (`Self::lost_first`), for a take to decide it.
    #[cfg(wz_face_places)]
    #[inline(always)]
    pub(in crate::engine) fn send_prepared(
        &self,
        leg: Leg<'_, '_>,
        reached: &DroppedOn,
        droppable: bool,
        carries: usize,
    ) -> Option<Result<usize, FanoutError>> {
        let wait = SendWait::of(droppable).carrying(carries);
        match self.legs_unheld(leg, reached, &wait) {
            None if wait.took() && wait.none_missed() => Some(Ok(0)),
            failed => self.prepared_short(failed, &wait, reached),
        }
    }

    /// What a prepared put is answered that no link took, or that not every link it was owed to did,
    /// its legs having come to `failed` (`Self::send_prepared`).
    // Out of line: a put its links took asks none of it, and its answer lies under no send.
    #[cfg(wz_face_places)]
    #[cold]
    #[inline(never)]
    fn prepared_short(
        &self,
        failed: Option<FanoutError>,
        wait: &SendWait,
        reached: &DroppedOn,
    ) -> Option<Result<usize, FanoutError>> {
        let sent = wait.answer(failed.map_or(Ok(0), Err));
        if self.lost_first(&sent, wait, reached) {
            return None;
        }
        Some(self.past_its_drop(sent, || wait.may_not_drop() || wait.dropped_as_one()))
    }

    /// Whether a put that came to `error` lost its links to the session's close: no link took it, and
    /// it is one on a closed session, which it is told (`FanoutError::SessionClosed`) whichever of
    /// the two its legs found gone.
    #[cfg(any(wz_puts_let_go, all(wz_dial_alone, not(wz_one_link))))]
    #[cold]
    fn closed_under(&self, error: FanoutError) -> bool {
        error == FanoutError::LinkLost && self.closed_meanwhile()
    }

    /// What a put that goes to its groups alone is answered: what its legs on their rows came to, but
    /// that one no group took, on a session closed as it waited for a row's send place, is one on a closed
    /// session, as one on links the close ended is (`Self::lost_first`).
    #[cfg(all(feature = "group", any(wz_face_places, wz_send_lock)))]
    #[inline(always)]
    fn answer_of_groups(
        &self,
        sent: crate::engine::room_wait::GroupsSent,
    ) -> Result<usize, FanoutError> {
        let (took, sent) = (sent.took, sent.answer());
        if took || !matches!(sent, Ok(_) | Err(FanoutError::LinkLost)) || !self.closed_meanwhile() {
            return sent;
        }
        self.closed_put()
    }

    /// Whether nothing of a put became a peer's since every face of `reached`, those the take that
    /// decided it found up, lost the link it found before any took the put: `sent`, what the put
    /// came to, names no failure, or that loss on a session closed since (`Self::closed_under`), and
    /// no link told its `wait` it took it; or the session was closed since. The put is then made again
    /// (`Answer::Again`), so that what it is answered, or sent on, is what a put begun after the loss
    /// is: its caller cannot tell which came first. One that waited on the links it lost can, and is
    /// told its failure (`SendWait::lost`). This is the one other reading of a link lost between a
    /// put's decision and its legs' end, whatever the put states and however its legs were passed.
    /// Read with nothing taken, off the word each face's link is told lost by before its place is
    /// let go of, so a put that waited for that place reads it.
    #[cfg(all(wz_puts_let_go, any(wz_face_places, wz_send_lock)))]
    #[inline(always)]
    fn lost_first(
        &self,
        sent: &Result<usize, FanoutError>,
        wait: &SendWait,
        reached: &DroppedOn,
    ) -> bool {
        if let Err(error) = *sent {
            return self.closed_under(error);
        }
        if wait.took() {
            return false;
        }
        // The close ends a link's sends before the face's word tells the link lost.
        let lost = self.closed_meanwhile()
            || !reached.is_empty()
                && self.none_stands(|at, face| direct::SessionRow::reached_by(face, reached, at));
        #[cfg(all(feature = "replay-cache", wz_owes_answers))]
        if !lost {
            self.none_took();
        }
        lost
    }

    /// `answer`, a take's to a put whose legs came to `sent`, or that the put is made again where
    /// its links were lost first (`Self::lost_first`).
    #[cfg(all(wz_puts_let_go, any(wz_face_places, wz_send_lock)))]
    fn unless_lost<'p>(
        &self,
        answer: Answer<'p>,
        sent: &Result<usize, FanoutError>,
        wait: &SendWait,
        reached: &DroppedOn,
    ) -> Answer<'p> {
        if matches!(answer, Answer::Through(_)) && self.lost_first(sent, wait, reached) {
            Answer::Again
        } else {
            answer
        }
    }

    /// `put`'s legs sent as its plan prepared them (`HeldPuts::read`) where every face shares
    /// the session's send lock: that lock waited for, or tried once by a put that may be dropped,
    /// and nothing of the session beside it, the faces the take that kept the put reached sent it
    /// under the lock, as zenoh-pico's put takes its transmit lock alone, by the walk a take's put
    /// is sent by (`Self::put_by_passes`). A put of a row no plan stands for takes no lock here
    /// (`HeldPuts::marked`). `None` where none stands, where that try finds the lock held, on a
    /// closed session and for a session that joins a group and reaches faces too; a take sends it,
    /// or drops it where the faces have no room (`Self::put_on_faces`).
    #[cfg(wz_send_lock)]
    #[inline(always)]
    fn put_prepared(
        &self,
        filter: FilterId,
        payload: RunRef<'_>,
        own: KeptOwn<'_>,
        droppable: bool,
        #[cfg(wz_kept_asks)] asked: Option<&direct::KeptAsks<'_>>,
    ) -> Option<Result<usize, FanoutError>> {
        let row = row_of(filter)?;
        if !self.prepared.marked(row) {
            return None;
        }
        // A write that asks something of its faces is the take's to answer for the groups.
        #[cfg(all(feature = "group", wz_kept_asks))]
        if self.joins_groups && asked.is_some() {
            return None;
        }
        // A session whose put goes to its groups alone sends a bare put its take kept for them as
        // that take sent it, under the send lock (`Self::put_prepared_group`); one that joins a
        // group and reaches faces too keeps none.
        #[cfg(feature = "group")]
        if self.joins_groups {
            if !self.puts_to_groups_alone() {
                return None;
            }
            let send = if droppable {
                self.try_send_held()?
            } else {
                self.send_for_door()?
            };
            return self.put_prepared_group(filter, payload, own, &send);
        }
        let wait = SendWait::of(droppable);
        let send = if droppable {
            self.try_send_held()?
        } else {
            self.send_for_door()?
        };
        // A plan stands for the session's life: none is read once its close began or it ended
        // (`Self::life`).
        if self.shut().is_some() || self.is_closing() {
            return None;
        }
        // A put on a thread that held the session would read one kept before a write of that same
        // hold standing; the lock is not reentrant and no callback runs under it, so none does.
        debug_assert_ne!(
            wz_platform::sync::SessionHeld::held_on_this_thread(core::ptr::from_ref(self).cast()),
            Some(true),
            "a prepared put is read on a thread that holds its session"
        );
        // One forgotten since the mark was read lets the lock go, and a take sends the put.
        let (kept, reached) = self.prepared.read(row, own.body.is_some())?;
        let reached = &reached;
        #[cfg(wz_kept_asks)]
        let mut narrowed = None;
        // Kept since the lock was waited for or tried, by a put of other levels: a take sends this
        // one, by the levels it reads.
        let way = Self::own_way(own.levels)?;
        #[cfg(any(test, feature = "filter-room"))]
        if self.kept_drops(&kept, way) != droppable {
            return None;
        }
        // SAFETY: the filter stands across its entity's put (`Self::row_key`).
        let (named, head, rides) = unsafe { Self::kept_parts(&kept, way) }?;
        // As where each face's leg is sent apart.
        #[cfg(wz_kept_asks)]
        let reached = self.ask_of_kept(asked, reached, &mut narrowed)?;
        let report = Self::kept_report(
            #[cfg(wz_kept_asks)]
            asked,
        );
        let put = HeadPut::of(head, payload);
        let whole = put.saying(own.body);
        let put = KeptPut::of(named, &put, &whole, rides, report);
        let sent = wait.answer(self.put_by_passes(Leg::Kept(&put), reached, &wait, send));
        #[cfg(wz_puts_let_go)]
        if self.lost_first(&sent, &wait, reached) {
            return None;
        }
        #[cfg(test)]
        {
            #[cfg(feature = "std")]
            self.takes.plans.fetch_add(1, Ordering::Relaxed);
            self.takes.prepared.fetch_add(1, Ordering::Relaxed);
        }
        Some(self.past_its_drop(sent, || wait.may_not_drop() || wait.dropped_as_one()))
    }

    /// `put` sent to the session's groups as the take that last sent its filter's bare put to
    /// every group named it (`PreparedPuts::keep_group`), with nothing of the session taken: the
    /// key, the declaration the groups are told it by and the facts that take read, each group's
    /// row's send place held as a take's put holds it (`Self::put_on_group_rows`), as
    /// zenoh-pico's put takes no lock but its transport's transmit lock. What the put stands on
    /// moves only under the session's lock, whose hold forgets it, as for `Self::put_prepared`.
    /// Where every face shares the session's send lock, the rows are sent under the caller's hold
    /// of it, as the take's put sends them (`Self::put_on_faces`). `None` where none stands, for a
    /// put that is not bare, and on a closed session; a take sends it.
    #[cfg(wz_prepared_group_puts)]
    #[inline(always)]
    pub(in crate::engine) fn put_prepared_group(
        &self,
        filter: FilterId,
        payload: RunRef<'_>,
        own: KeptOwn<'_>,
        #[cfg(wz_send_lock)] _send: &SendHeld<'_>,
    ) -> Option<Result<usize, FanoutError>> {
        // A build that keeps none sends every put by a take, and builds none of what follows.
        if !<GroupPutsKept as Presence>::KEPT {
            return None;
        }
        // The groups' rows are sent a payload in one slice; one of several is joined by its door,
        // and one whose body is laid already says its fields, which each row's Push is made of.
        let payload = payload.flat()?;
        let body = match own.body {
            None => None,
            Some(KeptBody::Said(body)) => Some(body),
            Some(KeptBody::Laid(_)) => return None,
        };
        let filter = row_of(filter)?;
        // As in `Self::put_prepared`: a plan stands for the session's life.
        if self.is_closing() || self.shut().is_some() {
            return None;
        }
        let (kept, _) = self.prepared.read(filter, own.body.is_some())?;
        let (mapping_id, qos) = kept.of_groups()?;
        let way = Self::own_way(own.levels)?;
        let (qos, send) = match way {
            Some(way) => (way.qos, way.send),
            None => (qos, kept.send()),
        };
        // SAFETY: as in `Self::put_prepared`: the filter stands across its entity's put.
        let keyexpr = unsafe { kept.text() };
        #[cfg(test)]
        self.takes.prepared.fetch_add(1, Ordering::Relaxed);
        let meta = plain_metadata(body, qos);
        // Named as the take's row named it (`Self::row_key`): by the filter's own declaration,
        // or in full where it holds none.
        let wire = match mapping_id {
            0 => WireKey::literal(),
            id => WireKey::aliased_tail(id, 0),
        };
        let group_put = GroupPut {
            keyexpr,
            wire: &wire,
            payload,
            kind: body.map_or(SampleKind::Put, |body| body.kind),
            meta: &meta,
            reliable: send.reliable,
            priority: send.priority,
            shm: InShm::default(),
            #[cfg(wz_write_reports)]
            report: None,
        };
        #[cfg(wz_face_places)]
        let sent = {
            let began = crate::engine::room_wait::DropWait::carrying(payload.len());
            self.answer_of_groups(self.put_on_group_rows(
                &group_put,
                self.kept_drops(&kept, way).then_some(&began),
                None,
                &mut DroppedOn::none(0),
                #[cfg(all(wz_send_waits, feature = "multicast-beside-unicast"))]
                None,
            ))
        };
        #[cfg(wz_send_lock)]
        let sent = self.answer_of_groups(self.put_on_group_rows_after_take(
            group_put,
            None,
            #[cfg(wz_groups_in_turn)]
            Some(&SendWait::of(self.kept_drops(&kept, way))),
        ));
        Some(sent)
    }

    /// Whether a put of the session goes to its groups alone, so that one sent to them may be kept
    /// and sent as kept: its transport is its groups, or none of its faces is up beside them, a
    /// face that comes up after taking the puts after it. Never in a build that keeps none, nor once
    /// the session's router holds its groups (`Self::route_groups`), which sends them the put.
    #[cfg(wz_prepared_group_puts)]
    #[inline(always)]
    fn puts_to_groups_alone(&self) -> bool {
        #[cfg(feature = "router")]
        if self.routes_groups() {
            return false;
        }
        #[cfg(feature = "multicast-beside-unicast")]
        {
            <GroupPutsKept as Presence>::KEPT && self.joins_groups && !self.direct.any_awake()
        }
        #[cfg(not(feature = "multicast-beside-unicast"))]
        {
            <GroupPutsKept as Presence>::KEPT && self.joins_groups
        }
    }

    /// Keep `put`, which a take sends to every group of a session that sends it to its groups
    /// alone as `record` says, for the bare puts after it (`Self::put_prepared_group`), under that
    /// take: a bare put of its filter's way, on the key and by the declaration the record names.
    /// One whose key a declaration names only in part is not kept: the groups are told it by what
    /// the take read.
    #[cfg(wz_prepared_group_puts)]
    #[inline(always)]
    fn keep_group_put(
        &self,
        core: &EngineState<L, C, Abi>,
        put: &PutOn<'_>,
        record: &Publication<'_>,
    ) {
        if !<GroupPutsKept as Presence>::KEPT || !matches!(put.by, PutBy::Bare(..)) {
            return;
        }
        let Some(filter) = put.filter().and_then(row_of) else {
            return;
        };
        let (qos, send) = match Self::entity_way(put) {
            Some(way) => (way.qos, way.send),
            None => (record.body.meta.qos, record.body.send),
        };
        let (mapping_id, rest) = record.wire.get().names_in(record.keyexpr);
        if mapping_id == 0 || rest.is_none() {
            let bodied = Self::carries_body(core, put);
            // SAFETY: the caller is a take, which holds the session's lock.
            unsafe {
                self.prepared
                    .keep_group(filter, record.keyexpr, mapping_id, qos, send, bodied);
            }
        }
    }

    /// Whether each write of the entity `put` is a write of carries more than its payload, as its
    /// filter's row says (`PlainWay::bodied`): a plan of such a one is read only by a write that
    /// brings a body. One that brings none was let through by its decision because its entity's
    /// carry none (`Self::decide_put`), so the row is asked only for one that brings a body.
    #[cfg(wz_prepared_puts)]
    fn carries_body(core: &EngineState<L, C, Abi>, put: &PutOn<'_>) -> bool {
        if put.by.body().is_none() {
            return false;
        }
        Self::filter_row(core, put.filter())
            .and_then(|row| row.plain())
            .is_some_and(|way| way.bodied)
    }

    /// How the entity `put` is a bare put of sends one that states nothing, where `put` states
    /// levels of its own: what a put is kept with for the puts after it. `None` for a put that
    /// rides by its entity's, which is kept with what its record says.
    #[cfg(wz_prepared_puts)]
    #[inline(always)]
    fn entity_way(put: &PutOn<'_>) -> Option<PlainPutParams> {
        match put.by {
            PutBy::Bare(facts, own) => own
                .levels
                .bits()
                .and_then(|_| facts.levels().plain_params()),
            PutBy::Options(_) | PutBy::Plain(_) => None,
        }
    }

    /// The faces' part of `put` where each face's leg is sent apart (`Self::put_on_links`): one
    /// take of the session answers the put and reads what it goes to (`Self::take_put`), the
    /// session is let go of, and each of those faces is sent the leg with its own send place held
    /// and nothing of the session (`Self::legs_unheld`), a droppable put's place tried, as
    /// zenoh-pico's put writes each peer under that peer's transmit lock. A put the take finds held
    /// back is sent nowhere, and a session none of whose faces may be up takes nothing for them.
    /// The take's answer to the put, `None` for a put no take decided (no face or group it may
    /// reach, a closed session, a put dropped before the take), with what the last face that failed
    /// came to, else `Ok(0)`.
    #[cfg(wz_face_places)]
    #[inline(always)]
    pub(in crate::engine) fn put_on_faces<'p>(
        &self,
        put: &PutOn<'p>,
        droppable: bool,
        #[cfg(wz_session_turns)] began: &crate::engine::room_wait::DropWait,
        #[cfg(feature = "router")] routed: bool,
    ) -> (Option<Answer<'p>>, Result<usize, FanoutError>) {
        #[cfg(wz_write_reports)]
        if let Some(asked) = put.asks_report() {
            return self.put_reported(
                put,
                droppable,
                #[cfg(wz_session_turns)]
                began,
                asked,
                #[cfg(feature = "router")]
                routed,
            );
        }
        self.put_in_two_phases(
            put,
            droppable,
            #[cfg(wz_session_turns)]
            began,
            #[cfg(wz_write_reports)]
            None,
            #[cfg(feature = "router")]
            routed,
        )
    }

    /// [`Self::put_on_faces`] by its take and then its sends, `report` being what the caller's report
    /// of them is kept by, which the take notes each face it reaches in and each leg settles, a
    /// group's leg noting its group; `None` for a put that asks for none. `began` is the put's one wait,
    /// which what it waits for after the sends goes on from.
    // Out of line: a put's faces are sent through this one body, whatever door the put came by. What
    // the put was decided in has returned by its first send, and what its faces are sent from lies
    // under no send to a session's groups alone (`Self::put_to_faces`).
    #[cfg(wz_face_places)]
    #[inline(never)]
    fn put_in_two_phases<'p>(
        &self,
        put: &PutOn<'p>,
        droppable: bool,
        #[cfg(wz_session_turns)] began: &crate::engine::room_wait::DropWait,
        #[cfg(wz_write_reports)] report: Option<&link_report::ReportedLegs<'_>>,
        #[cfg(feature = "router")] routed: bool,
    ) -> (Option<Answer<'p>>, Result<usize, FanoutError>) {
        let mut record = None;
        let mut reached = DroppedOn::none(0);
        #[cfg(feature = "group")]
        let mut groups_to = None;
        let taken = self.take_put(
            put,
            #[cfg(wz_session_turns)]
            droppable.then_some(began),
            #[cfg(not(wz_session_turns))]
            droppable,
            &mut record,
            &mut reached,
            #[cfg(feature = "group")]
            &mut groups_to,
            #[cfg(wz_write_reports)]
            report,
            #[cfg(feature = "router")]
            routed,
        );
        match &taken {
            LeftToSend::Settled(answer, sent) => (*answer, *sent),
            #[cfg(feature = "group")]
            LeftToSend::ToGroups(record, groups_to) => self.put_to_groups(
                droppable,
                #[cfg(wz_session_turns)]
                began,
                record,
                *groups_to,
                #[cfg(wz_write_reports)]
                report,
            ),
            LeftToSend::ToFaces(record, faces) => self.put_to_faces(
                put,
                droppable,
                #[cfg(wz_session_turns)]
                began,
                record,
                faces,
            ),
        }
    }

    /// The second phase of a put that goes to the groups' rows alone (`Self::put_on_faces`), as
    /// `Self::put_to_faces` is the one of a put that goes to faces.
    // Out of line: a put to faces makes no group's leg.
    #[cfg(all(wz_face_places, feature = "group"))]
    #[inline(never)]
    fn put_to_groups<'p>(
        &self,
        droppable: bool,
        #[cfg(wz_session_turns)] before: &crate::engine::room_wait::DropWait,
        record: &Publication<'p>,
        groups_to: Option<&filter_scope::GroupPlaces>,
        #[cfg(wz_write_reports)] report: Option<&link_report::ReportedLegs<'_>>,
    ) -> (Option<Answer<'p>>, Result<usize, FanoutError>) {
        let put = Self::group_put(
            record,
            record.body.send,
            #[cfg(wz_write_reports)]
            report,
        );
        let began = crate::engine::room_wait::DropWait::carrying(put.payload.len());
        #[cfg(wz_session_turns)]
        began.goes_on_from(before);
        let sent = self.put_on_group_rows(
            &put,
            droppable.then_some(&began),
            groups_to.copied(),
            &mut DroppedOn::none(0),
            #[cfg(all(wz_send_waits, feature = "multicast-beside-unicast"))]
            None,
        );
        #[cfg(wz_session_turns)]
        before.goes_on_from(&began);
        (
            Some(Answer::Through(record.keyexpr)),
            self.answer_of_groups(sent),
        )
    }

    /// [`Self::put_on_faces`] of a put whose caller asked for a report of its sends, `asked`: kept
    /// here for its take and its legs, and over once they are.
    // Out of line: the entries of a report, one for each place, lie under the sends of the puts that
    // asked for one alone.
    #[cfg(all(wz_face_places, wz_write_reports))]
    #[inline(never)]
    fn put_reported<'p>(
        &self,
        put: &PutOn<'p>,
        droppable: bool,
        #[cfg(wz_session_turns)] began: &crate::engine::room_wait::DropWait,
        asked: wz_session_core::link_report::ReportRef<'_>,
        #[cfg(feature = "router")] routed: bool,
    ) -> (Option<Answer<'p>>, Result<usize, FanoutError>) {
        self.put_in_two_phases(
            put,
            droppable,
            #[cfg(wz_session_turns)]
            began,
            Some(&link_report::ReportedLegs::new(asked)),
            #[cfg(feature = "router")]
            routed,
        )
    }

    /// The first phase of a put whose legs are each sent apart (`Self::put_on_faces`), over before
    /// the first of them is sent: under one take of the session the put is answered
    /// (`Self::decide_put`), its key is named for its legs, the put's own text, so what the legs
    /// send outlives the take, and the faces that are up and the groups it goes to are read
    /// (`Self::faces_reached`) into `reached` and `groups_at`, with the plan of a bare put that found
    /// none.
    // Out of line, so that nothing a put is decided in lies under its sends: what they need is this
    // call's answer.
    // The places it writes are the sender's own locals, not one record: a record of them would keep
    // the faces' rows in a layer that owns no fact of them.
    #[cfg(wz_face_places)]
    #[inline(never)]
    #[allow(clippy::too_many_arguments)]
    fn take_put<'p, 't>(
        &self,
        put: &PutOn<'p>,
        #[cfg(wz_session_turns)] drops: crate::engine::room_wait::Drops<'_>,
        #[cfg(not(wz_session_turns))] droppable: bool,
        record: &'t mut Option<Publication<'p>>,
        reached: &'t mut DroppedOn,
        #[cfg(feature = "group")] groups_at: &'t mut Option<filter_scope::GroupPlaces>,
        #[cfg(wz_write_reports)] report: Option<&'t link_report::ReportedLegs<'_>>,
        #[cfg(feature = "router")] routed: bool,
    ) -> LeftToSend<'p, 't> {
        // A session whose transport is its group builds no face's leg: its put is the group's one
        // write, and no face's row is looked at.
        #[cfg(all(feature = "group", not(feature = "multicast-beside-unicast")))]
        let faces_awake = !self.joins_groups && self.direct.any_awake();
        // A session's groups are rows the take reaches whatever its faces' state.
        #[cfg(not(all(feature = "group", not(feature = "multicast-beside-unicast"))))]
        let faces_awake = self.direct.any_awake();
        // The router sends the put to the faces once it speaks for the session on them
        // (`Self::route_own_put`): no face's leg is built here.
        #[cfg(feature = "router")]
        let faces_awake = faces_awake && !routed;
        // Nor does a node's put reach its groups' rows once its router holds the groups
        // (`Self::route_groups`): the router sends them the put as it sends the faces theirs.
        #[cfg(all(feature = "group", feature = "router"))]
        let joins_groups = self.joins_groups && !(routed && self.routes_groups());
        #[cfg(all(feature = "group", not(feature = "router")))]
        let joins_groups = self.joins_groups;
        // A put made again was sent every group by the run before.
        #[cfg(feature = "group")]
        let joins_groups = joins_groups && !self.put_went_before();
        #[cfg(feature = "group")]
        let reaches_rows = faces_awake || joins_groups;
        #[cfg(not(feature = "group"))]
        let reaches_rows = faces_awake;
        if !reaches_rows {
            return LeftToSend::Settled(None, Ok(0));
        }
        // The take holds no face's place: a put that is not dropped for want of its turn on the
        // session is dropped, if at all, on each face's place after.
        let deciding: LinkTxOf<'_, C, L> = direct::FaceTx::deciding();
        #[cfg(wz_session_turns)]
        let fresh = match Fresh::in_turn(self, drops) {
            Ok(fresh) => fresh,
            Err(NoTake::Closed) => {
                return LeftToSend::Settled(Some(self.closed_answer()), Ok(0));
            }
            Err(NoTake::Held) => {
                let (answer, sent) = self.kept_out_put(self.tells_drop());
                return LeftToSend::Settled(Some(answer), sent);
            }
        };
        // The take is made at the deciding place whatever the put reaches: each group's leg is
        // sent on its own row's place after the take (`Self::put_on_group_rows`).
        #[cfg(not(wz_session_turns))]
        let leg_place = deciding.leg_place();
        #[cfg(not(wz_session_turns))]
        let fresh = match Fresh::to_publish(self, droppable, leg_place) {
            ToPublish::Live(fresh) => fresh,
            ToPublish::Closed => return LeftToSend::Settled(Some(self.closed_answer()), Ok(0)),
            ToPublish::DroppedOn { told, .. } => {
                self.count_unsent_drop();
                let answer = Some(self.dropped_answer(put));
                let sent = if told {
                    Err(FanoutError::HeldConduit)
                } else {
                    Ok(0)
                };
                return LeftToSend::Settled(answer, sent);
            }
        };
        #[cfg_attr(not(wz_two_ways), allow(unused_mut))]
        let mut goes = fresh.decide(move |state| {
            #[cfg(all(wz_session_turns, any(test, feature = "filter-room")))]
            let droppable = drops.is_some();
            #[cfg(any(test, feature = "filter-room"))]
            if self.rides_anew(put, droppable) {
                return PutGoes::Unsent(Answer::NotPlain);
            }
            #[cfg(feature = "router")]
            if !routed && self.router().is_some() {
                return PutGoes::Unsent(Answer::Again);
            }
            #[cfg(feature = "router")]
            let to_links = !routed;
            #[cfg(not(feature = "router"))]
            let to_links = true;
            Self::decide_put(
                state,
                put,
                record,
                to_links,
                #[cfg(feature = "publish-targets")]
                self.own_node(),
            )
        });
        let core = fresh.taken();
        #[cfg(wz_two_ways)]
        if joins_groups && faces_awake {
            self.number_both_ways(&core.0, put, &mut goes);
        }
        // The put's reach is kept beside its record, not in it: the take that decides the put reads
        // the faces it reaches alone (`Self::faces_reached`), and the groups' rows it reaches are
        // read under the same take.
        let (record, plans, reach): (&'t Publication<'p>, _, _) = match goes {
            PutGoes::Unsent(answer) => return LeftToSend::Settled(Some(answer), Ok(0)),
            PutGoes::Sent(Decided {
                put,
                plans,
                ref reach,
            }) => (put, plans, reach),
        };
        // Named in the session's tables only for a face's leg (`Self::named_of`), a plain put is
        // counted for the tests.
        #[cfg(all(test, feature = "std"))]
        if matches!(put.by, PutBy::Plain(_) | PutBy::Bare(..)) && faces_awake {
            self.takes.namings.fetch_add(1, Ordering::Relaxed);
        }
        let keyexpr = record.keyexpr;
        // A session whose faces all rest sends the put to its groups' rows alone, after the take
        // that decided it, its key named nowhere in the session's tables. An empty key is no
        // group's: a plain put is left to the general publish, which refuses it on every leg alike,
        // and a put by options is refused here.
        #[cfg(feature = "group")]
        let groups_to = core.0.groups_reached(reach);
        #[cfg(feature = "group")]
        if !(faces_awake || put.by.reaches_all_or_none()) {
            if keyexpr.is_empty() {
                return if matches!(put.by, PutBy::Plain(_) | PutBy::Bare(..)) {
                    LeftToSend::Settled(Some(Answer::NotPlain), Ok(0))
                } else {
                    LeftToSend::Settled(
                        Some(Answer::Through(keyexpr)),
                        Err(FanoutError::ExceedsCapacity),
                    )
                };
            }
            #[cfg(feature = "transport-shm")]
            self.plan_shm_uses(
                &core.0,
                put,
                keyexpr,
                record.body.kind,
                core::iter::empty(),
                Some(groups_to),
            );
            // A bare put this take sends to every group is kept for the puts after it, which send
            // it with nothing taken.
            if groups_to.is_none() {
                self.keep_group_put(&core.0, put, record);
            }
            #[cfg(wz_write_reports)]
            if let Some(report) = report {
                core.0.note_group_members(report, groups_to);
            }
            *groups_at = groups_to;
            return LeftToSend::ToGroups(record, groups_at.as_ref());
        }
        // An empty key names nothing a link carries.
        let Some(named) = Self::named_of(&core.0, record, reach) else {
            return LeftToSend::Settled(
                Some(Answer::Through(keyexpr)),
                Err(FanoutError::ExceedsCapacity),
            );
        };
        *reached = self.faces_reached(&core.0, reach);
        let goes_to_all = self.goes_to(&core.0, put, reached);
        #[cfg(wz_write_reports)]
        if let Some(report) = report {
            core.0.note_reached(report, reached);
            // The groups' members after the faces, where the groups are sent the put below.
            #[cfg(all(feature = "group", feature = "multicast-beside-unicast"))]
            if joins_groups {
                core.0.note_group_members(report, groups_to);
            }
        }
        // The groups' rows are sent a leg here only where groups lie beside the links, or by a put
        // that reaches every link or none.
        #[cfg(all(feature = "transport-shm", feature = "group"))]
        let group_legs = (cfg!(any(feature = "multicast-beside-unicast", wz_atomic_tx))
            && joins_groups)
            .then_some(groups_to);
        #[cfg(feature = "transport-shm")]
        self.plan_shm_uses(
            &core.0,
            put,
            keyexpr,
            record.body.kind,
            Self::places_of_legs(&core.0, reached),
            #[cfg(feature = "group")]
            group_legs,
        );
        // Kept for every face the entity's puts go to, of which the put may name some, and one made
        // again, or past a link another way goes to, goes to fewer.
        if plans && goes_to_all {
            #[cfg(wz_kept_lists)]
            let whole = (reach.to_every_node()).map(|every| self.faces_reached(&core.0, &every));
            #[cfg(wz_kept_lists)]
            let kept_for = whole.as_ref().unwrap_or(reached);
            #[cfg(not(wz_kept_lists))]
            let kept_for = &*reached;
            self.keep_plan(&core.0, put, record, named, kept_for, deciding);
        }
        #[cfg(feature = "group")]
        {
            *groups_at = groups_to;
        }
        LeftToSend::ToFaces(
            record,
            FacesToSend {
                leg: LinkLeg {
                    put: &record.body,
                    named,
                    planned: false,
                    #[cfg(wz_write_reports)]
                    report,
                },
                reached,
                #[cfg(all(
                    feature = "group",
                    any(wz_atomic_tx, feature = "multicast-beside-unicast")
                ))]
                groups_to: groups_at.as_ref(),
                #[cfg(all(feature = "group", feature = "multicast-beside-unicast"))]
                joins_groups,
            },
        )
    }

    /// The second phase of a put that goes to faces (`Self::put_on_faces`), `record` being what it
    /// sends and `faces` what its take read of where it goes: sent with nothing of the session held,
    /// the groups beside its links first.
    // Out of line: what the passes of a put's faces are made of lies under no put to groups alone.
    #[cfg(wz_face_places)]
    #[inline(never)]
    fn put_to_faces<'p>(
        &self,
        put: &PutOn<'p>,
        droppable: bool,
        #[cfg(wz_session_turns)] before: &crate::engine::room_wait::DropWait,
        record: &Publication<'p>,
        faces: &FacesToSend<'_>,
    ) -> (Option<Answer<'p>>, Result<usize, FanoutError>) {
        let (keyexpr, reached) = (record.keyexpr, faces.reached);
        // The groups beside the put's faces are told of its wait as its faces are.
        let wait = &put.wait(droppable);
        #[cfg(wz_session_turns)]
        wait.began().goes_on_from(before);
        #[cfg(any(
            all(feature = "publish-targets", wz_promises),
            wz_atomic_tx,
            all(feature = "group", feature = "multicast-beside-unicast"),
            all(feature = "admission-retry", feature = "listen")
        ))]
        if Self::asks_more(put, faces) {
            let answered = self.put_asking_more(put, droppable, (record, faces), wait);
            #[cfg(wz_session_turns)]
            before.goes_on_from(wait.began());
            return answered;
        }
        // Every put waits for a face's room with none of the face's send place held, within its
        // own wait (`Self::legs_unheld`).
        let failed = self.legs_unheld(Leg::Taken(&faces.leg), reached, wait);
        let sent = wait.answer(failed.map_or(Ok(0), Err));
        #[cfg(wz_session_turns)]
        before.goes_on_from(wait.began());
        self.faces_told(droppable, wait, reached, keyexpr, sent)
    }

    /// What a put that goes to `reached` through `keyexpr` is answered, its legs having come to
    /// `sent`: its links' loss read once whatever it states, and a drop told where it is the
    /// put's. One that reached no link was its groups' alone to take, and is told as theirs.
    #[cfg(wz_face_places)]
    #[inline(always)]
    fn faces_told<'p>(
        &self,
        droppable: bool,
        wait: &SendWait,
        reached: &DroppedOn,
        keyexpr: &'p str,
        sent: Result<usize, FanoutError>,
    ) -> (Option<Answer<'p>>, Result<usize, FanoutError>) {
        let answer = Answer::Through(keyexpr);
        #[cfg(wz_puts_let_go)]
        let answer = self.unless_lost(answer, &sent, wait, reached);
        let told = || !droppable || wait.dropped_as_one() || reached.is_empty();
        (Some(answer), self.past_its_drop(sent, told))
    }

    /// Whether `put`, which goes to `faces`, asks more than one leg of each face
    /// (`Self::put_asking_more`): a promise of every one, another try of them, or its groups.
    #[cfg(all(
        wz_face_places,
        any(
            all(feature = "publish-targets", wz_promises),
            wz_atomic_tx,
            all(feature = "group", feature = "multicast-beside-unicast"),
            all(feature = "admission-retry", feature = "listen")
        )
    ))]
    #[inline(always)]
    fn asks_more(put: &PutOn<'_>, faces: &FacesToSend<'_>) -> bool {
        #[cfg(all(feature = "group", feature = "multicast-beside-unicast"))]
        if faces.joins_groups {
            return true;
        }
        #[cfg(not(all(feature = "group", feature = "multicast-beside-unicast")))]
        let _ = faces;
        let PutBy::Options(options) = put.by else {
            return false;
        };
        #[cfg(all(feature = "publish-targets", wz_promises))]
        if options
            .target_nodes()
            .is_some_and(|nodes| nodes.all_or_none())
        {
            return true;
        }
        #[cfg(wz_atomic_tx)]
        if options.atomic_tx {
            return true;
        }
        #[cfg(all(feature = "admission-retry", feature = "listen"))]
        if options.admission_retry.is_some() {
            return true;
        }
        let _ = options;
        false
    }

    /// [`Self::put_to_faces`] of a put that asks more than one leg of each face
    /// (`Self::asks_more`), sent within `wait`.
    // Out of line: the sets of its passes, its groups' leg and their wait lie under no put that is
    // sent each face once.
    #[cfg(all(
        wz_face_places,
        any(
            all(feature = "publish-targets", wz_promises),
            wz_atomic_tx,
            all(feature = "group", feature = "multicast-beside-unicast"),
            all(feature = "admission-retry", feature = "listen")
        )
    ))]
    #[inline(never)]
    fn put_asking_more<'p>(
        &self,
        put: &PutOn<'p>,
        droppable: bool,
        (record, faces): (&Publication<'p>, &FacesToSend<'_>),
        wait: &SendWait,
    ) -> (Option<Answer<'p>>, Result<usize, FanoutError>) {
        let keyexpr = record.keyexpr;
        // Its options are read below where the build has one that asks more of a leg.
        let _ = put;
        let FacesToSend {
            leg,
            reached,
            #[cfg(all(
                feature = "group",
                any(wz_atomic_tx, feature = "multicast-beside-unicast")
            ))]
            groups_to,
            #[cfg(all(feature = "group", feature = "multicast-beside-unicast"))]
            joins_groups,
        } = faces;
        // Every end of the put is told through here or `Self::faces_told`, its links' loss read
        // once whatever it states.
        #[cfg(any(
            all(feature = "publish-targets", wz_promises),
            wz_atomic_tx,
            all(feature = "admission-retry", feature = "listen")
        ))]
        let told = |answer, sent| {
            #[cfg(wz_puts_let_go)]
            let answer = self.unless_lost(answer, &sent, wait, reached);
            (Some(answer), sent)
        };
        // A put addressed to a list of nodes goes on as any put does, to the faces of those
        // reached; one addressed to a set goes to the face of every node of the set under its
        // promise of room, or to none (`Self::nodes_on_faces`), and to no group.
        #[cfg(all(feature = "publish-targets", wz_promises))]
        if let PutBy::Options(opts) = put.by {
            if opts.target_nodes().is_some_and(|nodes| nodes.all_or_none()) {
                let pass = self.nodes_on_faces(leg, reached, droppable, wait);
                let (answer, sent) = self.nodes_answer(pass, droppable, keyexpr, wait);
                return told(answer, sent);
            }
        }
        // A put that states the all-or-none form reaches every face and group it may use or none
        // (`Self::atomic_on_faces`), a retry it states asking them again, and so each gateway of its
        // region, one the others are not told of yet too. One that reached none is
        // handed to no subscriber of the session either.
        #[cfg(wz_atomic_tx)]
        if let PutBy::Options(PublishOptions {
            atomic_tx: true,
            admission_retry,
            ..
        }) = put.by
        {
            let sent = self.atomic_on_faces(
                leg,
                reached,
                #[cfg(feature = "group")]
                groups_to.copied(),
                *admission_retry,
                wait,
            );
            return match sent {
                Ok(Some(sent)) => told(Answer::Through(keyexpr), Ok(sent)),
                Ok(None) => told(Answer::Dropped, atomic::unsent(*admission_retry)),
                Err(error) => told(Answer::Through(keyexpr), Err(error)),
            };
        }
        // Where groups lie beside the links, each group's row is sent its leg on the row's own
        // place, after the take that decided the put, as each face is (`Self::put_on_group_rows`),
        // so the put is decided once for faces and groups alike. Where the session's transport is
        // its links or its group, a put that reached the faces is no group's.
        #[cfg(all(feature = "group", feature = "multicast-beside-unicast"))]
        let group_put = Self::group_put(
            record,
            record.body.send,
            #[cfg(wz_write_reports)]
            leg.report,
        );
        #[cfg(all(feature = "group", feature = "multicast-beside-unicast"))]
        let mut refused = DroppedOn::none(0);
        // A put that states an admission retry waits for its groups by themselves: its faces are waited
        // for by no pass, but offered it again as it states.
        #[cfg(all(feature = "group", feature = "multicast-beside-unicast", wz_send_waits))]
        let (mut waits, together) = {
            #[cfg(all(feature = "admission-retry", feature = "listen"))]
            let retries = matches!(
                put.by,
                PutBy::Options(PublishOptions {
                    admission_retry: Some(_),
                    ..
                })
            );
            #[cfg(not(all(feature = "admission-retry", feature = "listen")))]
            let retries = false;
            (0, !retries)
        };
        #[cfg(all(feature = "group", feature = "multicast-beside-unicast"))]
        let sent = if *joins_groups {
            self.put_on_group_rows(
                &group_put,
                droppable.then(|| wait.began()),
                groups_to.copied(),
                &mut refused,
                #[cfg(wz_send_waits)]
                together.then_some(&mut waits),
            )
        } else {
            crate::engine::room_wait::GroupsSent::NONE
        };
        #[cfg(all(feature = "group", feature = "multicast-beside-unicast"))]
        let groups = wait.beside(sent);
        #[cfg(not(all(feature = "group", feature = "multicast-beside-unicast")))]
        let groups: Result<usize, FanoutError> = Ok(0);
        // A put that states an admission retry offers its faces the leg by passes
        // (`Self::retry_on_faces`); the groups' rows were sent it once, above.
        #[cfg(all(feature = "admission-retry", wz_face_places, feature = "listen"))]
        if let PutBy::Options(PublishOptions {
            admission_retry: Some(retry),
            ..
        }) = put.by
        {
            let offer = |faces: &DroppedOn| {
                self.retry_on_faces(
                    leg,
                    droppable,
                    wait,
                    faces,
                    *retry,
                    #[cfg(feature = "publish-reached-targets")]
                    put.by.listed(),
                )
            };
            #[cfg(not(feature = "gossip"))]
            let offered = offer(reached);
            #[cfg(feature = "gossip")]
            let offered = match self.passed_by(reached) {
                None => offer(reached),
                Some(passed) => {
                    let by = |at| Leg::Taken(leg).passed_by(at);
                    self.judged_at_its_end(wait, || {
                        let (first, late) = self.send_handing_over(reached, passed, by, offer);
                        late.map_or(first, |late| first.and(late))
                    })
                }
            };
            #[cfg(all(feature = "group", feature = "multicast-beside-unicast", wz_send_waits))]
            self.count_groups_refused(wait.took(), &mut refused, wait.turn());
            return told(Answer::Through(keyexpr), wait.answer(groups.and(offered)));
        }
        // A group that failed answers the put, as the faces'
        // failure would, a drop told answered as sent where a face or a group took the put.
        #[cfg(all(feature = "group", feature = "multicast-beside-unicast", wz_send_waits))]
        if waits != 0 {
            let (found, mut past) = (&refused, DroppedOn::none(0));
            let (by, first) = ((wait, waits), (found, sent));
            let mut behind = GroupsBehind::of(&group_put, *groups_to, by, first);
            let beside = (&mut behind, &mut past);
            let faces = self.legs_beside_groups(Leg::Taken(leg), reached, wait, beside);
            let groups = wait.beside(behind.sent);
            self.count_groups_refused(wait.took(), &mut past, wait.turn());
            let sent = wait.answer(groups.and(faces.map_or(Ok(0), Err)));
            return self.faces_told(droppable, wait, reached, keyexpr, sent);
        }
        let faces = self.legs_unheld(Leg::Taken(leg), reached, wait);
        #[cfg(all(feature = "group", feature = "multicast-beside-unicast", wz_send_waits))]
        self.count_groups_refused(wait.took(), &mut refused, wait.turn());
        let sent = wait.answer(groups.and(faces.map_or(Ok(0), Err)));
        self.faces_told(droppable, wait, reached, keyexpr, sent)
    }

    /// The faces' part of `put` where every face shares the session's send lock
    /// (`Self::put_on_links`), in one body under one hold of that lock, as zenoh-pico writes its
    /// transport under its transmit lock: a put the door found no prepared put for
    /// (`Self::put_prepared`) is decided by one take of the session (`Self::decide_put`), which
    /// names its leg, reads the
    /// faces it goes to that are up and the groups it reaches, and lets the session go with the
    /// send lock kept, under which the groups and then the faces are sent it
    /// (`Self::send_by_passes`), as zenoh-pico writes its transport once its session's lock is let
    /// go of (`vendor/zenoh-pico/src/net/primitives.c` @ `_z_session_mutex_unlock(zn);`, before
    /// `_z_send_n_msg`). A put that states the all-or-none form or an admission retry is sent by
    /// passes of its own (`Self::atomic_on_links`, `Self::retry_on_links`). A put that is not
    /// `remote`, which no peer is sent, is decided by the same take and takes no send lock. The
    /// take's answer to the put, `None` on a closed session, with what the put came to.
    // Out of line: a put is sent through this one body, whatever door it came by.
    #[cfg(wz_send_lock)]
    #[inline(never)]
    pub(in crate::engine) fn put_on_faces<'p>(
        &self,
        put: &PutOn<'p>,
        droppable: bool,
        #[cfg(wz_session_turns)] began: &crate::engine::room_wait::DropWait,
        remote: bool,
    ) -> (Option<Answer<'p>>, Result<usize, FanoutError>) {
        let wait = &put.wait(droppable);
        let answered = self.put_under_the_send_lock(put, droppable, wait, remote);
        #[cfg(wz_session_turns)]
        began.goes_on_from(wait.began());
        answered
    }

    /// [`Self::put_on_faces`], `wait` being the put's one wait for its links' room.
    #[cfg(wz_send_lock)]
    #[inline(always)]
    fn put_under_the_send_lock<'p>(
        &self,
        put: &PutOn<'p>,
        droppable: bool,
        wait: &SendWait,
        remote: bool,
    ) -> (Option<Answer<'p>>, Result<usize, FanoutError>) {
        // A put that goes to no peer is decided by the take alone.
        let send = if remote {
            let send = self.send_to_publish(
                droppable,
                #[cfg(any(wz_lock_turns, wz_held_turns))]
                wait.began(),
            );
            match send {
                ToPublish::Live(send) => Some(send),
                ToPublish::Closed => return (Some(self.closed_answer()), Ok(0)),
                #[cfg(wz_session_turns)]
                ToPublish::DroppedOn { told, .. } => {
                    let (answer, sent) = self.kept_out_put(told);
                    return (Some(answer), sent);
                }
                #[cfg(not(wz_session_turns))]
                ToPublish::DroppedOn { told, .. } => {
                    self.count_unsent_drop();
                    let answer = Some(self.dropped_answer(put));
                    return if told {
                        (answer, Err(FanoutError::HeldConduit))
                    } else {
                        (answer, Ok(0))
                    };
                }
            }
        } else {
            None
        };
        // The session's lock after the send lock, waited for: a holder of it sends nothing with it
        // held but under the send lock, and lets it go once its step is done. A put that may be
        // dropped waits for both locks within its one wait.
        #[cfg(not(wz_session_turns))]
        let Some(fresh) = Fresh::live(self) else {
            return (Some(self.closed_answer()), Ok(0));
        };
        #[cfg(wz_session_turns)]
        let fresh = match Fresh::in_turn(self, droppable.then(|| wait.began())) {
            Ok(fresh) => fresh,
            Err(NoTake::Closed) => return (Some(self.closed_answer()), Ok(0)),
            Err(NoTake::Held) => {
                let (answer, sent) = self.kept_out_put(self.tells_drop());
                return (Some(answer), sent);
            }
        };
        let mut record = None;
        #[cfg_attr(not(wz_two_ways), allow(unused_mut))]
        let mut goes = fresh.decide(|state| {
            #[cfg(any(test, feature = "filter-room"))]
            if self.rides_anew(put, droppable) {
                return PutGoes::Unsent(Answer::NotPlain);
            }
            Self::decide_put(
                state,
                put,
                &mut record,
                remote,
                #[cfg(feature = "publish-targets")]
                self.own_node(),
            )
        });
        let core = fresh.taken();
        #[cfg(wz_two_ways)]
        if remote {
            self.number_both_ways(&core.0, put, &mut goes);
        }
        let decided = match &goes {
            PutGoes::Unsent(answer) => return (Some(*answer), Ok(0)),
            PutGoes::Sent(decided) => decided,
        };
        // Named in the session's tables only for a face's leg (`Self::leg_of`), a plain put is
        // counted for the tests.
        #[cfg(all(test, feature = "std"))]
        if matches!(put.by, PutBy::Plain(_) | PutBy::Bare(..))
            && core.0.up_wires_at().next().is_some()
        {
            self.takes.namings.fetch_add(1, Ordering::Relaxed);
        }
        // Read where the decision wrote it: the record is a put's largest value.
        let Decided {
            put: publication,
            plans,
        } = decided;
        let keyexpr = publication.keyexpr;
        let Some(send) = send else {
            return (Some(Answer::Through(keyexpr)), Ok(0));
        };
        // The caller's report of the put's sends, which the take notes each face it reaches in and
        // each leg settles, a group's leg noting its group.
        #[cfg(wz_write_reports)]
        let reported = put.asks_report().map(link_report::ReportedLegs::new);
        // The faces the put reaches that are up, read under the take: the set every pass of its
        // legs walks, and the one a bare put is kept for.
        let reach = &publication.body.reach;
        let mut reached = self.faces_reached(&core.0, reach);
        let goes_to_all = self.goes_to(&core.0, put, &mut reached);
        let reached = reached;
        #[cfg(all(
            wz_put_narrows,
            any(
                wz_atomic_tx,
                all(feature = "publish-targets", wz_promises),
                all(feature = "admission-retry", feature = "listen")
            )
        ))]
        let to = (!goes_to_all).then_some(&reached);
        // Every end of the put is told through here, its links' loss read once whatever it states.
        let told = |answer, sent| {
            #[cfg(wz_puts_let_go)]
            let answer = self.unless_lost(answer, &sent, wait, &reached);
            (Some(answer), sent)
        };
        // A put addressed to a list of nodes goes on as any put does, to the faces of those
        // reached; one addressed to a set goes to the face of every node of the set under its
        // promise of room, or to none (`Self::nodes_on_links`).
        #[cfg(all(feature = "publish-targets", wz_promises))]
        if let PutBy::Options(opts) = put.by {
            if opts.target_nodes().is_some_and(|nodes| nodes.all_or_none()) {
                let pass = self.nodes_on_links(
                    core.keeping(send),
                    publication,
                    #[cfg(wz_put_narrows)]
                    to,
                    droppable,
                    wait,
                );
                let (answer, sent) = self.nodes_answer(pass, droppable, keyexpr, wait);
                return told(answer, sent);
            }
        }
        let tx = self.every_face();
        #[cfg(any(wz_atomic_tx, all(feature = "admission-retry", feature = "listen")))]
        if let PutBy::Options(opts) = put.by {
            #[cfg(wz_atomic_tx)]
            if opts.atomic_tx {
                let core = core.keeping(send);
                let sent = self.atomic_on_links(
                    core,
                    publication,
                    #[cfg(wz_put_narrows)]
                    to,
                    opts.admission_retry,
                    wait,
                );
                return match sent {
                    Ok(Some(sent)) => told(Answer::Through(keyexpr), Ok(sent)),
                    // Sent to no face, and so handed to no subscriber of the session.
                    Ok(None) => told(Answer::Dropped, atomic::unsent(opts.admission_retry)),
                    Err(error) => told(Answer::Through(keyexpr), Err(error)),
                };
            }
            #[cfg(all(feature = "admission-retry", feature = "listen"))]
            if let Some(retry) = opts.admission_retry {
                let retried = Retried {
                    retry,
                    #[cfg(wz_put_narrows)]
                    to,
                    #[cfg(feature = "publish-reached-targets")]
                    listed: put.by.listed(),
                    #[cfg(all(wz_write_reports, feature = "publish-reached-targets"))]
                    reported: reported.as_ref(),
                    #[cfg(not(any(
                        wz_put_narrows,
                        all(wz_write_reports, feature = "publish-reached-targets")
                    )))]
                    borrows: core::marker::PhantomData,
                };
                let sent = self.retry_on_links(core.keeping(send), publication, retried, wait);
                return told(Answer::Through(keyexpr), wait.answer(sent));
            }
        }
        // An empty key names nothing a link carries.
        let Some(leg) = Self::leg_of(&core.0, publication) else {
            return told(Answer::Through(keyexpr), Err(FanoutError::ExceedsCapacity));
        };
        #[cfg(wz_write_reports)]
        if let Some(report) = &reported {
            core.0.note_reached(report, &reached);
        }
        #[cfg(wz_write_reports)]
        let leg = LinkLeg {
            report: reported.as_ref(),
            ..leg
        };
        // Kept where the set names each face it reached; one that reached none is decided again, as
        // a face may come up.
        if *plans && !reached.is_every() && !reached.is_empty() && goes_to_all {
            // For every face the entity's puts go to, of which the put may name some.
            #[cfg(wz_kept_lists)]
            let whole = (reach.to_every_node()).map(|every| self.faces_reached(&core.0, &every));
            #[cfg(wz_kept_lists)]
            let reached = whole.as_ref().unwrap_or(&reached);
            #[cfg(not(wz_kept_lists))]
            let reached = &reached;
            self.keep_plan(&core.0, put, publication, leg.named, reached, tx);
        }
        // The groups the put reaches, read under the take.
        #[cfg(feature = "group")]
        let groups = core.0.groups_reached(reach);
        // Planned once the put's key is named, before any leg is sent.
        #[cfg(feature = "transport-shm")]
        self.plan_shm_uses(
            &core.0,
            put,
            keyexpr,
            publication.body.kind,
            Self::places_of_legs(&core.0, &reached),
            #[cfg(feature = "group")]
            Some(groups),
        );
        // A session whose transport is its group sends the put there alone.
        #[cfg(all(feature = "group", not(feature = "multicast-beside-unicast")))]
        let to_group = core.0.engine.config.groups > 0;
        // The groups' members after the faces, read under the take, where the groups are sent it.
        #[cfg(all(feature = "group", wz_write_reports))]
        if let Some(report) = leg.report {
            #[cfg(not(feature = "multicast-beside-unicast"))]
            let to_groups = to_group;
            #[cfg(feature = "multicast-beside-unicast")]
            let to_groups = true;
            if to_groups {
                core.0.note_group_members(report, groups);
            }
        }
        // One it sends to its groups alone and to every one is kept for the
        // bare puts after it, which send it under the send lock alone (`Self::put_prepared_group`).
        #[cfg(wz_prepared_group_puts)]
        if groups.is_none() && self.puts_to_groups_alone() {
            self.keep_group_put(&core.0, put, publication);
        }
        drop(core);
        #[cfg(all(feature = "group", not(feature = "multicast-beside-unicast")))]
        if to_group {
            let sent = self.answer_of_groups(self.put_on_group_rows_after_take(
                Self::group_put(
                    publication,
                    leg.put.send,
                    #[cfg(wz_write_reports)]
                    leg.report,
                ),
                groups,
                #[cfg(wz_groups_in_turn)]
                Some(wait),
            ));
            drop(send);
            // Its groups' answer read the close already, and no link's loss is this put's.
            return (Some(Answer::Through(keyexpr)), sent);
        }
        // The groups beside the links are sent the put once, under the send lock the faces' first
        // pass is made under; a group that took it is a face that took it for the put's answer.
        #[cfg(all(feature = "group", feature = "multicast-beside-unicast"))]
        let groups = if self.put_went_before() {
            Ok(0)
        } else {
            wait.beside(self.put_on_group_rows_after_take(
                Self::group_put(
                    publication,
                    leg.put.send,
                    #[cfg(wz_write_reports)]
                    leg.report,
                ),
                groups,
                #[cfg(wz_groups_in_turn)]
                Some(wait),
            ))
        };
        #[cfg(not(all(feature = "group", feature = "multicast-beside-unicast")))]
        let groups: Result<usize, FanoutError> = Ok(0);
        let sent = self.put_by_passes(Leg::Taken(&leg), &reached, wait, send);
        let (answer, sent) = told(Answer::Through(keyexpr), wait.answer(groups.and(sent)));
        // One that reached no link was its groups' alone to take, and is told as theirs.
        let told = || !droppable || wait.dropped_as_one() || reached.is_empty();
        (answer, self.past_its_drop(sent, told))
    }

    /// Tell a buffer of shared memory the put sends how many references its legs take, under the
    /// take that decided the put: one for each face its legs go to (`faces`, their places as the
    /// legs of the form walk them, none for a put sent to its groups alone) whose leg sends the
    /// descriptor, one for each group its group legs go to (`groups`) whose leg sends it, and one
    /// for the session's own subscribers when one of them matches the put's key now. A face sent
    /// the bytes is not counted: its stamp says so by the rule its leg chooses by, so no reference
    /// is planned that no receiver is handed, and the last receiver holds the buffer alone however
    /// the faces are made up. A count no leg exceeds, so a
    /// buffer its owner gave up hands the owner's reference on to the last receiver with every
    /// other reference already taken (`ShmSendBuffer::plan_receivers`). A put the router speaks
    /// for plans nothing: its legs take references as they go.
    #[cfg(feature = "transport-shm")]
    pub(in crate::engine) fn plan_shm_uses(
        &self,
        core: &EngineState<L, C, Abi>,
        put: &PutOn<'_>,
        keyexpr: &str,
        kind: SampleKind,
        faces: impl Iterator<Item = usize>,
        #[cfg(feature = "group")] groups: Option<Option<filter_scope::GroupPlaces>>,
    ) {
        let Some(buffer) = put.shm else {
            return;
        };
        #[cfg(feature = "router")]
        if self.router().is_some() {
            return;
        }
        // A deletion is sent as no descriptor on any leg (`LinkLeg::shm_push`).
        if kind != SampleKind::Put {
            return;
        }
        let protocol = buffer.protocol();
        // Each face the put reached whose tables say its link's leg sends the descriptor: the
        // stamp of the link's session (`registry::ShmStamp`), read by the rule that leg reads it
        // by (`wz_session_core::extshm::admits_protocol`).
        let sent_descriptor = |at: usize| {
            core.faces
                .get(at)
                .is_some_and(|place| place.row.peer.subscribers().shm_admits(protocol))
        };
        let to_faces = faces.filter(|at| sent_descriptor(*at)).count();
        // Each group the put's group legs reach whose row says its leg sends the descriptor: a
        // group of shared memory, stamped as one (`registry::ShmStamp::UNHANDED`) from the same
        // record its send reads (`EngineState::group_shm`), by the same rule as a face.
        #[cfg(feature = "group")]
        let to_groups = groups.map_or(0, |reached| {
            groups_of(&core.faces)
                .joins()
                .filter(|group| {
                    reached.is_none_or(|reached| reached.contains(group.at()))
                        && sent_descriptor(group.at())
                })
                .count()
        });
        #[cfg(not(feature = "group"))]
        let to_groups = 0;
        // The session's own subscribers are handed one view, taken once for them all
        // (`Self::publish_handed_to_subscribers`).
        #[cfg(feature = "local-subscriber")]
        let to_own = usize::from(match put.by {
            PutBy::Options(opts) => {
                self.local_subscribers
                    && opts.allowed_destination.allows_local()
                    && opts.target().takes_own(self.zid.padded())
                    && tables(&core.app).own_sample_reaches_any(keyexpr)
            }
            PutBy::Plain(_) | PutBy::Bare(..) => false,
        });
        #[cfg(not(feature = "local-subscriber"))]
        let to_own = {
            let _ = keyexpr;
            0
        };
        buffer.plan_receivers(to_faces.saturating_add(to_groups).saturating_add(to_own));
    }

    /// The places of the faces the legs of a put whose take read `reached` go to, read by the
    /// rule those legs walk the faces by ([`leg_goes_to`]), where the legs are sent once the take
    /// let the session go.
    #[cfg(all(feature = "transport-shm", any(wz_face_places, wz_send_lock)))]
    fn places_of_legs<'r>(
        core: &'r EngineState<L, C, Abi>,
        reached: &'r DroppedOn,
    ) -> impl Iterator<Item = usize> + 'r {
        core.faces
            .placed()
            .filter(|(at, place)| leg_goes_to(reached, *at, || FaceRec::up_wire(place).is_some()))
            .map(|(at, _)| at)
    }

    /// The faces' legs of a put whose take read `reached` (`Self::put_on_faces`), dropped
    /// once its wait is spent when `droppable`, sent as every send that waits for room with
    /// nothing held is (`Self::until_room`), within the put's own wait (`SendWait`): each face the
    /// take found up is sent `leg` under a hold of its send place by a send that waits for
    /// nothing (`FaceSend::Probe`), a face whose link has no room for it now passed by, and once
    /// every place is let go of the leg is offered again to the faces that had no room and to no
    /// other. A wait under a face's place would hold up the read of that face, which takes the
    /// place to answer its peer, and a peer whose read is so held stops reading too: two such
    /// peers would wait on each other until a lease ended. Once the wait is spent each of those
    /// faces is sent the leg by a send that has spent it (`FaceSend::Spent`). What the last leg
    /// that failed came to, if one did, which the caller answers by `wait` once whatever else
    /// the put reaches was sent (`SendWait::answer`). A sender that waits for no room
    /// (`Self::waits_for_no_room`), a callback's put on the session's reader among them, is
    /// refused the put by a face that had no room (`FanoutError::NoRoom`).
    // Out of line: the one frame of a put's passes, its first pass inlined in it.
    #[cfg(wz_face_places)]
    #[inline(never)]
    pub(in crate::engine) fn legs_unheld(
        &self,
        leg: Leg<'_, '_>,
        reached: &DroppedOn,
        wait: &SendWait,
    ) -> Option<FanoutError> {
        #[cfg(all(test, feature = "std", wz_beats_wait))]
        self.beat_is_given(wait.restates());
        #[cfg(feature = "gossip")]
        if let Some(passed) = self.passed_by(reached) {
            return self.legs_handing_over(leg, (reached, passed), wait);
        }
        #[cfg(all(wz_link_pipeline, wz_send_waits))]
        wait.goes_first(leg.block_first());
        let legs = self.unheld(leg, reached, wait);
        let whole = match self.judged_whole_first(&legs) {
            Ok(whole) => whole,
            Err(answer) => return answer,
        };
        // The first pass is the put's own call: a put whose every face took it, the most of them,
        // waits for nothing and goes through no pass of the wait: it walks the faces and sends each its
        // leg in its own frame.
        let mut no_room = DroppedOn::none(reached.as_of());
        let first = self.unheld_pass(&legs, whole, &mut no_room);
        if no_room.is_empty() {
            return first;
        }
        // What a cold step is lent of the legs is the one place they lie in, here as where a face's
        // place is held (`Self::lay_put`): a copy for each would be one more in this frame.
        self.legs_until_room(
            &legs,
            first,
            no_room,
            #[cfg(all(wz_send_waits, feature = "group", feature = "multicast-beside-unicast"))]
            None,
        )
    }

    /// What every pass of `leg` to the faces of `reached` within `wait` reads.
    #[cfg(wz_face_places)]
    #[inline(always)]
    fn unheld<'l, 'a>(
        &self,
        leg: Leg<'l, 'a>,
        reached: &'l DroppedOn,
        wait: &'l SendWait,
    ) -> UnheldLegs<'l, 'a> {
        UnheldLegs {
            leg,
            #[cfg(wz_write_reports)]
            report: leg.report(),
            reached,
            wait,
            sender: self.chain_sender(),
            droppable: wait.droppable(),
        }
    }

    /// [`Self::legs_unheld`] of a put that waits for the groups of `groups` too, those that refuse it
    /// once its wait is spent named in the set beside them: its links are sent their first pass, and
    /// those with no room are waited for with the groups in the one wait, so a peer at rest on a link
    /// and a group that takes nothing hold the put no longer than one of them.
    #[cfg(all(
        wz_face_places,
        wz_send_waits,
        feature = "group",
        feature = "multicast-beside-unicast"
    ))]
    #[cold]
    #[inline(never)]
    fn legs_beside_groups(
        &self,
        leg: Leg<'_, '_>,
        reached: &DroppedOn,
        wait: &SendWait,
        groups: (&mut GroupsBehind<'_>, &mut DroppedOn),
    ) -> Option<FanoutError> {
        // The groups wait with the links sent first, and no link is passed by for longer.
        #[cfg(feature = "gossip")]
        if let Some(passed) = self.passed_by(reached) {
            let mut groups = Some(groups);
            let send = |faces: &DroppedOn| match groups.take() {
                Some(groups) => self.legs_with_groups(leg, faces, wait, groups),
                None => self.legs_unheld(leg, faces, wait),
            };
            return self.judged_at_its_end(wait, || {
                let (first, late) =
                    self.send_handing_over(reached, passed, |at| leg.passed_by(at), send);
                first.or(late.flatten())
            });
        }
        self.legs_with_groups(leg, reached, wait, groups)
    }

    /// The one wait of [`Self::legs_beside_groups`], for the links `reached` names.
    #[cfg(all(
        wz_face_places,
        wz_send_waits,
        feature = "group",
        feature = "multicast-beside-unicast"
    ))]
    fn legs_with_groups(
        &self,
        leg: Leg<'_, '_>,
        reached: &DroppedOn,
        wait: &SendWait,
        groups: (&mut GroupsBehind<'_>, &mut DroppedOn),
    ) -> Option<FanoutError> {
        #[cfg(wz_link_pipeline)]
        wait.goes_first(leg.block_first());
        let legs = self.unheld(leg, reached, wait);
        let (first, whole) = match self.judged_whole_first(&legs) {
            Ok(whole) => (None, Some(whole)),
            Err(answer) => (answer, None),
        };
        let no_room = DroppedOn::none(reached.as_of());
        self.legs_until_room(&legs, first, no_room, Some((groups, whole)))
    }

    /// [`Self::legs_unheld`] of a put that passes by the faces `passed` of new gateways
    /// (`Self::send_handing_over`).
    #[cfg(all(wz_face_places, feature = "gossip"))]
    #[cold]
    #[inline(never)]
    fn legs_handing_over(
        &self,
        leg: Leg<'_, '_>,
        (reached, passed): (&DroppedOn, DroppedOn),
        wait: &SendWait,
    ) -> Option<FanoutError> {
        let send = |faces: &DroppedOn| self.legs_unheld(leg, faces, wait);
        self.judged_at_its_end(wait, || {
            let (first, late) =
                self.send_handing_over(reached, passed, |at| leg.passed_by(at), send);
            first.or(late.flatten())
        })
    }

    /// Whether the first pass of a put's legs (`Self::legs_unheld`) is judged on all of its faces
    /// together, `Err` of what the put answers where that judgement drops it. Under `every-face`
    /// the first pass of a put that may be dropped is dropped on every face where a send waits for
    /// room on any (`Self::dropped_before_any`), and on none sent where its turn on the first face
    /// drops it. Once neither does, each further face's place is waited for, so no face drops it
    /// behind a sender that took a place since. Only a first pass judges so, and the passes after
    /// it never do.
    #[cfg(wz_face_places)]
    #[inline(always)]
    fn judged_whole_first(&self, legs: &UnheldLegs<'_, '_>) -> Result<bool, Option<FanoutError>> {
        #[cfg(wz_drops_whole)]
        let whole = legs.droppable && self.drops_whole();
        #[cfg(wz_drops_whole)]
        if whole {
            if self.dropped_before_any() {
                self.drop_as_one(legs);
                return Err(Some(FanoutError::HeldConduit));
            }
            #[cfg(all(test, feature = "std"))]
            self.judged_whole();
        }
        #[cfg(not(wz_drops_whole))]
        let whole = {
            let _ = legs;
            false
        };
        Ok(whole)
    }

    /// The put of `legs` is dropped on every face it reaches, none asked for room.
    #[cfg(all(wz_face_places, wz_drops_whole))]
    #[cold]
    #[inline(never)]
    fn drop_as_one(&self, legs: &UnheldLegs<'_, '_>) {
        legs.wait.drop_as_one();
        #[cfg(wz_beats_wait)]
        if legs.wait.restates() {
            let _ = self.beat_fell_short(legs.reached);
        }
    }

    /// The passes of a put's legs after its first (`Self::legs_unheld`), which came to `first`
    /// and found no room on the faces `no_room` names: each a pass (`Self::later_pass`) over the faces
    /// the wait offers the leg again to. The wait is for the groups
    /// of `beside` too, where the put waits for any (`Self::legs_beside_groups`): the first pass is
    /// then made here, judged as it says, but for a put it says is dropped on every face.
    // Out of line: the wait of a put whose faces had room at once is never made.
    #[cfg(wz_face_places)]
    #[inline(never)]
    fn legs_until_room(
        &self,
        legs: &UnheldLegs<'_, '_>,
        first: Option<FanoutError>,
        no_room: DroppedOn,
        #[cfg(all(
            wz_send_waits,
            feature = "group",
            feature = "multicast-beside-unicast"
        ))]
        beside: Option<((&mut GroupsBehind<'_>, &mut DroppedOn), Option<bool>)>,
    ) -> Option<FanoutError> {
        let mut kept = first;
        #[cfg(all(wz_send_waits, feature = "group", feature = "multicast-beside-unicast"))]
        let (mut groups, judged) = match beside {
            Some((groups, judged)) => (Some(groups), judged),
            None => (None, None),
        };
        #[cfg(all(wz_send_waits, feature = "group", feature = "multicast-beside-unicast"))]
        let (found, whole) = (
            groups.as_ref().map(|(groups, _)| *groups.found),
            judged.unwrap_or(false),
        );
        #[cfg(not(all(wz_send_waits, feature = "group", feature = "multicast-beside-unicast")))]
        let whole = false;
        // Those whose link refused the put past its wait: each lost it only where another took it,
        // which is known once the last pass is made.
        #[cfg(all(wz_send_waits, wz_counts_refused))]
        let mut refused = DroppedOn::none(legs.reached.as_of());
        #[cfg(wz_write_reports)]
        let left_waiting = |no_room: &DroppedOn, spent: bool| {
            if let Some(report) = legs.report {
                report.left_waiting(no_room, spent || self.waits_for_no_room_rarely());
            }
        };
        #[cfg(wz_write_reports)]
        left_waiting(&no_room, false);
        let mut pass = |spent: bool, again: Option<&Again>, no_room: &mut DroppedOn| {
            let whole = whole && again.is_none();
            kept = self.later_pass(legs, spent, again, whole, no_room).or(kept);
            #[cfg(all(wz_send_waits, wz_counts_refused))]
            if spent {
                let mut from = 0;
                while let Some(at) = no_room.next_from(from) {
                    from = at.saturating_add(1);
                    refused.insert(at);
                }
                *no_room = DroppedOn::none(no_room.as_of());
            }
            #[cfg(wz_write_reports)]
            left_waiting(no_room, spent);
            #[cfg(all(wz_send_waits, feature = "group", feature = "multicast-beside-unicast"))]
            if let (Some((groups, past)), Some(again)) = (groups.as_mut(), again) {
                self.pass_groups_behind(groups, past, spent, again, no_room);
            }
            kept
        };
        #[cfg(all(wz_send_waits, feature = "group", feature = "multicast-beside-unicast"))]
        let (first, no_room) = {
            let (mut first, mut no_room) = (first, no_room);
            if judged.is_some() {
                first = pass(false, None, &mut no_room);
            }
            let mut from = 0;
            while let Some(at) = found.and_then(|found| found.next_from(from)) {
                from = at.saturating_add(1);
                no_room.insert(at);
            }
            (first, no_room)
        };
        let failed = self.until_room(
            legs.reached.as_of(),
            legs.wait,
            (first, no_room),
            crate::engine::room_wait::EachPass::new(&mut pass),
            |_, why| {
                self.count_unsent_drop();
                Some(why)
            },
        );
        #[cfg(all(wz_send_waits, wz_counts_refused))]
        self.lost_on(legs.wait, &refused);
        failed
    }

    /// The leg of `legs` on the link of the face whose place a pass holds (`tx`), sent as `how`
    /// says after the passes `again` names (`Self::unheld_pass`): passed over, the face put in
    /// `no_room`, where a wait for room stands ahead of it there, and put there too where its link
    /// had no room for it or refused it past its wait (`LegFate::Refused`); what the link made of it
    /// told to the put's wait. What the leg's send failed with, if it did.
    #[cfg(wz_face_places)]
    #[inline(always)]
    fn leg_on_link(
        &self,
        legs: &UnheldLegs<'_, '_>,
        how: FaceSend,
        again: Option<&Again>,
        tx: LinkTxOf<'_, C, L>,
        no_room: &mut DroppedOn,
    ) -> Option<FanoutError> {
        let at = tx.leg_place().unwrap_or(0);
        let (failed, fate) = self.leg_settled(legs, how, again, tx, at);
        if matches!(fate, LegFate::NoRoom | LegFate::Refused) {
            no_room.insert(at);
        }
        failed
    }

    /// [`Self::leg_on_link`] for the face at place `at`, but for the set of those with no room: what the
    /// leg failed with, if it did, and what its link made of it, [`LegFate::NoRoom`] where it was passed
    /// over.
    #[cfg(wz_face_places)]
    #[inline(always)]
    fn leg_settled(
        &self,
        legs: &UnheldLegs<'_, '_>,
        how: FaceSend,
        again: Option<&Again>,
        tx: LinkTxOf<'_, C, L>,
        at: usize,
    ) -> (Option<FanoutError>, LegFate) {
        // Each of `legs` read where it is used: a copy of them all up front is written to the frame.
        let Some(alone) = tx.alone_wire() else {
            #[cfg(wz_write_reports)]
            legs.settles(at, link_report::of_leg(false, None));
            return (None, LegFate::TookNothing);
        };
        // Read once for the whole leg, on both sides of its send.
        #[cfg(wz_write_reports)]
        let report = legs.report;
        // A drop before this send was another send's.
        #[cfg(wz_write_reports)]
        if report.is_some() {
            let _ = alone.actions.take_untold_drop();
        }
        #[cfg(wz_put_rings)]
        if tx.holds_laid() {
            if let Some(behind) = self.leg_behind_laid(legs, how, alone, at) {
                return behind;
            }
        }
        if self.passes_over_owing(
            at,
            again,
            legs.droppable,
            || tx.owes_first(),
            || alone.actions.keeps_chain_for(legs.sender),
        ) {
            return (None, LegFate::NoRoom);
        }
        let kept = self.kept_before(again, || alone.actions.kept_chain_sent(legs.sender));
        let (failed, fate) = self.send_alone(legs.leg, alone, how, legs.sender);
        #[cfg(wz_keeps_puts)]
        let fate = if fate == LegFate::NoRoom
            && self
                .keeps_behind(legs, &alone.actions, again)
                .is_some_and(|behind| {
                    self.keep_put(at, legs.leg, &alone.actions, behind, legs.wait)
                }) {
            LegFate::Took
        } else {
            fate
        };
        #[cfg(wz_write_reports)]
        if let Some(report) = report {
            report.settle_on(at, fate, failed, &alone.actions);
        }
        legs.wait
            .answered(fate, kept, || alone.actions.kept_chain_sent(legs.sender));
        legs.wait.failed_on(failed);
        (failed, fate)
    }

    /// Whether a put the link of `actions` found no room for after the passes `again` names may be laid
    /// for it (`Self::keep_put`), and as which: one past one frame while its peer was not told the
    /// end of its declarations, or any that may be dropped while it was not told what it is told first
    /// (`Replays::sends_first_at`), once the put itself found no room to tell it. `None` where neither
    /// stands, and no other send asks for more than the first of the two.
    #[cfg(wz_keeps_puts)]
    #[cold]
    #[inline(never)]
    fn keeps_behind(
        &self,
        legs: &UnheldLegs<'_, '_>,
        actions: &LinkActions<C, SinkOf<L>>,
        again: Option<&Again>,
    ) -> Option<bool> {
        #[cfg(wz_holds_sends)]
        if legs.droppable && again.is_some() && actions.sends_held() {
            return Some(true);
        }
        let _ = (legs, again);
        actions.chains_held().then_some(false)
    }

    /// The leg of `legs` on the link of `alone`, the face's at place `at`, for which puts are laid:
    /// `None` where it is sent as any other is, none of its priority left before it, and else what it
    /// came to, told to the put's wait and report. A put stands behind every one laid for the end of the
    /// link's declarations, or for what its peer is told first (`Self::keep_put`), whoever makes it and
    /// however short it is, laid as they are while that is owed and the ring has room, so no value overtakes one put before it. Under the
    /// face's send place, which the caller holds.
    #[cfg(wz_put_rings)]
    #[cold]
    #[inline(never)]
    fn leg_behind_laid(
        &self,
        legs: &UnheldLegs<'_, '_>,
        how: FaceSend,
        alone: &LinkSessionOf<C, L>,
        at: usize,
    ) -> Option<(Option<FanoutError>, LegFate)> {
        let actions = &alone.actions;
        #[cfg(wz_keeps_puts)]
        let waits = actions.chains_held();
        #[cfg(all(wz_keeps_puts, wz_holds_sends))]
        let waits = waits || actions.sends_held();
        #[cfg(wz_keeps_puts)]
        if waits {
            let (failed, fate) = if self.keep_put(at, legs.leg, actions, true, legs.wait) {
                (None, LegFate::Took)
            } else if how != FaceSend::Spent {
                return Some((None, LegFate::NoRoom));
            } else {
                // Its own send would find the room those before it wait for no longer.
                let failed = self.spent_behind_kept(legs.droppable, actions);
                if failed == Some(FanoutError::Expired) && counts_refused_itself(how) {
                    (failed, LegFate::Refused)
                } else {
                    actions.count_refused_lost(1);
                    (failed, LegFate::TookNothing)
                }
            };
            #[cfg(wz_write_reports)]
            if let Some(report) = legs.report {
                report.settle_on(at, fate, failed, actions);
            }
            legs.wait.answered(fate, None, || None);
            legs.wait.failed_on(failed);
            return Some((failed, fate));
        }
        // The link has no room for those before it, and so none for it: what a wait spent on it costs
        // is its own send's to settle.
        (self.behind_laid(at, actions, legs.leg.priority()) && how != FaceSend::Spent)
            .then_some((None, LegFate::NoRoom))
    }

    /// Lay the leg of `legs` for the face at place `at`, whose place another thread held past the put's
    /// wait: whoever takes the place next sends it, ahead of what is sent there after it
    /// (`OwedAnswers::lay`), and the face's reader is woken to. Whether it was laid, the put then sent as
    /// far as its caller is told; not one of a form the build writes from no parts, nor one the ring has no
    /// room for, nor one that restates, which the face is owed once whatever its periods come to, nor one
    /// the session's close came before, which is told that close.
    #[cfg(wz_lays_puts)]
    #[cold]
    #[inline(never)]
    fn lay_put(&self, legs: &UnheldLegs<'_, '_>, at: usize) -> Result<(), direct::LegUnplaced> {
        #[cfg(wz_beats_wait)]
        if legs.wait.restates() {
            return Err(direct::LegUnplaced::Held);
        }
        let laid = self.laid_on(at, legs.reached, legs.leg, legs.sender);
        match laid {
            Ok(()) => {
                #[cfg(wz_write_reports)]
                if let Some(report) = legs.report {
                    report.settle_fate(at, LegFate::Took, None);
                }
                legs.wait.answered(LegFate::Took, None, || None);
            }
            Err(direct::LegUnplaced::Closing) => {
                #[cfg(wz_write_reports)]
                if let Some(report) = legs.report {
                    report.settle(at, link_report::LinkOutcome::Aborted);
                }
                legs.wait.failed_on(Some(FanoutError::SessionClosed));
            }
            Err(_) => {}
        }
        laid
    }

    /// What a put whose wait was spent behind those kept on the link of `actions` is answered: a drop
    /// told as the queue profile tells one, or the expiry of one that may not be dropped, settled as
    /// the session settles it. One whose answer does not say that it was dropped, by such a profile
    /// or for a link the expiry ends, is left to the put's report.
    #[cfg(wz_keeps_puts)]
    fn spent_behind_kept(
        &self,
        droppable: bool,
        actions: &LinkActions<C, SinkOf<L>>,
    ) -> Option<FanoutError> {
        use wz_session_core::tx_deadline::TxExpiry;
        if droppable {
            let told = self.tells_drop().then_some(FanoutError::HeldConduit);
            #[cfg(wz_write_reports)]
            if told.is_none() {
                actions.note_untold_drop();
            }
            return told;
        }
        match actions.settle_blocking_expiry() {
            TxExpiry::Kept => Some(FanoutError::Expired),
            TxExpiry::Closing => {
                #[cfg(wz_write_reports)]
                actions.note_untold_drop();
                leg_failure_on(actions, SendWireError::TransportUnavailable)
            }
        }
    }

    /// The first pass of [`Self::legs_unheld`] over the faces `legs` reached, the faces with no room
    /// put in `no_room`, judged `whole` where so: what the last leg that failed came to, if one did.
    // The walk of the faces and the send of each face's leg inlined in it (`Self::walk_face_legs`), so
    // no leg of most puts is sent through a pointer. Every other pass is of a put that waits
    // (`Self::later_pass`).
    #[cfg(wz_face_places)]
    #[inline(always)]
    fn unheld_pass(
        &self,
        legs: &UnheldLegs<'_, '_>,
        whole: bool,
        no_room: &mut DroppedOn,
    ) -> Option<FanoutError> {
        let (mut on, drops) = self.pass_of(legs, false, None);
        self.walk_face_legs(drops, whole, legs.reached, None, &mut on, no_room)
    }

    /// A pass of a put's wait (`Self::legs_until_room`), as [`Self::unheld_pass`] but for the faces of
    /// `again` alone where it names any, its wait over where `spent`: walked by the one body every pass
    /// but a first is.
    #[cfg(wz_face_places)]
    fn later_pass(
        &self,
        legs: &UnheldLegs<'_, '_>,
        spent: bool,
        again: Option<&Again>,
        whole: bool,
        no_room: &mut DroppedOn,
    ) -> Option<FanoutError> {
        let (mut on, drops) = self.pass_of(legs, spent, again);
        let faces = again.map(Again::faces);
        self.walk_lent_legs(drops, whole, legs.reached, faces, &mut on, no_room)
    }

    /// The leg a pass of `legs` sends each face, after the passes `again` names, and the wait its place
    /// is tried within. A droppable put's first pass is dropped where another holder has a face's place
    /// or a wait stands ahead of it there, as its queue profile drops it (`Self::on_face_legs`); a pass
    /// after it is of a put that waits, and takes the place as a blocking one does, but where a put may be
    /// laid for a face: it waits for no place past its one wait then, on any pass.
    #[cfg(wz_face_places)]
    #[inline(always)]
    fn pass_of<'p, 'l, 'a>(
        &'p self,
        legs: &'p UnheldLegs<'l, 'a>,
        spent: bool,
        again: Option<&'p Again>,
    ) -> (
        PassLeg<'p, 'l, 'a, L, C, Abi>,
        crate::engine::room_wait::Drops<'l>,
    ) {
        let how = if spent {
            FaceSend::Spent
        } else {
            FaceSend::Probe
        };
        let drops =
            (legs.droppable && (cfg!(wz_lays_puts) || again.is_none())).then(|| legs.wait.began());
        let on = PassLeg {
            session: self,
            legs,
            how,
            again,
        };
        (on, drops)
    }

    /// What a test set to run once every face was found to take a put and none was sent it yet
    /// (`Takes::judged_whole`), with nothing held.
    #[cfg(all(test, feature = "std", wz_face_places, wz_drops_whole))]
    fn judged_whole(&self) {
        let run = self.takes.judged_whole.take();
        if let Some(run) = run {
            run();
        }
    }

    /// The pause a put that states an admission retry makes between two of its passes
    /// (`RetryPasses::after_pass`), `delay_us` long.
    #[cfg(any(wz_atomic_tx, all(feature = "admission-retry", feature = "listen")))]
    pub(in crate::engine) fn retry_pause(delay_us: u32) {
        os::pause_us(delay_us);
        // The one point between two passes a test of the simulated world can act at.
        #[cfg(all(test, feature = "std", feature = "admission-retry"))]
        crate::tests::beside_a_retry_pause();
    }

    /// The faces' legs of a put that states the admission retry `retry` (`Self::put_on_faces`),
    /// passed as every engine passes them (`RetryPasses`): the first pass offers `leg` to each
    /// face the take that read `reached` found up, without waiting for room (`LinkLeg::offer_to`,
    /// `OfferedLeg`). A pass in which some face had no room waits `delay_us` with
    /// nothing of the session held, has every link write what it owes under a take of the
    /// session, so a slot its stack has since taken the bytes of is free again, and offers the leg
    /// to the faces that had no room and to no other, up to the retry's further passes: each face
    /// apart, as upstream's router sends each face its own push, so a face that took the put is not
    /// offered it again and does not end the retry of one that had no room. A face that found no
    /// room on the last pass is not sent the put, the session open: `Ok`, and
    /// `FanoutError::RetrySpent` where the last pass left such a face and no face took the put on
    /// any, which a group that took it answers as sent (`SendWait::answer`). A face that failed
    /// ends the put with its failure, but for a drop a droppable put's queue profile tells on a face
    /// whose place another holder has, which is that face's alone and ends no other face's retry.
    /// Each face whose link took the offer is told to the put's `wait`,
    /// so a drop told on a face is answered as sent where another face took the put
    /// (`SendWait::answer`). A put `listed` for the nodes reached
    /// (`TargetNodes::reached`) goes on to the faces that had no room past a face that failed,
    /// whose failure answers the put once the retry ends. Each face's last offer settles its entry
    /// in the put's report.
    // Out of line, as the two below are: what one form of a put is sent by lies under no other put.
    #[cfg(all(feature = "admission-retry", wz_face_places, feature = "listen"))]
    #[inline(never)]
    pub(in crate::engine) fn retry_on_faces(
        &self,
        leg: &LinkLeg<'_>,
        droppable: bool,
        wait: &SendWait,
        reached: &DroppedOn,
        retry: AdmissionRetry,
        #[cfg(feature = "publish-reached-targets")] listed: bool,
    ) -> Result<usize, FanoutError> {
        // A pass after the first offers the put only to a link that admitted it and had no room.
        let mut ask = EgressAsk::Admission;
        let mut passes = RetryPasses::of(retry);
        let mut again: Option<DroppedOn> = None;
        // A drop told on a face of a droppable put is that face's alone: the faces that had no
        // room are offered the put again, and the drop answers the put once the retry ends, as
        // sent where another face took it (`SendWait::answer`).
        let mut told = Ok(0);
        loop {
            let mut offer = OfferedLeg {
                leg,
                wait,
                ask,
                passes: &mut passes,
                outcome: Ok(0),
            };
            let mut no_room = DroppedOn::none(reached.as_of());
            if let Some(again) = &again {
                wait.offered(again.len());
            }
            let drops = droppable.then(|| wait.began());
            let told_behind = self.walk_lent_legs(
                drops,
                false,
                reached,
                again.as_ref(),
                &mut offer,
                &mut no_room,
            );
            if let Some(error) = told_behind {
                offer.failed_with(error);
            }
            let pass = offer.outcome;
            if let Some(again) = &again {
                self.legs_left(wait, false, again, &no_room);
            }
            let sent = match pass {
                // A failure outweighs a drop told on another face, on whichever pass it came.
                #[cfg(feature = "publish-reached-targets")]
                Err(error) if listed => {
                    if error != FanoutError::HeldConduit || told.is_ok() {
                        told = Err(error);
                    }
                    0
                }
                Err(FanoutError::HeldConduit) => {
                    told = Err(FanoutError::HeldConduit);
                    0
                }
                pass => {
                    self.given_up_for(pass.is_err(), wait, &no_room);
                    pass?
                }
            };
            let after = passes.after_pass();
            self.given_up_for(!matches!(after, AfterPass::Again(_)), wait, &no_room);
            #[cfg(all(wz_write_reports, feature = "publish-reached-targets"))]
            if let Some(report) = leg.report {
                report.left_waiting(&no_room, !matches!(after, AfterPass::Again(_)));
            }
            let delay_us = match after {
                AfterPass::Again(delay_us) => delay_us,
                AfterPass::Ended => return told.and(Ok(sent)),
                AfterPass::NoneTook => return Err(spent_after(told)),
            };
            #[cfg(test)]
            self.takes.retry_pauses.fetch_add(1, Ordering::Relaxed);
            Self::retry_pause(delay_us);
            if !self.writes_owed_between(
                #[cfg(wz_session_turns)]
                drops,
            ) {
                self.lost_in_wait(wait, None);
                return told.and(Ok(0));
            }
            again = Some(no_room);
            ask = EgressAsk::Qos;
        }
    }

    /// Count what a pass of a put left with no room on `no_room` lost on each of those links where
    /// no pass follows it, `over`: a retried put's offer counts nothing, as another may. A put no link
    /// took and its caller is refused is lost on none (`SendWait::settles_refused`).
    #[cfg(all(feature = "admission-retry", feature = "listen"))]
    #[inline(always)]
    fn given_up_for(&self, over: bool, wait: &SendWait, no_room: &DroppedOn) {
        #[cfg(wz_counts_refused)]
        if over {
            self.lost_on(wait, no_room);
        }
        #[cfg(not(wz_counts_refused))]
        let _ = (over, wait, no_room);
    }

    /// The faces' legs of a put that states the all-or-none form (`Self::put_on_faces`), in the
    /// two phases every engine takes (`wz_session_core::atomic_tx`): each face the take that read
    /// `reached` found up is asked, under its send place, to promise room for the frame chain of
    /// its own Push, or for the first frame of a chain longer than its link's ring, without waiting
    /// (`LinkLeg::promise_on`); the promises are kept with nothing of the session or of a face
    /// held, and only when no face had too little is each face sent its Push under its promise
    /// (`Self::send_under_promises`), no other sender given the room meanwhile, and what is left of
    /// a longer chain then brought to its end whatever the put's deadline
    /// (`Self::chains_to_their_end`). A face that had too little ends the
    /// pass with every promise given back and nothing sent, and `retry`, when the put states one,
    /// asks again after its delay, as [`Self::retry_on_faces`] waits. A face that is down, or
    /// whose link cannot send, takes no part, as a send to it is skipped. Each face's Push is asked
    /// of its link's egress gate before its room (`SessionLinkActions::egress_judged_for_room`),
    /// as upstream asks each face's interceptors before its transport takes a message: a face the
    /// gate refuses takes no part either, one it admits is promised room for the Push as the gate
    /// leaves it, and a further pass asks a gate that admitted the Push its QoS alone
    /// (`atomic::Verdicts`). `Some` of what the sends came to, `None` for a put sent to no face;
    /// a Push no face could carry, or a send a face refuses, ends the put with the error.
    #[cfg(all(wz_atomic_tx, wz_face_places))]
    #[inline(never)]
    pub(in crate::engine) fn atomic_on_faces(
        &self,
        leg: &LinkLeg<'_>,
        reached: &DroppedOn,
        #[cfg(feature = "group")] groups_to: Option<filter_scope::GroupPlaces>,
        retry: Option<wz_session_core::admission_retry::AdmissionRetry>,
        wait: &SendWait,
    ) -> Result<Option<usize>, FanoutError> {
        // Read before the wait turns into one to the end: between two passes nothing is begun.
        #[cfg(wz_session_turns)]
        let drops = wait.droppable().then(|| wait.began());
        wait.go_to_the_end();
        #[cfg(feature = "group")]
        let groups = core::cell::Cell::new(Ok(0));
        // Each face's gate is asked whole once in the publish, however many passes offer it.
        let mut verdicts = atomic::Verdicts::none();
        let mut promises = atomic::Promises::of_sender(self.promised_sender());
        let mut begun = (Ok(0), DroppedOn::none(reached.as_of()));
        let mut short = DroppedOn::none(reached.as_of());
        let sent = atomic::passes(
            retry,
            &mut promises,
            |promises| {
                short = DroppedOn::none(reached.as_of());
                let (pass, asked) = self.promise_faces(
                    atomic::Promising::AllOrNone,
                    leg,
                    reached,
                    (&mut verdicts, promises),
                    (None, None),
                    Some(&mut short),
                );
                pass?;
                #[cfg(feature = "group")]
                let asked = asked.and_then(|asked| {
                    let to = (&mut verdicts, promises);
                    self.promise_groups(leg, to, (asked, &mut short), |on| {
                        self.each_group_lent(groups_to, None, on)
                    })
                });
                asked
            },
            |promises| {
                let pass = PromisedPass::first(wait);
                begun.0 = self.send_under_promises(leg, reached, promises, &pass, &mut begun.1);
                #[cfg(feature = "group")]
                groups.set(
                    self.send_to_groups(leg, promises, &pass, &mut begun.1, |on, each| {
                        self.each_group_lent(groups_to, Some(on), each)
                    }),
                );
                Ok(0)
            },
            |delay_us| {
                Self::retry_pause(delay_us);
                // Its next pass answers a session that closed.
                let _ = self.writes_owed_between(
                    #[cfg(wz_session_turns)]
                    drops,
                );
            },
        )?;
        #[cfg(wz_counts_refused)]
        self.count_short_of_whole(sent.is_some(), retry, wait, &short);
        if sent.is_none() {
            return Ok(None);
        }
        let sent = self.chains_to_their_end(
            leg,
            reached,
            #[cfg(feature = "group")]
            (groups_to, &groups),
            &mut promises,
            wait,
            begun,
        );
        // The groups' failure is read with the links' and before the wait's: a group whose wait was
        // spent leaves the wait with no link to go on with, which it reads as its links lost.
        #[cfg(feature = "group")]
        let sent = sent.and_then(|sent| groups.get().map(|_| sent));
        wait.answer(sent).map(Some)
    }

    /// The groups' part of a pass that asks every link a put reaches for its promise of room or
    /// sends to none (`Self::atomic_on_faces`, `Self::atomic_on_links`), after the faces, which
    /// answered `asked`: `walk` hands each group the put reaches, asked under the hold its sends are
    /// made under (`GroupTx::promise_put`), up to the first short of room, its promise kept in
    /// `promises`; no group is asked once a face was short. In `missed` the groups that did not carry
    /// the put where their rules admit it: one short of room, and one no join of which has a link its
    /// first JOIN left on. What faces and groups answered, or the refusal that ended the asking, a group
    /// whose link was lost among them.
    #[cfg(all(wz_atomic_tx, feature = "group"))]
    fn promise_groups(
        &self,
        leg: &LinkLeg<'_>,
        (verdicts, promises): (&mut atomic::Verdicts, &mut atomic::Promises),
        (mut asked, missed): (Rooms, &mut DroppedOn),
        walk: impl FnOnce(direct::OnGroup<'_, L, C>),
    ) -> Result<Rooms, FanoutError> {
        if !self.joins_groups || asked.is_short() || self.put_went_before() {
            return Ok(asked);
        }
        let mut refused = None;
        let mut ask = |at: usize, part: direct::GroupPart<'_, L, C>| {
            let room = part.map_or_else(
                |none| none,
                |group| group.promise_put(leg, at, verdicts, promises),
            );
            match room {
                Ok(room) => {
                    // The gate that refused the put is asked it no more, so the group took it in.
                    if room != LegRoom::Granted && verdicts.ask_at(at).is_some() {
                        missed.insert(at);
                    }
                    asked.note(room);
                    !asked.is_short()
                }
                Err(error) => {
                    refused = Some(error);
                    false
                }
            }
        };
        walk(direct::OnGroup::new(&mut ask));
        refused.map_or(Ok(asked), Err)
    }

    /// Count an all-or-none put lost once on each link and group of `missed` that did not carry it,
    /// which its asking for promises counted nowhere: `sent` to the others it reaches, or to none and
    /// dropped. Its caller is answered of the drop as of a put sent, whether it may be dropped or not
    /// (`atomic::unsent`), but for one that stated a `retry` and may not be dropped, which is refused
    /// and so its caller's still (`SendWait::settles_refused`).
    #[cfg(all(wz_atomic_tx, wz_counts_refused))]
    fn count_short_of_whole(
        &self,
        sent: bool,
        retry: Option<wz_session_core::admission_retry::AdmissionRetry>,
        wait: &SendWait,
        missed: &DroppedOn,
    ) {
        if missed.is_empty() || !(sent || retry.is_none() || wait.settles_refused()) {
            return;
        }
        #[cfg(feature = "group")]
        self.count_on_groups(missed, wait.turn());
        if !sent && !self.keeps_refused(true) {
            self.count_refused_on(wait, missed);
        }
    }

    /// The groups' part of a pass of the sends made under those promises, as `pass` says: `walk`
    /// hands each group that keeps one, which is sent the put under it
    /// (`GroupTx::send_promised_put`) and put in `rest` where its link has more of it to take, or
    /// is not lent now. What the last group that failed came to, else `Ok(0)`.
    #[cfg(all(wz_atomic_tx, feature = "group"))]
    fn send_to_groups(
        &self,
        leg: &LinkLeg<'_>,
        promises: &mut atomic::Promises,
        pass: &PromisedPass<'_>,
        rest: &mut DroppedOn,
        walk: impl FnOnce(&DroppedOn, direct::OnGroup<'_, L, C>),
    ) -> Result<usize, FanoutError> {
        if !self.joins_groups {
            return Ok(0);
        }
        let promised_on = *promises.places();
        let sender = promises.sender();
        let mut outcome = Ok(0);
        let mut send = |at: usize, part: direct::GroupPart<'_, L, C>| {
            let waits = match &part {
                Ok(group) => {
                    !pass.first
                        && self.passes_over(at, pass.again, false, || group.keeps_chain_for(sender))
                }
                Err(without) => *without == Ok(LegRoom::NoRoom),
            };
            if waits {
                rest.insert(at);
                return true;
            }
            let sent = match part {
                Ok(group) => group.send_promised_put(leg, at, promises, pass, rest),
                Err(gone) => {
                    promises.give_back_at(at);
                    gone.map(|_| 0)
                }
            };
            if sent.is_err() {
                outcome = sent;
            }
            true
        };
        walk(&promised_on, direct::OnGroup::new(&mut send));
        outcome
    }

    /// The name a put sent under promises makes its sends by (`atomic::Promises::sender`): its own,
    /// and none where it waits for no room (`Self::waits_for_no_room`).
    #[cfg(wz_promises)]
    fn promised_sender(&self) -> u64 {
        if self.waits_for_no_room() {
            0
        } else {
            self.chain_sender_rarely()
        }
    }

    /// One pass of a put sent under promises (`Self::atomic_on_faces`, `Self::nodes_on_faces`):
    /// each face the take that read `reached` found up is asked, under its send place, for its
    /// promise of room for its own Push (`LinkLeg::promise_on`), the place dropped where
    /// `drops` and another sender holds it. A face with no link of its own takes no part. The
    /// all-or-none form ends the pass at the first face short of room; a set asks every face, one
    /// a wait ahead of it stands on (`Self::passes_over` of `again`) short of room as one with
    /// none, and puts each face short of room in `no_room`. Each promise is kept in `promises`.
    /// What the faces' pass came to, and what they answered or the refusal that ended the asking.
    #[cfg(all(wz_promises, wz_face_places))]
    pub(in crate::engine) fn promise_faces(
        &self,
        how: atomic::Promising,
        leg: &LinkLeg<'_>,
        reached: &DroppedOn,
        (verdicts, promises): (&mut atomic::Verdicts, &mut atomic::Promises),
        (drops, again): (Option<&crate::engine::room_wait::DropWait>, Option<&Again>),
        no_room: Option<&mut DroppedOn>,
    ) -> (Result<usize, FanoutError>, Result<Rooms, FanoutError>) {
        let mut asked = Rooms::default();
        let mut refused = None;
        let mut reserve =
            |tx: LinkTxOf<'_, C, L>, no_room: &mut DroppedOn| -> Option<FanoutError> {
                if refused.is_some() || (how.ends_short() && asked.is_short()) {
                    return None;
                }
                let (Some(alone), Some(at)) = (tx.alone_wire(), tx.leg_place()) else {
                    asked.note(LegRoom::Absent);
                    return None;
                };
                let room = if how.waits_in_line() && self.passes_over(at, again, false, || false) {
                    Ok(LegRoom::NoRoom)
                } else {
                    leg.promise_on(&alone.actions, at, verdicts, promises)
                };
                match room {
                    Ok(room) => {
                        if let LegRoom::NoRoom = room {
                            no_room.insert(at);
                        }
                        asked.note(room);
                    }
                    Err(error) => refused = Some(error),
                }
                None
            };
        let mut unread = DroppedOn::none(reached.as_of());
        let no_room = no_room.unwrap_or(&mut unread);
        let pass = self.walk_lent_legs(drops, false, reached, None, &mut reserve, no_room);
        (pass.map_or(Ok(0), Err), refused.map_or(Ok(asked), Err))
    }

    /// A pass of the second phase of a put that reaches all of its faces or none
    /// (`Self::atomic_on_faces`, `Self::nodes_on_faces`), as `pass` says: each face of `reached`
    /// that promised room in `promises`, or that the pass before found more of the put owed to, is
    /// sent its Push under its promise, its send place held, so no frame the room covers waits for
    /// any; a face whose link has more of the Push to take is put in `rest`. A face that went down
    /// since its promise is passed over, and its promise is given back with the publish's. What the
    /// last send that failed came to, else `Ok(0)`.
    #[cfg(all(wz_promises, wz_face_places))]
    pub(in crate::engine) fn send_under_promises(
        &self,
        leg: &LinkLeg<'_>,
        reached: &DroppedOn,
        promises: &mut atomic::Promises,
        pass: &PromisedPass<'_>,
        rest: &mut DroppedOn,
    ) -> Result<usize, FanoutError> {
        let promised_on = *promises.places();
        let on = match pass.again {
            Some(again) if !pass.first => again.faces(),
            _ => &promised_on,
        };
        let sender = promises.sender();
        let mut send = |tx: LinkTxOf<'_, C, L>, rest: &mut DroppedOn| -> Option<FanoutError> {
            let (alone, at) = (tx.alone_wire()?, tx.leg_place()?);
            let actions = &alone.actions;
            if !pass.first
                && self.passes_over(at, pass.again, false, || actions.keeps_chain_for(sender))
            {
                rest.insert(at);
                return None;
            }
            leg.send_under_promise_at(actions, at, promises, pass, rest, false)
                .err()
        };
        self.walk_lent_legs(None, false, reached, Some(on), &mut send, rest)
            .map_or(Ok(0), Err)
    }

    /// The rest of an all-or-none put (`Self::atomic_on_faces`), `begun` being what its sends came
    /// to and the faces whose links have more of it to take: a chain longer than a link's ring,
    /// whose first frame alone its promise covered. Past that frame the put cannot be taken back,
    /// and its other faces may have it whole, so it goes on to the end of every chain whatever its
    /// congestion control and its deadline (`wait`, `SendWait::go_to_the_end`), waiting with nothing
    /// held for each link's room (`Self::until_room`). A link lost on the way is a lost link, as
    /// one lost with a put of one frame still in its stack is: the put goes on with the others, and
    /// is answered as every put that waited for a link that is gone (`SendWait::lost`). What the
    /// last send that failed came to, else `Ok(0)`.
    #[cfg(all(wz_atomic_tx, wz_face_places))]
    fn chains_to_their_end(
        &self,
        leg: &LinkLeg<'_>,
        reached: &DroppedOn,
        #[cfg(feature = "group")] (groups_to, groups): (
            Option<filter_scope::GroupPlaces>,
            &core::cell::Cell<Result<usize, FanoutError>>,
        ),
        promises: &mut atomic::Promises,
        wait: &SendWait,
        begun: (Result<usize, FanoutError>, DroppedOn),
    ) -> Result<usize, FanoutError> {
        let mut outcome = begun.0;
        self.until_room(
            reached.as_of(),
            wait,
            begun,
            crate::engine::room_wait::EachPass::new(&mut |spent, again, no_room| {
                let pass = PromisedPass {
                    wait,
                    first: false,
                    spent,
                    again,
                };
                let sent = self.send_under_promises(leg, reached, promises, &pass, no_room);
                if sent.is_err() {
                    outcome = sent;
                }
                #[cfg(feature = "group")]
                {
                    let sent = self.send_to_groups(leg, promises, &pass, no_room, |on, each| {
                        self.each_group_lent(groups_to, Some(on), each)
                    });
                    if sent.is_err() {
                        groups.set(sent);
                    }
                }
                outcome
            }),
            |_, why| {
                self.count_unsent_drop();
                Err(why)
            },
        )
    }

    /// The faces' legs of a put addressed to a set of nodes (`Self::put_on_faces`), every face of
    /// the set or none, whatever room their links have: each pass asks every face the take that
    /// read `reached` found, under its send place, to promise room for the frame chain of its own
    /// Push without waiting (`LinkLeg::promise_on`, as [`Self::atomic_on_faces`] asks), and only
    /// once every one of them promised is each sent its Push under its promise
    /// (`Self::send_under_promises`), a chain longer than a link's ring then brought to its end
    /// (`Self::chains_to_their_end`). A pass on which a face had too little room, or stood behind
    /// a wait ahead of the put (`Self::passes_over`), gives every promise back, waits for that
    /// room with nothing held within the put's own wait (`Self::until_room`,
    /// `SendWait::of(droppable)`) and asks every face again; once the wait is spent no face is
    /// sent the put. A droppable put whose first pass finds a face's place held by another sender
    /// is dropped on every face, as its queue profile drops it on that one
    /// (`Self::on_face_legs`), and under `every-face` one a send waiting for room on any face drops
    /// before any face is asked (`Self::nodes_dropped_whole`). A face of the set lost since the take, or whose link's egress gate
    /// refuses the Push, leaves every face unsent. A face lost after every promise was made is
    /// lost after the send, as it is for any put (`Self::lost_first`).
    #[cfg(all(feature = "publish-targets", wz_promises, wz_face_places))]
    #[inline(never)]
    pub(in crate::engine) fn nodes_on_faces(
        &self,
        leg: &LinkLeg<'_>,
        reached: &DroppedOn,
        droppable: bool,
        wait: &SendWait,
    ) -> atomic::NodesPass {
        use atomic::NodesPass;
        use wz_session_core::atomic_tx::SetVerdict;
        #[cfg(wz_drops_whole)]
        if self.nodes_dropped_whole(droppable) {
            return NodesPass::Held(true);
        }
        let expected = reached.len();
        // Each face's gate is asked whole once in the publish, however many passes ask it.
        let mut verdicts = atomic::Verdicts::none();
        let mut promises = atomic::Promises::of_sender(self.promised_sender());
        // What the put's sends came to, once every link promised it room: it then goes on to the
        // end of every chain its links began.
        let mut begun: Option<Result<usize, FanoutError>> = None;
        #[cfg(any(wz_links_end_apart, feature = "link-facts", feature = "call-cause"))]
        wait.every_face_or_none();
        let mut pass = |spent: bool, again: Option<&Again>, no_room: &mut DroppedOn| {
            let first = begun.is_none();
            if first {
                // A place held is a drop on a pass after a wait too where the put's one wait bounds
                // the turn for it, as no other bound would end that turn.
                let may_drop = droppable && (cfg!(wz_session_turns) || again.is_none());
                let (pass, asked) = self.promise_faces(
                    atomic::Promising::Set,
                    leg,
                    reached,
                    (&mut verdicts, &mut promises),
                    (may_drop.then(|| wait.began()), again),
                    Some(no_room),
                );
                let unsent = match asked {
                    Err(error) => Some(NodesPass::Ended(Err(error))),
                    // A face whose link went down since the take may still hold its parts and
                    // its queue, and promise room or want room it will never be given: the set
                    // is lost whatever the other faces had. Read with the promises held, so a
                    // face lost after it is lost after the send.
                    Ok(asked) => match self.faces_still_reached(
                        reached,
                        #[cfg(wz_session_turns)]
                        droppable.then(|| wait.began()),
                    ) {
                        (still, _) if still != expected => Some(NodesPass::Lost),
                        // The put is not sent past a session whose record of its faces it could
                        // not read: kept out of it, it is dropped as at any other take.
                        (_, read) => match asked.decide_set(expected) {
                            #[cfg(wz_session_turns)]
                            SetVerdict::Commit if !read => Some(NodesPass::Held(
                                self.kept_out_put(self.tells_drop()).1.is_err(),
                            )),
                            SetVerdict::Commit => {
                                debug_assert!(read, "a put with no bound reads the session");
                                None
                            }
                            SetVerdict::Short => Some(NodesPass::Short),
                            SetVerdict::Missing if may_drop => {
                                Some(NodesPass::Held(pass == Err(FanoutError::HeldConduit)))
                            }
                            SetVerdict::Missing => Some(NodesPass::Lost),
                        },
                    },
                };
                if let Some(unsent) = unsent {
                    // Every promise is given back before the wait, which a pass that ended the
                    // put makes none of.
                    promises.give_back();
                    if unsent != NodesPass::Short {
                        *no_room = DroppedOn::none(no_room.as_of());
                    }
                    // A face that promised is asked again with those that had no room, and a face
                    // lost is a leg that says nothing of itself (`Self::legs_left`).
                    wait.offered(no_room.len().saturating_add(unsent.lost_a_face()));
                    return unsent;
                }
                wait.go_to_the_end();
                wait.offered(promises.places().len());
                #[cfg(all(test, feature = "std", wz_drops_whole))]
                self.judged_whole();
            }
            let pass = PromisedPass {
                wait,
                first,
                spent,
                again,
            };
            let sent = self.send_under_promises(leg, reached, &mut promises, &pass, no_room);
            let outcome = begun.get_or_insert(Ok(0));
            if sent.is_err() {
                *outcome = sent;
            }
            NodesPass::Ended(*outcome)
        };
        let mut no_room = DroppedOn::none(reached.as_of());
        let made = pass(false, None, &mut no_room);
        let ended = self.until_room(
            reached.as_of(),
            wait,
            (made, no_room),
            crate::engine::room_wait::EachPass::new(&mut pass),
            |pass, why| {
                self.count_unsent_drop();
                pass.refused(why)
            },
        );
        #[cfg(feature = "call-cause")]
        if wait.lost() {
            self.note_lost_of(wait, reached);
        }
        ended
    }

    /// Whether a droppable put addressed to a set of nodes is dropped on every face before any is
    /// asked for its promise, as every droppable put is judged under `every-face`
    /// (`BehindWaiters::judges_whole`): whatever nodes the set names, a send waiting for room on
    /// any face of the session drops it, counted once.
    #[cfg(all(feature = "publish-targets", wz_promises, wz_drops_whole))]
    pub(in crate::engine) fn nodes_dropped_whole(&self, droppable: bool) -> bool {
        let dropped = droppable
            && self.drops_whole()
            && BehindWaiters::new(true, None).judges_whole(&self.rooms);
        if dropped {
            self.count_unsent_drop();
        }
        dropped
    }

    /// What a put addressed to a set of nodes answers and came to, by what its passes came to
    /// (`Self::nodes_on_faces`, `Self::nodes_on_links`): the key it went on once every face of
    /// the set was sent it. One sent to none for want of room is answered dropped, handed to none
    /// of the session's own subscribers: a droppable put as a drop, its caller told where the queue
    /// profile tells one, a blocking one as an expiry
    /// its caller is told of whatever the session's expiry policy, since no face was sent any of
    /// it; one some faces took and others lost as every send to several is (`SendWait::answer`);
    /// one dropped behind another sender's hold of a face's place as that drop; and one that
    /// waited, or was begun, and that no face took as a link of the set was lost, as that loss
    /// where the session tells an unsent write (`Self::answers_unsent`). One that found a face
    /// of the set lost before it waited is unreached, which is what the next put to the set is
    /// answered: its caller cannot tell which came first (`Self::lost_first`).
    #[cfg(all(feature = "publish-targets", wz_promises))]
    #[cfg_attr(wz_face_places, inline(never))]
    pub(in crate::engine) fn nodes_answer<'p>(
        &self,
        pass: atomic::NodesPass,
        droppable: bool,
        keyexpr: &'p str,
        wait: &SendWait,
    ) -> (Answer<'p>, Result<usize, FanoutError>) {
        use atomic::NodesPass;
        let unreached = (Answer::NodesUnreached, Ok(0));
        // Handed to none of the session's own subscribers, as no node of the set was sent it.
        let lost = if self.answers_unsent() {
            (Answer::Dropped, Err(FanoutError::LinkLost))
        } else {
            unreached
        };
        match pass {
            // A link of the set, or the session, went in the wait, with no face sent the put whole.
            NodesPass::Ended(Ok(_)) | NodesPass::Short | NodesPass::Lost if wait.gone() => lost,
            NodesPass::Ended(sent) => match wait.answer(sent) {
                Err(FanoutError::LinkLost) => lost,
                // A link that goes with a chain begun fails no send, so its wait alone tells it.
                Ok(_) if wait.gone_untaken() => lost,
                sent => (Answer::Through(keyexpr), sent),
            },
            NodesPass::Short => {
                // Whoever sent it: a pass that asks for promises alone counts no drop itself.
                self.count_unsent_drop();
                let sent = if droppable {
                    self.dropped_for_room()
                } else {
                    Err(FanoutError::Expired)
                };
                (Answer::Dropped, sent)
            }
            #[cfg(any(wz_face_places, wz_drops_whole))]
            NodesPass::Held(told) => {
                let sent = if told {
                    Err(FanoutError::HeldConduit)
                } else {
                    Ok(0)
                };
                (Answer::Dropped, sent)
            }
            NodesPass::Lost => unreached,
        }
    }

    /// The faces' legs of a put that states the all-or-none form where every face is sent under
    /// the session's lock (`Self::put_leg`), in the two phases every engine takes
    /// (`wz_session_core::atomic_tx`): each pass holds the session, under which every send on a
    /// face's link is made, asks each face the put reaches for its promise as
    /// [`Self::atomic_on_faces`] asks it (`LinkLeg::promise_on`) and, when no face had too
    /// little, sends each face its Push under its promise before the session is let go of, so no
    /// other sender is given a face's room between its promise and its send. A pass that found a
    /// face short of room gives every promise back and lets go of the session for the wait a
    /// stated `retry` makes, after which the session is taken again and the put's key named afresh
    /// (`Self::leg_of`). `core` is the hold the put was decided under. `Some` of what the sends
    /// came to, `None` for a put sent to no face; a Push no face could carry, or a send a face
    /// refuses, ends the put with the error. `wait` is told which links took it.
    #[cfg(all(wz_atomic_tx, not(wz_face_places)))]
    #[inline(never)]
    pub(in crate::engine) fn atomic_on_links<'s>(
        &'s self,
        core: LiveCore<'s, L, C, Abi>,
        put: &Publication<'_>,
        #[cfg(wz_put_narrows)] to: Option<&DroppedOn>,
        retry: Option<wz_session_core::admission_retry::AdmissionRetry>,
        wait: &SendWait,
    ) -> Result<Option<usize>, FanoutError> {
        wait.go_to_the_end();
        // The session and the mark of its holder as a publish, kept together across the two phases
        // of a pass and let go of together for a wait.
        let held = core::cell::RefCell::new(Some((
            core,
            SendingOn::enter(&self.sending_on, Holder::Publish),
        )));
        // Each face's gate is asked whole once in the publish, however many passes offer it.
        let mut verdicts = atomic::Verdicts::none();
        let mut promises = atomic::Promises::of_sender(self.promised_sender());
        let mut begun = (Ok(0), DroppedOn::none(0));
        let mut short = DroppedOn::none(0);
        #[cfg(feature = "group")]
        let groups = core::cell::Cell::new(Ok(0));
        let sent = atomic::passes(
            retry,
            &mut promises,
            |promises| {
                short = DroppedOn::none(0);
                let mut slot = held.borrow_mut();
                if slot.is_none() {
                    *slot = self
                        .live_to_send()
                        .map(|core| (core, SendingOn::enter(&self.sending_on, Holder::Publish)));
                }
                // A session closed during a wait owes the put nothing.
                let Some((core, _)) = slot.as_mut() else {
                    return Ok(Rooms::default());
                };
                // What was handed to the session before this pass leaves before it.
                #[cfg(all(wz_one_lock, any(feature = "listen", feature = "group")))]
                self.send_handed(&mut core.0);
                // An empty key names nothing a link carries.
                let leg = Self::leg_of(&core.0, put).ok_or(FanoutError::ExceedsCapacity)?;
                let asked = self.promise_links(
                    atomic::Promising::AllOrNone,
                    &core.0,
                    (put, &leg),
                    #[cfg(wz_put_narrows)]
                    to,
                    (&mut verdicts, promises),
                    (None, &mut short),
                );
                #[cfg(feature = "group")]
                let asked = asked.and_then(|asked| {
                    let to = (&mut verdicts, promises);
                    self.promise_groups(&leg, to, (asked, &mut short), |on| {
                        self.each_group_lent(&core.0, put.body.reach, None, on)
                    })
                });
                asked
            },
            |promises| match held.borrow().as_ref() {
                Some((core, _)) => {
                    // The session was held since the faces were asked, so the key is named as it was
                    // then.
                    let leg = Self::leg_of(&core.0, put).ok_or(FanoutError::ExceedsCapacity)?;
                    let pass = PromisedPass::first(wait);
                    begun.0 = self.send_promised_on_links(
                        &core.0,
                        (put, &leg),
                        promises,
                        &pass,
                        &mut begun.1,
                    );
                    #[cfg(feature = "group")]
                    groups.set(self.send_to_groups(
                        &leg,
                        promises,
                        &pass,
                        &mut begun.1,
                        |on, each| self.each_group_lent(&core.0, put.body.reach, Some(on), each),
                    ));
                    Ok(0)
                }
                None => Ok(0),
            },
            |delay_us| {
                // Every promise of the pass was given back before the wait.
                drop(held.borrow_mut().take());
                Self::retry_pause(delay_us);
                if let Some(core) = self.live_to_send() {
                    // A link whose stack failed the write writes nothing more, and the next pass's send on it
                    // answers the failure.
                    #[cfg(wz_runtime_link_owes)]
                    let _ = core.0.engine.transport.links.write_owed_now(&core.0.faces);
                }
            },
        )?;
        drop(held);
        #[cfg(wz_counts_refused)]
        self.count_short_of_whole(sent.is_some(), retry, wait, &short);
        if sent.is_none() {
            return Ok(None);
        }
        let sent = self.chains_to_their_end(
            put,
            #[cfg(feature = "group")]
            &groups,
            &mut promises,
            wait,
            begun,
        );
        // The groups' failure is read with the links' and before the wait's: a group whose wait was
        // spent leaves the wait with no link to go on with, which it reads as its links lost.
        #[cfg(feature = "group")]
        let sent = sent.and_then(|sent| groups.get().map(|_| sent));
        wait.answer(sent).map(Some)
    }

    /// Hand `on` each face `reach` takes a put to whose link is up, by its place, with its
    /// link's actions lent, `None` for a link not lent now, until `on` answers that the walk ends:
    /// what each pass that asks or sends to the links one at a time under the hold `state` is
    /// walks.
    // Out of line: reading which links a reach takes and lending each is most of such a pass, and
    // the passes share this one body of it.
    #[cfg(all(
        not(wz_face_places),
        any(wz_promises, all(feature = "admission-retry", feature = "listen"))
    ))]
    #[inline(never)]
    fn each_lent(
        state: &EngineState<L, C, Abi>,
        reach: Reach<'_>,
        mut on: OnLent<'_, C, SinkOf<L>>,
    ) {
        for (at, wire) in state.up_wires_on(reach) {
            let goes_on = lend_link(&wire, |actions| on.call(at, Some(actions)));
            if !goes_on.unwrap_or_else(|| on.call(at, None)) {
                break;
            }
        }
    }

    /// One pass of a put sent under promises where every face is sent under the session's lock
    /// (`Self::atomic_on_links`, `Self::nodes_on_links`), under the hold `state` is: each face
    /// the put reaches is asked for its promise of room for its own Push (`LinkLeg::promise_on`).
    /// The all-or-none form ends the pass at the first face short of room, and a link not lent
    /// takes no part, as one that is down takes none; a set asks every face, one a wait ahead of
    /// it stands on (`Self::passes_over` of `again`) or whose link is not lent now short of room,
    /// and puts each face short of room in `no_room`. Each promise is kept in `promises`. What the
    /// faces answered, or the refusal that ended the asking.
    #[cfg(all(wz_promises, not(wz_face_places)))]
    pub(in crate::engine) fn promise_links(
        &self,
        how: atomic::Promising,
        state: &EngineState<L, C, Abi>,
        (put, leg): (&Publication<'_>, &LinkLeg<'_>),
        #[cfg(wz_put_narrows)] to: Option<&DroppedOn>,
        (verdicts, promises): (&mut atomic::Verdicts, &mut atomic::Promises),
        (again, no_room): (Option<&Again>, &mut DroppedOn),
    ) -> Result<Rooms, FanoutError> {
        let mut asked = Rooms::default();
        let mut refused = None;
        let mut ask = |at: usize, actions: Option<&LinkActions<C, SinkOf<L>>>| {
            #[cfg(wz_put_narrows)]
            if to.is_some_and(|to| !to.contains(at)) {
                return true;
            }
            let room = match actions {
                Some(_) if how.waits_in_line() && self.passes_over(at, again, false, || false) => {
                    LegRoom::NoRoom
                }
                Some(actions) => match leg.promise_on(actions, at, verdicts, promises) {
                    Ok(room) => room,
                    Err(error) => {
                        refused = Some(error);
                        return false;
                    }
                },
                None => how.unlent(),
            };
            if matches!(room, LegRoom::NoRoom) {
                no_room.insert(at);
            }
            asked.note(room);
            !(how.ends_short() && asked.is_short())
        };
        Self::each_lent(state, put.body.reach, OnLent::new(&mut ask));
        refused.map_or(Ok(asked), Err)
    }

    /// A pass of the second phase of a put sent under promises where every face is sent under the
    /// session's lock, as `pass` says, under the hold `state` is: each face the put reaches that
    /// holds a promise in `promises` is sent its Push under it, marked as the sender on its place,
    /// and put in `rest` where its link has more of it to take. What the last send that failed
    /// came to, else `Ok(0)`.
    #[cfg(all(wz_promises, not(wz_face_places)))]
    pub(in crate::engine) fn send_promised_on_links(
        &self,
        state: &EngineState<L, C, Abi>,
        (put, leg): (&Publication<'_>, &LinkLeg<'_>),
        promises: &mut atomic::Promises,
        pass: &PromisedPass<'_>,
        rest: &mut DroppedOn,
    ) -> Result<usize, FanoutError> {
        let sender = promises.sender();
        let mut outcome = Ok(0);
        let mut send = |at: usize, actions: Option<&LinkActions<C, SinkOf<L>>>| {
            if !promises.holds(at) {
                return true;
            }
            // A face's link is lent to the first sends as it was to the promises, made under one
            // hold of the session; a later pass may find it held by another's use of it.
            let Some(actions) = actions else {
                rest.insert(at);
                return true;
            };
            if !pass.first
                && self.passes_over(at, pass.again, false, || actions.keeps_chain_for(sender))
            {
                rest.insert(at);
                return true;
            }
            let _sending = SendingOn::enter(
                &self.sending_on,
                Holder::Sending(wz_session_core::face_send::mark_of_place(at)),
            );
            let sent = leg.send_under_promise_at(actions, at, promises, pass, rest, false);
            if sent.is_err() {
                outcome = sent;
            }
            true
        };
        Self::each_lent(state, put.body.reach, OnLent::new(&mut send));
        outcome
    }

    /// The rest of an all-or-none put where every face is sent under the session's lock
    /// (`Self::atomic_on_links`), `begun` being what its sends came to and the faces whose links
    /// have more of it to take: a chain longer than a link's ring, whose first frame alone its
    /// promise covered. Past that frame the put cannot be taken back, and its other faces may have
    /// it whole, so it goes on to the end of every chain whatever its congestion control and its
    /// deadline (`wait`, `SendWait::go_to_the_end`), waiting with nothing held for each link's room
    /// (`Self::until_room`) and taking the session again for each pass. A link lost on the way is a
    /// lost link, as one lost with a put of one frame still in its stack is: the put goes on with
    /// the others and is answered by it only where no link took the put. What the last send that
    /// failed came to, else `Ok(0)`.
    #[cfg(all(wz_atomic_tx, not(wz_face_places)))]
    #[inline(never)]
    fn chains_to_their_end(
        &self,
        put: &Publication<'_>,
        #[cfg(feature = "group")] groups: &core::cell::Cell<Result<usize, FanoutError>>,
        promises: &mut atomic::Promises,
        wait: &SendWait,
        begun: (Result<usize, FanoutError>, DroppedOn),
    ) -> Result<usize, FanoutError> {
        let mut outcome = begun.0;
        self.until_room(
            0,
            wait,
            begun,
            crate::engine::room_wait::EachPass::new(&mut |spent, again, no_room| {
                let Some(core) = self.live_to_send() else {
                    return outcome;
                };
                #[cfg(all(wz_one_lock, any(feature = "listen", feature = "group")))]
                let mut core = core;
                let publishing = SendingOn::enter(&self.sending_on, Holder::Publish);
                // What was handed to the session before this pass leaves before it, and what was
                // handed to it meanwhile after.
                #[cfg(all(wz_one_lock, any(feature = "listen", feature = "group")))]
                self.send_handed(&mut core.0);
                if let Some(leg) = Self::leg_of(&core.0, put) {
                    let pass = PromisedPass {
                        wait,
                        first: false,
                        spent,
                        again,
                    };
                    let sent =
                        self.send_promised_on_links(&core.0, (put, &leg), promises, &pass, no_room);
                    if sent.is_err() {
                        outcome = sent;
                    }
                    #[cfg(feature = "group")]
                    {
                        let sent =
                            self.send_to_groups(&leg, promises, &pass, no_room, |on, each| {
                                self.each_group_lent(&core.0, put.body.reach, Some(on), each)
                            });
                        if sent.is_err() {
                            groups.set(sent);
                        }
                    }
                }
                #[cfg(all(wz_one_lock, any(feature = "listen", feature = "group")))]
                self.send_handed(&mut core.0);
                drop(publishing);
                outcome
            }),
            |_, why| {
                self.count_unsent_drop();
                Err(why)
            },
        )
    }

    /// The faces' legs of a put addressed to a set of nodes where every face is sent under the
    /// session's lock (`Self::put_leg`), every face of the set or none whatever room their links
    /// have: each pass holds the session, asks each face the put reaches for its promise as
    /// [`Self::nodes_on_faces`] asks it (`LinkLeg::promise_on`) and, only once every one of them
    /// promised, sends each its Push under its promise before the session is let go of. A pass on
    /// which a face had too little room, stood behind a wait ahead of the put, or had its link not
    /// lent gives every promise back and lets go of the session for the wait for that room, within
    /// the put's own wait (`Self::until_room`), after which the session is taken again, the key
    /// named afresh (`Self::leg_of`) and every face asked again; once the wait is spent no face is
    /// sent the put. A pass that finds fewer faces than the first found under the take that judged
    /// the set, a face whose link's egress gate refuses the Push, or the session closed, leaves
    /// every face unsent. `core` is the hold the put was decided under, which the first pass asks
    /// under.
    #[cfg(all(feature = "publish-targets", wz_promises, not(wz_face_places)))]
    #[inline(never)]
    pub(in crate::engine) fn nodes_on_links<'s>(
        &'s self,
        core: LiveCore<'s, L, C, Abi>,
        put: &Publication<'_>,
        #[cfg(wz_put_narrows)] to: Option<&DroppedOn>,
        droppable: bool,
        wait: &SendWait,
    ) -> atomic::NodesPass {
        use atomic::NodesPass;
        use wz_session_core::atomic_tx::SetVerdict;
        #[cfg(wz_drops_whole)]
        if self.nodes_dropped_whole(droppable) {
            return NodesPass::Held(true);
        }
        #[cfg(not(wz_drops_whole))]
        let _ = droppable;
        let mut held = Some(core);
        // How many faces the first pass found, under the take that judged the set.
        let mut found = None;
        // Each face's gate is asked whole once in the publish, however many passes ask it.
        let mut verdicts = atomic::Verdicts::none();
        let mut promises = atomic::Promises::of_sender(self.promised_sender());
        // What the put's sends came to, once every link promised it room: it then goes on to the
        // end of every chain its links began.
        let mut begun: Option<Result<usize, FanoutError>> = None;
        #[cfg(any(wz_links_end_apart, feature = "link-facts", feature = "call-cause"))]
        wait.every_face_or_none();
        let mut pass = |spent: bool, again: Option<&Again>, no_room: &mut DroppedOn| {
            let ended = 'pass: {
                let Some(core) = held.take().or_else(|| self.live_to_send()) else {
                    break 'pass begun.map_or(NodesPass::Lost, NodesPass::Ended);
                };
                #[cfg(all(wz_one_lock, any(feature = "listen", feature = "group")))]
                let mut core = core;
                // Marked as the holder for as long as it holds the session, as every publish
                // is.
                let publishing = SendingOn::enter(&self.sending_on, Holder::Publish);
                // What was handed to the session before this pass leaves before it.
                #[cfg(all(wz_one_lock, any(feature = "listen", feature = "group")))]
                self.send_handed(&mut core.0);
                // An empty key names nothing a link carries.
                let Some(leg) = Self::leg_of(&core.0, put) else {
                    let none = Err(FanoutError::ExceedsCapacity);
                    break 'pass NodesPass::Ended(begun.unwrap_or(none));
                };
                let first = begun.is_none();
                let unsent = if first {
                    let asked = self.promise_links(
                        atomic::Promising::Set,
                        &core.0,
                        (put, &leg),
                        #[cfg(wz_put_narrows)]
                        to,
                        (&mut verdicts, &mut promises),
                        (again, no_room),
                    );
                    match asked {
                        Err(error) => Some(NodesPass::Ended(Err(error))),
                        Ok(asked) => {
                            let expected = *found.get_or_insert(asked.asked());
                            match asked.decide_set(expected) {
                                SetVerdict::Commit => None,
                                SetVerdict::Short => Some(NodesPass::Short),
                                SetVerdict::Missing => Some(NodesPass::Lost),
                            }
                        }
                    }
                } else {
                    None
                };
                let ended = match unsent {
                    // Every promise is given back before the session is let go of.
                    Some(unsent) => {
                        promises.give_back();
                        unsent
                    }
                    None => {
                        if first {
                            wait.go_to_the_end();
                            wait.offered(promises.places().len());
                        }
                        let pass = PromisedPass {
                            wait,
                            first,
                            spent,
                            again,
                        };
                        let sent = self.send_promised_on_links(
                            &core.0,
                            (put, &leg),
                            &mut promises,
                            &pass,
                            no_room,
                        );
                        let outcome = begun.get_or_insert(Ok(0));
                        if sent.is_err() {
                            *outcome = sent;
                        }
                        NodesPass::Ended(*outcome)
                    }
                };
                // What was handed to the session while it was held leaves after the pass.
                #[cfg(all(wz_one_lock, any(feature = "listen", feature = "group")))]
                self.send_handed(&mut core.0);
                drop(publishing);
                ended
            };
            // Nothing is waited for once the put ended with no link sent it.
            if begun.is_none() {
                if ended != NodesPass::Short {
                    *no_room = DroppedOn::none(no_room.as_of());
                }
                // A face that promised is asked again with those that had no room, and a face
                // lost is a leg that says nothing of itself (`Self::legs_left`).
                wait.offered(no_room.len().saturating_add(ended.lost_a_face()));
            }
            ended
        };
        let mut no_room = DroppedOn::none(0);
        let made = pass(false, None, &mut no_room);
        let ended = self.until_room(
            0,
            wait,
            (made, no_room),
            crate::engine::room_wait::EachPass::new(&mut pass),
            |pass, why| {
                self.count_unsent_drop();
                pass.refused(why)
            },
        );
        #[cfg(feature = "call-cause")]
        if wait.lost() {
            self.note_lost_of(wait, verdicts.asked());
        }
        ended
    }

    /// The faces' legs of a put that states the admission retry `retry` where every face is sent
    /// under the session's lock (`Self::put_leg`), passed as every engine passes them
    /// (`RetryPasses`): each pass holds the session and offers the put's leg to each face it
    /// reaches without waiting for room (`LinkLeg::offer_to`), as [`Self::retry_on_faces`]
    /// offers it. A pass in which some face had no room lets go of the session, waits
    /// `delay_us`, has every link write what it owes and offers the leg, its key named afresh
    /// (`Self::leg_of`), to the faces that had no room and to no other, up to the retry's further
    /// passes, each face apart as [`Self::retry_on_faces`] passes them. The groups beside the
    /// links are sent the put once, on the first pass, and a session whose transport is its group
    /// sends it there alone. A face that found no room on the last pass is not sent the put, the
    /// session open: `Ok`, and `FanoutError::RetrySpent` where neither a face nor a group took the
    /// put on any pass; a face that failed ends the put with its failure, unless the put is
    /// `listed`, which goes on past it as [`Self::retry_on_faces`] does. The first pass notes the
    /// faces it reaches in `reported`, the put's report, and each face's last offer settles its
    /// entry. `core` is the hold the put was decided under, and `wait` is told which links took it.
    #[cfg(all(feature = "admission-retry", feature = "listen", not(wz_face_places)))]
    #[inline(never)]
    pub(in crate::engine) fn retry_on_links<'s>(
        &'s self,
        core: LiveCore<'s, L, C, Abi>,
        put: &Publication<'_>,
        retried: Retried<'_>,
        wait: &SendWait,
    ) -> Result<usize, FanoutError> {
        let Retried {
            retry,
            #[cfg(wz_put_narrows)]
            to,
            #[cfg(feature = "publish-reached-targets")]
            listed,
            #[cfg(all(wz_write_reports, feature = "publish-reached-targets"))]
            reported,
            ..
        } = retried;
        let mut held = Some(core);
        let mut passes = RetryPasses::of(retry);
        // The last failure of a face that a listed put went on past.
        #[cfg(feature = "publish-reached-targets")]
        let mut told: Result<usize, FanoutError> = Ok(0);
        #[cfg(not(feature = "publish-reached-targets"))]
        let told: Result<usize, FanoutError> = Ok(0);
        // A pass after the first offers the put only to a link that admitted it and had no room.
        let mut again: Option<DroppedOn> = None;
        let mut ask = EgressAsk::Admission;
        // What the groups beside the links came to, which the first pass sends the put.
        #[cfg(all(feature = "group", feature = "multicast-beside-unicast"))]
        let mut groups: Result<usize, FanoutError> = Ok(0);
        #[cfg(not(all(feature = "group", feature = "multicast-beside-unicast")))]
        let groups: Result<usize, FanoutError> = Ok(0);
        loop {
            let Some(core) = held.take().or_else(|| self.live_to_send()) else {
                return groups.and(told);
            };
            // Marked as the holder for as long as it holds the session, as every publish is.
            let publishing = SendingOn::enter(&self.sending_on, Holder::Publish);
            // What was handed to the session before this pass leaves before it, where a publish
            // dropped behind a holder is handed on.
            #[cfg(all(wz_one_lock, any(feature = "listen", feature = "group")))]
            let mut core = core;
            #[cfg(all(wz_one_lock, any(feature = "listen", feature = "group")))]
            self.send_handed(&mut core.0);
            // An empty key names nothing a link carries.
            let Some(leg) = Self::leg_of(&core.0, put) else {
                return Err(FanoutError::ExceedsCapacity);
            };
            #[cfg(all(wz_write_reports, feature = "publish-reached-targets"))]
            let leg = LinkLeg {
                report: reported,
                ..leg
            };
            #[cfg(all(wz_write_reports, feature = "publish-reached-targets"))]
            if let Some(report) = reported.filter(|_| again.is_none()) {
                let reached = self.faces_reached(&core.0, &leg.put.reach);
                #[cfg(wz_put_narrows)]
                let reached = to.map_or(reached, |to| *to);
                core.0.note_reached(report, &reached);
            }
            // A session whose transport is its group has no link to offer the put to: the put is
            // the group's one write, made as the form makes every put's write to its group: under
            // the session's lock where the faces share it, and where they share its send lock,
            // under that lock alone once the session's is let go of (`Self::put_on_faces`).
            #[cfg(all(feature = "group", not(feature = "multicast-beside-unicast")))]
            if core.0.engine.config.groups > 0 {
                #[cfg(not(wz_send_lock))]
                return self
                    .put_on_group_rows_held(
                        &core.0,
                        Self::group_put(
                            put,
                            leg.put.send,
                            #[cfg(wz_write_reports)]
                            leg.report,
                        ),
                        leg.put.reach,
                        None,
                        #[cfg(wz_groups_in_turn)]
                        Some(wait),
                    )
                    .answer();
                #[cfg(wz_send_lock)]
                {
                    let groups = core.0.groups_reached(&leg.put.reach);
                    let mut core = core;
                    let send = core.send.take();
                    debug_assert!(send.is_some(), "a put's take holds the session's send lock");
                    drop(core);
                    let sent = self.answer_of_groups(self.put_on_group_rows_after_take(
                        Self::group_put(
                            put,
                            leg.put.send,
                            #[cfg(wz_write_reports)]
                            leg.report,
                        ),
                        groups,
                        #[cfg(wz_groups_in_turn)]
                        Some(wait),
                    ));
                    drop(send);
                    return sent;
                }
            }
            #[cfg(all(feature = "group", feature = "multicast-beside-unicast"))]
            if again.is_none() && !self.put_went_before() {
                let sent = self.put_on_group_rows_held(
                    &core.0,
                    Self::group_put(
                        put,
                        leg.put.send,
                        #[cfg(wz_write_reports)]
                        leg.report,
                    ),
                    leg.put.reach,
                    None,
                    #[cfg(wz_groups_in_turn)]
                    Some(wait),
                );
                if sent.took {
                    passes.note(Offered::Took);
                }
                groups = wait.beside(sent);
            }
            let mut no_room = DroppedOn::none(0);
            let mut outcome = Ok(0);
            if let Some(again) = &again {
                wait.offered(again.len());
            }
            let mut offer = |at: usize, actions: Option<&LinkActions<C, SinkOf<L>>>| {
                if again.as_ref().is_some_and(|again| !again.contains(at)) {
                    return true;
                }
                #[cfg(wz_put_narrows)]
                if to.is_some_and(|to| !to.contains(at)) {
                    return true;
                }
                // A link not lent takes no part, as a link that is down takes none.
                let Some(actions) = actions else {
                    #[cfg(all(wz_write_reports, feature = "publish-reached-targets"))]
                    leg.settle_offer(at, None, None);
                    return true;
                };
                let _sending = SendingOn::enter(
                    &self.sending_on,
                    Holder::Sending(wz_session_core::face_send::mark_of_place(at)),
                );
                let (sent, offered) = leg.offer_to(actions, ask);
                #[cfg(all(wz_write_reports, feature = "publish-reached-targets"))]
                leg.settle_offer(at, offered, sent.err());
                if let Some(offered) = offered {
                    passes.note(offered);
                    match offered {
                        Offered::NoRoom => no_room.insert(at),
                        Offered::Took => wait.taken(),
                    }
                } else {
                    #[cfg(feature = "link-facts")]
                    wait.met();
                }
                wait.failed_on(sent.err());
                if sent.is_err() {
                    outcome = sent;
                }
                true
            };
            Self::each_lent(&core.0, leg.put.reach, OnLent::new(&mut offer));
            // What was handed to the session while this pass held it leaves after it.
            #[cfg(all(wz_one_lock, any(feature = "listen", feature = "group")))]
            self.send_handed(&mut core.0);
            drop(publishing);
            drop(core);
            if let Some(again) = &again {
                self.legs_left(wait, false, again, &no_room);
            }
            #[cfg(feature = "publish-reached-targets")]
            if listed && outcome.is_err() {
                told = core::mem::replace(&mut outcome, Ok(0));
            }
            // A link that failed ends the put, which its caller answers as sent where another link or
            // a group took it (`SendWait::answer`).
            self.given_up_for(outcome.is_err(), wait, &no_room);
            let sent = outcome?;
            let after = passes.after_pass();
            self.given_up_for(!matches!(after, AfterPass::Again(_)), wait, &no_room);
            #[cfg(all(wz_write_reports, feature = "publish-reached-targets"))]
            if let Some(report) = reported {
                report.left_waiting(&no_room, !matches!(after, AfterPass::Again(_)));
            }
            let delay_us = match after {
                AfterPass::Again(delay_us) => delay_us,
                AfterPass::Ended => return groups.and(told).and(Ok(sent)),
                AfterPass::NoneTook => {
                    return groups.and(Err(spent_after(told)));
                }
            };
            #[cfg(test)]
            self.takes.retry_pauses.fetch_add(1, Ordering::Relaxed);
            Self::retry_pause(delay_us);
            let Some(core) = self.live_to_send() else {
                self.lost_in_wait(wait, None);
                return groups.and(told);
            };
            // A link whose stack failed the write writes nothing more, and the next pass's send on it
            // answers the failure.
            #[cfg(wz_runtime_link_owes)]
            let _ = core.0.engine.transport.links.write_owed_now(&core.0.faces);
            held = Some(core);
            again = Some(no_room);
            ask = EgressAsk::Qos;
        }
    }

    /// Plan the plain way of `put`'s write filter, its put sent with its key named `named`, as its
    /// leg named it (`Self::leg_of`), under the take that decided it: kept when that is the
    /// filter's key and every link names it whole by one id its peer knows, whatever the form that
    /// gave the key that id (`WriteFilterRow::keep_plan`), so a plan is never made of a key the put
    /// was not sent on. `tx` is the deciding
    /// take's, which holds no face's place: a link whose place another sender holds is not asked,
    /// nor waited for under the lock, so no plan is kept and the next bare put plans again. Where a
    /// put is sent as a take kept it (`Self::put_prepared`) the plan is that put (`HeldPuts::keep`),
    /// kept for the faces `reached` this take found, and no row keeps one beside it: its key is
    /// `record`'s, which the take that decided the put read off the row, and it rides as the
    /// record says, or as the entity's puts do (`Self::entity_way`) where `put` states levels
    /// of its own, which are that put's alone.
    // Out of line: asking the links of its key is in no frame the put's own legs are sent under.
    #[inline(never)]
    pub(in crate::engine) fn keep_plan(
        &self,
        core: &EngineState<L, C, Abi>,
        put: &PutOn<'_>,
        #[cfg(wz_prepared_puts)] record: &Publication<'_>,
        named: NamedKey<'_>,
        #[cfg(wz_prepared_puts)] reached: &DroppedOn,
        tx: LinkTxOf<'_, C, L>,
    ) {
        // What refuses the way whatever the links answer is read before any is asked: a put of no
        // filter, a key the links name by no one id (`HeldPuts::name_apart`), and a session that
        // rewrites the keys it originates, which writes its Puts from the owned message and keeps
        // none (`SessionLinkActions::rewrites_originated_keys`).
        #[cfg(wz_prepared_puts)]
        let Some(filter) = put
            .filter()
            .and_then(row_of)
            .filter(|filter| !self.prepared.named_apart(*filter))
        else {
            return;
        };
        // A key sent whole because a link was not told its declaration yet is planned once every
        // link the put goes to was: the links name it by no two ids.
        #[cfg(wz_prepared_puts)]
        if wz_session_core::session_tables::HOLDS_FOR_MATCH
            && record.wire.get().declared().id != 0
            && named.wire().id() == 0
        {
            return;
        }
        #[cfg(all(wz_prepared_puts, feature = "routing-namespace"))]
        if core
            .engine
            .config
            .link_namespace(&core.engine.namespace)
            .is_some()
        {
            return;
        }
        // Where a link names a key its own way, each link the put goes to is asked how it names this
        // one, and the way is planned only when every one names it alike and owes its peer nothing first
        // (`put_key_known_on_link`): by the session's declaration its peer was told, by an id of
        // the dictionary or by one of the build's key table. Without the key-wire forms every link
        // names a key the table does not list as the session does, and without them or the table
        // every key, so what is left to check is the row's own: no link is asked. A link whose
        // face's place another put's leg holds goes unasked (`ask_through`), and the way is left
        // for a later put to plan.
        #[cfg(feature = "key-wire-forms")]
        let asks = true;
        #[cfg(all(feature = "static-key-ids", not(feature = "key-wire-forms")))]
        let asks = named.wire().id() == 0 && NamedKey::by_key_table(named.text()).is_some();
        #[cfg(any(feature = "key-wire-forms", feature = "static-key-ids"))]
        let planned = if asks {
            let alike = core::cell::Cell::new(None);
            // Whether two links name the key apart, or the one asked names it by no id alone: an
            // answer that stands as long as the links do.
            #[cfg(wz_prepared_puts)]
            let apart = core::cell::Cell::new(false);
            let wires = core.up_wires_at();
            // A kept put goes to the faces it was kept for, and a hold that moves which those are
            // forgets it, so a link it does not reach, which may never be told its key, has no say.
            #[cfg(wz_prepared_puts)]
            let mut wires = wires.filter(|(at, _)| reached.contains(*at));
            #[cfg(not(wz_prepared_puts))]
            let mut wires = wires;
            let known = wires.all(|(_, wire)| {
                #[cfg(all(test, feature = "std"))]
                core.engine.plan_links.set(core.engine.plan_links.get() + 1);
                ask_through(&wire, tx, &|actions: &LinkActions<C, SinkOf<L>>| {
                    let Some(known) = put_key_known_on_link(actions, named) else {
                        return false;
                    };
                    let first: NamedKey<'_> = alike.get().unwrap_or(known);
                    alike.set(Some(first));
                    let one = first.wire() == known.wire();
                    #[cfg(wz_prepared_puts)]
                    let one =
                        one && matches!(known.wire(), wz_session_core::wire_key::WireKey::Id(_));
                    #[cfg(wz_prepared_puts)]
                    apart.set(!one);
                    one
                }) == Some(true)
            });
            if !known {
                #[cfg(wz_prepared_puts)]
                if apart.get() {
                    self.prepared.name_apart(filter);
                }
                return;
            }
            alike.get().unwrap_or(named)
        } else {
            named
        };
        #[cfg(not(any(feature = "key-wire-forms", feature = "static-key-ids")))]
        let planned = named;
        #[cfg(not(any(feature = "key-wire-forms", feature = "static-key-ids")))]
        let _ = (core, tx);
        #[cfg(not(wz_prepared_puts))]
        if let Some(row) = Self::filter_row(core, put.filter()) {
            row.keep_plan(planned);
        }
        #[cfg(wz_prepared_puts)]
        {
            // Every link of the session writes a plain Put alike, so the head is judged once, by
            // the Push's form. The kept head states the entity's QoS, so it is judged by the entity's metadata.
            let entitys;
            let mut meta = &record.body.meta;
            let mut send = record.body.send;
            if let Some(way) = Self::entity_way(put) {
                entitys = PushMetadata {
                    qos: way.qos,
                    ..PushMetadata::default()
                };
                meta = &entitys;
                send = way.send;
            }
            let parts = wz_session_core::session_actions::PushParts {
                kind: record.body.kind,
                value: wz_session_core::byte_run::RunRef::of(record.body.payload),
                meta,
            };
            let Some(head) = parts.kept_head(planned) else {
                return;
            };
            let bodied = Self::carries_body(core, put);
            // SAFETY: this is a take, which holds the session's lock. The text is the row's own,
            // which lies in the session's key arena while the row stands.
            unsafe {
                self.prepared
                    .keep(filter, record.keyexpr, head, send, bodied, reached);
            }
        }
    }

    /// A put where every face is sent under the session's lock, the faces sharing it as their one
    /// send place or the one-lock form holding the dial role's face under it, dropped once its
    /// wait is spent when `droppable`, sent as every send that waits for room with nothing held
    /// is (`Self::until_room`), within its own wait (`SendWait`): each pass takes the session, sends
    /// each face the put by a send that waits for no room (`FaceSend::Probe`), a face whose link
    /// has none passed by, and lets go of the session before the wait for that room, which a wait
    /// under the lock would hold the read of every face up for. The pass after the wait offers the
    /// put to the faces that had no room and to no other, and once the wait is spent each is sent
    /// it by a send that has spent it (`FaceSend::Spent`). The first pass sends the
    /// leg the take made where it made one (`TakenLeg`), and the groups; each pass after it names
    /// the put's key afresh (`Self::leg_of`), as the session was let go of between them. What was
    /// handed to the session meanwhile is sent around each pass, and a bare put's first at a send
    /// epoch (`plan`) plans its way on the first. What the last leg that failed came to, else
    /// `Ok(0)`; a sender that waits for no room (`Self::waits_for_no_room`), a callback's put on
    /// the session's reader among them, is refused the put by a face that had no room
    /// (`FanoutError::NoRoom`).
    // Out of line: every put of this form is sent by passes.
    #[cfg(not(any(wz_face_places, wz_send_lock, wz_dial_alone, wz_in_place)))]
    #[inline(never)]
    pub(in crate::engine) fn fan_out_unheld<'s, 'p>(
        &'s self,
        core: LiveCore<'s, L, C, Abi>,
        put: &Publication<'p>,
        taken: TakenLeg<'_, 'p>,
        tx: LinkTxOf<'_, C, L>,
        wait: &SendWait,
    ) -> Result<usize, FanoutError> {
        let TakenLeg {
            leg: mut first,
            plan,
            #[cfg(wz_put_narrows)]
            to,
        } = taken;
        #[cfg(wz_put_narrows)]
        let plan = plan.filter(|_| to.is_none());
        let droppable = wait.droppable();
        #[cfg(all(wz_link_pipeline, wz_send_waits))]
        wait.goes_first(put.body.block_first());
        let mut held = Some(core);
        let mut outcome = Ok(0);
        #[cfg(wz_counts_refused)]
        let mut refused = room_wait::Unsettled::none(0);
        let sender = self.chain_sender();
        let mut pass = |spent: bool, again: Option<&Again>, no_room: &mut DroppedOn| {
            let Some(mut core) = held.take().or_else(|| self.live_to_send()) else {
                return outcome;
            };
            // Marked as the holder for as long as it holds the session, as every publish is.
            let publishing = SendingOn::enter(&self.sending_on, Holder::Publish);
            // What was handed to the session before this pass leaves before it, and what was
            // handed while it held the session leaves after it.
            #[cfg(all(wz_one_lock, any(feature = "listen", feature = "group")))]
            self.send_handed(&mut core.0);
            // What the faces are owed leaves first, so a key named afresh names what each face
            // was told (`Self::leg_of`).
            #[cfg(all(not(wz_plans), not(wz_told_at_once)))]
            self.write_told_under(&mut core.0, tx);
            // The take's own leg, or the key named afresh, which borrows the put no longer than
            // this pass.
            let leg = match first.take() {
                Some(leg) => Some(leg),
                None => Self::leg_of(&core.0, put),
            };
            let sent = match &leg {
                Some(leg) => {
                    if let Some(filtered) = plan.filter(|_| again.is_none()) {
                        self.keep_plan(&core.0, filtered, leg.named, tx);
                    }
                    let fan = Fan {
                        how: if spent {
                            FaceSend::Spent
                        } else {
                            FaceSend::Probe
                        },
                        // Dropped behind a wait ahead of it on its first pass alone, as a
                        // droppable put's queue profile drops it (`BehindWaiters`).
                        droppable: droppable && again.is_none(),
                        skip: None,
                        #[cfg(wz_put_narrows)]
                        to,
                        again,
                        no_room: Some(no_room),
                        #[cfg(wz_counts_refused)]
                        refused: Some(&mut refused),
                        sender,
                        wait: Some(wait),
                    };
                    self.fan_out_leg(&mut core.0, put, leg, fan, tx)
                }
                // An empty key names nothing a link carries.
                None => Err(FanoutError::ExceedsCapacity),
            };
            if sent.is_err() {
                outcome = sent;
            }
            #[cfg(all(wz_one_lock, any(feature = "listen", feature = "group")))]
            self.send_handed(&mut core.0);
            drop(publishing);
            drop(core);
            outcome
        };
        let mut no_room = DroppedOn::none(0);
        let made = pass(false, None, &mut no_room);
        let sent = self.until_room(
            0,
            wait,
            (made, no_room),
            crate::engine::room_wait::EachPass::new(&mut pass),
            |_, why| {
                self.count_unsent_drop();
                Err(why)
            },
        );
        #[cfg(wz_counts_refused)]
        self.lost_on(wait, refused.faces());
        sent
    }

    /// Send `put` under the hold `core` its caller took, where every send ends in its call: one
    /// leg to every face it reaches, each link's room waited for there. No other thread stands
    /// behind the hold, which the send-lock form lets go of instead (`Self::send_by_passes`).
    #[cfg(all(wz_in_place, not(any(wz_face_places, wz_send_lock, wz_dial_alone))))]
    #[inline(never)]
    pub(in crate::engine) fn fan_out_unheld<'s, 'p>(
        &'s self,
        core: LiveCore<'s, L, C, Abi>,
        put: &Publication<'p>,
        taken: TakenLeg<'_, 'p>,
        tx: LinkTxOf<'_, C, L>,
        wait: &SendWait,
    ) -> Result<usize, FanoutError> {
        let mut core = core;
        let _publishing = SendingOn::enter(&self.sending_on, Holder::Publish);
        // An empty key names nothing a link carries.
        let Some(leg) = taken.leg.or_else(|| Self::leg_of(&core.0, put)) else {
            return Err(FanoutError::ExceedsCapacity);
        };
        if let Some(filtered) = taken.plan {
            self.keep_plan(&core.0, filtered, leg.named, tx);
        }
        let fan = Fan {
            how: FaceSend::Send,
            droppable: wait.droppable(),
            skip: None,
            wait: Some(wait),
        };
        self.fan_out_leg(&mut core.0, put, &leg, fan, tx)
    }

    /// Send `put` to each face whose link is up and to each group the session joined, but the
    /// faces in `skip`. Each face is sent the put, and one a face's link could not have carried is
    /// the one that is reported; a face whose link is down is skipped, as a send over it would.
    /// The face being sent to is marked as the one this publish holds ([`SendingOn`]) for as long
    /// as its send takes. What a handed leg is sent by, its key named afresh, as the session was
    /// let go of since the leg was handed; a build that hands none has none.
    #[cfg(all(wz_one_lock, any(feature = "listen", feature = "group")))]
    pub(in crate::engine) fn fan_out(
        &self,
        core: &mut EngineState<L, C, Abi>,
        put: &Publication<'_>,
        skip: Option<&DroppedOn>,
    ) -> Result<usize, FanoutError> {
        // An empty key names nothing a link carries.
        let Some(leg) = Self::leg_of(core, put) else {
            return Err(FanoutError::ExceedsCapacity);
        };
        // A handed publish is one that may be dropped.
        let fan = Fan {
            skip,
            ..Fan::every(true)
        };
        self.fan_out_leg(core, put, &leg, fan, self.every_face())
    }

    /// `leg`, the leg `put` is sent each link by (`Self::leg_of`), sent as `fan` says: on a
    /// session whose transport is its group, to that group alone; otherwise to the faces
    /// (`Self::send_on_links`), then to each group beside them, which a pass after a wait for a
    /// face's room sends nothing, its first pass having sent every group.
    // Inlined whole: a put's leg sends through it in its own body, with no call added.
    #[cfg(not(any(wz_face_places, wz_send_lock, wz_dial_alone)))]
    #[inline(always)]
    pub(in crate::engine) fn fan_out_leg(
        &self,
        core: &mut EngineState<L, C, Abi>,
        put: &Publication<'_>,
        leg: &LinkLeg<'_>,
        fan: Fan<'_>,
        tx: LinkTxOf<'_, C, L>,
    ) -> Result<usize, FanoutError> {
        // A session whose transport is its group has no link to send the put on: the put is the
        // group's one write, on the group whose face lies at its fixed place.
        #[cfg(all(feature = "group", not(feature = "multicast-beside-unicast")))]
        if core.engine.config.groups > 0 {
            let group_put = Self::group_put(
                put,
                leg.put.send,
                #[cfg(wz_write_reports)]
                leg.report,
            );
            return self
                .put_on_group_rows_held(
                    core,
                    group_put,
                    leg.put.reach,
                    fan.skip,
                    #[cfg(wz_groups_in_turn)]
                    fan.wait,
                )
                .answer();
        }
        #[cfg(all(feature = "group", feature = "multicast-beside-unicast"))]
        let (skip, wait) = (fan.skip, fan.wait);
        #[cfg(all(feature = "group", feature = "multicast-beside-unicast", wz_send_waits))]
        let groups = fan.again.is_none();
        #[cfg(all(
            feature = "group",
            feature = "multicast-beside-unicast",
            wz_send_waits,
            feature = "replay-cache",
            wz_owes_answers
        ))]
        let groups = groups && !(fan.wait.is_some() && self.put_went_before());
        #[cfg(all(
            feature = "group",
            feature = "multicast-beside-unicast",
            not(wz_send_waits)
        ))]
        let groups = true;
        // A face owed changes of the declarations is written them first: the put may name what
        // they declare (`Self::send_on_links` passes over one still owed any).
        #[cfg(all(not(wz_plans), not(wz_told_at_once)))]
        self.write_told_under(core, tx);
        let outcome = self.send_on_links(core, leg, fan, tx);
        #[cfg(all(feature = "group", feature = "multicast-beside-unicast"))]
        if groups {
            let rows = self.put_on_group_rows_held(
                core,
                Self::group_put(
                    put,
                    leg.put.send,
                    #[cfg(wz_write_reports)]
                    leg.report,
                ),
                leg.put.reach,
                skip,
                #[cfg(wz_groups_in_turn)]
                wait,
            );
            // A put sent by passes answers a group's took through its wait, which reads its faces
            // too (`SendWait::beside`); the caller's own send has its groups alone to read.
            match wait {
                Some(wait) => wait.beside(rows),
                None => rows.answer(),
            }?;
        }
        #[cfg(not(all(feature = "group", feature = "multicast-beside-unicast")))]
        let _ = put;
        outcome
    }

    /// The faces' legs of a put, `leg`, sent to the faces of `reached` where every face shares the
    /// session's send lock, a take's (`Self::put_on_faces`) and a prepared put's
    /// (`Self::put_prepared`) alike, within the put's own `wait`, the first the hold `send` its
    /// caller took: where every send ends in its call by the one walk of a put's faces
    /// (`Self::write_lane`), and by passes otherwise, as every send of that form is
    /// (`Self::send_by_passes`), where a put refused for room a sender may not wait for is counted
    /// as dropped. What the caller answers by `wait` (`SendWait::answer`).
    #[cfg(wz_send_lock)]
    #[inline(always)]
    fn put_by_passes(
        &self,
        leg: Leg<'_, '_>,
        reached: &DroppedOn,
        wait: &SendWait,
        send: SendHeld<'_>,
    ) -> Result<usize, FanoutError> {
        #[cfg(feature = "gossip")]
        if let Some(passed) = self.passed_by(reached) {
            return self.passes_handing_over(leg, (reached, passed), wait, send);
        }
        #[cfg(all(wz_link_pipeline, wz_send_waits))]
        wait.goes_first(leg.block_first());
        #[cfg(wz_in_place)]
        let sent = self.write_lane(&leg, reached, wait, send);
        #[cfg(not(wz_in_place))]
        let sent = self.send_by_passes(&leg, reached, wait, send);
        #[cfg(not(wz_in_place))]
        if sent == Err(FanoutError::NoRoom) {
            self.count_unsent_drop();
        }
        sent
    }

    /// [`Self::put_by_passes`] of a put that passes by the faces `passed` of new gateways
    /// (`Self::send_handing_over`), the first of them under the hold `send`.
    #[cfg(all(wz_send_lock, feature = "gossip"))]
    #[cold]
    #[inline(never)]
    fn passes_handing_over(
        &self,
        leg: Leg<'_, '_>,
        (reached, passed): (&DroppedOn, DroppedOn),
        wait: &SendWait,
        send: SendHeld<'_>,
    ) -> Result<usize, FanoutError> {
        let mut held = Some(send);
        let pass = |faces: &DroppedOn| {
            let send = held.take().unwrap_or_else(|| self.send_held());
            self.put_by_passes(leg, faces, wait, send)
        };
        self.judged_at_its_end(wait, || {
            let (first, late) =
                self.send_handing_over(reached, passed, |at| leg.passed_by(at), pass);
            late.map_or(first, |late| first.and(late))
        })
    }

    /// The put `put` as each link is sent it ([`LinkLeg`]), read off the session's tables:
    /// `None` for a key that names nothing a link carries.
    #[cfg(not(wz_face_places))]
    pub(in crate::engine) fn leg_of<'p>(
        core: &EngineState<L, C, Abi>,
        put: &'p Publication<'p>,
    ) -> Option<LinkLeg<'p>> {
        Some(LinkLeg {
            put: &put.body,
            named: Self::named_of(core, put, &put.body.reach)?,
            planned: false,
            #[cfg(wz_write_reports)]
            report: None,
        })
    }

    /// The key of `put` as the session's tables name it to every face `reach` takes it to: `None`
    /// for one that names nothing a link carries.
    fn named_of<'p>(
        core: &EngineState<L, C, Abi>,
        put: &Publication<'p>,
        reach: &Reach<'_>,
    ) -> Option<NamedKey<'p>> {
        // The key as the session's tables name it, by the declaration the ABI named it by while
        // that declaration stands, and whole otherwise.
        // One leg goes to every face, so the key goes whole while a face was not told the
        // declaration (`Replays::names_everywhere`, `Replays::names_to`), and the put waits for no
        // replay.
        let declared = put.wire.get().declared();
        let declared = if core.names_everywhere(declared.id)
            && (!wz_session_core::session_tables::HOLDS_FOR_MATCH || core.names_to(declared, reach))
        {
            declared
        } else {
            wz_session_core::session_tables::KeyexprRef::by_id(0)
        };
        tables(&core.app).named_at(put.keyexpr, declared)
    }

    /// The publication `put` as each group is sent it, riding as `send` says, each group noted in
    /// `report`, the put's report of its sends, where it states one.
    #[cfg(feature = "group")]
    pub(in crate::engine) fn group_put<'p>(
        put: &'p Publication<'p>,
        send: wz_session_core::session_actions::SendAs,
        #[cfg(wz_write_reports)] report: Option<&'p link_report::ReportedLegs<'p>>,
    ) -> GroupPut<'p> {
        GroupPut {
            keyexpr: put.keyexpr,
            wire: put.wire.get(),
            payload: put.body.payload,
            kind: put.body.kind,
            meta: &put.body.meta,
            reliable: send.reliable,
            priority: send.priority,
            shm: put.body.shm,
            #[cfg(wz_write_reports)]
            report,
        }
    }

    /// A blocking publish's leg `leg` on the one face `tx` holds alone, whose wire is `alone`
    /// (`Self::put_leg`): `None` for a key that names nothing a link carries; the groups sent under `core`, which is let go of
    /// before the face is sent the put, so the send is made with that face's send place held and
    /// nothing of the session, its want of room answered as the hold of that place named it on the
    /// link (`Self::on_dial_unheld`). The face is sent it while the session's record of it is up,
    /// as a fan-out sends only the faces that are. A bare put that found no plan (`plan`, its
    /// put) plans its way under `core`, with the key its leg named, before the session is let go
    /// of.
    #[cfg(not(any(wz_face_places, wz_send_lock, wz_one_link)))]
    #[inline(never)]
    pub(in crate::engine) fn publish_alone(
        &self,
        core: LiveCore<'_, L, C, Abi>,
        put: &Publication<'_>,
        leg: Option<LinkLeg<'_>>,
        alone: &LinkSessionOf<C, L>,
        tx: LinkTxOf<'_, C, L>,
        plan: Option<&PutOn<'_>>,
    ) -> Result<usize, FanoutError> {
        let Some(leg) = leg else {
            return Err(FanoutError::ExceedsCapacity);
        };
        if let Some(filtered) = plan {
            self.keep_plan(&core.0, filtered, leg.named, tx);
        }
        let up = Self::up_alone(&core.0, leg.put.reach);
        // Each group is sent the put where the put's reach takes it (`Reach::groups`), where groups
        // lie beside the links: a session whose transport is its links holds no group.
        #[cfg(all(feature = "group", feature = "multicast-beside-unicast"))]
        let groups = self
            .put_on_group_rows_held(
                &core.0,
                Self::group_put(
                    put,
                    leg.put.send,
                    #[cfg(wz_write_reports)]
                    leg.report,
                ),
                leg.put.reach,
                None,
                #[cfg(wz_groups_in_turn)]
                None,
            )
            .answer();
        drop(core);
        // What the publish came to before the leg: the groups' failure, where groups lie beside
        // the links.
        #[cfg(all(feature = "group", feature = "multicast-beside-unicast"))]
        let outcome = groups.and(Ok(0));
        #[cfg(not(all(feature = "group", feature = "multicast-beside-unicast")))]
        let outcome = Ok(0);
        #[cfg(not(all(feature = "group", feature = "multicast-beside-unicast")))]
        let _ = put;
        self.send_leg_alone(&leg, alone, up, outcome)
    }

    /// What a leg sent with nothing of the session held reads of the session first: whether the
    /// one link it holds is up and one `reach` takes the put to, as a fan-out sends only the faces
    /// that are.
    #[cfg(not(any(wz_face_places, wz_send_lock)))]
    pub(in crate::engine) fn up_alone(core: &EngineState<L, C, Abi>, reach: Reach<'_>) -> bool {
        core.up_wires_on(reach).next().is_some()
    }

    /// Send `leg` over `alone`, the one link a leg holds, with nothing of the session held, as
    /// the caller's own send (`Self::publish_alone`): nothing when the link was not `up`. The
    /// send asks its link for room as the hold of the face's place named it
    /// (`Self::on_dial_unheld`); a put whose faces' legs are each sent apart is sent by passes of
    /// its own (`Self::legs_unheld`). `outcome` is what the publish came to before the leg, which
    /// a failed send replaces.
    #[cfg(not(any(wz_face_places, wz_send_lock, wz_one_link)))]
    pub(in crate::engine) fn send_leg_alone(
        &self,
        leg: &LinkLeg<'_>,
        alone: &LinkSessionOf<C, L>,
        up: bool,
        mut outcome: Result<usize, FanoutError>,
    ) -> Result<usize, FanoutError> {
        if up {
            let (failed, _) = self.send_alone(Leg::Taken(leg), alone, FaceSend::Send, 0);
            outcome = failed.map_or(outcome, Err);
        }
        outcome
    }

    /// Send `leg` over `alone` as `how` says, under the name `sender` (`Self::chain_sender`),
    /// with nothing of the session held: what the send failed with, if it did, and what the link
    /// made of it, [`LegFate::NoRoom`] where it had no room for a send that waits for none.
    // Inlined where each face keeps its place, as the leg's own send is (`Leg::send_to`): the
    // pass is its one caller there, and a frame between the two cost every put.
    #[cfg(not(any(wz_send_lock, wz_one_link)))]
    #[cfg_attr(wz_face_places, inline(always))]
    pub(in crate::engine) fn send_alone(
        &self,
        leg: Leg<'_, '_>,
        alone: &LinkSessionOf<C, L>,
        how: FaceSend,
        sender: u64,
    ) -> (Option<FanoutError>, LegFate) {
        let sent = leg.send_to(&alone.actions, how, sender);
        #[cfg(test)]
        if sent.planned {
            self.takes.planned.fetch_add(1, Ordering::Relaxed);
        }
        (sent.failed, sent.fate)
    }

    /// Send `leg` to the dial role's face, the one face of the session, by the caller's own send:
    /// its caller's pass, which holds the face's place, named how the link is asked for room and
    /// waits for it (`Self::on_dial_unheld`). The face is marked as the session's holder's send on
    /// it while it is sent (`SendingOn`).
    #[cfg(all(wz_dial_alone, not(wz_one_link)))]
    pub(in crate::engine) fn send_on_dial(
        &self,
        core: &EngineState<L, C, Abi>,
        leg: &LinkLeg<'_>,
        tx: LinkTxOf<'_, C, L>,
    ) -> Result<usize, FanoutError> {
        let Some((at, wire)) = core.up_wires_on(leg.put.reach).next() else {
            return Ok(0);
        };
        let _sending = SendingOn::enter(
            &self.sending_on,
            Holder::Sending(wz_session_core::face_send::mark_of_place(at)),
        );
        #[cfg(all(test, feature = "std"))]
        self.takes.face_marks.fetch_add(1, Ordering::Relaxed);
        #[cfg(test)]
        self.takes.place_tries.fetch_add(1, Ordering::Relaxed);
        let Some(sent) = publish_through(&wire, tx, leg, FaceSend::Send, 0, None) else {
            return Ok(0);
        };
        #[cfg(test)]
        if sent.planned {
            self.takes.planned.fetch_add(1, Ordering::Relaxed);
        }
        sent.failed.map_or(Ok(0), Err)
    }

    /// Send `leg` to the session's links as `fan` says, each face marked as the session's holder's
    /// send on it while it is sent (`SendingOn`), as every put the session sends to its links is, a
    /// plain one through a write filter among them. A link that does not take the plain form (one
    /// that rewrites the keys the session originates) is sent the owned message in its place, so
    /// each link answers for itself. A face whose link had no room for a send that waits for none
    /// is put in the pass's set (`Fan::no_room`), and the faces after it are sent the put as ever.
    // Out of line: the publish and the put through a write filter send through this one body.
    #[cfg(not(any(wz_face_places, wz_send_lock, wz_dial_alone)))]
    #[inline(never)]
    pub(in crate::engine) fn send_on_links(
        &self,
        core: &EngineState<L, C, Abi>,
        leg: &LinkLeg<'_>,
        fan: Fan<'_>,
        tx: LinkTxOf<'_, C, L>,
    ) -> Result<usize, FanoutError> {
        #[cfg(wz_send_waits)]
        let mut fan = fan;
        let mut outcome = Ok(0);
        #[cfg(not(all(wz_one_lock, any(feature = "listen", feature = "group"))))]
        let _ = fan.skip;
        // A face a blocking send waits on for its room, with the session let go of, is passed over
        // by a droppable put, as each face's leg is where the places are held apart: the room the
        // wait is for is not given to the droppable send that happens to look first.
        #[cfg(wz_one_lock)]
        let mut behind = BehindWaiters::new(fan.droppable, fan.wait.map(SendWait::began));
        #[cfg(not(wz_one_lock))]
        let _ = fan.droppable;
        // Under `every-face` a put that may be dropped is judged once before any face is sent,
        // and one that a send waiting for room anywhere drops goes to none
        // (`BehindWaiters::judges_whole`).
        #[cfg(wz_drops_whole)]
        let dropped_whole = fan.droppable && self.drops_whole() && behind.judges_whole(&self.rooms);
        #[cfg(not(wz_drops_whole))]
        let dropped_whole = false;
        // A put goes to the faces its reach takes it to alone (`Reach::face`).
        let wires = core.up_wires_on(leg.put.reach).filter(|_| !dropped_whole);
        // And passes by a new gateway while an older one carries it: but where a face had no room, for
        // that one may be told of the new gateway before a later pass writes it the put.
        #[cfg(feature = "gossip")]
        let short = core::cell::Cell::new(false);
        #[cfg(feature = "gossip")]
        let wires = {
            let passes_by =
                |at| super::super::gossip::gateways::put_passes_by(core, &leg.put.reach, at);
            let late = core.up_wires_on(leg.put.reach).filter(|_| !dropped_whole);
            let short = &short;
            #[cfg(wz_send_waits)]
            let (again, wait) = (fan.again, fan.wait);
            let late = late.filter(move |(at, _)| {
                let passed = passes_by(*at);
                // One a pass waited for and that an older one carries the put to by now is no leg
                // left (`Self::legs_left`).
                #[cfg(wz_send_waits)]
                if passed && !short.get() && again.is_some_and(|again| again.contains(*at)) {
                    if let Some(wait) = wait {
                        wait.settled();
                    }
                }
                short.get() && passed
            });
            wires.filter(move |(at, _)| !passes_by(*at)).chain(late)
        };
        for (at, wire) in wires {
            // A pass after a wait for room goes to the faces the pass before found none on alone.
            #[cfg(wz_send_waits)]
            if fan.again.is_some_and(|again| !again.contains(at)) {
                continue;
            }
            #[cfg(wz_put_narrows)]
            if fan.to.is_some_and(|to| !to.contains(at)) {
                continue;
            }
            #[cfg(all(wz_one_lock, any(feature = "listen", feature = "group")))]
            if fan
                .skip
                .is_some_and(|dropped| self.rooms.skips(dropped, at))
            {
                continue;
            }
            #[cfg(wz_one_lock)]
            if behind.drops(
                (&self.rooms, &UnderLock(self, || core.now_us())),
                self.held_drop,
                at,
                |wait| {
                    let whole_us = self.wait_before_drop_us;
                    let left_us =
                        wait.map_or(whole_us, |wait| wait.left_us(whole_us, core.now_us()));
                    self.at_most_stated(Some(at), left_us)
                },
                |_| {},
            ) {
                #[cfg(feature = "link-facts")]
                crate::engine::room_wait::count_dropped_in(core, at);
                continue;
            }
            // A pass of a put that may not be dropped stands back from a face another's wait for
            // its room stands ahead of it on, as from one with no room (`Self::passes_over`).
            #[cfg(wz_send_waits)]
            if let Some(no_room) = fan.no_room.as_deref_mut() {
                if self.passes_over(at, fan.again, fan.droppable, || {
                    keeps_chain_through(&wire, tx, fan.sender)
                }) {
                    no_room.insert(at);
                    #[cfg(feature = "gossip")]
                    short.set(true);
                    continue;
                }
            }
            let place = wz_session_core::face_send::mark_of_place(at);
            let _sending = SendingOn::enter(&self.sending_on, Holder::Sending(place));
            #[cfg(all(test, feature = "std"))]
            self.takes.face_marks.fetch_add(1, Ordering::Relaxed);
            #[cfg(test)]
            self.takes.place_tries.fetch_add(1, Ordering::Relaxed);
            // What the face's link kept of the send's chain before this send, read only for a send
            // that waits for its room.
            #[cfg(wz_send_waits)]
            let kept = fan
                .wait
                .and_then(|_| kept_chain_through(&wire, tx, fan.sender));
            #[cfg(wz_send_waits)]
            let sender = fan.sender;
            // A send that waits in place leaves no chain for its sender to come back for.
            #[cfg(not(wz_send_waits))]
            let sender = 0;
            // Each link's room is waited for in turn, a droppable put's for what its one wait has left.
            #[cfg(wz_waits_in_turn)]
            let left_us = fan
                .wait
                .and_then(|wait| wait.left_in_turn(self.wait_before_drop_us, || core.now_us()));
            #[cfg(not(wz_waits_in_turn))]
            let left_us = None;
            // A link not lent to the put skips it, as a link that is down does.
            let Some(sent) = publish_through(&wire, tx, leg, fan.how, sender, left_us) else {
                continue;
            };
            #[cfg(test)]
            if sent.planned {
                self.takes.planned.fetch_add(1, Ordering::Relaxed);
            }
            if let Some(error) = sent.failed {
                outcome = Err(error);
            }
            // Only a send that waits for no room finds none, and its pass waits for that face's,
            // within a wait a chain the face's link keeps for it extends.
            #[cfg(wz_send_waits)]
            if sent.fate == LegFate::NoRoom {
                if let Some(no_room) = fan.no_room.as_deref_mut() {
                    no_room.insert(at);
                    #[cfg(feature = "gossip")]
                    short.set(true);
                }
            }
            #[cfg(all(wz_send_waits, wz_counts_refused))]
            if sent.fate == LegFate::Refused {
                if let Some(refused) = fan.refused.as_deref_mut() {
                    refused.insert(at);
                }
            }
            // The send's wait reads what the link made of it, a link that is down taking nothing.
            if let Some(wait) = fan.wait {
                #[cfg(wz_send_waits)]
                wait.answered(sent.fate, kept, || {
                    kept_chain_through(&wire, tx, fan.sender)
                });
                #[cfg(not(wz_send_waits))]
                wait.made(sent.fate);
                wait.failed_on(sent.failed);
            }
        }
        // A put so dropped is counted once and its caller told as its profile says. A publish
        // handed to the session, which names the faces it was dropped on (`skip`), was counted
        // when it was handed and has no caller left to tell.
        #[cfg(wz_one_lock)]
        if let Some(told) = behind.dropped() {
            if fan.skip.is_none() {
                self.count_unsent_drop();
                if told && outcome.is_ok() {
                    outcome = Err(FanoutError::HeldConduit);
                }
            }
        }
        outcome
    }

    /// How a dropped put names its key to the holder that sends it: its caller's text, or the write
    /// filter whose row names it, which that holder reads under its take, as the dropping thread
    /// holds none.
    #[cfg(all(wz_one_lock, any(feature = "listen", feature = "group")))]
    pub(in crate::engine) fn handed_key<'p>(
        put: &PutOn<'p>,
    ) -> wz_session_core::handed::HandedKey<'p> {
        match put.named {
            PutNamed::Given { keyexpr, .. } => wz_session_core::handed::HandedKey::Text(keyexpr),
            PutNamed::Row(filter) => wz_session_core::handed::HandedKey::Filter(filter),
        }
    }

    /// What a dropped put is kept as for the holder that sends it: the buffer of shared memory its
    /// payload lies in where it lies in one, so that a face whose peer reads it is sent its descriptor
    /// there too, or its bytes.
    #[cfg(all(wz_one_lock, any(feature = "listen", feature = "group")))]
    fn handed_payload<'p>(put: &PutOn<'p>) -> wz_session_core::handed::HandedPayload<'p> {
        #[cfg(feature = "transport-shm")]
        if let Some(buffer) = put.shm {
            return wz_session_core::handed::HandedPayload::Buffer(buffer);
        }
        wz_session_core::handed::HandedPayload::Bytes(put.payload)
    }

    /// Owe the publish of `payload` on `key` (its text, or the write filter whose row names it,
    /// read back by the holder that sends it) with `opts` to the session's faces it was not
    /// dropped on (`dropped_on`): it is kept in a place the session took at open and sent by
    /// whoever next holds the session for a publish or a read, ahead of what that holder sends, and
    /// here at once when the session is free by now. Where it is not, the read is due at once
    /// (`Self::session_due_us`) and the session's wake ends the wait it is in. Past the publishes of
    /// its priority the session keeps at most, or with no place for it, it is dropped on the other
    /// faces too, as a message that finds its queue full is, and counted as the one drop it already
    /// is; so is one made on a session closed since, whose close sent what was kept before
    /// (`Self::close`). Whether it was kept.
    // Out of line: the copy of a dropped publish is taken only when a holder drops it.
    #[cfg(all(wz_one_lock, any(feature = "listen", feature = "group")))]
    #[inline(never)]
    pub(in crate::engine) fn hand_off(
        &self,
        key: wz_session_core::handed::HandedKey<'_>,
        payload: wz_session_core::handed::HandedPayload<'_>,
        opts: &PublishOptions<'_>,
        dropped_on: DroppedOn,
    ) -> bool {
        let kept = {
            let mut handed = self.handed();
            // Read under the table's lock, which the close takes after its mark to send what the
            // table keeps: one kept before that is sent, and one after reads the mark.
            let kept = self.shut().is_none()
                && handed.keep_within(&self.handed_limits, key, payload, opts, dropped_on);
            if kept {
                self.owed.store(true, Ordering::SeqCst);
                #[cfg(any(feature = "listen", feature = "group"))]
                self.look_moved();
            }
            kept
        };
        // The holder may have let go of the session since the publish found it held, with
        // nobody left to send what was handed.
        if let Some(mut core) = self.try_lock() {
            if self.shut().is_none() {
                self.send_handed(&mut core.0);
            }
        } else if kept {
            // The holder looked at the queue as it took the session, and may be the last to take it
            // for a publish: the read in its wait is told, whose wait is bounded by its links'
            // dues alone.
            if let Some(waker) = &self.reader_wake {
                waker.wake_by_ref();
            }
        }
        kept
    }

    /// Send what was handed to the session ([`Self::hand_off`]), in the order it was handed, each
    /// publish to the faces it was not dropped on.
    // Out of line: four sends of a publish and of its hand-off ask it, each a copy inlined.
    #[cfg(all(wz_one_lock, any(feature = "listen", feature = "group")))]
    #[inline(never)]
    pub(in crate::engine) fn send_handed(&self, core: &mut EngineState<L, C, Abi>) {
        if self.owed.load(Ordering::SeqCst) {
            self.send_handed_now(core);
        }
    }

    /// [`Self::send_handed`] by a read, which holds nothing of the session: the session taken only
    /// where a publish is owed, so a read that finds none owed takes nothing for it.
    #[cfg(all(wz_one_lock, any(feature = "listen", feature = "group")))]
    pub(crate) fn send_handed_owed(&self) {
        if self.owed.load(Ordering::SeqCst) {
            if let Some(mut core) = self.live() {
                self.send_handed_now(&mut core.0);
            }
        }
    }

    /// [`Self::send_handed`], looking at the table under its lock whatever `owed` says. Each publish is taken out under the table's lock, sent with the lock let go, since a
    /// send may wait for room and a publish that finds the session held must not wait behind it,
    /// and given back under the lock, so its place is free for the next. It is sent by its whole
    /// key, which holds no declaration the session might retract meanwhile, or, when its write
    /// filter names it, as the filter's row names it, whose declaration stands while the row does.
    #[cfg(all(wz_one_lock, any(feature = "listen", feature = "group")))]
    pub(in crate::engine) fn send_handed_now(&self, core: &mut EngineState<L, C, Abi>) {
        let whole = WireKey::literal();
        loop {
            // The empty table almost every step finds returns under the lock, before a leg's
            // place exists: an `Option` of a leg carried out of the block is a copy of a whole
            // leg, made even when it holds none.
            let leg = {
                let mut handed = self.handed();
                let Some(leg) = handed.take_first() else {
                    self.owed.store(false, Ordering::SeqCst);
                    return;
                };
                leg
            };
            // A publish its write filter names was judged by that filter's word as the thread that
            // put it read it (`Self::way_of`), once, as zenoh-pico's put reads
            // its filter once before it writes. It is named by the filter's row, read under this
            // take; one whose filter went since is its entity's no more, and is sent nowhere.
            let named = match leg.filter() {
                Some(filter) => Self::filter_row(core, Some(filter)).map(|row| {
                    // SAFETY: the row stands across the send, made under the take that read it.
                    let key = unsafe { Self::row_key(core, row) };
                    let to = Some(leg.options().allowed_destination);
                    let matching = Self::put_match(core, Some(row), key.keyexpr, to);
                    (Self::gated_key(core, key, filter), matching)
                }),
                None => Some((
                    PutKey {
                        keyexpr: leg.keyexpr(),
                        wire: PutWire::Given(&whole),
                        links: RowLinks::ANY,
                        node: None,
                        #[cfg(feature = "link-history-gate")]
                        gate: None,
                    },
                    Self::put_match(core, None, leg.keyexpr(), None),
                )),
            };
            if let Some((named, matching)) = named {
                // The buffer the put lay in, sent as the put's own legs send it.
                #[cfg(feature = "transport-shm")]
                let shm = leg.buffer();
                #[cfg(not(feature = "transport-shm"))]
                let shm = InShm::default();
                let opts = leg.options();
                let meta = opts.push_metadata();
                let send = wz_session_core::session_actions::SendAs {
                    reliable: opts.reliable_bool(),
                    express: meta.is_express(),
                    priority: opts.priority_band(),
                };
                let reach = named.reach_of(
                    Reach::new(
                        statements::of_put(
                            link_sets::of_set(statements::of_publish(&opts)),
                            named.links,
                        ),
                        matching,
                    )
                    .of_row(named.node)
                    .of_publish(&opts),
                );
                // The caller was answered when the publish was kept.
                let _ = self.fan_out(
                    core,
                    &Publication {
                        keyexpr: named.keyexpr,
                        wire: named.wire,
                        body: PutBody {
                            payload: leg.payload(),
                            kind: opts.kind,
                            meta,
                            send,
                            shm,
                            reach,
                        },
                    },
                    Some(leg.dropped_on()),
                );
            }
            self.handed().give_back(leg);
        }
    }
}

impl<L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks>
    Session<L, C, Abi>
{
    /// The session's [`SessionApi::publish_on_wire_all`].
    #[inline(never)]
    pub fn publish_on_wire_all(
        &self,
        keyexpr: &str,
        wire: &WireKey,
        payload: &[u8],
        opts: &PublishOptions,
    ) -> Result<usize, FanoutError> {
        match self.put_on_links(&PutOn {
            named: PutNamed::Given { keyexpr, wire },
            payload,
            by: PutBy::Options(opts),
            shm: InShm::default(),
            #[cfg(all(feature = "transport-shm", feature = "local-subscriber"))]
            own: None,
        }) {
            FilteredPut::Sent(sent) => sent,
            // A publish its caller names has no filter to hold it back, and is no plain put.
            FilteredPut::Suppressed | FilteredPut::NotPlain => Ok(0),
        }
    }

    /// The session's [`SessionApi::put_plain_filtered`].
    pub fn put_plain_filtered(
        &self,
        filter: FilterId,
        payload: &[u8],
        params: &PlainPutParams,
    ) -> FilteredPut {
        // Named by the filter's row, whose declaration names the whole key, as a group is sent it
        // too; it rides as the facts it is sent from say.
        self.put_on_links(&PutOn {
            named: PutNamed::Row(filter),
            payload,
            by: PutBy::Plain(*params),
            shm: InShm::default(),
            #[cfg(all(feature = "transport-shm", feature = "local-subscriber"))]
            own: None,
        })
    }

    /// The session's [`SessionApi::publish_kept`]: a bare put of `filter`'s entity sent from the
    /// plan a take of the filter kept (`Self::put_from_plan`), one of `payload` alone that rides by
    /// the entity's levels: what a write may bring of its own is a constant here, so this body asks
    /// nothing of it.
    #[inline(always)]
    pub fn publish_kept(
        &self,
        filter: FilterId,
        payload: &[u8],
        facts: &wz_session_core::session_tables::FilterFacts,
    ) -> Option<Result<usize, FanoutError>> {
        #[cfg(all(wz_face_places, feature = "group"))]
        if self.joins_groups {
            return self.publish_kept_to_groups(filter, payload, facts);
        }
        self.publish_kept_to_faces(filter, payload, facts)
    }

    /// [`Self::publish_kept`] of a session that joins no group, and of every session of a build that
    /// sends both under one lock.
    // Out of line: the body of every bare put a plan stands for, whatever door it came by. The faces'
    // and the groups' apart, as no put is sent by both and each would lie over the other's frame.
    #[inline(never)]
    fn publish_kept_to_faces(
        &self,
        filter: FilterId,
        payload: &[u8],
        facts: &wz_session_core::session_tables::FilterFacts,
    ) -> Option<Result<usize, FanoutError>> {
        self.put_from_plan(
            filter,
            RunRef::of(payload),
            facts,
            KeptOwn::NONE,
            #[cfg(wz_kept_asks)]
            None,
            #[cfg(all(wz_face_places, feature = "group"))]
            false,
        )
    }

    /// [`Self::publish_kept`] of a session that joins a group.
    #[cfg(all(wz_face_places, feature = "group"))]
    #[inline(never)]
    fn publish_kept_to_groups(
        &self,
        filter: FilterId,
        payload: &[u8],
        facts: &wz_session_core::session_tables::FilterFacts,
    ) -> Option<Result<usize, FanoutError>> {
        self.put_from_plan(
            filter,
            RunRef::of(payload),
            facts,
            KeptOwn::NONE,
            #[cfg(wz_kept_asks)]
            None,
            true,
        )
    }

    /// The session's [`SessionApi::publish_kept_own`]: [`Self::publish_kept`] for a write that
    /// brings `own`, by the same steps. One that asks something of the faces it goes to
    /// (`WriteOwn::asks`) is sent from the same plan, narrowed to the faces it names and noted in its
    /// report first (`Self::ask_of_kept`); `None` in a build whose faces tell no node, and for a set
    /// sent to all of its nodes or none.
    #[inline(always)]
    pub fn publish_kept_own(
        &self,
        filter: FilterId,
        payload: &RunRef<'_>,
        facts: &wz_session_core::session_tables::FilterFacts,
        own: &KeptOwn<'_>,
    ) -> Option<Result<usize, FanoutError>> {
        match own.asks {
            None => self.put_own(
                filter,
                payload,
                facts,
                own,
                #[cfg(wz_kept_asks)]
                None,
            ),
            #[cfg(feature = "replay-cache")]
            Some(asks) if asks.left_alone() => self.put_own(
                filter,
                payload,
                facts,
                own,
                #[cfg(wz_kept_asks)]
                None,
            ),
            #[cfg(wz_kept_asks)]
            Some(asks) => self.put_own_asking(filter, payload, facts, own, asks),
            #[cfg(not(wz_kept_asks))]
            Some(_) => None,
        }
    }

    /// The body of every write a plan stands for that brings something of its own
    /// (`Self::publish_kept_own`), whatever door it came by, with what it asks of the faces, where it
    /// does.
    #[inline(never)]
    fn put_own(
        &self,
        filter: FilterId,
        payload: &RunRef<'_>,
        facts: &wz_session_core::session_tables::FilterFacts,
        own: &KeptOwn<'_>,
        #[cfg(wz_kept_asks)] asked: Option<&direct::KeptAsks<'_>>,
    ) -> Option<Result<usize, FanoutError>> {
        self.put_from_plan(
            filter,
            *payload,
            facts,
            *own,
            #[cfg(wz_kept_asks)]
            asked,
            #[cfg(all(wz_face_places, feature = "group"))]
            self.joins_groups,
        )
    }

    /// [`Self::put_own`] of a write that asks `asks` of the faces it goes to.
    // Out of line: the entries of its report lie in this frame, which a write that asks nothing
    // never makes.
    #[cfg(wz_kept_asks)]
    #[inline(never)]
    fn put_own_asking(
        &self,
        filter: FilterId,
        payload: &RunRef<'_>,
        facts: &wz_session_core::session_tables::FilterFacts,
        own: &KeptOwn<'_>,
        asks: &wz_session_core::publish_options::WriteAsks<'_>,
    ) -> Option<Result<usize, FanoutError>> {
        if !statements::carries_asks(asks) {
            return None;
        }
        self.put_own(
            filter,
            payload,
            facts,
            own,
            Some(&direct::KeptAsks::of(asks)),
        )
    }

    /// A write of `filter`'s entity sent from the plan a take of the filter kept, under each face's
    /// own place alone or under the send lock every face shares (`Self::put_prepared`), riding as
    /// `facts` say, or by its `own` levels where it states them, on the head the plan keeps laid for
    /// those; `None` where none stands (one its filter holds back, or that is not plain, has none),
    /// nothing taken. The one read of a plan: a door asks it first, and sends a write it finds none
    /// for by a take (`Self::publish_filtered`), which reads none. `joins_groups` is the session's
    /// own, a constant where the caller's body is of one of the two.
    #[inline(always)]
    fn put_from_plan(
        &self,
        filter: FilterId,
        payload: RunRef<'_>,
        facts: &wz_session_core::session_tables::FilterFacts,
        own: KeptOwn<'_>,
        #[cfg(wz_kept_asks)] asked: Option<&direct::KeptAsks<'_>>,
        #[cfg(all(wz_face_places, feature = "group"))] joins_groups: bool,
    ) -> Option<Result<usize, FanoutError>> {
        // One a run that puts makes, and one left to a node that stands for a link, is decided by a
        // take, which reads the faces it goes to.
        #[cfg(all(wz_prepared_puts, feature = "replay-cache"))]
        if self.answered.asks() && self.answered.takes_apart(kept_left_by(&own)) {
            return None;
        }
        // So is one that may be named while a gateway may carry it back, which keeps its name
        // (`Self::keep_own_put`).
        #[cfg(all(wz_prepared_puts, feature = "gossip"))]
        if own.body.is_some() && self.gateways.hears_twice() {
            return None;
        }
        #[cfg(wz_prepared_puts)]
        {
            // The kept put says how it rides where each face keeps its own place.
            #[cfg(wz_face_places)]
            let _ = facts;
            let sent = self.put_prepared(
                filter,
                payload,
                own,
                #[cfg(wz_send_lock)]
                self.drops_put(&PutBy::Bare(facts, WriteOwn::riding(own.levels))),
                #[cfg(wz_kept_asks)]
                asked,
                #[cfg(all(wz_face_places, feature = "group"))]
                joins_groups,
            );
            #[cfg(wz_close_bounds_sends)]
            if let Some(Err(error)) = sent {
                return Some(Err(self.told_of_the_close(error)));
            }
            sent
        }
        #[cfg(not(wz_prepared_puts))]
        {
            let _ = (filter, payload, facts, own);
            #[cfg(all(wz_face_places, feature = "group"))]
            let _ = joins_groups;
            None
        }
    }

    /// The session's [`SessionApi::may_be_kept`]: the mark of the plan alone (`PreparedPuts::marked`).
    #[inline(always)]
    pub fn may_be_kept(&self, filter: FilterId) -> bool {
        #[cfg(wz_prepared_puts)]
        {
            row_of(filter).is_some_and(|row| self.prepared.marked(row))
        }
        #[cfg(not(wz_prepared_puts))]
        {
            let _ = filter;
            false
        }
    }

    /// The session's [`SessionApi::holds_back`]: the word `Self::way_of` reads, for a write not
    /// made yet. A filter with no word is judged first (`Self::judged_first`), where nobody else
    /// holds the session; where one does it is said to hold none back, and the write made of it
    /// has it judged. A closed session holds none back: its write is refused by the take.
    pub fn holds_back(&self, filter: FilterId) -> bool {
        let way = |row| self.verdicts.way(row, PutBrings::Nothing);
        let held = self.shut().is_none()
            && row_of(filter).and_then(|row| {
                way(row).or_else(|| self.judged_first(row, false).then(|| way(row)).flatten())
            }) == Some(PutWay::HeldBack);
        held && matches!(self.count_held_back(Some(filter)), FilteredPut::Suppressed)
    }

    /// The session's [`SessionApi::publish_filtered`]: the put named and handed to the one body
    /// every put goes through (`Self::put_on_links`), in its caller's frame.
    #[inline(always)]
    pub fn publish_filtered(
        &self,
        filter: FilterId,
        payload: &[u8],
        write: FilteredWrite<'_>,
    ) -> FilteredPut {
        // A write with options goes the general way, written from its publisher's plain way where
        // the options leave it a plain put; one that brings nothing of its own goes the plain way
        // its filter's row keeps, riding as the row's facts say, and is answered `NotPlain` where
        // it is not plain on this session.
        // Either asks its filter under the take its first leg makes. Named by the filter's row,
        // which keeps the entity's key and its wire form.
        let put = PutOn {
            named: PutNamed::Row(filter),
            payload,
            by: match write {
                FilteredWrite::Options(opts) => PutBy::Options(opts),
                FilteredWrite::Bare(facts, own) => PutBy::Bare(facts, own),
            },
            shm: InShm::default(),
            #[cfg(all(feature = "transport-shm", feature = "local-subscriber"))]
            own: None,
        };
        self.put_on_links(&put)
    }

    /// The session's [`SessionApi::publish_shm_on_wire_all`].
    // The put is decided once, as one of bytes is: each face's leg then sends the buffer's
    // descriptor where its peer reads the buffer and its bytes elsewhere (`LinkLeg::send_shm_to`),
    // and the session's own subscribers are handed the buffer.
    #[cfg(feature = "transport-shm")]
    pub(crate) fn publish_shm_on_wire_all(
        &self,
        keyexpr: &str,
        wire: &WireKey,
        payload: wz_session_core::extshm::ShmSendHandle,
        opts: &PublishOptions,
    ) -> Result<usize, FanoutError> {
        // The links borrow the put's one handle of the buffer, and the session's own subscribers
        // are given it once they are done.
        let make = || {
            #[cfg(feature = "local-subscriber")]
            let owed = core::cell::Cell::new(None);
            #[cfg(wz_session_turns)]
            let began = crate::engine::room_wait::DropWait::new();
            let made = self.put_once(
                &PutOn {
                    named: PutNamed::Given { keyexpr, wire },
                    payload: payload.bytes(),
                    by: PutBy::Options(opts),
                    shm: Some(&payload),
                    #[cfg(feature = "local-subscriber")]
                    own: Some(&owed),
                },
                #[cfg(wz_session_turns)]
                &began,
            );
            #[cfg(feature = "local-subscriber")]
            if let Some(links) = owed.take() {
                let (sent, unsent) = (links.sent, links.unsent);
                let given = || {
                    self.publish_handed_to_subscribers(
                        keyexpr,
                        payload,
                        opts,
                        #[cfg(wz_session_turns)]
                        links.droppable.then_some(&began),
                    )
                };
                return match self.own_leg(given) {
                    Ok(more) => Self::told_past_own(sent.saturating_add(more), unsent),
                    Err(error) => FilteredPut::Sent(Err(error)),
                };
            }
            made
        };
        match self.put_in_its_run(
            // No publisher made it (`PutOn::link_runs_filter`).
            #[cfg(feature = "replay-cache")]
            || None,
            make,
        ) {
            FilteredPut::Sent(sent) => sent,
            FilteredPut::Suppressed | FilteredPut::NotPlain => Ok(0),
        }
    }
}

#[cfg(all(
    not(wz_face_places),
    any(wz_promises, all(feature = "admission-retry", feature = "listen"))
))]
wz_session_core::thin_fn_mut! {
    /// What a pass makes of each link of a walk (`Session::each_lent`): its face's place and its
    /// actions, `None` while it is not lent, answered by whether the walk goes on.
    struct OnLent<C, D>: FnMut(at: usize, actions: Option<&LinkActions<C, D>>) -> bool
    where [C: ClockSource + 'static, D: ?Sized + DynSink];
}

/// A pass of the sends of a put whose links promised it room (`LinkLeg::send_under_promise_at`).
#[cfg(wz_promises)]
pub(in crate::engine) struct PromisedPass<'a> {
    /// The put's wait, for the chains its links began once it sent to them.
    wait: &'a SendWait,
    /// Whether it makes each link's first send, under the room the link promised it.
    first: bool,
    /// Whether the wait is spent, so that a link which still has no room is given up.
    spent: bool,
    /// What the passes before it found.
    again: Option<&'a Again>,
}

#[cfg(wz_atomic_tx)]
impl<'a> PromisedPass<'a> {
    /// The pass that makes each link's first send.
    const fn first(wait: &'a SendWait) -> Self {
        Self {
            wait,
            first: true,
            spent: false,
            again: None,
        }
    }
}

/// What a face answers once its link promised room: that room, where the publish kept the promise
/// (`atomic::Promises::keep`), and none where it has no row for the face.
#[cfg(wz_promises)]
fn kept(kept: bool) -> LegRoom {
    if kept {
        LegRoom::Granted
    } else {
        LegRoom::NoRoom
    }
}

/// What a publish's leg to the links finds of the session ([`Session::live_to_publish`]), the
/// faces a drop is on named by their places in the table of rooms.
#[cfg(all(wz_one_lock, any(feature = "listen", feature = "group")))]
pub(in crate::engine) type ToPublish<Live> = wz_session_core::face_send::ToPublish<Live, DroppedOn>;

/// What a publish's leg to the links finds of the session ([`Session::live_to_publish`]): a drop
/// names no face, since the one the session's holder holds is the one it is on.
#[cfg(not(any(
    wz_one_link,
    all(wz_session_turns, not(wz_send_lock)),
    all(wz_one_lock, any(feature = "listen", feature = "group"))
)))]
pub(in crate::engine) type ToPublish<Live> = wz_session_core::face_send::ToPublish<Live, ()>;

impl<L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks>
    Session<L, C, Abi>
{
    /// The session's state for a publish's leg to its links. A publish that may not be dropped
    /// waits for it ([`Self::live`]). One that may takes the session when it is free, and behind a
    /// holder does as its queue profile says.
    ///
    /// A profile that waits (`tx-held-wait`) waits for its turn in the session's line, as zenoh's
    /// pipeline queues a droppable message behind the one that holds its stage
    /// (`io/zenoh-transport/src/common/pipeline.rs` @ `let mut queue = zlock!(self.stage_in[idx]);`).
    /// Where a holder may wait for a link's room with the session held that is for what is left of
    /// the publish's one wait before a drop, `wait` ([`Self::live_in_turn`]); elsewhere every hold
    /// ends with its step.
    ///
    /// Any other profile answers by the holder ([`Holder::behind`]): on the face another publish is
    /// sending on, or the one face whose send place the leg holds, at place `leg`, the publish is
    /// dropped at once and its caller told ([`FanoutError::HeldConduit`]), as pico's put fails when
    /// its held transmit lock drops it; behind a publish between its sends it tries the session
    /// again, and behind what is not a publish it waits for the session.
    ///
    /// Either drop is the faces' it names alone, as each of zenoh's transports drops on its own
    /// queue: the publish is still owed to the others
    /// ([`wz_session_core::face_send::ToPublish::DroppedOn`], [`Self::hand_off`]). Where each face
    /// has a send place of its own the take is made with none held and sends nothing, so no holder
    /// drops it there. The take is handed out as `live` makes it where it is taken
    /// (`deciding::Fresh::to_publish`), so no caller rebuilds the answer.
    // Out of line: what is done behind a holder is done only when the session is held.
    #[cfg(not(any(wz_send_lock, wz_one_link, wz_session_turns)))]
    #[inline(never)]
    pub(in crate::engine) fn live_to_publish<'s, T>(
        &'s self,
        droppable: bool,
        leg: Option<usize>,
        #[cfg(wz_held_turns)] wait: &crate::engine::room_wait::DropWait,
        live: impl Fn(LiveCore<'s, L, C, Abi>) -> T,
    ) -> ToPublish<T> {
        let waited = || {
            self.live_to_send()
                .map_or(ToPublish::Closed, |core| ToPublish::Live(live(core)))
        };
        if !droppable || cfg!(wz_face_places) {
            return waited();
        }
        loop {
            if self.shut().is_some() {
                return ToPublish::Closed;
            }
            if let Some(guard) = self.try_lock() {
                return self.taken_to_publish(guard, &live);
            }
            #[cfg(wz_held_waits)]
            if self.held_drop.waits() {
                #[cfg(wz_held_turns)]
                return self.live_in_turn(leg, wait, live);
                #[cfg(not(wz_held_turns))]
                return waited();
            }
            match self.holder().behind(leg) {
                Behind::TryAgain => {
                    #[cfg(test)]
                    self.takes.spins.fetch_add(1, Ordering::Relaxed);
                    wz_host_sync::spin_loop();
                }
                Behind::WaitForSession => return waited(),
                #[cfg_attr(
                    not(all(wz_one_lock, any(feature = "listen", feature = "group"))),
                    allow(unused_variables)
                )]
                Behind::Dropped(face) => {
                    return ToPublish::DroppedOn {
                        #[cfg(all(wz_one_lock, any(feature = "listen", feature = "group")))]
                        faces: self.rooms.dropped_on(place_of_mark(face)),
                        // The dial face alone: the face held by another publish's send is that
                        // face, and there is no other to owe the publish to.
                        #[cfg(not(all(wz_one_lock, any(feature = "listen", feature = "group"))))]
                        faces: (),
                        told: true,
                    };
                }
            }
        }
    }

    /// What a publish finds of the session under `guard`, a take of its lock that `live` has read
    /// none of.
    #[cfg(not(any(wz_send_lock, wz_one_link, wz_session_turns)))]
    #[inline(always)]
    fn taken_to_publish<'s, T>(
        &'s self,
        guard: crate::engine::CoreGuard<'s, L, C, Abi>,
        live: &impl Fn(LiveCore<'s, L, C, Abi>) -> T,
    ) -> ToPublish<T> {
        #[cfg(test)]
        self.takes.core.fetch_add(1, Ordering::Relaxed);
        // A close that took the session first is seen under it, as `live` sees it.
        if self.shut().is_some() {
            return ToPublish::Closed;
        }
        ToPublish::Live(live(LiveCore {
            core: core::mem::ManuallyDrop::new(guard),
        }))
    }

    /// The turn of a droppable publish on the session's one lock, which it found held: waited for in
    /// the lock's own line, for what is left of its one wait before a drop, `wait`
    /// (`Self::turn_left_us`), since a put on a group, and one that asks a face for room behind
    /// another's wait, wait for that room with the session held. What holds it beside a send lets go
    /// once its step is done: such a hold is waited out, whatever is left, and drops nothing. Past
    /// its turn the publish is dropped on the face the send it stands behind is on, and on every face
    /// behind a publish that is on none.
    #[cfg(all(wz_held_turns, wz_one_lock))]
    #[cold]
    #[inline(never)]
    fn live_in_turn<'s, T>(
        &'s self,
        leg: Option<usize>,
        wait: &crate::engine::room_wait::DropWait,
        live: impl Fn(LiveCore<'s, L, C, Abi>) -> T,
    ) -> ToPublish<T> {
        #[cfg(test)]
        self.takes.puts_found_held.fetch_add(1, Ordering::Relaxed);
        loop {
            let left_us = self.turn_left_us(leg, wait);
            let turn_us = if self.holder().sends() {
                left_us
            } else {
                left_us.max(wz_runtime_coop::session_drive::LOOK_US)
            };
            if let Some(guard) = self.lock_within(turn_us.saturating_mul(1_000)) {
                return self.taken_to_publish(guard, &live);
            }
            if self.shut().is_some() {
                return ToPublish::Closed;
            }
            let holder = self.holder();
            if holder.sends() {
                return ToPublish::DroppedOn {
                    faces: self.rooms.dropped_on(place_of_mark(holder.mark())),
                    told: self.tells_drop(),
                };
            }
        }
    }

    /// The session's send lock for a put's legs to the faces that share it: waited for by a put
    /// that may not be dropped. One that may be dropped waits for its turn in the lock's line within
    /// its one wait before a drop, `wait`, as one that finds a face's place held does
    /// (`direct::Session::place_in_turn`): every holder lets go once its write is done, a send that
    /// waits for its link's room waiting with nothing held (`Self::until_room`), whose faces the
    /// put's passes then answer for (`BehindWaiters`).
    // Out of line: the wait is taken only when the lock is held.
    #[cfg(wz_lock_turns)]
    #[inline(never)]
    pub(in crate::engine) fn send_to_publish(
        &self,
        droppable: bool,
        wait: &crate::engine::room_wait::DropWait,
    ) -> ToPublish<SendHeld<'_>> {
        let send = if !droppable {
            match self.send_for_door() {
                Some(send) => send,
                None => return ToPublish::Closed,
            }
        } else if let Some(send) = self.try_send_held() {
            send
        } else {
            // The send that holds it is below on this thread, and lets go only after this one.
            if self.is_in_program_call() {
                return ToPublish::DroppedOn {
                    faces: (),
                    told: true,
                };
            }
            return self.send_in_turn(wait);
        };
        // A close that took the session first is seen under the lock, as a take sees it.
        if self.shut().is_some() {
            return ToPublish::Closed;
        }
        ToPublish::Live(send)
    }

    /// The turn of a droppable put on the send lock, which it found held: waited for in the lock's
    /// own line for what is left of its one wait before a drop, `wait` (`Self::turn_left_us`).
    #[cfg(any(wz_lock_turns, all(wz_held_turns, wz_send_lock)))]
    #[inline(always)]
    fn send_in_turn(&self, wait: &crate::engine::room_wait::DropWait) -> ToPublish<SendHeld<'_>> {
        #[cfg(test)]
        self.takes.puts_found_held.fetch_add(1, Ordering::Relaxed);
        let wait_us = self.turn_left_us(None, wait);
        let turn = (wait_us > 0)
            .then(|| self.send_held_within(wait_us.saturating_mul(1_000)))
            .flatten();
        match turn {
            Some(_) if self.shut().is_some() => ToPublish::Closed,
            Some(send) => ToPublish::Live(send),
            None => ToPublish::DroppedOn {
                faces: (),
                told: self.tells_drop(),
            },
        }
    }

    /// The session's send lock for a put's legs to the faces that share it: waited for by a put
    /// that may not be dropped. A send of this build waits for its link's room, or its group's, with
    /// the lock held, so one that may be dropped and finds it held does as its queue profile says. A
    /// profile that waits (`tx-held-wait`) waits for its turn in the lock's line, for what is left of
    /// the put's one wait, `wait` (`Self::send_in_turn`). Any other answers by what the holder marks
    /// it is doing ([`SendingOn`]), whether it holds the session's lock or writes the faces with it
    /// let go of (`Self::legs_after_take`), as `Self::live_to_publish` says of the session: as
    /// zenoh-pico's droppable put tries its transmit lock.
    // Out of line: what is done behind a holder is done only when the lock is held.
    #[cfg(wz_lock_held_in_room_wait)]
    #[inline(never)]
    pub(in crate::engine) fn send_to_publish(
        &self,
        mut droppable: bool,
        #[cfg(wz_held_turns)] wait: &crate::engine::room_wait::DropWait,
    ) -> ToPublish<SendHeld<'_>> {
        loop {
            let send = if droppable {
                self.try_send_held()
            } else {
                match self.send_for_door() {
                    Some(send) => Some(send),
                    None => return ToPublish::Closed,
                }
            };
            // A close that took the session first is seen under the lock, as a take sees it.
            if self.shut().is_some() {
                return ToPublish::Closed;
            }
            if let Some(send) = send {
                return ToPublish::Live(send);
            }
            #[cfg(wz_held_turns)]
            if self.held_drop.waits() {
                return self.send_in_turn(wait);
            }
            match self.holder().behind(None) {
                Behind::TryAgain => {
                    #[cfg(test)]
                    self.takes.spins.fetch_add(1, Ordering::Relaxed);
                    wz_host_sync::spin_loop();
                }
                Behind::WaitForSession => droppable = false,
                Behind::Dropped(_) => {
                    return ToPublish::DroppedOn {
                        faces: (),
                        told: true,
                    }
                }
            }
        }
    }

    /// Who holds the session now, as its holder marked itself ([`SendingOn`]).
    #[cfg(not(any(wz_one_link, wz_lock_turns, wz_session_turns)))]
    fn holder(&self) -> Holder {
        self.sending_on.holder()
    }

    /// Whether this session refuses an admission retry: a build that cannot carry one out
    /// ([`crate::CARRIES_ADMISSION_RETRY`]) always, a session its router speaks for
    /// (`Self::routes_its_own`), and a session opened with its `publisher-admission-retry` off. A
    /// closed session refuses none here, as `Self::refuses_links` says: `admitted` answers whether
    /// the session's policy, read under a take of it, admits what it is asked.
    fn refuses_retry(&self, admitted: impl FnOnce(PolicyAdmits) -> bool) -> bool {
        !crate::CARRIES_ADMISSION_RETRY
            || self.routes_its_own()
            || !admitted(|policy| policy.publisher_admission_retry())
    }

    /// Whether this session refuses the all-or-none form of a publish: a build that cannot carry it
    /// out ([`crate::CARRIES_ATOMIC_TX`]) always, a session its router speaks for
    /// (`Self::routes_its_own`), and a session opened with its `multi-route-atomic-tx` off. A closed
    /// session refuses none here, as `Self::refuses_retry` says.
    fn refuses_atomic(&self, admitted: impl FnOnce(PolicyAdmits) -> bool) -> bool {
        !crate::CARRIES_ATOMIC_TX
            || self.routes_its_own()
            || !admitted(|policy| policy.multi_route_atomic_tx())
    }

    /// Have the session's links write what their stacks are owed, between two passes of a put: a link
    /// whose stack failed the write writes nothing more, and the next pass's send on it answers the
    /// failure. Nothing where the session is held past what is left of the put's one wait `drops`,
    /// the next pass's sends writing it. `false` once the session is closed.
    #[cfg(all(
        wz_face_places,
        any(wz_atomic_tx, all(feature = "admission-retry", feature = "listen"))
    ))]
    fn writes_owed_between(
        &self,
        #[cfg(wz_session_turns)] drops: crate::engine::room_wait::Drops<'_>,
    ) -> bool {
        #[cfg(wz_session_turns)]
        let core = match self.live_in_turn(drops) {
            Err(NoTake::Held) => return true,
            took => took.ok(),
        };
        #[cfg(not(wz_session_turns))]
        let core = self.live();
        #[cfg(wz_runtime_link_owes)]
        if let Some(core) = &core {
            let _ = core.0.engine.transport.links.write_owed_now(&core.0.faces);
        }
        core.is_some()
    }
}

/// How a leg's send made as `how` says asks its link for room and for a slot.
fn push_ask(how: FaceSend) -> PushAsk {
    match how {
        // The link is asked for room and for a slot without any wait: a link's room is known at
        // once, and a send that found none waits for it with nothing of the session held.
        FaceSend::Probe => PushAsk::Pass,
        FaceSend::Send => PushAsk::Send(EgressAsk::Admission),
        // A send whose wait for room was spent with the session let go waits for none again.
        FaceSend::Spent if counts_refused_itself(how) => PushAsk::SpentUncounted,
        FaceSend::Spent => PushAsk::Spent,
    }
}

/// Whether a put sent as `how` says counts itself, once its passes are done, the links that refused it
/// past its wait (`LegFate::Refused`): its passes alone know whether another link took it.
const fn counts_refused_itself(how: FaceSend) -> bool {
    cfg!(all(wz_send_waits, wz_counts_refused)) && matches!(how, FaceSend::Spent)
}

/// What an offer of a retried put that the link of `actions` answered `sent` came to: whether the
/// link took it or had no room for it, or the put's failure (`leg_failure_on`). A chain is offered
/// to none.
#[cfg(all(feature = "admission-retry", feature = "listen"))]
fn offered<C: ClockSource + 'static, D: ?Sized + DynSink>(
    actions: &LinkActions<C, D>,
    sent: Result<Probed, SendWireError>,
) -> (Result<usize, FanoutError>, Option<Offered>) {
    match sent {
        Ok(Probed::Sent) => (Ok(0), Some(Offered::Took)),
        Ok(Probed::NoRoom) => (Ok(0), Some(Offered::NoRoom)),
        Ok(Probed::Chain) => (Err(FanoutError::RetriedChain), None),
        Err(error) => (leg_failure_on(actions, error).map_or(Ok(0), Err), None),
    }
}

/// What a put whose retry ended with no link having taken it is answered, `told` being the failure
/// its passes went on past: that failure, which says more than the want of room the retry ended
/// with, but for a drop told on a face whose place another holder has, which says no more and is
/// all a put goes on past where the build has no list to go on for.
#[cfg(all(feature = "admission-retry", feature = "listen"))]
fn spent_after(told: Result<usize, FanoutError>) -> FanoutError {
    told.err()
        .filter(|error| {
            cfg!(feature = "publish-reached-targets") && *error != FanoutError::HeldConduit
        })
        .unwrap_or(FanoutError::RetrySpent)
}

/// What `error`, the failure of one send, means for a publish, `fails` being whether the session answers a write
/// its link failed (`SessionLinkActions::fails_unsent`): a link that is not there, or whose writer
/// went, fails it there (`FanoutError::LinkLost`) and is skipped elsewhere, a link that is up but
/// took nothing within the deadline fails it, and anything else is a message no link could have
/// carried; `None` where it fails none, small enough to come back in a register.
pub(in crate::engine) fn leg_failure(error: SendWireError, fails: bool) -> Option<FanoutError> {
    // A link that lent no slot for the frame refused it before a byte left. Read as a link that is
    // down, as its publish error reads it, a blocking put would be answered as sent and never
    // reach the peer; it is a send that failed, as the refusal of a declaration is.
    #[cfg(feature = "tx-lend-only")]
    if error == SendWireError::LinkRefused(wz_session_core::link::LinkDropCause::NoTxSlot) {
        return Some(FanoutError::ExceedsCapacity);
    }
    // Read before the publish error, which folds a gate's refusal into the same unavailability.
    #[cfg(feature = "tx-lend-only")]
    if error == SendWireError::LinkRefused(wz_session_core::link::LinkDropCause::WriterGone) {
        return fails.then_some(FanoutError::LinkLost);
    }
    if fails && error == SendWireError::TransportUnavailable {
        return Some(FanoutError::LinkLost);
    }
    match PublishError::from(error) {
        PublishError::TransportUnavailable | PublishError::RequiresUnicast => None,
        // The link's queue profile dropped the put behind a held conduit and says so: the other
        // links are still sent it, and the publish is answered as dropped.
        PublishError::HeldConduit => Some(FanoutError::HeldConduit),
        // The policy kept the session through the expiry and the message is dropped: read as a
        // link that is down, the put would be answered as sent and never reach the peer.
        PublishError::Expired => Some(FanoutError::Expired),
        _ => Some(FanoutError::ExceedsCapacity),
    }
}

/// Whether a send answered `error` for the message's own length, and for no other of the failures
/// [`leg_failure`] answers as a message no link could have carried.
#[cfg(feature = "call-cause")]
fn past_a_message(error: SendWireError) -> bool {
    PublishError::from(error) == PublishError::ExceedsCapacity
}

/// [`leg_failure`] of a send that answered `error` on the link of `actions`. A link that still
/// takes sends lost the one message and not its writer, as a datagram its stack refused is lost
/// alone (`wz_session_core::link::LinkDropCause::NoRoom`): the publish was dropped on it
/// (`FanoutError::HeldConduit`), and only a link whose sends are closed is answered as lost. A
/// peer skips that one, as a put begun after its end finds no link and is answered so
/// (`SessionLinkActions::fails_unlinked`), but for a put that waited in it, whose caller knows it
/// was made before; one that waited for it past the send is read by its wait (`SendWait::lost`).
fn leg_failure_on<C: ClockSource + 'static, D: ?Sized + DynSink>(
    actions: &LinkActions<C, D>,
    error: SendWireError,
) -> Option<FanoutError> {
    let failed = leg_failure(error, actions.fails_unsent())?;
    if failed != FanoutError::LinkLost {
        #[cfg(feature = "call-cause")]
        if failed == FanoutError::ExceedsCapacity && !past_a_message(error) {
            use wz_session_core::link::{LinkCause, LinkCauseKind};
            actions.note_unsent(LinkCause::new(LinkCauseKind::Other, 0));
        } else {
            crate::engine::room_wait::note_leg(actions, failed);
        }
        return Some(failed);
    }
    if actions.sends_open() {
        #[cfg(feature = "call-cause")]
        actions.note_send_failed(wz_session_core::link::LinkCauseKind::Other);
        return Some(FanoutError::HeldConduit);
    }
    #[cfg(wz_links_wait)]
    let waited = actions.ended_a_wait();
    #[cfg(not(wz_links_wait))]
    let waited = false;
    if !(waited || actions.fails_unlinked()) {
        return None;
    }
    #[cfg(feature = "call-cause")]
    actions.note_send_failed(wz_session_core::link::LinkCauseKind::Other);
    Some(failed)
}

/// What a send of a put's leg that answered `sent` on the link of `actions` came to, and the
/// publish's failure it means, if any ([`leg_failure`]). `uncounted` where the link leaves the count of
/// a put it refused past its wait to its sender ([`counts_refused_itself`]).
pub(in crate::engine) fn leg_sent<C: ClockSource + 'static, D: ?Sized + DynSink>(
    actions: &LinkActions<C, D>,
    sent: Result<Probed, SendWireError>,
    uncounted: bool,
) -> LegSent {
    if sent == Ok(Probed::NoRoom) {
        return LegSent::of(None, LegFate::NoRoom);
    }
    let sent = sent.map(|_| ());
    let fate = match sent {
        Err(SendWireError::Expired) if uncounted => LegFate::Refused,
        _ => LegFate::of(&sent),
    };
    let failed = sent.err().and_then(|error| leg_failure_on(actions, error));
    LegSent::of(failed, fate)
}

/// The key a put names on the link of `actions`: as the link names any key (`key_on_link`), then
/// by its id in the build's key table where the link's peer announced the same table and the key
/// is named whole (`SessionLinkActions::named_by_key_table`). Only a put's key is named by the
/// table: a declaration, an Interest or a query names its key as any link does, so what a peer
/// that holds no table is told is never an id of it.
#[cfg(feature = "static-key-ids")]
#[inline(never)]
fn put_key_on_link<'k, C: ClockSource + 'static, D: ?Sized + DynSink>(
    actions: &LinkActions<C, D>,
    key: NamedKey<'k>,
) -> NamedKey<'k> {
    actions.named_by_key_table(key_on_link(actions, key))
}

/// [`put_key_on_link`] with nothing sent: `None` where the link owes its peer a declaration first
/// (`key_known_on_link`), as what a plan of the puts asks of each link.
#[cfg(any(feature = "key-wire-forms", feature = "static-key-ids"))]
#[inline(always)]
fn put_key_known_on_link<'k, C: ClockSource + 'static, D: ?Sized + DynSink>(
    actions: &LinkActions<C, D>,
    key: NamedKey<'k>,
) -> Option<NamedKey<'k>> {
    let known = key_known_on_link(actions, key)?;
    #[cfg(feature = "static-key-ids")]
    let known = actions.named_by_key_table(known);
    Some(known)
}

/// A build without a key table names a put's key as any key (`key_on_link`).
#[cfg(not(feature = "static-key-ids"))]
#[inline(always)]
fn put_key_on_link<'k, C: ClockSource + 'static, D: ?Sized + DynSink>(
    actions: &LinkActions<C, D>,
    key: NamedKey<'k>,
) -> NamedKey<'k> {
    key_on_link(actions, key)
}

#[cfg(all(test, not(any(wz_face_places, wz_send_lock, wz_one_link))))]
mod asked_tests {
    use super::{Answer, Asked};

    /// The first leg of a put to hold the session answers it, and a later leg that finds otherwise
    /// (its filter's row gone meanwhile) changes nothing of that answer, so the caller is not sent
    /// to the general publish for a put the faces before were sent. Turned red by an answer a
    /// later leg overwrites.
    #[test]
    fn the_first_leg_answers_the_put() {
        let asked = Asked::new();
        assert!(asked.first(), "no leg answered yet");
        asked.answer_first(Answer::Through("k"));
        asked.answer_first(Answer::NotPlain);
        assert_eq!(asked.answer.get(), Some(Answer::Through("k")));
        assert!(!asked.first());
    }

    /// A put its first leg held back or found not plain stops every leg after it, whatever a later
    /// leg finds; one no leg answered yet, or one sent, stops none. Turned red by a leg that sends
    /// after the put was answered so, or that sends nothing after it was sent.
    #[test]
    fn a_put_answered_unsent_stops_the_legs_after_it() {
        let asked = Asked::new();
        assert!(!asked.stops(), "CONTROL: no leg answered yet");
        asked.answer_first(Answer::Through("k"));
        assert!(!asked.stops(), "the legs after a sent put send it");
        for answer in [Answer::Closed, Answer::Gone, Answer::NotPlain] {
            let asked = Asked::new();
            asked.answer_first(answer);
            assert!(asked.stops(), "{answer:?} stops the legs after it");
            asked.answer_first(Answer::Through("k"));
            assert_eq!(asked.answer.get(), Some(answer));
        }
    }
}

#[cfg(test)]
mod put_record_tests {
    use super::*;

    fn put_on<'a>(wire: &'a WireKey, by: PutBy<'a>) -> PutOn<'a> {
        PutOn {
            named: PutNamed::Given {
                keyexpr: "a/b",
                wire,
            },
            payload: b"v",
            by,
            shm: InShm::default(),
            #[cfg(all(feature = "transport-shm", feature = "local-subscriber"))]
            own: None,
        }
    }

    fn key() -> PutKey<'static> {
        PutKey {
            keyexpr: "a/b",
            wire: PutWire::Row(WireKey::literal()),
            links: RowLinks::ANY,
            node: None,
            #[cfg(feature = "link-history-gate")]
            gate: None,
        }
    }

    /// A put by options is recorded with its own kind, every metadata field its options carry and
    /// the ride they state.
    #[test]
    fn a_put_by_options_records_its_options_metadata() {
        let mut opts = PublishOptions::del();
        opts.attachment = Some(b"at");
        let wire = WireKey::literal();
        let put = put_on(&wire, PutBy::Options(&opts));
        let mut record = None;
        let decided = put.decided(
            &mut record,
            key(),
            None,
            PutFacts::Options(&opts),
            None,
            false,
        );
        let body = &decided.put.body;
        let meta = opts.push_metadata();
        assert_eq!(body.kind, SampleKind::Del);
        assert_eq!(body.meta.attachment, meta.attachment);
        assert_eq!(body.meta.qos, meta.qos);
        assert_eq!(
            body.send,
            wz_session_core::session_actions::SendAs {
                reliable: opts.reliable_bool(),
                express: meta.is_express(),
                priority: opts.priority_band(),
            }
        );
        assert_eq!(decided.put.keyexpr, "a/b");
        #[cfg(not(wz_prepared_puts))]
        assert!(decided.planned.is_none());
        assert!(!decided.plans);
    }

    /// A plain put is recorded as a Put carrying its facts' QoS and nothing else, riding as its
    /// facts say.
    #[test]
    fn a_plain_put_records_its_qos_alone() {
        let params = PlainPutParams {
            destination: Locality::Any,
            qos: Some(QosLevel::from_raw(0x02)),
            send: wz_session_core::publish_options::SendAs {
                reliable: false,
                express: true,
                priority: wz_session_core::qos::Priority::DataLow,
            },
        };
        let wire = WireKey::literal();
        let put = put_on(&wire, PutBy::Plain(params));
        let mut record = None;
        let decided = put.decided(
            &mut record,
            key(),
            None,
            PutFacts::Plain(params),
            None,
            true,
        );
        let body = &decided.put.body;
        assert_eq!(body.kind, SampleKind::Put);
        assert_eq!(body.meta.qos, params.qos);
        assert!(body.meta.attachment.is_none());
        assert!(body.meta.encoding.is_none());
        assert_eq!(
            body.send,
            wz_session_core::session_actions::SendAs {
                reliable: false,
                express: true,
                priority: wz_session_core::qos::Priority::DataLow,
            }
        );
        assert!(decided.plans);
    }

    /// A write that brings its body alone is recorded with its kind and its fields, its QoS and its
    /// ride its facts'. Turned red by a record that leaves the body out.
    #[test]
    fn a_bare_write_records_the_body_it_brings() {
        use wz_session_core::publish_options::QosLevels;
        use wz_session_core::session_tables::FilterFacts;
        let params = PublishOptions::put()
            .plain_put_params()
            .expect("a plain put");
        let brought = WriteBody {
            kind: SampleKind::Del,
            timestamp: None,
            encoding: None,
            source_info: None,
            attachment: Some(b"at"),
        };
        let wire = WireKey::literal();
        // Made here, as this module is a build's with no `std` too, where `crate::tests` is not.
        let facts = FilterFacts::zero();
        let levels = QosLevels::of_plain(&params);
        let word = FilterFacts::word_of(levels, None).expect("levels and no encoding make a word");
        facts.word().store(word, Ordering::Relaxed);
        let own = WriteOwn {
            body: Some(&brought),
            ..WriteOwn::NONE
        };
        let put = put_on(&wire, PutBy::Bare(&facts, own));
        let mut record = None;
        let decided = put.decided(
            &mut record,
            key(),
            None,
            PutFacts::Plain(params),
            None,
            true,
        );
        let body = &decided.put.body;
        assert_eq!(body.kind, SampleKind::Del);
        assert_eq!(body.meta.qos, params.qos);
        assert_eq!(body.meta.attachment, brought.metadata(None).attachment);
        assert!(decided.plans);
    }
}

#[cfg(all(test, feature = "admission-retry", feature = "listen"))]
mod spent_retry_tests {
    //! What a put whose retry was spent with no link taking it is answered.
    use super::spent_after;
    use wz_capi_port::FanoutError;

    /// A failure the passes went on past answers the put in a build with a list; a drop on a held
    /// place, no failure at all and any failure where no list is built are the retry spent. Turned
    /// red by a failure hidden behind the spent retry, or by one told where no list is built.
    #[test]
    fn a_failure_gone_past_answers_before_the_want_of_room() {
        #[cfg(feature = "publish-reached-targets")]
        assert_eq!(
            spent_after(Err(FanoutError::ExceedsCapacity)),
            FanoutError::ExceedsCapacity
        );
        // With no list to go on for, a put goes on past no failure.
        #[cfg(not(feature = "publish-reached-targets"))]
        assert_eq!(
            spent_after(Err(FanoutError::ExceedsCapacity)),
            FanoutError::RetrySpent
        );
        assert_eq!(
            spent_after(Err(FanoutError::HeldConduit)),
            FanoutError::RetrySpent
        );
        assert_eq!(spent_after(Ok(0)), FanoutError::RetrySpent);
    }
}

#[cfg(test)]
mod leg_failure_tests {
    //! What a publish's leg answers for each way its send ended.
    /// A put is told its own length for a message its codec could not write, and for no chain left
    /// off part-way, which is answered by the same failure. Turned red by either told as the other.
    #[cfg(feature = "call-cause")]
    #[test]
    fn a_put_is_told_its_length_for_that_alone() {
        use super::{leg_failure, past_a_message, FanoutError, SendWireError};
        let long = SendWireError::Codec(sce_forge_runtime::codec::CodecError::LengthOutOfRange);
        for (error, past) in [
            (long, true),
            (SendWireError::FragmentTxBudgetExhausted, false),
        ] {
            let failed = leg_failure(error, true);
            assert_eq!(failed, Some(FanoutError::ExceedsCapacity), "{error:?}");
            assert_eq!(past_a_message(error), past, "{error:?}");
        }
    }

    use super::{leg_failure, LegFate};
    use wz_session_core::send_wire_error::SendWireError;

    /// A link that is down is skipped by the publish as a link that took the leg is passed, both
    /// `None`, but took nothing of it: the fate tells the two apart, and so does a send the link
    /// refused. Red if a link that is down reads as one that took the leg.
    #[test]
    fn a_link_that_is_down_took_nothing_though_the_publish_skips_it() {
        let down = SendWireError::TransportUnavailable;
        assert_eq!(LegFate::of(&Err(down)), LegFate::TookNothing);
        assert_eq!(
            leg_failure(down, false),
            None,
            "CONTROL: the publish of a session that does not answer it skips it"
        );
        assert_eq!(LegFate::of(&Ok(())), LegFate::Took);
        assert_eq!(
            LegFate::of(&Err(SendWireError::Expired)),
            LegFate::TookNothing
        );
    }

    /// A send the link refused for want of a slot is a failed send, where a link that is down is
    /// skipped and a sent frame is sent. Turned red by a `leg_failure` that answers the refusal
    /// as it answers a link that is down (`None`), which a blocking put reads as sent.
    #[cfg(feature = "tx-lend-only")]
    #[test]
    fn a_frame_the_link_lent_no_slot_for_is_a_failed_send() {
        use wz_capi_port::FanoutError;
        use wz_session_core::link::LinkDropCause;
        for fails in [false, true] {
            assert_eq!(
                leg_failure(SendWireError::LinkRefused(LinkDropCause::NoTxSlot), fails),
                Some(FanoutError::ExceedsCapacity)
            );
        }
        assert_eq!(
            leg_failure(SendWireError::LinkRefused(LinkDropCause::WriterGone), false),
            None,
            "CONTROL: a link whose writer is gone is down, and skipped"
        );
        assert_eq!(
            leg_failure(SendWireError::LinkRefused(LinkDropCause::WriterGone), true),
            Some(FanoutError::LinkLost),
            "a session that answers a failed write is told its writer went"
        );
    }

    /// A link that is not there is no failure of the publish of a session that does not answer a
    /// failed write: a peer's, or one under `send-without-link = accept`.
    #[test]
    fn a_link_that_is_down_is_no_failure() {
        assert_eq!(
            leg_failure(SendWireError::TransportUnavailable, false),
            None
        );
    }

    /// A link that is not there, or whose writer went under the send, fails the publish of a
    /// session that answers a failed write (a client's under `send-without-link = refuse`), as
    /// the link it lost (`FanoutError::LinkLost`), where it skips the same link of one that does
    /// not; a gate's refusal, which the publish error folds into the same unavailability, is no
    /// lost link. Turned red by a `leg_failure` that skips the link whatever the session answers.
    #[test]
    fn a_link_that_is_not_there_fails_the_publish_of_a_session_that_answers_it() {
        use wz_capi_port::FanoutError;
        assert_eq!(
            leg_failure(SendWireError::TransportUnavailable, true),
            Some(FanoutError::LinkLost)
        );
        assert_eq!(
            leg_failure(SendWireError::UnsupportedVariant, true),
            None,
            "CONTROL: a send the link cannot carry as stated is skipped"
        );
        assert_ne!(
            leg_failure(SendWireError::EgressRefused, true),
            Some(FanoutError::LinkLost),
            "CONTROL: a gate's refusal is no lost link"
        );
    }

    /// A message its link took nothing of within the deadline, the session kept, fails the
    /// publish: it is not a link that is down. Turned red by an expiry read through the publish
    /// error, which folds it into the transport not taking it and answers it as sent.
    #[test]
    fn a_message_expired_on_a_link_that_is_up_fails_the_publish() {
        for fails in [false, true] {
            assert_eq!(
                leg_failure(SendWireError::Expired, fails),
                Some(wz_capi_port::FanoutError::Expired)
            );
        }
    }
}
