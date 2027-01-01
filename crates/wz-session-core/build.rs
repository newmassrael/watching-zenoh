// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The one statement of which builds hold the staged handshake extension chains, as the cfg
//! `wz_ext_chains` every use reads. The rule and its tests are `src/ext_chains_cfg.rs`.
//!
//! It also states which items of `link::SessionRuntime` this build declares, as the metadata
//! keys of `links = "wz_session_core"`: a crate that implements the trait reads them as
//! `DEP_WZ_SESSION_CORE_<KEY>` (`1` declared, `0` not) and binds the items on what they say.
//! A feature of the implementing crate cannot say it: Cargo unifies this crate's features across
//! the graph, so any crate in it can turn on what declares the items. Whether this build answers a
//! peer's Interest (`interest-answer`) is stated the same way, as `interest_answer`, and whether
//! it keeps the Interest's row (`interest-future`), as `interest_future`, for an engine that
//! compiles its own half of the answer beside this crate's. Whether it was built for a zenoh
//! preset (`limits-zenoh`) is stated as `limits_zenoh`, which a C ABI crate's conformance
//! statement reads, and whether it serves the pico ABI alone as `limits_pico`, beside the cfg
//! `wz_limits_pico` the generated limits read.

// `wz_script_alone` is no build's: `scripts/lib/leg_forms.py` compiles this script with it, by rustc
// and without the build dependencies, to ask which cfgs a form sets. Only what needs a build
// dependency, and states no cfg, stands under its absence.
#![allow(unexpected_cfgs)]

#[path = "src/ext_chains_cfg.rs"]
mod ext_chains_cfg;

#[path = "src/profile_rows.rs"]
mod profile_rows;

#[path = "src/stated_names.rs"]
mod stated_names;

/// The policies and the limits the build has, as the crate reads them.
const DECLARATIONS: [&str; 3] = [
    include_str!("src/policy_generated.rs"),
    include_str!("src/caps_generated.rs"),
    include_str!("src/limits_generated.rs"),
];

