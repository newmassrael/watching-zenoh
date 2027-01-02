// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Whether `wz_session_core::link::SessionRuntime` declares `wrap_actions` in this build, as the
//! cfg `wz_wrap_actions` the MCU profile's binding (`src/session_runtime.rs`) reads.
//!
//! The session core takes the item away under its `session-slot`, which this crate's
//! `session-slot` turns on but another crate of the graph can turn on too: Cargo unifies the
//! session core's features across the graph, so a feature of this crate cannot say whether the
//! item is declared. The session core's build script says it (`links = "wz_session_core"`), and
//! Cargo hands what it says to this direct dependent as `DEP_WZ_SESSION_CORE_WRAP_ACTIONS`;
//! without the session core in the build the variable is absent and the cfg off.
//!
//! The other way round, it states which of its own features an item an engine implements or
//! writes is under ([`IMPLEMENTED_ITEMS`]): a method of `faces::FaceSession`, an item of
//! `faces::WireParts`, a field of `transport::state::TransportState`; and whether
//! `udp_link::DatagramSocket` declares `Waits`, the heap form's alone (`alloc` without
//! `session-slot`), under the key `heap_waits`; and whether `transport::state::PumpPlace` carries
//! the word a placed link counts its promises of room in (`promises`), under the key
//! `room_promises`. An engine's or a shell's own features cannot say
//! it for the same reason, since any crate of the graph can turn this crate's on; a direct
//! dependent reads each as `DEP_WZ_RUNTIME_COOP_<KEY>` (`1` declared, `0` not).

const WRAP_ACTIONS: &str = "DEP_WZ_SESSION_CORE_WRAP_ACTIONS";

/// Whether a link's transmit ring leaves a batch a window filled for the batches behind it, as
/// the session core's build script says it (its `wz_link_parks`): read as the cfg of the same
/// name, under which a stream link leaves such a batch in its ring and writes what the ring
/// published in one write of its stream. A build whose rings leave nothing for later carries none
/// of that code; this crate's tests carry it in every build.
const LINK_PARKS: &str = "DEP_WZ_SESSION_CORE_LINK_PARKS";

/// Whether a link's ring is offered a record it may have no room for, as the session core's build
/// script says it (its `wz_ring_offers`): read as the cfg of the same name, under which a link answers
/// such an offer.
const RING_OFFERS: &str = "DEP_WZ_SESSION_CORE_RING_OFFERS";

/// Whether a send waits in its call for the room its link refused a batch, as the session core's
/// build script says it (its `wz_batches_wait`): read as the cfg of the same name, under which a link
/// waits so.
const BATCHES_WAIT: &str = "DEP_WZ_SESSION_CORE_BATCHES_WAIT";

/// Whether batches of several priorities share a link's transmit ring, as the session core's build
/// script says it (its `wz_bands_share_ring`): read as the cfg of the same name, under which a
/// link answers whether a frame waits in its ring behind a batch still being written.
const BANDS_SHARE_RING: &str = "DEP_WZ_SESSION_CORE_BANDS_SHARE_RING";

/// Whether a session leaves a Request its link has no room to answer unread, as the session core's
/// build script says it (its `wz_requests_stay`): read as the cfg of the same name, under which the
/// session's step keeps the unit it stopped in and waits for its link's room.
const REQUESTS_STAY: &str = "DEP_WZ_SESSION_CORE_REQUESTS_STAY";

/// Whether a link's transmit ring keeps more than one record in this build
/// (`wz_session_core::tx_ring::RING_RECORDS`): read as the cfg `wz_many_records`, which only
/// the tests of a write of several records ask.
const MANY_RECORDS: &str = "DEP_WZ_SESSION_CORE_MANY_RECORDS";

/// Whether reads of a session may lead and follow each other, as the session core's build script says
/// it (its `carries-concurrent-reads`): read as the cfg `wz_readers_wait`, under which a walk may
/// tell its link that its reader waits on the link's socket next (`session_drive::WalkedBy`). In
/// every other build no reader says so, and a link carries none of what it would answer; this
/// crate's tests carry it in every build.
const CONCURRENT_READS: &str = "DEP_WZ_SESSION_CORE_CONCURRENT_READS";

/// Whether a link's session keeps the transport counters, as the session core's build script says it
/// (its `transport-stats`): with `lifetime-counts` it is the cfg `wz_link_stats`, under which the
/// totals of a session's links sum them too. Any crate of the graph can have them kept, so no feature
/// here says it.
const TRANSPORT_STATS: &str = "DEP_WZ_SESSION_CORE_TRANSPORT_STATS";

/// Whether a session asks the peer of a link it closes what it read, as the session core's build
/// script says it (its `wz_close_asks`): with `close-tells-peers` it is read as the cfg of the same
/// name, which only the tests of a link that was asked through ask.
const CLOSE_ASKS: &str = "DEP_WZ_SESSION_CORE_CLOSE_ASKS";

