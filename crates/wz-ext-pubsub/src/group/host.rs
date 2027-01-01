// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A group a host joins over the engine's port ([`SessionApi`]): ONE copy, for a host that is one
//! data plane, so what it publishes reaches every face and its own subscribers, and what its faces
//! publish reaches its own subscriber. A router node is one; the cooperative engine is one. The
//! aggregate ([`GroupAggregate`]) is the one a host of many copies keeps, with this copy its one
//! source.
//!
//! The membership rules are [`wz_session_core::group_view`]'s, the ones the tokio runtime's own
//! group runs: the same keys, the same ids refused, the same table of leases and the same reaction
//! to an event. What is the host's here is the transport: the join announces itself on the event
//! key, the event subscriber and the member's queryable are the engine's entities, the keep-alive
//! and the watchdog are the engine's own periodic jobs (no runtime of a thread is asked for), and a
//! member heard of by its beacon alone is asked for its record by a get of the engine's.

use std::sync::Arc;

use wz_capi_port::{
    EngineHolder, EntityRow, PortCallbacks, QueryRow, QueryableSink, ReplyCallback, SessionApi,
    SubscriberSink, Tick, Ticker, WireKey,
};
use wz_host_sync::{Mutex, MutexGuard};
use wz_session_core::group_membership::{
    decode_member, decode_net_event, encode_member, encode_net_event, GroupNetEvent, Member,
    MemberLiveliness,
};
use wz_session_core::group_view::{
    check_ids, event_keyexpr, keepalive_period_ms, member_keyexpr, react, GroupEvent, IdError,
    MemberTable, Reaction, MEMBER_QUERY_TIMEOUT_MS, WATCHDOG_PERIOD_MS,
};
use wz_session_core::locality::Locality;
use wz_session_core::qos::Priority;
use wz_session_core::query_options::QueryOptions;
use wz_session_core::query_sink::{QueryRef, ReplyOut};
use wz_session_core::reply_sink::ReplyRef;
use wz_session_core::sink::SampleRef;

use super::{event_publish_options, GroupAggregate, Via};

/// Why a host could not join a group.
#[derive(Debug)]
pub enum HostedGroupError {
    /// A group or member id may not join.
    Id(IdError),
    /// The engine refused a declaration the group is made of, or could not carry its
    /// announcement.
    Refused(&'static str),
}

/// What the callbacks of one copy hold: the leases it tracks and where its events go. The engine
/// is reached, not held: the engine holds these callbacks, and a hold back would keep both
/// standing.
struct HostedCopy<H: EngineHolder> {
    gid: String,
    local_mid: String,
    members: Mutex<MemberTable>,
    agg: Arc<GroupAggregate>,
    via: Via,
    engine: H::Handle,
}

impl<H> HostedCopy<H>
where
    H: EngineHolder,
    H::Target: SessionApi<Callbacks = PortCallbacks>,
{
    fn table(&self) -> MutexGuard<'_, MemberTable> {
        self.members.lock()
    }

    /// One event heard on the group's event key.
    fn heard(self: &Arc<Self>, event: GroupNetEvent) {
        let Some(engine) = H::upgrade(&self.engine) else {
            return;
        };
        let reaction = react(&mut self.table(), &self.local_mid, event, engine.now_ms());
        match reaction {
            Reaction::Joined(member) => self.agg.apply(self.via, GroupEvent::Join(member)),
            Reaction::Left(mid) => self.agg.apply(self.via, GroupEvent::Leave(mid)),
            Reaction::Unknown(mid) => self.ask(&engine, mid),
            Reaction::None => {}
        }
    }