fn on(feature: &str) -> bool {
    std::env::var_os(feature).is_some()
}

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=src/ext_chains_cfg.rs");
    for name in stated_names::declared(&DECLARATIONS) {
        println!("cargo:rerun-if-env-changed={name}");
    }
    let unread = stated_names::undeclared(
        std::env::vars_os().map(|(name, _)| name.to_string_lossy().into_owned()),
        &DECLARATIONS,
    );
    assert!(
        unread.is_empty(),
        "the environment states {}, which no policy or limit of this build is stated by: \
         deploy/wz-config.toml declares the names",
        unread.join(", ")
    );
    println!("cargo:rustc-check-cfg=cfg(wz_ext_chains)");
    let build = ext_chains_cfg::ExtChainFeatures {
        fixed_storage: on("CARGO_FEATURE_SESSION_FIXED_STORAGE"),
        tx_lend_only: on("CARGO_FEATURE_TX_LEND_ONLY"),
        unicast_accept: on("CARGO_FEATURE_SESSION_UNICAST_ACCEPT"),
        qos: on("CARGO_FEATURE_TRANSPORT_QOS"),
        extshm: on("CARGO_FEATURE_SESSION_EXTSHM"),
        extauth: on("CARGO_FEATURE_SESSION_EXTAUTH"),
        multilink: on("CARGO_FEATURE_TRANSPORT_MULTILINK"),
        lowlatency: on("CARGO_FEATURE_TRANSPORT_LOWLATENCY"),
        extcompression: on("CARGO_FEATURE_SESSION_EXTCOMPRESSION"),
        init_body: on("CARGO_FEATURE_CODEC_INIT_BODY"),
        open_body: on("CARGO_FEATURE_CODEC_OPEN_BODY"),
    };
    if build.holds_chains() {
        println!("cargo:rustc-cfg=wz_ext_chains");
    }

    // `SessionRuntime::EntropyDraw` and `SessionRuntime::ActionsHandle`, declared in
    // `src/link.rs` under the cfg this states.
    let session_unicast = on("CARGO_FEATURE_SESSION_UNICAST");
    let unicast_runtime_items = on("CARGO_FEATURE_STORAGE_PROFILE") && session_unicast;
    // `WrapsActions`: absent under `session-slot`, where a slot hands the
    // handle out and no runtime makes one of a bundle by value.
    let wrap_actions =
        on("CARGO_FEATURE_ALLOC") && session_unicast && !on("CARGO_FEATURE_SESSION_SLOT");
    // The one statement of both facts: this crate's own declarations read them as cfgs, and an
    // implementing crate as metadata, so the two cannot disagree.
    println!("cargo:rustc-check-cfg=cfg(wz_unicast_runtime_items)");
    println!("cargo:rustc-check-cfg=cfg(wz_wrap_actions)");
    if unicast_runtime_items {
        println!("cargo:rustc-cfg=wz_unicast_runtime_items");
    }
    if wrap_actions {
        println!("cargo:rustc-cfg=wz_wrap_actions");
    }
    println!(
        "cargo:unicast_runtime_items={}",
        u8::from(unicast_runtime_items)
    );
    println!("cargo:wrap_actions={}", u8::from(wrap_actions));
    println!(
        "cargo:interest_answer={}",
        u8::from(on("CARGO_FEATURE_INTEREST_ANSWER"))
    );
    println!(
        "cargo:interest_future={}",
        u8::from(on("CARGO_FEATURE_INTEREST_FUTURE"))
    );
    // Whether this build answers the lifecycle verbs as a query (`lifecycle_query`, the condition
    // of its module), which a router routes where the core answers them.
    let lifecycle_query = on("CARGO_FEATURE_STORAGE_PROFILE")
        && on("CARGO_FEATURE_SESSION_UNICAST")
        && on("CARGO_FEATURE_SESSION_CLOSE_INGRESS")
        && on("CARGO_FEATURE_ALLOC");
    println!("cargo:session_close_ingress={}", u8::from(lifecycle_query));
    // Whether the scheme of the link of QUIC datagrams is a tag of the grammar
    // (`link-quic-datagram`), for a dependent whose match of the tags names each.
    println!(
        "cargo:quic_datagram={}",
        u8::from(on("CARGO_FEATURE_LINK_QUIC_DATAGRAM"))
    );
    // Whether the scheme of the DTLS link is a tag of the grammar (`link-dtls`), likewise.
    println!("cargo:dtls={}", u8::from(on("CARGO_FEATURE_LINK_DTLS")));
    // Whether a link's session keeps the transport counters (`transport-stats`), for a dependent
    // that sums them past the link's life.
    println!(
        "cargo:transport_stats={}",
        u8::from(on("CARGO_FEATURE_TRANSPORT_STATS"))
    );
    // Whether reads of a session may lead and follow each other (`carries-concurrent-reads`), for a
    // dependent whose links answer such a reader otherwise than a program's step.
    println!(
        "cargo:concurrent_reads={}",
        u8::from(on("CARGO_FEATURE_CARRIES_CONCURRENT_READS"))
    );
    // Which default the limits that a zenoh preset takes upstream's value of were compiled with
    // (`limits-zenoh`, `caps_generated.rs`), for a C ABI crate's conformance statement.
    println!(
        "cargo:limits_zenoh={}",
        u8::from(on("CARGO_FEATURE_LIMITS_ZENOH"))
    );
    // The same for the limits zenoh-pico bounds itself: a core that serves the pico ABI and no
    // other holds them at that bound, as its Kconfig defaults to it. In a graph that serves another
    // original's ABI too, the one core keeps the declared defaults, which hold both.
    println!("cargo:rustc-check-cfg=cfg(wz_limits_pico)");
    let pico_alone = on("CARGO_FEATURE_ORIGINAL_ZENOH_PICO")
        && !on("CARGO_FEATURE_ORIGINAL_ZENOH_C")
        && !on("CARGO_FEATURE_ORIGINAL_ZENOH");
    if pico_alone {
        println!("cargo:rustc-cfg=wz_limits_pico");
    }
    println!("cargo:limits_pico={}", u8::from(pico_alone));

    // Whether an open may leave rows it reserved for their first use to commit: the far blocks of a key
    // arena (`key_arena::KeySpace::leave_far`) and the rows the peers share past those kept for each
    // (`peer_tables::leave_peer_pools`) on Windows in every build, which charges a page to the
    // system's commit limit as it is committed and not as it is written, so a block committed whole
    // would charge every session for rows it may never take; elsewhere with `commit-rows`, which on
    // every host governs the rows of the application's tables past their guaranteed counts too. A test
    // build whose host's pages fault until they are committed (`--cfg wz_commit_faults`,
    // `wz-host-sync`) leaves what Windows does.
    println!("cargo:rustc-check-cfg=cfg(wz_rows_late)");
    if on("CARGO_FEATURE_COMMIT_ROWS")
        || on("CARGO_CFG_WINDOWS")
        || on("CARGO_CFG_WZ_COMMIT_FAULTS")
    {
        println!("cargo:rustc-cfg=wz_rows_late");
    }

    // Whether this build admits what a frame walk reads (`drive::decide_admitted`): a build that
    // reads a Frame, on the heap or in a session slot. The condition of that admission and of every
    // session action only it calls, stated once, so that a build without it (an acceptor image
    // built without the frame codec) compiles none of them instead of actions nothing calls.
    println!("cargo:rustc-check-cfg=cfg(wz_frame_admission)");
    let frame_admission = on("CARGO_FEATURE_CODEC_FRAME")
        && (on("CARGO_FEATURE_ALLOC") || on("CARGO_FEATURE_SESSION_SLOT"));
    if frame_admission {
        println!("cargo:rustc-cfg=wz_frame_admission");
    }

    // Whether this build can hold an establishment answer for a replay
    // (`SessionLinkActions::held_answer`): one that writes the acceptor's InitAck or the
    // initiator's OpenSyn, the two answers held, on either send profile. The condition of the
    // hold, of its release and of the replay that sends it again, stated once, so that a build
    // that writes neither compiles no hold that nothing fills and no replay of it.
    println!("cargo:rustc-check-cfg=cfg(wz_held_answer)");
    let held_answer = (on("CARGO_FEATURE_CODEC_INIT_BODY")
        && on("CARGO_FEATURE_SESSION_UNICAST_ACCEPT"))
        || (on("CARGO_FEATURE_CODEC_OPEN_BODY") && on("CARGO_FEATURE_SESSION_UNICAST_OPEN"));
    if held_answer {
        println!("cargo:rustc-cfg=wz_held_answer");
    }

    // Whether an acceptor answers a node by the statement made for it
    // (`HandshakeFacts::answer_node`): a build of `link-settings` that records an InitSyn, or
    // restores one from its cookie. The condition of the word a link keeps of that node's pace,
    // stated once, so that a build that is never told a node's name keeps no word of it.
    println!("cargo:rustc-check-cfg=cfg(wz_answers_node)");
    let answers_node = on("CARGO_FEATURE_LINK_SETTINGS")
        && on("CARGO_FEATURE_SESSION_UNICAST_ACCEPT")
        && (on("CARGO_FEATURE_CODEC_INIT_BODY") || on("CARGO_FEATURE_ACCEPT_COOKIE"));
    if answers_node {
        println!("cargo:rustc-cfg=wz_answers_node");
    }

    // Whether a record lent where its frame lies (`driver_loop::InPlaceRecord`) holds a record and
    // answers its kind: a build that reads a Push, a Request or a Response off the wire, or a
    // control record. The condition of the record's field, stated once for the planes
    // that take a record by its kind.
    println!("cargo:rustc-check-cfg=cfg(wz_lent_records)");
    let lent_records = on("CARGO_FEATURE_CODEC_PUSH")
        || on("CARGO_FEATURE_CODEC_REQUEST")
        || on("CARGO_FEATURE_CODEC_RESPONSE")
        || (on("CARGO_FEATURE_CODEC_FRAME")
            && (on("CARGO_FEATURE_RX_CONTROL")
                || (on("CARGO_FEATURE_CODEC_RESPONSE_FINAL") && on("CARGO_FEATURE_RX_RESPONSE"))));
    if lent_records {
        println!("cargo:rustc-cfg=wz_lent_records");
    }

    // Whether a lent Push keeps the bytes of its extensions and body as they arrived
    // (`network_message::PushRead::tail`), so that a router relays them without making the Push
    // whole: a heap build that reads a Push off a unicast link. A build that only lends
    // (`rx-lent-only`, the C library) hands no record on past its own delivery and keeps none.
    println!("cargo:rustc-check-cfg=cfg(wz_relay_wire)");
    let relay_wire = on("CARGO_FEATURE_ALLOC")
        && on("CARGO_FEATURE_CODEC_FRAME")
        && on("CARGO_FEATURE_CODEC_PUSH")
        && on("CARGO_FEATURE_RX_PUSH")
        && on("CARGO_FEATURE_SESSION_UNICAST")
        && !on("CARGO_FEATURE_RX_LENT_ONLY");
    if relay_wire {
        println!("cargo:rustc-cfg=wz_relay_wire");
    }

    // Whether a Request whose body is a Put or a Del is handed to the subscribers
    // (`network_message::Publication::Request`): a build that reads such a body and reads a Push
    // off the wire, whose delivery the publication goes through, and that hands its subscribers a
    // Put or a Del (`pubsub-put`, `pubsub-delete`), the condition of that delivery's
    // `Publication`: a build that hands neither has nothing to lend such a body to.
    println!("cargo:rustc-check-cfg=cfg(wz_request_publication)");
    let request_publication = on("CARGO_FEATURE_CODEC_REQUEST")
        && on("CARGO_FEATURE_RX_REQUEST")
        && on("CARGO_FEATURE_REQUEST_PUT_DEL")
        && on("CARGO_FEATURE_CODEC_PUSH")
        && on("CARGO_FEATURE_RX_PUSH")
        && on("CARGO_FEATURE_STORAGE_PROFILE")
        && (on("CARGO_FEATURE_PUBSUB_PUT") || on("CARGO_FEATURE_PUBSUB_DELETE"));
    if request_publication {
        println!("cargo:rustc-cfg=wz_request_publication");
    }

    // Whether a walk may hand a Query as what it asks (`query::RequestAsk`), its view let go of
    // (`driver_loop::EventSink::takes_asks`): a build that walks a frame's records where they lie
    // and reads a Query among them.
    println!("cargo:rustc-check-cfg=cfg(wz_asked_requests)");
    let asked_requests = on("CARGO_FEATURE_CODEC_FRAME")
        && on("CARGO_FEATURE_CODEC_REQUEST")
        && on("CARGO_FEATURE_RX_REQUEST")
        && on("CARGO_FEATURE_REQUEST_QUERY")
        && on("CARGO_FEATURE_STORAGE_PROFILE")
        && (on("CARGO_FEATURE_SESSION_UNICAST")
            || (on("CARGO_FEATURE_SESSION_MULTICAST")
                && on("CARGO_FEATURE_CODEC_JOIN")
                && on("CARGO_FEATURE_CODEC_CLOSE")));
    if asked_requests {
        println!("cargo:rustc-cfg=wz_asked_requests");
    }

    // Whether a link holds a Request its session has no room to answer (`answer_place`): a session
    // of the slot profile, which neither waits for room nor keeps a reply, and answers queries. Said
    // to the engine that reads the link too, which holds the unit the Request lies in.
    println!("cargo:rustc-check-cfg=cfg(wz_requests_stay)");
    let requests_stay = asked_requests
        && session_unicast
        && on("CARGO_FEATURE_SESSION_SLOT")
        && on("CARGO_FEATURE_RX_IN_PLACE")
        && on("CARGO_FEATURE_QUERY_QUERYABLE")
        && on("CARGO_FEATURE_CODEC_RESPONSE")
        && on("CARGO_FEATURE_CODEC_RESPONSE_FINAL");
    if requests_stay {
        println!("cargo:rustc-cfg=wz_requests_stay");
    }
    println!("cargo:requests_stay={}", u8::from(requests_stay));

    // Whether such a walk leaves a peer's reply, and the end of its replies, beside a Query
    // (`reply::ReplyAsk`): the room is one for either, so a build that answers no query has none.
    println!("cargo:rustc-check-cfg=cfg(wz_asked_replies)");
    if asked_requests
        && on("CARGO_FEATURE_CODEC_RESPONSE")
        && on("CARGO_FEATURE_CODEC_RESPONSE_FINAL")
        && on("CARGO_FEATURE_RX_RESPONSE")
    {
        println!("cargo:rustc-cfg=wz_asked_replies");
    }

    // Whether a delivery of this build reads the source info of a body lent where its frame lies
    // (`network_message::LentBody`): a publication's and a reply's do, each under the feature its
    // record says it by. A body of any other build keeps none.
    println!("cargo:rustc-check-cfg=cfg(wz_lent_source_info)");
    if (on("CARGO_FEATURE_PUBSUB_SOURCE_INFO")
        && (on("CARGO_FEATURE_PUBSUB_PUT") || on("CARGO_FEATURE_PUBSUB_DELETE")))
        || (on("CARGO_FEATURE_CODEC_RESPONSE") && on("CARGO_FEATURE_REPLY_SOURCE_INFO"))
    {
        println!("cargo:rustc-cfg=wz_lent_source_info");
    }

    // Whether this build reads a group's Frame (`multicast_rx`, `group_step`): the condition of
    // that arm, which the crate-private record walk it lends a group's records through reads as
    // this cfg, so that a group build missing one of these codecs compiles neither instead of a
    // walk nothing calls. The public modules state the same features by name in `lib.rs`, so that
    // a refused import of their items names the feature it lacks.
    println!("cargo:rustc-check-cfg=cfg(wz_group_frames)");
    let group_frames = on("CARGO_FEATURE_SESSION_MULTICAST")
        && on("CARGO_FEATURE_CODEC_JOIN")
        && on("CARGO_FEATURE_CODEC_FRAME")
        && on("CARGO_FEATURE_CODEC_CLOSE")
        && on("CARGO_FEATURE_STORAGE_PROFILE");
    if group_frames {
        println!("cargo:rustc-cfg=wz_group_frames");
    }

    // Whether that arm counts the frames of a group's nodes it does not read
    // (`received-loss-count`): of a member's numbers its table read past, and of a node the table
    // turned away. The condition of what the table keeps for it.
    println!("cargo:rustc-check-cfg=cfg(wz_group_counts_loss)");
    if group_frames && on("CARGO_FEATURE_RECEIVED_LOSS_COUNT") {
        println!("cargo:rustc-cfg=wz_group_counts_loss");
    }

    // Whether a walk of a frame's records tells of a message it passes over unread
    // (`IterationEvent::Undecoded`): a build that says so in its log (`log`), or counts what it
    // received and let go of (`received-loss-count`, `transport-stats`). Any other has nobody to
    // tell.
    println!("cargo:rustc-check-cfg=cfg(wz_tells_undecoded)");
    if on("CARGO_FEATURE_LOG")
        || on("CARGO_FEATURE_RECEIVED_LOSS_COUNT")
        || on("CARGO_FEATURE_TRANSPORT_STATS")
    {
        println!("cargo:rustc-cfg=wz_tells_undecoded");
    }

    // Whether the build reads the part of a unit that came so far for what it answers
    // (`UnicastRx::hear_part`): it reads a link's units where the link holds them, and a get of its
    // may count its time from its last answer.
    println!("cargo:rustc-check-cfg=cfg(wz_hears_parts)");
    if on("CARGO_FEATURE_SESSION_UNICAST")
        && on("CARGO_FEATURE_RX_IN_PLACE")
        && on("CARGO_FEATURE_REPLY_LOSS_MARKS")
    {
        println!("cargo:rustc-cfg=wz_hears_parts");
    }

    // Whether the build reads what a group's members say for what it shows of the list of keys the
    // session names the group's keys by (`peer_list`): it reads a group's Frame, and the facts of a
    // record are read with an allocator alone.
    println!("cargo:rustc-check-cfg=cfg(wz_hears_lists)");
    if group_frames && on("CARGO_FEATURE_GROUP_KEY_FORM") && on("CARGO_FEATURE_ALLOC") {
        println!("cargo:rustc-cfg=wz_hears_lists");
    }

    // Whether a group keeps what a node declared before its JOIN was heard (`unmet`): a build that
    // reads a group's datagrams where its members' own buffers rejoin them, and whose liveliness
    // subscribers are told what a member declares and no more once it was missed. One with no
    // allocator drops it, as zenoh-pico does, and keeps no place for it.
    println!("cargo:rustc-check-cfg=cfg(wz_keeps_unmet)");
    if group_frames
        && on("CARGO_FEATURE_REASSEMBLY")
        && on("CARGO_FEATURE_ALLOC")
        && on("CARGO_FEATURE_LIVELINESS_SUBSCRIBER")
    {
        println!("cargo:rustc-cfg=wz_keeps_unmet");
    }

    // Whether the build walks a link's datagram and a group member's (`unit_walk`): the link's
    // receive and the group's kept walk, which then reach one walk body and one head read.
    println!("cargo:rustc-check-cfg=cfg(wz_group_walk)");
    if group_frames && on("CARGO_FEATURE_REASSEMBLY") && on("CARGO_FEATURE_SESSION_UNICAST") {
        println!("cargo:rustc-cfg=wz_group_walk");
    }

    // Whether the build sends data: a message body (a put, a query, a reply, a declaration, a
    // token) through a send place. Every item of that path reads this one cfg, so a feature added
    // to the set is added here alone: a set repeated at each item lost a member at one of them and
    // left a build that compiles the item without what it calls.
    println!("cargo:rustc-check-cfg=cfg(wz_data_send)");
    let data_send = [
        "CARGO_FEATURE_CODEC_PUSH",
        "CARGO_FEATURE_CODEC_REQUEST",
        "CARGO_FEATURE_CODEC_RESPONSE",
        "CARGO_FEATURE_CODEC_RESPONSE_FINAL",
        "CARGO_FEATURE_DECLARE_KEYEXPR",
        "CARGO_FEATURE_DECLARE_SUBSCRIBER",
        "CARGO_FEATURE_DECLARE_QUERYABLE",
        "CARGO_FEATURE_DECLARE_TOKEN",
        "CARGO_FEATURE_DECLARE_INTEREST",
        "CARGO_FEATURE_LIVELINESS_TOKEN",
    ]
    .iter()
    .any(|feature| on(feature));
    if data_send {
        println!("cargo:rustc-cfg=wz_data_send");
    }

    // Whether a session's owner may hold its data sends back behind a first message it owes the
    // peer (`SessionLinkActions::hold_sends`): the topology list, by which the peer judges what the
    // session forwards, and the tokens the session holds, by which the peer knows whose values it
    // reads, in a build that keeps what a peer was told.
    println!("cargo:rustc-check-cfg=cfg(wz_send_hold)");
    if data_send
        && unicast_runtime_items
        && (on("CARGO_FEATURE_CODEC_LINKSTATE")
            || (on("CARGO_FEATURE_LIVELINESS_TOKEN") && on("CARGO_FEATURE_TOLD_ROWS")))
    {
        println!("cargo:rustc-cfg=wz_send_hold");
    }

    // Whether a unicast session's send place gives up a frame its link let go for want of room, whose
    // message is then offered again within its wait or answered congested, rather than lose it
    // (`RouteGroup::gives_up`): over a host's sockets, whose datagram links answer so. Whether a send
    // place of the build gives one up at all: a group's does too.
    println!("cargo:rustc-check-cfg=cfg(wz_unicast_lets_go)");
    println!("cargo:rustc-check-cfg=cfg(wz_room_let_go)");
    let unicast_lets_go =
        (on("CARGO_CFG_UNIX") || on("CARGO_CFG_WINDOWS")) && unicast_runtime_items && data_send;
    if unicast_lets_go {
        println!("cargo:rustc-cfg=wz_unicast_lets_go");
    }
    if unicast_lets_go || on("CARGO_FEATURE_SESSION_MULTICAST") {
        println!("cargo:rustc-cfg=wz_room_let_go");
    }

    // Whether a sender may say several messages to a group in one window that is answered as one
    // (`SessionLinkActions::begin_told_window`): a build that batches and sends data to groups through
    // the bundle's own doors, whose senders ask for room once (`RoomAsk`).
    println!("cargo:rustc-check-cfg=cfg(wz_told_window)");
    if data_send
        && unicast_runtime_items
        && on("CARGO_FEATURE_TRANSPORT_BATCHING")
        && on("CARGO_FEATURE_SESSION_MULTICAST")
        && on("CARGO_FEATURE_ALLOC")
    {
        println!("cargo:rustc-cfg=wz_told_window");
    }

    // Whether a message to a group may leave in one datagram with the JOIN ahead of it
    // (`SessionLinkActions::lay_join_of_list`): a build whose sessions name a group's keys by a list,
    // the members of which have a node beside them open its transport anew.
    println!("cargo:rustc-check-cfg=cfg(wz_lays_ahead)");
    if data_send
        && on("CARGO_FEATURE_GROUP_KEY_FORM")
        && on("CARGO_FEATURE_CODEC_JOIN")
        && on("CARGO_FEATURE_STORAGE_PROFILE")
        && on("CARGO_FEATURE_SESSION_UNICAST")
        && on("CARGO_FEATURE_TRANSPORT_KEEPALIVE")
        && on("CARGO_FEATURE_ALLOC")
    {
        println!("cargo:rustc-cfg=wz_lays_ahead");
    }

    // Whether a link keeps its block-first messages for its room, one a priority
    // (`session_actions/first_waits.rs`): a build whose links take their buffers of their
    // pipeline, as upstream's do, and whose send places keep a chain for the sender that comes back
    // for it, as whoever offers such a message again does.
    println!("cargo:rustc-check-cfg=cfg(wz_first_waits)");
    if data_send
        && unicast_runtime_items
        && on("CARGO_FEATURE_LINK_PIPELINE")
        && on("CARGO_FEATURE_TX_KEPT_CHAIN")
        && !on("CARGO_FEATURE_TX_LEND_ONLY")
    {
        println!("cargo:rustc-cfg=wz_first_waits");
    }

    // Whether a send made under promised room goes on to its end
    // (`SessionLinkActions::promise_frames`): a chain longer than the link's ring is promised the
    // room of its first fragment, and its place keeps the rest for the sender that comes back for
    // it, which no other sender cuts.
    println!("cargo:rustc-check-cfg=cfg(wz_chain_to_end)");
    if on("CARGO_FEATURE_TX_KEPT_CHAIN")
        && on("CARGO_FEATURE_ROOM_PROMISES")
        && on("CARGO_FEATURE_TRANSPORT_FRAGMENTATION")
        && on("CARGO_FEATURE_CODEC_PUSH")
        && unicast_runtime_items
    {
        println!("cargo:rustc-cfg=wz_chain_to_end");
    }

    // Whether a session holds faces beside its dial, whose peers' rows lie in its pools: one that
    // accepts a link or joins a group. What each of its rows keeps a place for
    // (`session_tables::told::ROW_FACES`). A session of its dial alone may keep its peer's rows in
    // pools too, and keeps no place for a face it never holds.
    println!("cargo:rustc-check-cfg=cfg(wz_many_faces)");
    let many_faces = on("CARGO_FEATURE_PEER_ROW_POOLS")
        && (on("CARGO_FEATURE_SESSION_UNICAST_ACCEPT") || on("CARGO_FEATURE_SESSION_MULTICAST"));
    if many_faces {
        println!("cargo:rustc-cfg=wz_many_faces");
    }

    // Whether a link keeps a word its session's owner says of the sender of its messages: the name of
    // one that comes back for a chain, or, in a session of several links, what a droppable message has
    // left of its one wait (`SessionLinkActions::with_wait_left`).
    println!("cargo:rustc-check-cfg=cfg(wz_sender_word)");
    if on("CARGO_FEATURE_SESSION_UNICAST")
        && (on("CARGO_FEATURE_TX_KEPT_CHAIN") || (many_faces && on("CARGO_FEATURE_ALLOC")))
    {
        println!("cargo:rustc-cfg=wz_sender_word");
    }

    // Whether a session's owner may hold back the messages past one frame until its peer was told
    // the end of the declarations of a new link (`SessionLinkActions::hold_chains`): one that
    // keeps what a peer was told and tells some peer that end, and whose sends come back for what
    // found no room, the peers it tells the links of a session of several (`wz_many_faces`) or one
    // whose Interest it answers.
    println!("cargo:rustc-check-cfg=cfg(wz_chain_hold)");
    if data_send
        && unicast_runtime_items
        && on("CARGO_FEATURE_TX_KEPT_CHAIN")
        && on("CARGO_FEATURE_TOLD_ROWS")
        && on("CARGO_FEATURE_TRANSPORT_FRAGMENTATION")
        && (many_faces || on("CARGO_FEATURE_INTEREST_ANSWER"))
    {
        println!("cargo:rustc-cfg=wz_chain_hold");
    }

    // Whether a send made under promised room may be a message of the group its link sends to
    // (`FramesRoom::on_group`): a build whose links promise room, in one that sends to groups.
    println!("cargo:rustc-check-cfg=cfg(wz_group_promises)");
    if on("CARGO_FEATURE_ROOM_PROMISES")
        && on("CARGO_FEATURE_SESSION_MULTICAST")
        && on("CARGO_FEATURE_CODEC_PUSH")
        && on("CARGO_FEATURE_ALLOC")
    {
        println!("cargo:rustc-cfg=wz_group_promises");
    }

    // Whether a link's send place keeps a batch its link had no room to begin
    // (`send_place::SendPlace::offer_held`): a build whose link places write in lent slots, the
    // one way a link answers that it has no room for a frame yet (`BoxedLinkDriver::tx_offer`).
    // A place keeps one where a build carries a group's `multicast-send-hold` too
    // (`wz_place_keeps`; without it a group's send waits for its socket): the condition of the kept
    // batch's state and of every step that offers it again, stated once.
    //
    // Not the lend-only build, the pico preset's: zenoh-pico keeps no batch its link did not take.
    // Its sender writes the batch under the transmit lock until the stream took all of it, and a
    // stream that takes less fails the send (`src/link/link.c` @ `if (link_is_streamed && wb != n) {`);
    // a message that may not be dropped waits for that lock, and one that may is dropped
    // (`src/transport/common/tx.c` @
    // `ret = _z_transport_tx_mutex_lock(ztc, cong_ctrl == Z_CONGESTION_CONTROL_BLOCK);`). So a
    // sender there waits for the link's room before it writes, with nothing kept.
    //
    // Only a build with the unicast session's link bundle (`session_actions`, the condition of its
    // module): its drive is the one walk that offers a kept batch again
    // (`SessionLinkActions::offer_kept`, `carry_link_intents` before a Close), so a link half
    // outside it keeps no batch it would leave unoffered and hands each to wait in its link.
    println!("cargo:rustc-check-cfg=cfg(wz_link_keeps)");
    println!("cargo:rustc-check-cfg=cfg(wz_place_keeps)");
    let lend_only = on("CARGO_FEATURE_TX_LEND_ONLY");
    let link_keeps =
        on("CARGO_FEATURE_TRANSPORT_TX_LEND") && data_send && !lend_only && unicast_runtime_items;
    if link_keeps {
        println!("cargo:rustc-cfg=wz_link_keeps");
    }
    // A binding joins a group (`SessionLinkActions::join_group`) in a build whose links keep: no walk
    // offers a group's batch again, so its conduits keep none.
    println!("cargo:rustc-check-cfg=cfg(wz_group_keeps_none)");
    let joins = [
        "CARGO_FEATURE_SESSION_MULTICAST",
        "CARGO_FEATURE_CODEC_JOIN",
        "CARGO_FEATURE_STORAGE_PROFILE",
        "CARGO_FEATURE_TRANSPORT_KEEPALIVE",
    ];
    if link_keeps && joins.into_iter().all(on) {
        println!("cargo:rustc-cfg=wz_group_keeps_none");
    }
    if link_keeps || on("CARGO_FEATURE_CARRIES_MULTICAST_SEND_HOLD") {
        println!("cargo:rustc-cfg=wz_place_keeps");
    }
    let batching = on("CARGO_FEATURE_TRANSPORT_BATCHING");

    // Whether the drive's step tells a peer of a chain cut short once the link has room
    // (`send_place::SendPlace::tell_cut_end`): a build whose sends leave the rest of a frame to
    // their link and come back for a chain (`tx-kept-chain`). A send that ends in its call waits
    // for the room of each write, and tells the peer ahead of its next chain.
    //
    // It rides the walk that offers a place's kept batch (`wz_step_offers`).
    println!("cargo:rustc-check-cfg=cfg(wz_tells_cut)");
    println!("cargo:rustc-check-cfg=cfg(wz_step_offers)");
    let tells_cut = on("CARGO_FEATURE_TX_KEPT_CHAIN")
        && on("CARGO_FEATURE_TRANSPORT_FRAGMENTATION")
        && data_send
        && unicast_runtime_items;
    if tells_cut {
        println!("cargo:rustc-cfg=wz_tells_cut");
    }
    if tells_cut || link_keeps {
        println!("cargo:rustc-cfg=wz_step_offers");
    }

    // Whether a send place counts what the loss of a batch loses of the messages it was handed
    // (`send_place::BatchLoss`): told its link as lost (`link-loss-count`), and, of a group's batch
    // given up for want of room, charged as the transport's drops (`transport-stats`), which a
    // build that sends to no group gives up none of.
    println!("cargo:rustc-check-cfg=cfg(wz_place_loss)");
    if on("CARGO_FEATURE_LINK_LOSS_COUNT")
        || (on("CARGO_FEATURE_TRANSPORT_STATS") && on("CARGO_FEATURE_SESSION_MULTICAST"))
    {
        println!("cargo:rustc-cfg=wz_place_loss");
    }

    // Whether a link place writes a frame sent whole and hands it over in one call of its lender
    // (`send_place::BatchLend::send_whole`), recording nothing of its slot: a build whose link
    // places keep no batch (the lend-only build), so such a frame leaves in the call that wrote it,
    // and that routes each conduit to the one link its binding holds, so the link the room is asked
    // of is the link the frame leaves by. An aggregating build records the slot, which a conduit
    // routed to another link meanwhile finds by it.
    // A link's ring holds the session's batches alone (`tx_ring::RING_RECORDS`): the build lends
    // every frame and one conduit writes at a time, so the ring holds as many records as the
    // batches the build names for it (`LINK_TX_BATCHES`, read here as `caps` reads it). At one,
    // the batch the session writes is the one its link writes out.
    println!("cargo:rustc-check-cfg=cfg(wz_ring_of_batches)");
    println!("cargo:rerun-if-env-changed=WZ_LIMIT_LINK_TX_BATCHES");
    let link_batches = std::env::var("WZ_LIMIT_LINK_TX_BATCHES")
        .ok()
        .and_then(|batches| batches.trim().parse::<usize>().ok())
        .unwrap_or(1);
    let batch_ring = lend_only
        && on("CARGO_FEATURE_ALLOC")
        && !on("CARGO_FEATURE_SESSION_SLOT")
        && !on("CARGO_FEATURE_TRANSPORT_QOS")
        && !on("CARGO_FEATURE_LINK_PIPELINE");
    if batch_ring {
        println!("cargo:rustc-cfg=wz_ring_of_batches");
    }

    // Whether a link's send place writes its batch in a record of its link's ring
    // (`transport_tx::RingLend`): a build of one ring whose conduits each route to the binding's
    // one link, so the record a batch is written in is always that link's.
    let one_link =
        lend_only && data_send && !(on("CARGO_FEATURE_TRANSPORT_MULTILINK") && session_unicast);
    let ring_place = batch_ring && one_link;
    println!("cargo:rustc-check-cfg=cfg(wz_ring_place)");
    if ring_place {
        println!("cargo:rustc-cfg=wz_ring_place");
    }

    // Whether a batch a window filled is left in its link's ring for a later write
    // (`BatchLend::offer_parked`): a ring place whose ring holds more than one batch, so the
    // batches a window fills leave together, in one write of the stream, once the ring is full, the
    // window ends, or a frame that may not wait is handed over behind them.
    // Said to the runtime crates (`links`) too, whose stream links write what was left for later
    // in one gathered write only where something is; and whether a ring keeps more than one
    // record, which their tests of such a write ask.
    println!("cargo:rustc-check-cfg=cfg(wz_link_parks)");
    let link_parks = ring_place && link_batches > 1;
    if link_parks {
        println!("cargo:rustc-cfg=wz_link_parks");
    }
    println!("cargo:link_parks={}", u8::from(link_parks));

    // Whether a ring's record is offered to its link, the place's own still where the link has no
    // room for it (`BoxedLinkDriver::ring_offer`): a ring place of a build whose batches hold
    // messages answered as sent. Said to the runtime crates (`links`) too, whose links answer.
    println!("cargo:rustc-check-cfg=cfg(wz_ring_offers)");
    let ring_offers = ring_place && (batching || link_parks);
    if ring_offers {
        println!("cargo:rustc-cfg=wz_ring_offers");
    }
    println!("cargo:ring_offers={}", u8::from(ring_offers));

    // Whether a send waits in its call for the room its link refused a batch of messages answered as
    // sent (`BoxedLinkDriver::let_wait`). Said to the runtime crates (`links`) too, whose links
    // wait.
    println!("cargo:rustc-check-cfg=cfg(wz_batches_wait)");
    let batches_wait_in_call = data_send && batching;
    if batches_wait_in_call {
        println!("cargo:rustc-cfg=wz_batches_wait");
    }
    println!("cargo:batches_wait={}", u8::from(batches_wait_in_call));

    // Whether batches of several priorities are written in one ring of their link's, whose records
    // leave in the order they were lent: a batch a window holds open then stands before every frame
    // of a more urgent conduit lent after it, so a send that may not wait for that window asks
    // its link (`BoxedLinkDriver::tx_held_back`) and sends the batches in front
    // (`TxRoute::send_batches_before`). Said to the runtime crates (`links`) too, whose links answer.
    println!("cargo:rustc-check-cfg=cfg(wz_bands_share_ring)");
    let bands_share_ring = on("CARGO_FEATURE_TRANSPORT_TX_LEND")
        && on("CARGO_FEATURE_TRANSPORT_QOS")
        && on("CARGO_FEATURE_TRANSPORT_BATCHING")
        && data_send;
    if bands_share_ring {
        println!("cargo:rustc-cfg=wz_bands_share_ring");
    }
    println!("cargo:bands_share_ring={}", u8::from(bands_share_ring));
    println!(
        "cargo:many_records={}",
        u8::from(!(batch_ring && link_batches <= 1))
    );

    // Whether a put on a conduit at rest is laid into the one ring record its link lends and handed
    // over in the call that sends it (`session_actions::PUSHES_AT_REST`): a frame the link's send
    // place opens is written whole in that record and leaves from it, over links that each lend a
    // record of their ring. Never a behaviour a build names: it is what the send place does there.
    println!("cargo:rustc-check-cfg=cfg(wz_rest_puts)");
    if ring_place && unicast_runtime_items && on("CARGO_FEATURE_CODEC_PUSH") {
        println!("cargo:rustc-cfg=wz_rest_puts");
    }

    // A frame sent whole is written and handed over in one call of its lender, so a lent slot needs
    // no record that outlives the call. A ring's record is recorded with one store, so there a frame
    // is claimed as a batch is and the place has one way to send.
    println!("cargo:rustc-check-cfg=cfg(wz_whole_frames)");
    if one_link && !ring_place {
        println!("cargo:rustc-cfg=wz_whole_frames");
    }

    // Whether a sender hands its link a frame to wait behind what the link holds
    // (`transport_tx::Handover::Queued`): a handshake message, and a batch of a build whose link
    // keeps none of a place's; a link's ring takes both as records. A Close is the link's last write and a
    // KeepAlive overtakes, so a build with none of these has no such frame.
    println!("cargo:rustc-check-cfg=cfg(wz_hands_queued)");
    let handshake = (on("CARGO_FEATURE_CODEC_INIT_BODY") || on("CARGO_FEATURE_CODEC_OPEN_BODY"))
        && (on("CARGO_FEATURE_SESSION_UNICAST_OPEN") || on("CARGO_FEATURE_SESSION_UNICAST_ACCEPT"));
    // A group's place in a build whose links' places keep a refused batch keeps none
    // (`SendPlace::keeps_none`), and sends as one of a build whose places keep none.
    let batches_wait = data_send && (!link_keeps || on("CARGO_FEATURE_SESSION_MULTICAST"));
    if (handshake || batches_wait) && !ring_place {
        println!("cargo:rustc-cfg=wz_hands_queued");
    }

    // Whether a send place asks its link to take a batch only where it has room for it, the batch its
    // own still otherwise (`transport_tx::Handover::Offered`): one a place keeps, and one whose
    // messages were answered as sent. A ring's record is asked so by the door of its ring
    // (`BoxedLinkDriver::ring_offer`).
    println!("cargo:rustc-check-cfg=cfg(wz_link_offers)");
    if data_send && !ring_place && (link_keeps || batching) {
        println!("cargo:rustc-cfg=wz_link_offers");
    }

    // Whether a transport hands its link a frame beside a ring's records
    // (`transport_tx::TransportTx::emit_on_link`): the handshake's messages and the batches where
    // the link lends no ring, and a KeepAlive and a Close but where they are written in the ring's
    // record as every frame is (`transport_tx::TxRoute::send_unframed`), which a link that paces
    // its fragments or keeps a Close for its close does not.
    println!("cargo:rustc-check-cfg=cfg(wz_emits_bytes)");
    let ends_or_keeps = on("CARGO_FEATURE_CODEC_CLOSE") || on("CARGO_FEATURE_TRANSPORT_KEEPALIVE");
    let ends_in_records = ring_place
        && handshake
        && !on("CARGO_FEATURE_FRAGMENT_PACING")
        && !on("CARGO_FEATURE_CARRIES_CLOSE_TELLS_PEERS");
    if (session_unicast && ((ends_or_keeps && !ends_in_records) || (handshake && !ring_place)))
        || (data_send && !ring_place)
    {
        println!("cargo:rustc-cfg=wz_emits_bytes");
    }

    // Whether a session asks the peer of a link it closes what it read (`close_confirm`): one that
    // accepts links, says a Close at their ends, writes a query and reads its Final. The link half
    // keeps the question with the Close, so only a build whose links keep one asks
    // (`carries-close-tells-peers`). Said to the runtime crates (`links`) too, whose tests of a link
    // that was asked through are of such a build.
    println!("cargo:rustc-check-cfg=cfg(wz_close_asks)");
    let close_asks = unicast_runtime_items
        && data_send
        && on("CARGO_FEATURE_ALLOC")
        && on("CARGO_FEATURE_SESSION_UNICAST_ACCEPT")
        && on("CARGO_FEATURE_CARRIES_CLOSE_TELLS_PEERS")
        && on("CARGO_FEATURE_CODEC_CLOSE")
        && on("CARGO_FEATURE_CODEC_FRAME")
        && on("CARGO_FEATURE_REQUEST_QUERY")
        && on("CARGO_FEATURE_CODEC_RESPONSE_FINAL");
    if close_asks {
        println!("cargo:rustc-cfg=wz_close_asks");
    }
    println!("cargo:close_asks={}", u8::from(close_asks));

    // Whether a link counts the frames that carried what its session says of its own, apart from the
    // program's messages (`SessionLinkActions::carried_for_the_program`): in the bits a build with an
    // allocator keeps of the link's sync.
    println!("cargo:rustc-check-cfg=cfg(wz_counts_own_frames)");
    if unicast_runtime_items
        && data_send
        && on("CARGO_FEATURE_ALLOC")
        && on("CARGO_FEATURE_SESSION_UNICAST")
        && on("CARGO_FEATURE_STORAGE_PROFILE")
        && on("CARGO_FEATURE_CODEC_OPEN_BODY")
    {
        println!("cargo:rustc-cfg=wz_counts_own_frames");
    }

    // Whether the link bundle's tests hand a frame to wait behind what the link holds
    // (`session_actions::bundle_tests`: the keepalive's marks, a frame the link did not write):
    // the conditions of their module, so that a test build holds that hand-over where they make
    // it and not in a build that hands none.
    println!("cargo:rustc-check-cfg=cfg(wz_tests_hand_queued)");
    let bundle_tests = unicast_runtime_items
        && on("CARGO_FEATURE_ALLOC")
        && !on("CARGO_FEATURE_SESSION_SLOT")
        && (on("CARGO_FEATURE_ACTION_TRACE")
            || (on("CARGO_FEATURE_REPLY_EGRESS_GATE") && on("CARGO_FEATURE_CODEC_RESPONSE"))
            || on("CARGO_FEATURE_CODEC_INIT_BODY")
            || on("CARGO_FEATURE_CODEC_OPEN_BODY"));
    if bundle_tests {
        println!("cargo:rustc-cfg=wz_tests_hand_queued");
    }

    // Whether a link's owner can install the egress gate of everything the link sends
    // (`SessionLinkActions::set_egress_gate`): a build that holds the link's bundle
    // (`session_actions`, the condition of its module) with the egress admission of replies
    // (`reply-egress-gate`) and that sends a reply or an Interest's answer, the gate of replies
    // being the one the link's own gate is asked beside. The condition of the gate, of the key
    // table it resolves the link's ids against and of every send that asks it, stated once, so
    // that a build without it compiles none of them: a router's chain alone turns the admission
    // of replies on with no session's link, and what only a link's send calls is not built there.
    println!("cargo:rustc-check-cfg=cfg(wz_egress_gate)");
    let egress_gate = unicast_runtime_items
        && on("CARGO_FEATURE_REPLY_EGRESS_GATE")
        && (on("CARGO_FEATURE_CODEC_RESPONSE")
            || on("CARGO_FEATURE_LIVELINESS_TOKEN")
            || on("CARGO_FEATURE_DECLARE_SUBSCRIBER"));
    if egress_gate {
        println!("cargo:rustc-cfg=wz_egress_gate");
    }
    // Whether that gate may give a message a QoS of its own (`egress-qos-overwrite`): the
    // condition of the verdict that carries one and of each send that writes the message with it.
    println!("cargo:rustc-check-cfg=cfg(wz_egress_qos)");
    if egress_gate && on("CARGO_FEATURE_EGRESS_QOS_OVERWRITE") {
        println!("cargo:rustc-cfg=wz_egress_qos");
    }

    // Whether the message of a key expression's declaration leaves in one frame with the message of
    // the entity made on it, and its retraction with the entity's (`session_tables::told::KeyBeside`):
    // a lend-only build, whose senders write a message from its parts into the frame, of a session
    // that declares key expressions and takes them back. Not where a send does more for each of the
    // two messages than write it: keeps it for a reconnect's replay, asks the egress gate of it,
    // tells its key at the first use, decorates it, counts it, or numbers it on one of several
    // links. What one link alone asks of the two, its own send answers
    // (`SessionLinkActions::keeps_together`).
    println!("cargo:rustc-check-cfg=cfg(wz_key_beside)");
    let one_send_a_message = egress_gate
        || [
            "CARGO_FEATURE_SESSION_RECONNECT",
            "CARGO_FEATURE_KEYEXPR_DECLARE_ON_USE",
            "CARGO_FEATURE_ROUTING_NAMESPACE",
            "CARGO_FEATURE_TRANSPORT_STATS",
            "CARGO_FEATURE_TRANSPORT_LOWLATENCY",
            "CARGO_FEATURE_TRANSPORT_MULTILINK",
        ]
        .into_iter()
        .any(on);
    if lend_only
        && unicast_runtime_items
        && on("CARGO_FEATURE_ALLOC")
        && on("CARGO_FEATURE_DECLARE_KEYEXPR")
        && on("CARGO_FEATURE_DECLARE_UNDECLARE")
        && !one_send_a_message
    {
        println!("cargo:rustc-cfg=wz_key_beside");
    }

    // Whether a session keeps the CURRENT half of a linked peer's Interest owed while the answer
    // to an earlier Interest of the same peer is under way (`pubsub::OnceAnswer`): a build that
    // carries an Interest's answer and keeps its FUTURE half on a subscriber's row. The condition of
    // the owed row, of the read that keeps it and of every step that forgets it, stated once, so
    // that a step of the read and its one caller cannot be compiled under two conditions.
    println!("cargo:rustc-check-cfg=cfg(wz_owes_interest)");
    if on("CARGO_FEATURE_STORAGE_PROFILE")
        && on("CARGO_FEATURE_DECLARE_SUBSCRIBER")
        && on("CARGO_FEATURE_INTEREST_FUTURE")
        && on("CARGO_FEATURE_DECLARE_UNDECLARE")
        && on("CARGO_FEATURE_CARRIES_INTEREST_ANSWER")
    {
        println!("cargo:rustc-cfg=wz_owes_interest");
    }

    // Whether a key of the session's arena lists the rows of the tokens that say it
    // (`key_arena::postings`). Whoever asks who else says a key asks it of a token and for a
    // liveliness subscriber's sake, so a session that has none lists no row, and its keys and rows keep
    // no word of a list.
    println!("cargo:rustc-check-cfg=cfg(wz_token_lists)");
    if on("CARGO_FEATURE_PEER_ROW_POOLS") && on("CARGO_FEATURE_LIVELINESS_SUBSCRIBER") {
        println!("cargo:rustc-cfg=wz_token_lists");
    }

    // The table of key ids the build is made with (`static-key-ids`, `src/static_key_ids.rs`): the
    // one `WZ_STATIC_KEY_IDS` names, which `scripts/lib/wz_config.py --static-key-ids` writes, or
    // the table of no key where it names none, handed to the crate as `WZ_STATIC_KEY_TABLE`. A
    // relative path is read from this crate's directory and handed on whole, since the compiler
    // reads the file from a directory of its own: so a test leg, whose environment cannot name a
    // checkout's absolute path, builds with a table of the tree (the crate's own fixture).
    println!("cargo:rerun-if-env-changed=WZ_STATIC_KEY_IDS");
    if on("CARGO_FEATURE_STATIC_KEY_IDS") {
        let crate_dir =
            std::path::PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").unwrap_or_default());
        let table = match std::env::var_os("WZ_STATIC_KEY_IDS") {
            // `join` keeps an absolute path as it is.
            Some(named) => crate_dir.join(named),
            None => crate_dir.join("src/static_key_ids/none_generated.rs"),
        };
        println!("cargo:rerun-if-changed={}", table.display());
        println!("cargo:rustc-env=WZ_STATIC_KEY_TABLE={}", table.display());
    }

    build_profiles();
    #[cfg(not(wz_script_alone))]
    feature_bits();
}