/// The features of this crate an item an engine implements or writes is under, and the metadata
/// key each is stated as.
const IMPLEMENTED_ITEMS: [(&str, &str); 3] = [
    // `FaceSession::message_reading`, `WireParts::Count` and `MessageCount::reading`.
    ("CARGO_FEATURE_RESOURCE_SNAPSHOT", "resource_snapshot"),
    // `TransportState::peer_links`.
    ("CARGO_FEATURE_TRANSPORT_MULTILINK", "transport_multilink"),
    // `TransportState::shm`.
    ("CARGO_FEATURE_TRANSPORT_SHM", "transport_shm"),
];

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    let set = |feature: &str| std::env::var_os(feature).is_some();
    for (feature, key) in IMPLEMENTED_ITEMS {
        println!("cargo:{key}={}", u8::from(set(feature)));
    }
    let heap_waits = set("CARGO_FEATURE_ALLOC") && !set("CARGO_FEATURE_SESSION_SLOT");
    println!("cargo:heap_waits={}", u8::from(heap_waits));
    // A group's datagrams leave by a link of the stack's, of the heap form alone
    // (`group_transport::GroupSocket::open_link`).
    println!("cargo:rustc-check-cfg=cfg(wz_group_links)");
    if heap_waits && set("CARGO_FEATURE_GROUP") {
        println!("cargo:rustc-cfg=wz_group_links");
    }
    // Whether a send of a datagram link waits for its socket's room as long as its sender may
    // (`StreamFlow::sent_with_room`): over a host's sockets, which answer a send at once and say
    // when they have room, over a stack that names `sends-wait`, and in every build whose groups
    // have links.
    println!("cargo:rustc-check-cfg=cfg(wz_sends_wait)");
    if set("CARGO_CFG_UNIX")
        || set("CARGO_CFG_WINDOWS")
        || set("CARGO_FEATURE_SENDS_WAIT")
        || (heap_waits && set("CARGO_FEATURE_GROUP"))
    {
        println!("cargo:rustc-cfg=wz_sends_wait");
    }
    // `MessageCount::stats`, which an engine that places links writes where this says so
    // (`link_stats`).
    println!("cargo:rustc-check-cfg=cfg(wz_link_stats)");
    println!("cargo:rerun-if-env-changed={TRANSPORT_STATS}");
    let link_stats = set("CARGO_FEATURE_LIFETIME_COUNTS")
        && std::env::var(TRANSPORT_STATS).is_ok_and(|kept| kept == "1");
    if link_stats {
        println!("cargo:rustc-cfg=wz_link_stats");
    }
    println!("cargo:link_stats={}", u8::from(link_stats));
    // A stream link's promise of room (`room-promises`) is the heap form's alone. Its count lies
    // in a word of the row that holds the link (`TransportState::place_wire`'s `PumpPlace`), so
    // a dependent that places links reads whether to lend one as the key `room_promises`.
    println!("cargo:rustc-check-cfg=cfg(wz_room_promises)");
    let room_promises = heap_waits && set("CARGO_FEATURE_ROOM_PROMISES");
    if room_promises {
        println!("cargo:rustc-cfg=wz_room_promises");
    }
    println!("cargo:room_promises={}", u8::from(room_promises));
    // A link whose own layer keeps a timer no input wakes its owner for: a QUIC connection's on
    // the heap form, and a DTLS socket's handshake on either form. Its owner bounds its wait by it.
    println!("cargo:rustc-check-cfg=cfg(wz_link_steps)");
    // A dependent whose reader asks a link for it reads it as the key `link_steps`.
    let link_steps = (set("CARGO_FEATURE_QUIC") && !set("CARGO_FEATURE_SESSION_SLOT"))
        || set("CARGO_FEATURE_DTLS");
    if link_steps {
        println!("cargo:rustc-cfg=wz_link_steps");
    }
    println!("cargo:link_steps={}", u8::from(link_steps));
    // Whether a link may be left owing its stack the rest of what it was handed: a stream's record
    // of it (`keeps-rest`), and a program's transport (`app-link`), whose writes take what they
    // take. Without either every frame is written whole in the call that sends it, so nothing
    // counts, tells or waits for a write owed. A dependent reads it as the key `link_owes`.
    println!("cargo:rustc-check-cfg=cfg(wz_link_owes)");
    let link_owes = set("CARGO_FEATURE_KEEPS_REST") || set("CARGO_FEATURE_APP_LINK");
    if link_owes {
        println!("cargo:rustc-cfg=wz_link_owes");
    }
    println!("cargo:link_owes={}", u8::from(link_owes));
    // Whether the closes of a session's links are drained by turns its caller waits between
    // (`faces::drain_closes`): where a session takes faces, and where its engine asks it.
    println!("cargo:rustc-check-cfg=cfg(wz_closes_by_turns)");
    if set("CARGO_FEATURE_LISTEN")
        || set("CARGO_FEATURE_GROUP")
        || set("CARGO_FEATURE_CLOSES_BY_TURNS")
    {
        println!("cargo:rustc-cfg=wz_closes_by_turns");
    }
    // Whether a datagram link's close waits for its socket's room as a stream's does: where a datagram
    // answered sent may be kept for that room, by the link or by its session.
    println!("cargo:rustc-check-cfg=cfg(wz_datagram_close_waits)");
    if link_owes || set("CARGO_FEATURE_FRAGMENT_PACING") {
        println!("cargo:rustc-cfg=wz_datagram_close_waits");
    }
    // Whether a link reads what is left of its session's close as a send waits in it
    // (`wz_session_core::close_time`): where each write ends in its call, on a target with the
    // atomics the word is written by. A dependent that places links lends the word where the key
    // `close_time` says so.
    println!("cargo:rustc-check-cfg=cfg(wz_close_time)");
    let atomics = std::env::var("CARGO_CFG_TARGET_HAS_ATOMIC").unwrap_or_default();
    let has = |width: &str| atomics.split(',').any(|had| had == width);
    let close_time = !set("CARGO_FEATURE_KEEPS_REST") && has("32") && has("ptr");
    if close_time {
        println!("cargo:rustc-cfg=wz_close_time");
    }
    println!("cargo:close_time={}", u8::from(close_time));
    // Whether a send may wait for room inside its link: where each write ends in its call, and in
    // a session of the dial role's face alone, whose link waits for it
    // (`SessionRuntime::LINKS_WAIT_FOR_ROOM`). Any other session waits with its links let go of.
    println!("cargo:rustc-check-cfg=cfg(wz_waits_in_call)");
    let many_faces = set("CARGO_FEATURE_LISTEN") || set("CARGO_FEATURE_GROUP");
    if !set("CARGO_FEATURE_KEEPS_REST") || !many_faces {
        println!("cargo:rustc-cfg=wz_waits_in_call");
    }
    println!("cargo:rustc-check-cfg=cfg(wz_wrap_actions)");
    println!("cargo:rerun-if-env-changed={WRAP_ACTIONS}");
    if std::env::var(WRAP_ACTIONS).is_ok_and(|declared| declared == "1") {
        println!("cargo:rustc-cfg=wz_wrap_actions");
    }
    println!("cargo:rustc-check-cfg=cfg(wz_link_parks)");
    println!("cargo:rerun-if-env-changed={LINK_PARKS}");
    if std::env::var(LINK_PARKS).is_ok_and(|parks| parks == "1") {
        println!("cargo:rustc-cfg=wz_link_parks");
    }
    println!("cargo:rustc-check-cfg=cfg(wz_ring_offers)");
    println!("cargo:rerun-if-env-changed={RING_OFFERS}");
    if std::env::var(RING_OFFERS).is_ok_and(|offers| offers == "1") {
        println!("cargo:rustc-cfg=wz_ring_offers");
    }
    println!("cargo:rustc-check-cfg=cfg(wz_batches_wait)");
    println!("cargo:rerun-if-env-changed={BATCHES_WAIT}");
    if std::env::var(BATCHES_WAIT).is_ok_and(|waits| waits == "1") {
        println!("cargo:rustc-cfg=wz_batches_wait");
    }
    println!("cargo:rustc-check-cfg=cfg(wz_bands_share_ring)");
    println!("cargo:rerun-if-env-changed={BANDS_SHARE_RING}");
    if std::env::var(BANDS_SHARE_RING).is_ok_and(|share| share == "1") {
        println!("cargo:rustc-cfg=wz_bands_share_ring");
    }
    println!("cargo:rustc-check-cfg=cfg(wz_requests_stay)");
    println!("cargo:rerun-if-env-changed={REQUESTS_STAY}");
    if std::env::var(REQUESTS_STAY).is_ok_and(|stay| stay == "1") {
        println!("cargo:rustc-cfg=wz_requests_stay");
    }
    println!("cargo:rustc-check-cfg=cfg(wz_readers_wait)");
    println!("cargo:rerun-if-env-changed={CONCURRENT_READS}");
    if std::env::var(CONCURRENT_READS).is_ok_and(|reads| reads == "1") {
        println!("cargo:rustc-cfg=wz_readers_wait");
    }
    println!("cargo:rustc-check-cfg=cfg(wz_many_records)");
    println!("cargo:rerun-if-env-changed={MANY_RECORDS}");
    if std::env::var(MANY_RECORDS).is_ok_and(|many| many == "1") {
        println!("cargo:rustc-cfg=wz_many_records");
    }
    println!("cargo:rustc-check-cfg=cfg(wz_close_asks)");
    println!("cargo:rerun-if-env-changed={CLOSE_ASKS}");
    if set("CARGO_FEATURE_CLOSE_TELLS_PEERS")
        && std::env::var(CLOSE_ASKS).is_ok_and(|asks| asks == "1")
    {
        println!("cargo:rustc-cfg=wz_close_asks");
    }
}
