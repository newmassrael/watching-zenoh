// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The parts of a session's image, each by its offset from the block's first byte and the pages it
//! lies on: what a reading of the pages a process wrote of the image (`/proc/<pid>/pagemap`) names
//! its rows by (`docs/size/steps/listener-face-at-open.md`, section 8). Four levels: the image's
//! head, the engine's fields, the fields of its state and those of the engine's half, then the
//! transport's. A part's bytes run to the next part of its level, its padding included. Fields a
//! test build alone has are named so, as they move what follows them. A measurement, read with
//! `--ignored --nocapture`: it asserts only that each part lies inside its level. The arena follows
//! the head and the application's rows the arena ([`block_parts`]), and `tests::arena_host` prints
//! the arena's rows by page.

use super::*;
use core::mem::{offset_of, size_of};
use std::vec::Vec;

type Links = crate::tests::HostLinks;
type Clock = wz_runtime_posix::host::Clock;
type Abi = wz_capi_port::PortCallbacks;
type Engine = Session<Links, Clock, Abi>;
type State = EngineState<Links, Clock, Abi>;
type Half = EngineHalf<Links, Clock, Abi>;
type Transport = TransportState<Links, Clock, Abi>;
type Own = StateLayout<FaceRec<Clock, Links, Abi>, Abi>;

/// The bytes of a page, as `/proc/<pid>/pagemap` counts them.
const PAGE: usize = 4096;

/// The fields of the engine and of its half a test build alone has.
const TEST_ONLY: [&str; 14] = [
    "sites",
    "takes",
    "reach",
    "test_pool",
    "let_go_runs",
    "verdict_writes",
    "due_readings",
    "services",
    "clock_reads",
    "link_polls",
    "links_let_go",
    "filter_rows",
    "plan_links",
    "group_places_made",
];

/// The parts of the block of a session whose open lays its tables out in it by a plan of `reserved`
/// bytes, as `image::take_with_arena` lays them: the head's
/// bytes, where the arena starts, where it ends, from which the application's rows start within a
/// page (`AfterArena`), and the block's bytes, the keys' blocks past those rows.
pub(crate) fn block_parts(reserved: usize) -> [usize; 4] {
    let block = image_block_layout::<Links, Clock, Abi>(reserved, &SessionLimits::BUILD)
        .expect("the block lies within the address space")
        .size();
    let head = size_of::<crate::image::ImageHead<Own, Engine>>();
    let arena_at = Engine::arena_at();
    [head, arena_at, arena_at + reserved, block]
}

/// A part of a session's image: the level it is a field of, its name, and where it starts and ends
/// from the block's first byte.
pub(crate) struct ImagePart {
    pub(crate) level: &'static str,
    pub(crate) name: &'static str,
    pub(crate) from: usize,
    pub(crate) to: usize,
}