/// The bit each capability has in a snapshot's `features` word (`feature_bits_generated` of
/// `src/lib.rs`), made from the declaration into the output directory, so that no tree holds a
/// copy two lanes that move the declaration would both write. A declaration the word cannot be
/// made of stops the build, naming why.
#[cfg(not(wz_script_alone))]
fn feature_bits() {
    let crate_dir =
        std::path::PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").unwrap_or_default());
    let out_dir = std::path::PathBuf::from(std::env::var_os("OUT_DIR").unwrap_or_default());
    let declaration = crate_dir.join("../../deploy/wz-config.toml");
    if let Err(why) = wz_decl_build::emit_feature_bits(&declaration, &out_dir) {
        panic!(
            "the features word of {} is refused: {why}",
            declaration.display()
        );
    }
}

/// The profiles the build declares (`src/profile_table.rs`): the `[[profile]]` rows of what
/// `WZ_SESSION_PROFILES_FILE` names, written as Rust into `build_profiles.rs` of the output
/// directory, or none where it names nothing. It names a file, or a directory whose files of
/// profiles are each file in it whose name ends in `.toml`, read in the byte order of their names
/// (`profile_rows::profile_files`), so a package hands the build its profiles in as many files as
/// it keeps them in. A relative path is read from this crate's directory, as `WZ_STATIC_KEY_IDS`
/// is. The cfg `wz_profile_limits` says a row states a limit, which a resolution then reads as a
/// layer of its own, `wz_profile_when_built` that a row states a policy for a build that has it,
/// whose statements this build leaves out a profile reads back, and `wz_build_profiles` that
/// something was named. A file that cannot be read, a row that is none, a profile two files
/// declare and a directory with no file of profiles stop the build, naming the file and the line.
fn build_profiles() {
    println!("cargo:rerun-if-changed=src/profile_rows.rs");
    println!("cargo:rerun-if-env-changed=WZ_SESSION_PROFILES_FILE");
    println!("cargo:rustc-check-cfg=cfg(wz_build_profiles)");
    println!("cargo:rustc-check-cfg=cfg(wz_profile_limits)");
    println!("cargo:rustc-check-cfg=cfg(wz_profile_when_built)");
    let out_dir = std::path::PathBuf::from(std::env::var_os("OUT_DIR").unwrap_or_default());
    let written = out_dir.join("build_profiles.rs");
    let text = match std::env::var_os("WZ_SESSION_PROFILES_FILE") {
        None => profile_rows::emit_none(),
        Some(named) => {
            let crate_dir = std::path::PathBuf::from(
                std::env::var_os("CARGO_MANIFEST_DIR").unwrap_or_default(),
            );
            // `join` keeps an absolute path as it is.
            let named = crate_dir.join(named);
            // Cargo looks at every file under a directory it is told of, so a file of profiles
            // added to one builds again.
            println!("cargo:rerun-if-changed={}", named.display());
            let files: Vec<profile_rows::File> = profile_paths(&named)
                .iter()
                .map(|path| {
                    let source = path.display().to_string();
                    let read = std::fs::read_to_string(path).unwrap_or_else(|error| {
                        panic!("WZ_SESSION_PROFILES_FILE names {source}, which cannot be read: {error}")
                    });
                    let rows = profile_rows::read(&read)
                        .unwrap_or_else(|why| panic!("the profiles of {source} are refused: {why}"));
                    profile_rows::File { source, rows }
                })
                .collect();
            let most = match std::env::var("CARGO_CFG_TARGET_POINTER_WIDTH").as_deref() {
                Ok("16") => u64::from(u16::MAX),
                Ok("32") => u64::from(u32::MAX),
                _ => u64::MAX,
            };
            let text = profile_rows::emit(&files, most).unwrap_or_else(|why| {
                panic!("the profiles of {} are refused: {why}", named.display())
            });
            println!("cargo:rustc-cfg=wz_build_profiles");
            let mut rows = files.iter().flat_map(|file| &file.rows);
            if rows.clone().any(|row| !row.limits.is_empty()) {
                println!("cargo:rustc-cfg=wz_profile_limits");
            }
            if rows.any(|row| !row.when_built.is_empty()) {
                println!("cargo:rustc-cfg=wz_profile_when_built");
            }
            text
        }
    };
    std::fs::write(&written, text)
        .unwrap_or_else(|error| panic!("{} cannot be written: {error}", written.display()));
}