    /// Ask a member heard of by its beacon alone for its record, which the member's own queryable
    /// serves, and take the record into the view.
    fn ask(self: &Arc<Self>, engine: &H, mid: String) {
        let key = member_keyexpr(&self.gid, &mid);
        // Every answer, not the newest per key: one member answers on one key, but a loopback and
        // a wire answer to the same key must both reach the view, as the runtime's group pins it.
        let options = QueryOptions::get()
            .with_allowed_destination(Locality::Any)
            .with_timeout_ms(MEMBER_QUERY_TIMEOUT_MS)
            .with_consolidation(wz_session_core::query_mode::ConsolidationMode::None);
        let copy = Arc::clone(self);
        let _ = engine.issue_get(
            &wz_capi_port::GetOrder::plain(
                &key,
                &WireKey::literal(),
                wz_capi_port::GetOf::Query(options.ask()),
            ),
            None,
            ReplyCallback::shared(move |reply: &ReplyRef<'_>| {
                // A member's record is read whole: borrowed where it lies in one slice, copied
                // together when its answerer lent it walked.
                let member = decode_member(&reply.payload.as_cow());
                let (Ok(member), Some(engine)) = (member, H::upgrade(&copy.engine)) else {
                    return;
                };
                copy.table().insert(member.clone(), engine.now_ms());
                copy.agg.apply(copy.via, GroupEvent::Join(member));
            }),
        );
    }

    /// The watchdog's body: evict every member whose lease has passed. `false` once the engine is
    /// gone, which ends the job.
    fn sweep(&self) -> bool {
        let Some(engine) = H::upgrade(&self.engine) else {
            return false;
        };
        let expired = self.table().sweep(engine.now_ms());
        for mid in expired {
            self.agg.apply(self.via, GroupEvent::LeaseExpired(mid));
        }
        true
    }
}

/// What the engine holds for a copy, retracted in the order the runtime's group retracts them: the
/// beacon and the watchdog stop first, then the subscriber and the queryable go.
struct Held<H: EngineHolder> {
    engine: H,
    keep_alive: Option<Ticker<H>>,
    watchdog: Option<Ticker<H>>,
    subscriber: EntityRow,
    queryable: EntityRow,
}

impl<H: EngineHolder> Drop for Held<H> {
    fn drop(&mut self) {
        // The jobs stop first: a beacon or a sweep must not run against what is being retracted.
        drop(self.keep_alive.take());
        drop(self.watchdog.take());
        self.engine.undeclare_entity(self.subscriber);
        self.engine.undeclare_entity(self.queryable);
    }
}

/// A group joined over an engine's port: the member, the copy the engine holds and the aggregate
/// the C program reads. Dropping it leaves the group.
pub struct HostedGroup<H: EngineHolder> {
    held: Option<Held<H>>,
    agg: Arc<GroupAggregate>,
}

