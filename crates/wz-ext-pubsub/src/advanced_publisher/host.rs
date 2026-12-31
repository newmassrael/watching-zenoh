// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! An advanced publisher's `@adv` entities hosted on an engine's port: the cache's queryable, the
//! liveliness token and the beacon's job, declared and retracted over [`SessionApi`] and nothing
//! else, so every host that holds a session's engine (the zenoh-c ABI's session on either engine,
//! the Rust API's session) declares them with one body.
//!
//! The host declares what the plan asks for after the plain publisher, which is the host's own
//! door's and named here by the entity id it took. Each entity is declared on its literal key, as
//! a C program's plain entities are, and the engine fans it out to every face and its own plane, so
//! ONE cache ring and ONE token serve every peer.

use alloc::sync::Arc;

use wz_capi_port::{
    EngineHolder, EntityRow, FilterId, ListenerAsk, PortCallbacks, QueryRow, QueryableSink,
    SessionApi, Tick, Ticker, WireKey,
};
use wz_node_time::timestamp_source::wall_clock_ntp64;
use wz_session_core::locality::Locality;
use wz_session_core::query_sink::QueryRef;

use super::{heartbeat_publish_options, AdvancedPublisherError, PublisherBlock, PublisherPlan};
use crate::advanced_cache::{CacheStore, TimeGrammar};

/// The `@adv` entities of one advanced publisher on the engine `H` holds, retracted when this is
/// dropped in the reference library's order
/// (`vendor/zenoh-pico/src/api/advanced_publisher.c` @
/// `z_result_t _ze_undeclare_advanced_publisher_clear(_ze_advanced_publisher_t *pub) {`): the
/// token, the beacon's job, the cache's queryable. The host retracts its plain publisher before
/// this and lets the block, whose cache holds the samples, go after it.
pub struct PublisherEntities<H: EngineHolder> {
    engine: H,
    token: Option<EntityRow>,
    beacon: Option<Ticker<H>>,
    /// What the beacon's job sends on, reached weakly by the job
    /// ([`PublisherBlock::beacon_tick`]), so a run under way as the publisher goes sends nothing
    /// after.
    beacon_engine: Option<Arc<H>>,
    queryable: Option<EntityRow>,
}