/// Add to `laid` the parts of one level, which starts `start` bytes into the image and is `bytes`
/// long, each at its offset into the level, in the order they lie.
fn lay_level(
    laid: &mut Vec<ImagePart>,
    level: &'static str,
    start: usize,
    bytes: usize,
    mut parts: Vec<(&'static str, usize)>,
) {
    parts.sort_by_key(|(_, at)| *at);
    for (index, (name, at)) in parts.iter().enumerate() {
        let end = parts.get(index + 1).map_or(bytes, |(_, next)| *next);
        assert!(
            *at <= end && end <= bytes,
            "{level}.{name} lies inside its level"
        );
        laid.push(ImagePart {
            level,
            name,
            from: start + at,
            to: start + end,
        });
    }
}

/// The image of a session over the host's links, by part. Read with `--ignored --nocapture`.
#[test]
#[ignore = "a measurement: prints the parts of a session's image by offset and page"]
fn print_the_parts_of_a_sessions_image() {
    let (state_at, engine_at, bytes) = crate::image::parts_of::<Own, Engine>();
    std::println!(
        "image head: {bytes} B, {} pages; its state at {state_at}, {} B; its engine at {engine_at}, {} B",
        bytes.div_ceil(PAGE),
        size_of::<Own>(),
        size_of::<Engine>(),
    );
    for part in parts_of_the_image() {
        let only = if TEST_ONLY.contains(&part.name) {
            " (test build only)"
        } else {
            ""
        };
        std::println!(
            "image-part: {}.{} at {} bytes {} pages {}-{}{only}",
            part.level,
            part.name,
            part.from,
            part.to - part.from,
            part.from / PAGE,
            part.to.saturating_sub(1) / PAGE,
        );
    }
}

/// The parts of a session's image over the host's links, level by level. A level that is a field of
/// another is both: its own parts follow it.
pub(crate) fn parts_of_the_image() -> Vec<ImagePart> {
    let (state_at, engine_at, bytes) = crate::image::parts_of::<Own, Engine>();
    let mut laid = Vec::new();
    lay_level(
        &mut laid,
        "image",
        0,
        bytes,
        std::vec![("count", 0), ("state", state_at), ("engine", engine_at)],
    );
    let mut engine = Vec::new();
    engine.push(("state", offset_of!(Engine, state)));
    #[cfg(feature = "router")]
    engine.push(("router", offset_of!(Engine, router)));
    #[cfg(feature = "router")]
    engine.push(("gated_faces", offset_of!(Engine, gated_faces)));
    engine.push(("direct", offset_of!(Engine, direct)));
    #[cfg(any(feature = "listen", feature = "group"))]
    engine.push(("epoch_us", offset_of!(Engine, epoch_us)));
    #[cfg(any(wz_face_places, wz_send_lock))]
    engine.push(("put_takes", offset_of!(Engine, put_takes)));
    #[cfg(feature = "threads")]
    engine.push(("reader_wake", offset_of!(Engine, reader_wake)));
    #[cfg(wz_tx_coalesce)]
    engine.push(("readers_waiting", offset_of!(Engine, readers_waiting)));
    #[cfg(all(wz_one_lock, any(feature = "listen", feature = "group")))]
    engine.push(("ways", offset_of!(Engine, ways)));
    #[cfg(wz_prepared_puts)]
    engine.push(("prepared", offset_of!(Engine, prepared)));
    engine.push(("settings", offset_of!(Engine, settings)));
    #[cfg(any(feature = "listen", feature = "group"))]
    engine.push(("due", offset_of!(Engine, due)));
    #[cfg(all(test, feature = "std"))]
    engine.push(("sites", offset_of!(Engine, sites)));
    engine.push((
        "wait_before_drop_us",
        offset_of!(Engine, wait_before_drop_us),
    ));
    #[cfg(all(feature = "push", wz_links_lent))]
    engine.push(("rx_shares", offset_of!(Engine, rx_shares)));
    #[cfg(not(wz_links_wait))]
    engine.push(("chain_senders", offset_of!(Engine, chain_senders)));
    #[cfg(feature = "interceptors")]
    engine.push(("ingress", offset_of!(Engine, ingress)));
    #[cfg(feature = "sample-verdict")]
    engine.push(("sample_judge", offset_of!(Engine, sample_judge)));
    engine.push(("sending_on", offset_of!(Engine, sending_on)));
    #[cfg(all(wz_session_turns, feature = "session-counts"))]
    engine.push(("kept_out", offset_of!(Engine, kept_out)));
    #[cfg(all(
        feature = "threads",
        feature = "push",
        feature = "tx-held-wait",
        not(wz_session_turns)
    ))]
    engine.push(("declares_run", offset_of!(Engine, declares_run)));
    #[cfg(wz_send_lock)]
    engine.push(("send_lock", offset_of!(Engine, send_lock)));
    #[cfg(all(wz_one_lock, any(feature = "listen", feature = "group")))]
    engine.push(("handed", offset_of!(Engine, handed)));
    engine.push(("program_drive", offset_of!(Engine, program_drive)));
    engine.push(("seat", offset_of!(Engine, seat)));
    #[cfg(wz_plans)]
    engine.push(("plans", offset_of!(Engine, plans)));
    #[cfg(wz_leaders)]
    engine.push(("returned", offset_of!(Engine, returned)));
    #[cfg(any(
        feature = "udp-listen",
        all(wz_leaders, any(feature = "listen", feature = "group"))
    ))]
    engine.push(("waits_moved", offset_of!(Engine, waits_moved)));
    #[cfg(all(feature = "listen", wz_links_lent))]
    engine.push(("buffer_awaited", offset_of!(Engine, buffer_awaited)));
    #[cfg(any(feature = "listen", feature = "group"))]
    engine.push(("quiet", offset_of!(Engine, quiet)));
    #[cfg(wz_leaders)]
    engine.push(("claim_room", offset_of!(Engine, claim_room)));
    #[cfg(wz_owners)]
    engine.push(("owners", offset_of!(Engine, owners)));
    #[cfg(wz_path_tasks)]
    engine.push(("paths", offset_of!(Engine, paths)));
    #[cfg(all(wz_one_lock, any(feature = "listen", feature = "group")))]
    engine.push(("handed_limits", offset_of!(Engine, handed_limits)));
    #[cfg(feature = "transport-stats")]
    engine.push(("unsent_drops", offset_of!(Engine, unsent_drops)));
    #[cfg(wz_owes_answers)]
    engine.push(("answers_owed", offset_of!(Engine, answers_owed)));
    #[cfg(wz_owes_answers)]
    engine.push(("records_kept", offset_of!(Engine, records_kept)));
    #[cfg(wz_owes_answers)]
    engine.push(("owed_wait_us", offset_of!(Engine, owed_wait_us)));
    #[cfg(feature = "node-clock")]
    engine.push(("node_clock", offset_of!(Engine, node_clock)));
    #[cfg(feature = "ticker")]
    engine.push(("next_local", offset_of!(Engine, next_local)));
    #[cfg(feature = "threads")]
    engine.push(("reader", offset_of!(Engine, reader)));
    #[cfg(feature = "threads")]
    engine.push(("reader_run", offset_of!(Engine, reader_run)));
    engine.push(("deliveries", offset_of!(Engine, deliveries)));
    #[cfg(wz_pushes_apart)]
    engine.push(("published", offset_of!(Engine, published)));
    #[cfg(all(wz_push_runs, not(wz_pushes_apart)))]
    engine.push(("rows_moved", offset_of!(Engine, rows_moved)));
    #[cfg(feature = "gossip")]
    engine.push(("gateways", offset_of!(Engine, gateways)));
    #[cfg(test)]
    engine.push(("takes", offset_of!(Engine, takes)));
    #[cfg(any(feature = "engine-rows", test))]
    engine.push(("reach", offset_of!(Engine, reach)));
    #[cfg(wz_transmit_hold)]
    engine.push(("transmit_holder", offset_of!(Engine, transmit_holder)));
    engine.push(("rooms", offset_of!(Engine, rooms)));
    engine.push(("held_back_puts", offset_of!(Engine, held_back_puts)));
    #[cfg(feature = "publish-target")]
    engine.push(("unreached_puts", offset_of!(Engine, unreached_puts)));
    #[cfg(feature = "query")]
    engine.push(("unasked_gets", offset_of!(Engine, unasked_gets)));
    #[cfg(feature = "link-history-gate")]
    engine.push(("gated_once", offset_of!(Engine, gated_once)));
    engine.push(("releases", offset_of!(Engine, releases)));
    #[cfg(feature = "queryable")]
    engine.push(("plane", offset_of!(Engine, plane)));
    #[cfg(feature = "connectivity")]
    engine.push(("faces", offset_of!(Engine, faces)));
    #[cfg(any(
        feature = "remote-declaration-watch",
        feature = "declarations-synced-event"
    ))]
    engine.push(("decl_watches", offset_of!(Engine, decl_watches)));
    #[cfg(all(test, wz_owners))]
    engine.push(("test_pool", offset_of!(Engine, test_pool)));
    engine.push(("longest_key", offset_of!(Engine, longest_key)));
    engine.push(("arena_bytes", offset_of!(Engine, arena_bytes)));
    #[cfg(feature = "memory-rows")]
    engine.push(("plan_again", offset_of!(Engine, plan_again)));
    engine.push(("verdicts", offset_of!(Engine, verdicts)));
    #[cfg(feature = "threads")]
    engine.push(("changed", offset_of!(Engine, changed)));
    engine.push(("lock", offset_of!(Engine, lock)));
    #[cfg(feature = "threads")]
    engine.push(("reader_ended", offset_of!(Engine, reader_ended)));
    #[cfg(all(feature = "threads", feature = "read-team"))]
    engine.push(("start_state", offset_of!(Engine, start_state)));
    #[cfg(all(feature = "threads", feature = "read-team"))]
    engine.push(("start_told", offset_of!(Engine, start_told)));
    #[cfg(feature = "task-attributes")]
    engine.push(("read_attributes", offset_of!(Engine, read_attributes)));
    #[cfg(feature = "task-deadlines")]
    engine.push(("read_timing", offset_of!(Engine, read_timing)));
    #[cfg(feature = "task-deadlines")]
    engine.push(("stop_state", offset_of!(Engine, stop_state)));
    #[cfg(feature = "group")]
    engine.push(("joins_groups", offset_of!(Engine, joins_groups)));
    #[cfg(any(feature = "listen", feature = "group"))]
    engine.push(("idle_wait_ms", offset_of!(Engine, idle_wait_ms)));
    #[cfg(any(wz_window_waits, wz_lane_finds_lost))]
    engine.push(("waits_written", offset_of!(Engine, waits_written)));
    #[cfg(wz_peer_puts_go_on)]
    engine.push(("drops_told", offset_of!(Engine, drops_told)));
    #[cfg(wz_answers_unsent)]
    engine.push(("refuses_unlinked", offset_of!(Engine, refuses_unlinked)));
    #[cfg(feature = "group")]
    engine.push(("groups_joined", offset_of!(Engine, groups_joined)));
    #[cfg(feature = "group")]
    engine.push(("groups_rest_owed", offset_of!(Engine, groups_rest_owed)));
    engine.push(("batching", offset_of!(Engine, batching)));
    #[cfg(feature = "liveliness-to-self")]
    engine.push(("hears_own", offset_of!(Engine, hears_own)));
    engine.push(("held_drop", offset_of!(Engine, held_drop)));
    #[cfg(feature = "push")]
    engine.push(("droppable", offset_of!(Engine, droppable)));
    #[cfg(wz_drops_whole)]
    engine.push(("drops_whole", offset_of!(Engine, drops_whole)));
    #[cfg(feature = "local-subscriber")]
    engine.push(("local_subscribers", offset_of!(Engine, local_subscribers)));
    #[cfg(all(feature = "push", feature = "local-subscriber"))]
    #[cfg(feature = "local-queryable")]
    engine.push(("local_queryables", offset_of!(Engine, local_queryables)));
    #[cfg(feature = "interest-answer")]
    engine.push((
        "answers_link_interests",
        offset_of!(Engine, answers_link_interests),
    ));
    #[cfg(any(feature = "interest-answer", feature = "group"))]
    engine.push((
        "answers_current_once",
        offset_of!(Engine, answers_current_once),
    ));
    #[cfg(all(feature = "queryable", feature = "node-clock"))]
    engine.push(("stamps_replies", offset_of!(Engine, stamps_replies)));
    #[cfg(any(feature = "query", feature = "queryable"))]
    engine.push(("reply_keys", offset_of!(Engine, reply_keys)));
    #[cfg(any(feature = "query", feature = "queryable"))]
    engine.push(("wire_dialect", offset_of!(Engine, wire_dialect)));
    #[cfg(feature = "query")]
    engine.push(("query_form", offset_of!(Engine, query_form)));
    #[cfg(all(wz_one_lock, any(feature = "listen", feature = "group")))]
    engine.push(("owed", offset_of!(Engine, owed)));
    #[cfg(wz_leaders)]
    engine.push(("sole_reader", offset_of!(Engine, sole_reader)));
    #[cfg(all(
        wz_leaders,
        feature = "read-team",
        any(feature = "listen", feature = "group")
    ))]
    engine.push(("followers", offset_of!(Engine, followers)));
    engine.push(("zid", offset_of!(Engine, zid)));
    engine.push(("standing", offset_of!(Engine, standing)));
    engine.push(("closing", offset_of!(Engine, closing)));
    engine.push(("dial_opened", offset_of!(Engine, dial_opened)));
    #[cfg(wz_joins_apart)]
    engine.push(("owes_parts", offset_of!(Engine, owes_parts)));
    #[cfg(all(wz_send_lock, not(wz_in_place)))]
    engine.push(("send_told", offset_of!(Engine, send_told)));
    #[cfg(all(feature = "threads", feature = "udp-listen"))]
    engine.push(("sort_told", offset_of!(Engine, sort_told)));
    #[cfg(all(feature = "threads", feature = "udp-listen"))]
    engine.push(("walk_at", offset_of!(Engine, walk_at)));
    engine.push(("links_held", offset_of!(Engine, links_held)));
    #[cfg(feature = "held-close")]
    engine.push(("close_call", offset_of!(Engine, close_call)));
    #[cfg(feature = "held-close")]
    engine.push(("close_until_ms", offset_of!(Engine, close_until_ms)));
    lay_level(&mut laid, "engine", engine_at, size_of::<Engine>(), engine);
    let mut place = std::boxed::Box::<Engine>::new_uninit();
    let at = NonNull::from(&mut *place).cast::<Engine>();
    // SAFETY: the box is the place of an engine, aligned for one; nothing is read or written.
    let state = unsafe { Engine::state_place(at) }.as_ptr() as usize - at.as_ptr() as usize;
    let state_start = engine_at + state;
    let mut parts = Vec::new();
    parts.push(("engine", offset_of!(State, engine)));
    parts.push(("faces", offset_of!(State, faces)));
    parts.push(("app", offset_of!(State, app)));
    parts.push(("departed", offset_of!(State, departed)));
    parts.push(("watchers", offset_of!(State, watchers)));
    parts.push(("decl_watches", offset_of!(State, decl_watches)));
    parts.push(("delivery", offset_of!(State, delivery)));
    parts.push(("entities", offset_of!(State, entities)));
    parts.push(("keys", offset_of!(State, keys)));
    parts.push(("local_requests", offset_of!(State, local_requests)));
    parts.push(("matching", offset_of!(State, matching)));
    parts.push(("replay_pacing", offset_of!(State, replay_pacing)));
    parts.push(("plane", offset_of!(State, plane)));
    parts.push(("holds", offset_of!(State, holds)));
    lay_level(
        &mut laid,
        "engine.state",
        state_start,
        size_of::<State>(),
        parts,
    );
    let half_start = state_start + offset_of!(State, engine);
    let mut half = Vec::new();
    half.push(("clock", offset_of!(Half, clock)));
    half.push(("session_time", offset_of!(Half, session_time)));
    half.push(("ledger", offset_of!(Half, ledger)));
    half.push(("ended_by", offset_of!(Half, ended_by)));
    half.push(("config", offset_of!(Half, config)));
    half.push(("limits", offset_of!(Half, limits)));
    #[cfg(feature = "group")]
    half.push(("group_redial_ms", offset_of!(Half, group_redial_ms)));
    #[cfg(feature = "routing-namespace")]
    half.push(("namespace", offset_of!(Half, namespace)));
    #[cfg(feature = "router")]
    half.push(("router_keys", offset_of!(Half, router_keys)));
    half.push(("policy", offset_of!(Half, policy)));
    #[cfg(feature = "key-set-closed")]
    half.push(("key_set", offset_of!(Half, key_set)));
    #[cfg(feature = "entity-link-rules")]
    half.push(("peer_table", offset_of!(Half, peer_table)));
    #[cfg(feature = "open-plan")]
    half.push(("aggregation", offset_of!(Half, aggregation)));
    half.push(("released", offset_of!(Half, released)));
    #[cfg(all(wz_leaders, wz_close_waits_place))]
    half.push(("walk_led", offset_of!(Half, walk_led)));
    half.push(("links_so_far", offset_of!(Half, links_so_far)));
    #[cfg(feature = "link-history-gate")]
    half.push(("history_gates", offset_of!(Half, history_gates)));
    #[cfg(all(feature = "push", not(wz_prepared_puts)))]
    half.push(("plans_at", offset_of!(Half, plans_at)));
    half.push(("verdicts_at", offset_of!(Half, verdicts_at)));
    #[cfg(any(feature = "listen", feature = "group"))]
    half.push(("due_at", offset_of!(Half, due_at)));
    #[cfg(all(test, feature = "std"))]
    half.push(("let_go_runs", offset_of!(Half, let_go_runs)));
    #[cfg(all(test, feature = "std"))]
    half.push(("verdict_writes", offset_of!(Half, verdict_writes)));
    #[cfg(feature = "listen")]
    half.push(("besides", offset_of!(Half, besides)));
    #[cfg(feature = "paced-window")]
    half.push(("paced_wake", offset_of!(Half, paced_wake)));
    #[cfg(all(test, any(feature = "listen", feature = "group")))]
    half.push(("due_readings", offset_of!(Half, due_readings)));
    #[cfg(test)]
    half.push(("services", offset_of!(Half, services)));
    #[cfg(test)]
    half.push(("clock_reads", offset_of!(Half, clock_reads)));
    #[cfg(test)]
    half.push(("link_polls", offset_of!(Half, link_polls)));
    #[cfg(test)]
    half.push(("links_let_go", offset_of!(Half, links_let_go)));
    #[cfg(test)]
    half.push(("filter_rows", offset_of!(Half, filter_rows)));
    #[cfg(all(test, feature = "std"))]
    half.push(("plan_links", offset_of!(Half, plan_links)));
    #[cfg(all(
        test,
        feature = "std",
        feature = "group",
        feature = "app-transport",
        not(feature = "threads")
    ))]
    half.push(("group_places_made", offset_of!(Half, group_places_made)));
    #[cfg(all(
        feature = "threads",
        any(feature = "quic", all(feature = "listen", feature = "serial-host"))
    ))]
    half.push(("port_wake", offset_of!(Half, port_wake)));
    #[cfg(any(feature = "time-base", feature = "threads"))]
    half.push(("wake", offset_of!(Half, wake)));
    half.push(("local", offset_of!(Half, local)));
    #[cfg(feature = "group")]
    half.push(("groups", offset_of!(Half, groups)));
    half.push(("transport", offset_of!(Half, transport)));
    half.push(("rooms", offset_of!(Half, rooms)));
    half.push(("entropy", offset_of!(Half, entropy)));
    #[cfg(all(feature = "transport-stats", feature = "admin-space"))]
    half.push(("face_stats", offset_of!(Half, face_stats)));
    #[cfg(feature = "session-counts")]
    half.push(("links_lost", offset_of!(Half, links_lost)));
    #[cfg(any(feature = "session-counts", feature = "transport-stats"))]
    half.push(("received_dropped", offset_of!(Half, received_dropped)));
    #[cfg(feature = "session-counts")]
    {
        half.push(("unread_key_dropped", offset_of!(Half, unread_key_dropped)));
        half.push(("frames_missed", offset_of!(Half, frames_missed)));
        half.push(("frames_refused", offset_of!(Half, frames_refused)));
    }
    #[cfg(all(feature = "session-counts", feature = "link-loss-detail"))]
    half.push(("declared_links_lost", offset_of!(Half, declared_links_lost)));
    #[cfg(all(feature = "session-close-ingress", feature = "router"))]
    half.push(("other_nodes", offset_of!(Half, other_nodes)));
    #[cfg(feature = "ticker")]
    half.push(("tickers", offset_of!(Half, tickers)));
    half.push(("face_chains", offset_of!(Half, face_chains)));
    #[cfg(feature = "gossip")]
    half.push(("gossip", offset_of!(Half, gossip)));
    #[cfg(feature = "router")]
    half.push(("router_tick_us", offset_of!(Half, router_tick_us)));
    #[cfg(feature = "router")]
    half.push(("hushed", offset_of!(Half, hushed)));
    #[cfg(feature = "router")]
    half.push(("role_ahead", offset_of!(Half, role_ahead)));
    #[cfg(feature = "router")]
    half.push(("routed_matches", offset_of!(Half, routed_matches)));
    #[cfg(feature = "scout-answer")]
    half.push(("scout_answer", offset_of!(Half, scout_answer)));
    #[cfg(feature = "lookup-walk")]
    half.push(("lookup", offset_of!(Half, lookup)));
    half.push(("lives", offset_of!(Half, lives)));
    half.push(("standing", offset_of!(Half, standing)));
    lay_level(
        &mut laid,
        "engine.state.engine",
        half_start,
        size_of::<Half>(),
        half,
    );
    lay_level(
        &mut laid,
        "engine.state.engine.transport",
        half_start + offset_of!(Half, transport),
        size_of::<Transport>(),
        std::vec![
            ("links", offset_of!(Transport, links)),
            ("endpoints", offset_of!(Transport, endpoints)),
            ("wire_zid", offset_of!(Transport, wire_zid)),
            ("router", offset_of!(Transport, router)),
        ],
    );
    laid
}