impl<H> HostedGroup<H>
where
    H: EngineHolder,
    H::Target: SessionApi<Callbacks = PortCallbacks>,
{
    /// Join `gid` as `member` over `engine`: announce the member on the event key, declare the
    /// event subscriber and the member's queryable, and start the beacon (for a member whose
    /// liveliness is automatic) and the watchdog. Its events go at `priority`. The aggregate
    /// answers the view, the leader and the events.
    pub fn join(
        engine: H,
        gid: String,
        member: Member,
        priority: Priority,
    ) -> Result<Self, HostedGroupError> {
        check_ids(&gid, &member.mid).map_err(HostedGroupError::Id)?;
        let agg = Arc::new(GroupAggregate::new(gid.clone(), member.clone()));
        let copy = Arc::new(HostedCopy::<H> {
            gid: gid.clone(),
            local_mid: member.mid.clone(),
            members: Mutex::new(MemberTable::new()),
            agg: Arc::clone(&agg),
            via: Via::fresh(),
            engine: H::downgrade(&engine),
        });
        let event_key = event_keyexpr(&gid);
        let options = event_publish_options(priority, Locality::Any);

        // The member is announced BEFORE the subscriber is declared, so that it never hears its
        // own join (a peer that already joined sees it; this one does not).
        engine
            .publish_on_wire_all(
                &event_key,
                &WireKey::literal(),
                &encode_net_event(&GroupNetEvent::Join(member.clone())),
                &options,
            )
            .map_err(|_| HostedGroupError::Refused("the join could not be announced"))?;

        let heard = Arc::clone(&copy);
        let sink = SubscriberSink::shared(move |sample: &SampleRef<'_>| {
            if let Ok(event) = decode_net_event(sample.payload) {
                heard.heard(event);
            }
        });
        let subscriber = engine
            .declare_entity_on_wire(
                &event_key,
                WireKey::literal(),
                None,
                wz_capi_port::ListenerAsk::subscriber(Locality::Any, sink),
            )
            .map_err(|_| HostedGroupError::Refused("the event subscriber was refused"))?
            .id;

        // The member's own record, served from its own key to whoever asks.
        let record = encode_member(&member);
        let record_key = member_keyexpr(&gid, &member.mid);
        let served = record_key.clone();
        let answerer = H::downgrade(&engine);
        let answer = QueryableSink::shared(
            move |view: &QueryRef<'_>, row: QueryRow, queryable: wz_capi_port::QblId| {
                // A call runs while the engine does: it holds the queryable and retracts it before it
                // goes.
                let Some(engine) = H::upgrade(&answerer) else {
                    return;
                };
                // Declared on the very key it answers under, so every query that reaches it
                // intersects it and the reply cannot be refused.
                let _ = wz_capi_port::answer_as(
                    &*engine,
                    row,
                    view.keyexpr,
                    queryable,
                    &mut |out: &mut dyn ReplyOut| {
                        let _ = out.send(wz_session_core::query_sink::AnswerParts::keyed(
                            &served, &record,
                        ));
                    },
                );
            },
        );
        let Ok(wz_capi_port::Declared { id: queryable }) = engine.declare_entity_on_wire(
            &record_key,
            WireKey::literal(),
            None,
            wz_capi_port::ListenerAsk::queryable(Locality::Any, true, false, answer),
        ) else {
            engine.undeclare_entity(subscriber);
            return Err(HostedGroupError::Refused(
                "the member's queryable was refused",
            ));
        };
        // From here on what the group is made of is held, so a step refused below retracts it
        // as a leave does.
        let mut held = Held {
            engine: engine.clone(),
            keep_alive: None,
            watchdog: None,
            subscriber,
            queryable,
        };

        // The keep-alive beacon, for a member that asserts its liveliness on its own.
        if matches!(member.liveliness, MemberLiveliness::Auto) {
            let beacon = encode_net_event(&GroupNetEvent::KeepAlive(member.mid.clone()));
            let sender = H::downgrade(&engine);
            let key = event_key.clone();
            // It says again that the member lives, so a link with less room than beacons may pass it over.
            let mut options = options;
            options.restates = true;
            // A beacon that cannot be sent is transient: the next tick sends again, and the
            // peers' leases have not yet run out.
            held.keep_alive = Ticker::start_on(
                engine.clone(),
                keepalive_period_ms(member.lease, member.refresh_ratio),
                Tick::shared(move || {
                    let Some(engine) = H::upgrade(&sender) else {
                        return false;
                    };
                    let _ =
                        engine.publish_on_wire_all(&key, &WireKey::literal(), &beacon, &options);
                    true
                }),
            )
            .ok();
        }
        held.watchdog = Some(
            Ticker::start_on(
                engine,
                WATCHDOG_PERIOD_MS,
                Tick::shared(move || copy.sweep()),
            )
            .map_err(|_| HostedGroupError::Refused("the watchdog could not be started"))?,
        );

        Ok(Self {
            held: Some(held),
            agg,
        })
    }
}

impl<H: EngineHolder> HostedGroup<H> {
    /// The aggregate the C program reads the view, the leader and the events from.
    pub fn aggregate(&self) -> &Arc<GroupAggregate> {
        &self.agg
    }
}

impl<H: EngineHolder> Drop for HostedGroup<H> {
    /// Leave the group. The C sink is retired FIRST, so that the teardown cannot deliver into a
    /// group the C program has already released, and so that its `drop(context)` runs before this
    /// returns, unless this is called from inside that group's own callback, where the sink falls
    /// with the aggregate (see `GroupAggregate::retire`).
    fn drop(&mut self) {
        let sink = self.agg.retire();
        drop(self.held.take());
        drop(sink);
    }
}