/// The files of profiles `named` holds: itself where it is no directory, and otherwise each
/// file in it whose name ends in `.toml`, in the byte order of the names. A directory that holds
/// none stops the build, as does a file of it whose name is no UTF-8 and ends in `.toml`.
fn profile_paths(named: &std::path::Path) -> Vec<std::path::PathBuf> {
    if !named.is_dir() {
        return vec![named.to_path_buf()];
    }
    let place = named.display();
    let entries = std::fs::read_dir(named).unwrap_or_else(|error| {
        panic!("WZ_SESSION_PROFILES_FILE names {place}, which cannot be read: {error}")
    });
    let mut names = Vec::new();
    for entry in entries {
        let entry = entry.unwrap_or_else(|error| {
            panic!("WZ_SESSION_PROFILES_FILE names {place}, which cannot be read: {error}")
        });
        // A link to a file is a file of the directory, as the reader of the file follows it.
        if !entry.path().is_file() {
            continue;
        }
        match entry.file_name().into_string() {
            Ok(name) => names.push(name),
            Err(name) => assert!(
                !name.to_string_lossy().ends_with(".toml"),
                "{place} holds {name:?}, a file of profiles whose name is no UTF-8"
            ),
        }
    }
    let names = profile_rows::profile_files(names);
    assert!(
        !names.is_empty(),
        "WZ_SESSION_PROFILES_FILE names {place}, a directory that holds no `.toml` file of profiles"
    );
    names.iter().map(|name| named.join(name)).collect()
}