/// What an open writes of the image past what lies ahead of the registry is one run, the registry its
/// first part. The run follows what is ahead of it where that ends on the block's first page, and else
/// starts a page, whatever it comes to: the open writes no page for the bytes between. The CONTROL is
/// the state, which starts inside a page, past the block's count. Turned red by a field laid ahead of
/// the registry the count of the bytes to its page does not read, or by a page left where the first
/// holds both.
#[cfg(all(wz_rows_apart, not(wz_rows_late)))]
#[test]
fn the_registry_starts_a_page_of_the_block_or_shares_the_first() {
    let (state_at, _, _) = crate::image::parts_of::<Own, Engine>();
    assert_ne!(state_at % PAGE, 0, "CONTROL");
    let registry_at = state_at + Own::REGISTRY_AT;
    type Places = StatePlaces<FaceRec<Clock, Links, Abi>, Abi>;
    let ahead = state_at + Own::PLACES_AT + size_of::<Places>();
    if ahead <= PAGE {
        assert!(registry_at <= PAGE, "at {registry_at} past {ahead}");
    } else {
        assert_eq!(registry_at % PAGE, 0, "at {registry_at} of the block");
    }
}

/// An open that commits its block in parts commits every page up to the first run that waits, so the
/// registry follows what lies ahead of it with nothing between but what aligns it, wherever that ends.
/// Turned red by bytes left between the two, which the open would commit and nothing write.
#[cfg(all(wz_rows_apart, wz_rows_late))]
#[test]
fn the_registry_follows_what_lies_ahead_where_the_block_is_committed_in_parts() {
    let (state_at, _, _) = crate::image::parts_of::<Own, Engine>();
    type Places = StatePlaces<FaceRec<Clock, Links, Abi>, Abi>;
    let ahead = Own::PLACES_AT + size_of::<Places>();
    let between = Own::REGISTRY_AT - ahead;
    assert!(
        between < core::mem::align_of::<Own>(),
        "{between} bytes between, from {} of the block",
        state_at + ahead
    );
}