impl<H> PublisherEntities<H>
where
    H: EngineHolder,
    H::Target: SessionApi<Callbacks = PortCallbacks>,
{
    /// Declare on `engine` what `plan` asks for beside the plain publisher that took the entity
    /// id `eid` and whose puts go through the write filter `filter`, `None` for a plain publisher
    /// that writes to no link. In the reference library's order: the cache's queryable, the
    /// token, then the block the samples are stamped and kept by and the beacon's job. A
    /// declaration the engine refuses is named by `refused`, handed the entity
    /// (`"cache queryable"`, `"liveliness token"`), the host's own words for it, and what stood
    /// is retracted. An engine that runs no periodic job sends no beacon, and the publisher
    /// stands.
    ///
    /// A gate of each new link the plan asks for (`link-history-gate`) is stated on `filter` once
    /// the cache's queryable stands, and an engine's refusal of it is
    /// `AdvancedPublisherError::LinkGate`. A publisher that writes to no link has no link to
    /// gate, and states none.
    pub fn declare(
        engine: &H,
        plan: PublisherPlan,
        eid: u32,
        filter: Option<FilterId>,
        refused: impl Fn(&'static str) -> AdvancedPublisherError,
    ) -> Result<(PublisherBlock, Self), AdvancedPublisherError> {
        let cache = plan.cache().map(CacheStore::new);
        let adv_keyexpr = plan.adv_keyexpr(eid);
        // From here on what stands is held, so a refusal below retracts it as the drop does.
        let mut entities = Self {
            engine: engine.clone(),
            token: None,
            beacon: None,
            beacon_engine: None,
            queryable: None,
        };
        if let Some(store) = &cache {
            entities.queryable = Some(
                declare_cache_queryable(engine, &adv_keyexpr, store)
                    .map_err(|_| refused("cache queryable"))?,
            );
        }
        // The plan admitted a gate only beside a cache, whose queryable stands by now. The engine
        // lets the gate go with the filter or the queryable, so nothing here retracts it.
        #[cfg(feature = "link-history-gate")]
        if let (Some(wait_ms), Some(filter), Some(cache)) =
            (plan.link_history(), filter, entities.queryable)
        {
            engine
                .gate_write_filter_links(filter, cache, wait_ms)
                .map_err(AdvancedPublisherError::LinkGate)?;
        }
        #[cfg(not(feature = "link-history-gate"))]
        let _ = filter;
        if plan.detection() {
            entities.token = Some(
                engine
                    .declare_entity_on_wire(
                        &adv_keyexpr,
                        WireKey::literal(),
                        None,
                        ListenerAsk::token(()),
                    )
                    .map(|declared| declared.id)
                    .map_err(|_| refused("liveliness token"))?,
            );
        }
        let block = plan.into_block(eid, cache);
        let beacon_engine = Arc::new(engine.clone());
        if let Some((period, tick)) = block.beacon_tick(&beacon_engine, send_beacon::<H>) {
            let period_ms = u64::try_from(period.as_millis()).unwrap_or(u64::MAX);
            entities.beacon = Ticker::start_on(engine.clone(), period_ms, Tick::Shared(tick)).ok();
            entities.beacon_engine = Some(beacon_engine);
        }
        Ok((block, entities))
    }
}

impl<H: EngineHolder> Drop for PublisherEntities<H> {
    fn drop(&mut self) {
        if let Some(token) = self.token.take() {
            self.engine.undeclare_entity(token);
        }
        drop(self.beacon.take());
        drop(self.beacon_engine.take());
        if let Some(queryable) = self.queryable.take() {
            self.engine.undeclare_entity(queryable);
        }
    }
}

/// The cache's queryable on `keyexpr`, answering out of `store`. INCOMPLETE, which is upstream's
/// default and the only honest answer a bounded ring can give, and kept in a row for history
/// caches where the engine keeps any. Every reply names the queryable, as the reference library's
/// cache answers through the queryable it declared (`zenoh-ext/src/advanced_cache.rs` @
/// `.declare_queryable(&queryable_key_expr)`).
fn declare_cache_queryable<H>(
    engine: &H,
    keyexpr: &str,
    store: &CacheStore,
) -> Result<EntityRow, wz_capi_port::Refusal>
where
    H: EngineHolder,
    H::Target: SessionApi<Callbacks = PortCallbacks>,
{
    // One handler for the queryable, kept in its row: a reply goes out on the query's own face, by
    // the row of the call. The engine is reached weakly: the queryable lives in it, and a strong
    // hold would keep it standing through its own declaration.
    let answer = store.answering(TimeGrammar(wz_session_core::time_range::core_float));
    let reach = H::downgrade(engine);
    let sink = QueryableSink::shared(
        move |query: &QueryRef<'_>, row: QueryRow, queryable: wz_capi_port::QblId| {
            // An engine that is gone answers nothing.
            if let Some(engine) = H::upgrade(&reach) {
                // The "now" of the query's `_time` range, by the clock the samples are stamped by.
                let now = engine.wall_ntp64().unwrap_or_else(wall_clock_ntp64);
                let _ =
                    wz_capi_port::answer_as(&*engine, row, query.keyexpr, queryable, &mut |out| {
                        answer(now, query, out)
                    });
            }
        },
    );
    engine
        .declare_entity_on_wire(
            keyexpr,
            WireKey::literal(),
            None,
            ListenerAsk::queryable(Locality::Any, false, true, sink),
        )
        .map(|declared| declared.id)
}

/// Send one beacon on its literal key, with no publisher of its own: whether every link took it. A
/// failure is not fatal: the next period sends it again.
fn send_beacon<H>(engine: &H, keyexpr: &str, payload: &[u8], sporadic: bool) -> bool
where
    H: EngineHolder,
{
    engine
        .publish_on_wire_all(
            keyexpr,
            &WireKey::literal(),
            payload,
            &heartbeat_publish_options(sporadic),
        )
        .is_ok()
}

#[cfg(all(test, feature = "engine-host"))]
mod tests;