/// What an open writes whole ahead of the registry lies on the block's first page, the planes of the
/// state's places last: the places of the faces' rooms, which it leaves unwritten, lie past them.
/// Turned red by a field the open writes declared after those, or by fields that no longer leave the
/// planes the page.
#[cfg(wz_rows_apart)]
#[test]
fn what_an_open_writes_ahead_of_the_registry_lies_on_the_first_page() {
    let (state_at, _, _) = crate::image::parts_of::<Own, Engine>();
    type Places = StatePlaces<FaceRec<Clock, Links, Abi>, Abi>;
    let ends = state_at + Own::PLACES_AT + Places::WRITTEN;
    assert!(ends <= PAGE, "the planes end {ends} bytes into the block");
}

/// The engine's own tables keep their heads alone among the fields an open writes, whatever their
/// rows come to: their rows are the arena's (`table_rows`). The one set of faces a put held back for
/// an answer stands on is no table of rows: a bit for each face the build holds, counted apart. Turned
/// red by a table that holds its rows again, or by one more pointer than its rows take.
#[cfg(wz_rows_apart)]
#[test]
fn the_engines_own_tables_keep_their_heads_alone() {
    let heads: &[(&str, usize)] = &[
        #[cfg(wz_owes_answers)]
        ("answers owed", size_of::<owed::OwedAnswers>()),
        #[cfg(feature = "ticker")]
        ("tickers", size_of::<Tickers>()),
        #[cfg(feature = "replay-cache")]
        ("answered", {
            #[cfg(wz_owes_answers)]
            let set = size_of::<answered::PutFaces>();
            #[cfg(not(wz_owes_answers))]
            let set = 0;
            size_of::<answered::Answered<Abi>>() - set
        }),
        #[cfg(wz_plans)]
        ("plans", size_of::<plan::PlanRoom>()),
        #[cfg(wz_prepared_puts)]
        ("prepared puts", size_of::<PreparedPuts>()),
    ];
    for &(name, bytes) in heads {
        std::println!("engine-table: {name} {bytes}");
        assert!(bytes <= 160, "{name} takes {bytes} bytes of the engine");
    }
}

/// The tables of a row for each write filter, whose rows the open does not write, end the engine one
/// right after another, so no field the open writes lies past the first of them: only the engine's
/// padding does. Turned red by a field declared after or between them.
#[test]
fn the_tables_of_the_write_filters_end_the_engine() {
    let tables = [
        (offset_of!(Engine, verdicts), size_of::<Verdicts>()),
        #[cfg(all(wz_one_lock, any(feature = "listen", feature = "group")))]
        (offset_of!(Engine, ways), size_of::<Ways>()),
        #[cfg(wz_prepared_puts)]
        (offset_of!(Engine, prepared), size_of::<PreparedPuts>()),
    ];
    let ends = tables
        .iter()
        .skip(1)
        .map(|(at, _)| *at)
        .chain([size_of::<Engine>()]);
    for ((at, bytes), next) in tables.iter().zip(ends) {
        assert!(
            next - (at + bytes) < core::mem::align_of::<Engine>(),
            "{} bytes lie between the table at {at} and what follows it at {next}",
            next - (at + bytes),
        );
    }
}
