// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The one statement of which form a `threads` build's locks take, as the cfg `wz_one_lock` every
//! use reads (the engine's form among them: `src/form.rs`, `LockForm::SessionLock`).
//!
//! The read hands each record out as it is read (`src/engine/direct.rs`), in every form. A read
//! task beside the program's calls (`threads`) reaches a face's values under the face's locks
//! where its target gives a host's lock to make them of; where it gives none (an image), every
//! value a link is lent is reached under the session's one lock (`wz_one_lock`): the read holds it
//! for each step of a link and lets it go only while it hands a record out, and every send is made
//! under it, as zenoh-pico's read task reads under its executor's lock.
//!
//! Where such a read task reads under the face's locks and `face-send-places` is not named, the
//! build takes zenoh-pico's locks, as the cfg
//! `wz_send_lock` reads it (docs/design/session-pico-preset.md, stage 1): the session's lock
//! (`_mutex_inner`), one send lock for every face and group (`_mutex_tx`), taken before the
//! session's lock by each send made under it and before every wait on a send place, and each
//! face's read slot, which the read steps the face under with neither of the others held. Every
//! face shares one send place, and no send is planned apart from the session's lock. In a build
//! whose reader waits for no room (`reader-never-waits`) the dial role's face, where it is the only
//! one, keeps its own place apart from the session's lock instead, as that build's reader sends
//! only what its link has room for.
//!
//! The environment may withhold the face's locks from a build whose target would give them
//! (`WZ_COOP_VALUE_LOCKS=off`): the one-lock form of a `threads` image is then built on a host,
//! whose tests have `std` and the lockset check, whatever the build names; a leg of the
//! non-default tests gate builds the crate's tests so. A build whose faces join a second link to
//! their peer (`transport-multilink` with `listen`, the cfg `wz_face_joins`) keeps the form its
//! target and `face-send-places` give it: the rows of a face's links share the face's
//! kernel, whose values a joined row's read reaches only as its handshake's, before the join, and a
//! joined link's parts go once the send place of the face it joined, which the face's sends on it
//! hold, was free after the link left the face (the cfg `wz_joins_apart`, where those places are
//! locks other threads wait on;
//! `docs/design/coop-multilink-face-locks.md`). A build with the router role (`router`) joins
//! them too, and its router reads a joined link as the face's it joined.
//!
//! And of how the direct form's sends hold the faces they send on, where the read takes faces
//! past the dial role's (`listen`, `group`): each face's send place apart, taken before the
//! session's lock, as the cfg `wz_face_places` reads it, where `face-send-places` is named and the
//! build is not in the one-lock form; else one place for every face, the session's lock, as the
//! cfg `wz_one_send_place` reads it: the one thread of a form without `threads`, the one-lock
//! form, whose places are flags no thread takes but under the session's lock, and the send-lock
//! form, whose places a send tries under the session's send lock. A build whose only face is the
//! dial role's has neither.
//! Where each face's place is a flag, whether a send's holder may be asked a change of it
//! meanwhile (the link's close, or its parts let go of), which it then makes as it lets go, as the
//! cfg `wz_place_carries` reads it: one thread over a transport of the program's, whose calls a
//! send makes. Elsewhere every change finds the flag free and the place keeps none.
//! A bare put is sent as the last take that sent one of its filter kept it, with
//! nothing of the session taken but the place it is sent under, as the cfg `wz_prepared_puts`
//! reads it: where each face's place is apart, and in the send-lock form. A
//! put so sent may name the nodes it goes to (`wz_kept_lists`) and ask what became of it on each
//! link (`wz_kept_reports`; `wz_kept_asks` where either), where the faces tell their nodes. A
//! bare put a take sent to every group of a session
//! whose put goes to its groups alone is sent so too, as the cfg `wz_prepared_group_puts` reads it:
//! in the same two forms.
//! A put whose links may all be lost between the take that decides it and its last leg is made
//! again where they were and none took it, as the cfg `wz_puts_let_go` reads it: every form whose
//! put may pass its faces more than once. Where it writes each face once, under the send lock, the
//! write that finds no link says what the put comes to, as the cfg `wz_lane_finds_lost` reads it.
//! Where it passes a face again, after a wait for the face's room or the pause of its retry, the
//! wait says so of the links it lost, as the cfg `wz_waits_find_lost` reads it. A form that
//! answers a write no link took off the session's policy with no take of its lock keeps that
//! answer beside the lock, as the cfg `wz_answers_unsent` reads it.
//! A peer's put that may be dropped and that its links had no room for goes on as one they took,
//! where its `peer-drop-told` policy is off, as
//! the cfg `wz_peer_puts_go_on` reads it, in every form whose links alone tell their put of such a
//! drop: not in the one-lock form, nor where threads share the dial role's one face, whose put may
//! be dropped behind the session's holder with no link asked.
//! A hold of every face's send place kept across the program's calls (`transmit-hold`) is built,
//! as the cfg `wz_transmit_hold` reads it, where those places are locks a read task beside the
//! program's calls waits on: a `threads` build with the face's locks.
//! Where a read task beside the program's calls steps the faces under the face's locks outside the
//! send-lock form, an operation writes its sends to the faces after the session's lock, from a
//! plan decided under it, as the cfg `wz_plans` reads it (`src/engine/plan.rs`), and there a group's
//! read leaves what it owes the group where another send holds the group's place, as the cfg
//! `wz_read_leaves` reads it. In every form but
//! the send-lock one whose sends end in their calls, a session that takes faces sends the KeepAlives
//! due between two records a read hands, as the cfg `wz_keeps_between` reads it. Where a
//! `wz_plans` build reads from several
//! threads at once (`concurrent-reads`), the reads lead and follow each other on the reader's seat,
//! as the cfg `wz_leaders` reads it (`src/engine/leader_seat.rs`). In a build without
//! `reader-never-waits` every send ends in the call that makes it, waiting there for its link's
//! room, as the cfg `wz_in_place` reads it. Every other build that answers
//! queries (`queryable`), in every form, keeps what its link has no room for: a Final stays in
//! its query's row and a reply is held for the link, both sent again once it has room
//! (`src/engine/owed.rs`); and it waits for a link's room for a blocking
//! send with nothing held, by the one wait every such send makes (`src/engine/room_wait.rs`); a
//! build whose only face is the dial role's and which takes no send lock lets go of that face's
//! place for it, as the cfg `wz_dial_alone` reads it, and one of one thread on that face
//! waits on its link alone, as the cfg `wz_one_link` reads it. Where another thread's droppable send
//! could take the room such a wait is for (a read task beside the program's calls), a droppable
//! send is dropped on a face a blocking send waits on, as the cfg `wz_behind_waiters` reads it. Such
//! a send takes the session itself within its one wait too, as the cfg `wz_session_turns` reads it,
//! where the session's lock keeps a line a thread may stand in for a time (the host's own lock), the
//! session's clock is read with that lock let go of (`listen`, `group`) and no wait for room holds
//! the send lock; elsewhere it reads what the session's holder marked itself as.
//! A build whose every send ends in its call, and one of one face and one thread, keeps nothing of
//! what its peers were told of its declarations and sends each change as it is made, as the cfg
//! `wz_told_at_once` reads it.
//! The engine's own tables whose rows no open writes (`src/engine/table_rows.rs`) are built as the
//! cfg `wz_rows_handed` reads it, the open being handed the rows of every one but the queries held,
//! and their rows lie in the session's arena, apart from the fields the open writes, as the cfg
//! `wz_rows_apart` reads it: where the block is the system's pages (`host-pages`) and the open
//! reserves the arena in it.
//!
//! And of whether the build keeps the process's table of engines (`engine-rows`), through which
//! an `EngineHandle` reaches an engine, as the metadata key `engine_rows` of
//! `links = "wz_capi_coop"` (`1` kept, `0` not): a dependent reads it as
//! `DEP_WZ_CAPI_COOP_ENGINE_ROWS`. A feature of the dependent cannot say it, since Cargo unifies
//! this crate's features across the graph and any crate in it can turn the table on.
//!
//! And, for the same reason, of whether a session is stepped by a read task (`threads`) or by the
//! program, as the key `threads` (`DEP_WZ_CAPI_COOP_THREADS`): a library that is the drop-in for
//! one of the two arms builds over an engine of that arm alone.
//!
//! It also states whether the session core answers a peer's Interest, as the cfg
//! `wz_interest_answer` the engine's half of that answer reads. This crate's `interest-answer`
//! asks the core for it, but Cargo unifies the core's features across the graph, so another crate
//! can turn the core's on while this crate's stays off (an engine beside this one in the graph that
//! answers its groups' members through the core); the core's build script says what it built
//! (`links = "wz_session_core"`), handed to this direct dependent as
//! `DEP_WZ_SESSION_CORE_INTEREST_ANSWER`. Where the core answers and this crate's feature is off,
//! the engine drops its links' Interests. A group's member is answered by the engine itself, from
//! its tables, whatever the core builds.
//!
//! And of whether a face that comes up is ended with the `DeclareFinal` of the initial interest,
//! as the cfg `wz_initial_final`: a build that answers Interests sends it (the core's answer to a
//! link, or the engine's own to a group's member, `group`), and so does one that listens, as
//! zenoh-pico's peer ends its push to a new peer with it. A build without the Declare (`declare`)
//! has no Final to send.
//! Whether the core keeps a peer's Interest to answer what is declared later (`interest-future`)
//! is stated the same way, as the cfg `wz_interest_future`, from
//! `DEP_WZ_SESSION_CORE_INTEREST_FUTURE`: the engine reconciles a face's kept Interests with what
//! the application declared only where the core keeps them.
//!
//! And of which items of the router's face and engine the router core of the build declares, each
//! as a cfg `wz_router_*`, from the core's own statement (`links = "wz_router_core"`), for the
//! same reason: another crate in the graph can turn on the core's feature an item is under while
//! this crate's `router` asks for none of them. A statement this crate needs is not left to
//! another crate: the feature that needs it hands the dependency's feature on itself, and a build in
//! which that feature is on while the dependency states it did not build the item is refused here,
//! as is a statement of the router core or the open plan no row reads (`src/dep_statements.rs`).
//!
//! And of whether a peer's gossip (`gossip`) is held in rows the open reserves, as the cfg
//! `wz_gossip_rows` reads it: where what the peers add is held to the build's rows (not
//! `grow-with-peers`, `crate::PeerGrowth`), the session's gossip is `wz-router-core`'s table of
//! rows, lent by the session's plan (`src/engine/gossip/held.rs`); elsewhere its core over the
//! graph of the heap.
//!
//! And of whether the read of a group names the member each of its records came from, as the cfg
//! `wz_group_senders` reads it: where the build joins groups (`group`) and addresses gets
//! (`get-to-peer`), a get addressed to one node that falls back to the groups holding it takes
//! that member's replies and Final alone (`src/engine/group.rs`, `RowCells`); where it holds the
//! advanced subscriber (`advanced`), what one member lost is told with that one's next sample alone
//! (`wz_session_core::session_tables`), so a history is counted short of no other publisher's loss.
//!
//! And of whether a write fills its caller's report of its sends, as the cfg `wz_write_reports`
//! reads it: where the build reports sends (`link-report`) and each face's leg is sent apart
//! (`wz_face_places`) or under the send lock (`wz_send_lock`), the take that decides a write
//! notes its faces and each leg, a group's too, settles its own (`src/engine/link_report.rs`).
//!
//! And of whether the door of a publish reads its statements one by one, as the cfg
//! `wz_publish_statements` reads it: where the build carries out one of them, a write's report
//! (`wz_write_reports`) among them. Any other build refuses every statement a publish makes
//! (`src/engine/push/statements.rs`).
//!
//! And of whether the session's state owns a plane its engine reaches by a handle that counts
//! nothing, as the cfg `wz_state_planes`: the queryables' (`queryable`), the watchers of its faces
//! (`connectivity`) and the declaration watches (`remote-declaration-watch`,
//! `declarations-synced-event`), each a field of the state's places (`src/engine/state_places.rs`)
//! in every form.

#[path = "src/dep_statements.rs"]
mod dep_statements;

use dep_statements::{
    Refusal, CLOSE_TIME, INTEREST_ANSWER, INTEREST_FUTURE, LINK_OWES, STATEMENTS,
};

/// The environment word that withholds the face's locks a host's target would give ([`withheld`]).
const VALUE_LOCKS: &str = "WZ_COOP_VALUE_LOCKS";

/// The form the bytes of a group's holders are written down in, whole: `std,group-host,connectivity`
/// and what they turn on. Any feature beside them may size a holder anew, so a build of one more
/// is another form (`wz_group_bytes`, `src/tests/arena.rs`).
const GROUP_BYTES_FORM: [&str; 7] = [
    "CARGO_FEATURE_CONNECTIVITY",
    "CARGO_FEATURE_DECLARE",
    "CARGO_FEATURE_ENGINE_ROWS",
    "CARGO_FEATURE_GROUP",
    "CARGO_FEATURE_GROUP_HOST",
    "CARGO_FEATURE_PUSH",
    "CARGO_FEATURE_STD",
];

/// Has the linker compress the debug sections of this crate's test programs: the names of the
/// engine's instances, one for each transport and clock a test opens it over, are most of the
/// file, and a backtrace reads its files and lines out of the compressed sections as they were.
/// It pays for that in the process that prints one, which holds the sections whole. An argument of
/// this script reaches the links of this package alone, and an rlib is not linked, so no image
/// that carries the engine is linked with it.
fn compress_test_debug_sections() {
    let is = |key: &str, value: &str| std::env::var(key).is_ok_and(|given| given == value);
    if is("CARGO_CFG_TARGET_OS", "linux") && is("PROFILE", "debug") {
        println!("cargo:rustc-link-arg=-Wl,--compress-debug-sections=zlib");
    }
}

fn main() {
    println!("cargo:rerun-if-changed=src/dep_statements.rs");
    compress_test_debug_sections();
    let vars: Vec<String> = std::env::vars_os()
        .filter_map(|(var, _)| var.into_string().ok())
        .collect();
    let stated = |var: &str| std::env::var(var).ok().map(|built| built == "1");
    match dep_statements::refusal(set, stated, vars.iter().map(String::as_str)) {
        Some(Refusal::Unbuilt { var, feature }) => panic!(
            "{feature} is set and {var} states its dependency did not build what it asks: the \
             feature hands the dependency's feature on itself (Cargo.toml), so no build of the \
             engine rests on another crate of the graph turning it on"
        ),
        Some(Refusal::Unread { var }) => panic!(
            "a dependency states {var} and no row of src/dep_statements.rs reads it: name the \
             feature of this crate that asks for it, or that none does"
        ),
        None => {}
    }
    println!("cargo:rustc-check-cfg=cfg(wz_group_bytes)");
    if GROUP_BYTES_FORM.into_iter().all(set)
        && vars
            .iter()
            .filter(|var| var.starts_with("CARGO_FEATURE_"))
            .all(|var| GROUP_BYTES_FORM.contains(&var.as_str()))
    {
        println!("cargo:rustc-cfg=wz_group_bytes");
    }
    println!("cargo:rustc-check-cfg=cfg(wz_one_lock)");
    println!("cargo:rustc-check-cfg=cfg(wz_place_waits)");
    println!("cargo:rustc-check-cfg=cfg(wz_waits_beside)");
    println!("cargo:rustc-check-cfg=cfg(wz_sleeps_on_link)");
    println!("cargo:rustc-check-cfg=cfg(wz_rows_wait)");
    println!("cargo:rustc-check-cfg=cfg(wz_place_carries)");
    println!("cargo:rustc-check-cfg=cfg(wz_send_lock)");
    println!("cargo:rustc-check-cfg=cfg(wz_close_waits_place)");
    println!("cargo:rustc-check-cfg=cfg(wz_close_bounds_sends)");
    println!("cargo:rustc-check-cfg=cfg(wz_closes_by_turns)");
    println!("cargo:rustc-check-cfg=cfg(wz_close_hands_on)");
    println!("cargo:rustc-check-cfg=cfg(wz_face_joins)");
    println!("cargo:rustc-check-cfg=cfg(wz_joins_apart)");
    println!("cargo:rustc-check-cfg=cfg(wz_face_places)");
    println!("cargo:rustc-check-cfg=cfg(wz_prepared_puts)");
    println!("cargo:rustc-check-cfg=cfg(wz_kept_asks)");
    println!("cargo:rustc-check-cfg=cfg(wz_kept_lists)");
    println!("cargo:rustc-check-cfg=cfg(wz_kept_reports)");
    println!("cargo:rustc-check-cfg=cfg(wz_prepared_group_puts)");
    println!("cargo:rustc-check-cfg=cfg(wz_atomic_tx)");
    println!("cargo:rustc-check-cfg=cfg(wz_promises)");
    println!("cargo:rustc-check-cfg=cfg(wz_one_send_place)");
    println!("cargo:rustc-check-cfg=cfg(wz_transmit_hold)");
    println!("cargo:rustc-check-cfg=cfg(wz_plans)");
    println!("cargo:rustc-check-cfg=cfg(wz_keeps_between)");
    println!("cargo:rustc-check-cfg=cfg(wz_group_beside)");
    println!("cargo:rustc-check-cfg=cfg(wz_group_rings)");
    println!("cargo:rustc-check-cfg=cfg(wz_behind_waiters)");
    println!("cargo:rustc-check-cfg=cfg(wz_session_turns)");
    println!("cargo:rustc-check-cfg=cfg(wz_state_turns)");
    println!("cargo:rustc-check-cfg=cfg(wz_place_turns)");
    println!("cargo:rustc-check-cfg=cfg(wz_lock_turns)");
    println!("cargo:rustc-check-cfg=cfg(wz_lock_held_in_room_wait)");
    println!("cargo:rustc-check-cfg=cfg(wz_drops_whole)");
    println!("cargo:rustc-check-cfg=cfg(wz_send_legs)");
    println!("cargo:rustc-check-cfg=cfg(wz_request_after_take)");
    println!("cargo:rustc-check-cfg=cfg(wz_request_passes)");
    println!("cargo:rustc-check-cfg=cfg(wz_request_places)");
    println!("cargo:rustc-check-cfg=cfg(wz_request_planned)");
    println!("cargo:rustc-check-cfg=cfg(wz_issue_waits)");
    println!("cargo:rustc-check-cfg=cfg(wz_request_waits)");
    println!("cargo:rustc-check-cfg=cfg(wz_windows_wait)");
    println!("cargo:rustc-check-cfg=cfg(wz_dial_wire)");
    println!("cargo:rustc-check-cfg=cfg(wz_send_waits)");
    println!("cargo:rustc-check-cfg=cfg(wz_passes_over)");
    println!("cargo:rustc-check-cfg=cfg(wz_window_waits)");
    println!("cargo:rustc-check-cfg=cfg(wz_face_set_lends)");
    println!("cargo:rustc-check-cfg=cfg(wz_face_set_reads)");
    println!("cargo:rustc-check-cfg=cfg(wz_room_asks)");
    println!("cargo:rustc-check-cfg=cfg(wz_session_tries)");
    println!("cargo:rustc-check-cfg=cfg(wz_held_waits)");
    println!("cargo:rustc-check-cfg=cfg(wz_program_writes)");
    println!("cargo:rustc-check-cfg=cfg(wz_filter_matches)");
    println!("cargo:rustc-check-cfg=cfg(wz_row_reaches)");
    println!("cargo:rustc-check-cfg=cfg(wz_reach_asks_peer)");
    println!("cargo:rustc-check-cfg=cfg(wz_hands_samples)");
    println!("cargo:rustc-check-cfg=cfg(wz_live_sends)");
    println!("cargo:rustc-check-cfg=cfg(wz_reached_faces)");
    println!("cargo:rustc-check-cfg=cfg(wz_alone_sends)");
    println!("cargo:rustc-check-cfg=cfg(wz_fans_out)");
    println!("cargo:rustc-check-cfg=cfg(wz_face_writes)");
    println!("cargo:rustc-check-cfg=cfg(wz_walks_up_wires)");
    println!("cargo:rustc-check-cfg=cfg(wz_walks_reach)");
    println!("cargo:rustc-check-cfg=cfg(wz_two_ways)");
    println!("cargo:rustc-check-cfg=cfg(wz_reaches)");
    println!("cargo:rustc-check-cfg=cfg(wz_walks_face_sets)");
    println!("cargo:rustc-check-cfg=cfg(wz_face_sets)");
    println!("cargo:rustc-check-cfg=cfg(wz_hands_news)");
    println!("cargo:rustc-check-cfg=cfg(wz_walks_records)");
    println!("cargo:rustc-check-cfg=cfg(wz_dial_alone)");
    println!("cargo:rustc-check-cfg=cfg(wz_told_at_once)");
    println!("cargo:rustc-check-cfg=cfg(wz_tells_ahead)");
    println!("cargo:rustc-check-cfg=cfg(wz_one_link)");
    println!("cargo:rustc-check-cfg=cfg(wz_in_place)");
    println!("cargo:rustc-check-cfg=cfg(wz_puts_let_go)");
    println!("cargo:rustc-check-cfg=cfg(wz_peer_puts_go_on)");
    println!("cargo:rustc-check-cfg=cfg(wz_lane_finds_lost)");
    println!("cargo:rustc-check-cfg=cfg(wz_waits_find_lost)");
    println!("cargo:rustc-check-cfg=cfg(wz_legs_said)");
    println!("cargo:rustc-check-cfg=cfg(wz_counts_refused)");
    println!("cargo:rustc-check-cfg=cfg(wz_judges_later)");
    println!("cargo:rustc-check-cfg=cfg(wz_answers_unsent)");
    println!("cargo:rustc-check-cfg=cfg(wz_reads_out_beside)");
    println!("cargo:rustc-check-cfg=cfg(wz_runtime_link_owes)");
    println!("cargo:rustc-check-cfg=cfg(wz_links_wait)");
    println!("cargo:rustc-check-cfg=cfg(wz_owes_answers)");
    println!("cargo:rustc-check-cfg=cfg(wz_replies_together)");
    // A group's datagram takes as many replies as it holds of an answer whose maker says which come
    // after each, as a replay cache's does (`GroupTx::replies`).
    let replies_together = set("CARGO_FEATURE_GROUP") && set("CARGO_FEATURE_REPLAY_CACHE");
    if replies_together {
        println!("cargo:rustc-cfg=wz_replies_together");
    }
    println!("cargo:rustc-check-cfg=cfg(wz_replies_paced)");
    println!("cargo:rustc-check-cfg=cfg(wz_asks_again)");
    println!("cargo:rustc-check-cfg=cfg(wz_beats_wait)");
    println!("cargo:rustc-check-cfg=cfg(wz_samples_say_peer)");
    // The engine states the node whose link each sample came over: where a message names it to the
    // program, and to an advanced subscriber, whose order of what another session stamped reads it
    // (`wz-session-core`'s `sample-link-peer`).
    if set("CARGO_FEATURE_LINK_PEER") || set("CARGO_FEATURE_ADVANCED") {
        println!("cargo:rustc-cfg=wz_samples_say_peer");
    }
    println!("cargo:rustc-check-cfg=cfg(wz_members_told)");
    // An advanced subscriber asks a member of a group for what it keeps, once each time it came: the
    // group's table notes when that was, and a sample says which member sent it.
    if set("CARGO_FEATURE_GROUP") && set("CARGO_FEATURE_ADVANCED") && set("CARGO_FEATURE_QUERY") {
        println!("cargo:rustc-cfg=wz_members_told");
    }
    println!("cargo:rustc-check-cfg=cfg(wz_link_beside)");
    // The one link of a session that listens on nothing, beside groups whose members come and go: which
    // of the nodes that came it was is noted (`GetRoom::link_came`), as each link's of a listener is with
    // its facts.
    if set("CARGO_FEATURE_GROUP")
        && set("CARGO_FEATURE_MULTICAST_BESIDE_UNICAST")
        && set("CARGO_FEATURE_ADVANCED")
        && set("CARGO_FEATURE_QUERY")
        && !set("CARGO_FEATURE_LISTEN")
    {
        println!("cargo:rustc-cfg=wz_link_beside");
    }
    println!("cargo:rustc-check-cfg=cfg(wz_looks_again)");
    println!("cargo:rustc-check-cfg=cfg(wz_put_narrows)");
    println!("cargo:rustc-check-cfg=cfg(wz_replies_by_link)");
    println!("cargo:rustc-check-cfg=cfg(wz_replies_wait)");
    println!("cargo:rustc-check-cfg=cfg(wz_reads_on)");
    println!("cargo:rustc-check-cfg=cfg(wz_holds_reads)");
    println!("cargo:rustc-check-cfg=cfg(wz_peer_progress)");
    println!("cargo:rustc-check-cfg=cfg(wz_links_end_apart)");
    println!("cargo:rustc-check-cfg=cfg(wz_drop_marks)");
    println!("cargo:rustc-check-cfg=cfg(wz_replies_in_line)");
    println!("cargo:rustc-check-cfg=cfg(wz_holds_in_call)");
    println!("cargo:rustc-check-cfg=cfg(wz_leaders)");
    println!("cargo:rustc-check-cfg=cfg(wz_leaves_answers)");
    println!("cargo:rustc-check-cfg=cfg(wz_leaves_declares)");
    println!("cargo:rustc-check-cfg=cfg(wz_owners)");
    println!("cargo:rustc-check-cfg=cfg(wz_path_tasks)");
    println!("cargo:rustc-check-cfg=cfg(wz_path_reads)");
    // The tasks a session runs beside its read task (`src/engine/path_tasks.rs`): its paths' and its
    // own lease task.
    if set("CARGO_FEATURE_LINK_TASKS") || set("CARGO_FEATURE_LEASE_BESIDE_READ") {
        println!("cargo:rustc-cfg=wz_path_tasks");
    }
    println!("cargo:rustc-check-cfg=cfg(wz_pushes_apart)");
    println!("cargo:rustc-check-cfg=cfg(wz_names_kept)");
    println!("cargo:rustc-check-cfg=cfg(wz_push_runs)");
    println!("cargo:rustc-check-cfg=cfg(wz_face_spans)");
    println!("cargo:rustc-check-cfg=cfg(wz_owed_let_go)");
    println!("cargo:rustc-check-cfg=cfg(wz_own_snapshot)");
    println!("cargo:rustc-check-cfg=cfg(wz_gossip_rows)");
    println!("cargo:rustc-check-cfg=cfg(wz_group_senders)");
    println!("cargo:rustc-check-cfg=cfg(wz_write_reports)");
    println!("cargo:rustc-check-cfg=cfg(wz_publish_statements)");
    println!("cargo:rustc-check-cfg=cfg(wz_tx_coalesce)");
    // A message sent on a group leaves its frame open for a read's next step, which ends a wait on
    // the session's wake, where the build carries `group-tx-coalesce`, a read waits on a thread of
    // its own beside the program's calls (`threads`) and the session joins groups (`group`).
    if set("CARGO_FEATURE_GROUP_TX_COALESCE")
        && set("CARGO_FEATURE_THREADS")
        && set("CARGO_FEATURE_GROUP")
    {
        println!("cargo:rustc-cfg=wz_tx_coalesce");
    }
    // The listening host's tests (`tests::listen_host`) are built where the build is a host's
    // (`std`), as every test of the crate is, and listens, gets, answers gets, puts and runs threads
    // of its own. Stated once here: the bodies those tests alone read follow it, so none is built in
    // a form that builds no reader of it.
    println!("cargo:rustc-check-cfg=cfg(wz_host_listen_tests)");
    if [
        "CARGO_FEATURE_STD",
        "CARGO_FEATURE_LISTEN",
        "CARGO_FEATURE_QUERY",
        "CARGO_FEATURE_QUERYABLE",
        "CARGO_FEATURE_THREADS",
        "CARGO_FEATURE_PUSH",
    ]
    .into_iter()
    .all(set)
    {
        println!("cargo:rustc-cfg=wz_host_listen_tests");
    }
    // The test of a path that bundles several groups (`tests::host_group`), which reads the rows
    // and the thread of the path's task as the listening host's tests do.
    println!("cargo:rustc-check-cfg=cfg(wz_host_group_path_tests)");
    if [
        "CARGO_FEATURE_GROUP_HOST",
        "CARGO_FEATURE_LINK_TASKS",
        "CARGO_FEATURE_MULTICAST_BESIDE_UNICAST",
        "CARGO_FEATURE_LISTEN",
        "CARGO_FEATURE_QUERY",
        "CARGO_FEATURE_QUERYABLE",
    ]
    .into_iter()
    .all(set)
        && std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("linux")
    {
        println!("cargo:rustc-cfg=wz_host_group_path_tests");
    }
    // A get addressed to one node may fall back to the groups that hold it, and then takes that
    // member's replies and Final alone, and a subscriber's history is short of what the member lost
    // that its next sample is of: the read of a group names the member each record came from where
    // the build joins groups (`group`) and addresses gets (`get-to-peer`) or holds the advanced
    // subscriber (`advanced`).
    if set("CARGO_FEATURE_GROUP")
        && (set("CARGO_FEATURE_GET_TO_PEER") || set("CARGO_FEATURE_ADVANCED"))
    {
        println!("cargo:rustc-cfg=wz_group_senders");
    }
    // A peer's gossip holds its nodes in the rows the open reserved, where what the peers add is
    // held to the build's rows; a build that grows with its peers keeps the graph of the heap.
    if set("CARGO_FEATURE_GOSSIP") && !set("CARGO_FEATURE_GROW_WITH_PEERS") {
        println!("cargo:rustc-cfg=wz_gossip_rows");
    }
    // A snapshot of a session whose own tokens answer it holds a leg on the session itself, and
    // its place past the faces' in a get's column: where the build tells the session its own
    // tokens (`liveliness-to-self`) and asks snapshots (`liveliness-get`).
    let own_snapshot =
        set("CARGO_FEATURE_LIVELINESS_TO_SELF") && set("CARGO_FEATURE_LIVELINESS_GET");
    if own_snapshot {
        println!("cargo:rustc-cfg=wz_own_snapshot");
    }
    // A let-go is owed past the session's lock where a row leaves its tables under it with a call
    // of it, or its drop, still to come with no lock held, which a join of the session's let-goes
    // waits for: a periodic job's row (`ticker`) and a get's callback (`query`).
    if set("CARGO_FEATURE_TICKER") || set("CARGO_FEATURE_QUERY") {
        println!("cargo:rustc-cfg=wz_owed_let_go");
    }
    // A session's block may be taken before its config is read (`src/open_ahead.rs`) where the
    // host's pages are a memory of the build (`host-pages`) and the block holds the session's
    // tables, by a region the build laid out.
    println!("cargo:rustc-check-cfg=cfg(wz_open_ahead)");
    if set("CARGO_FEATURE_HOST_PAGES") && (set("CARGO_CFG_UNIX") || set("CARGO_CFG_WINDOWS")) {
        println!("cargo:rustc-cfg=wz_open_ahead");
    }
    // Whether a session keeps what the plan of its arena is read again from, for its report of its
    // memory (`memory-rows`).
    println!("cargo:rustc-check-cfg=cfg(wz_rows_held)");
    if set("CARGO_FEATURE_MEMORY_ROWS") {
        println!("cargo:rustc-cfg=wz_rows_held");
    }
    // Whether a session commits its block in parts: the far blocks of its keys and the rows its peers
    // share, as one is first used, on Windows, which charges a page to the system's commit limit as it
    // is committed and not as it is written; and with `commit-rows`, on every host, those and the rows
    // past its tables' guaranteed counts. A test build whose host's pages fault until they are committed
    // (`--cfg wz_commit_faults`, `wz-host-sync`) commits what Windows does.
    println!("cargo:rustc-check-cfg=cfg(wz_rows_late)");
    if set("CARGO_FEATURE_COMMIT_ROWS")
        || set("CARGO_CFG_WINDOWS")
        || set("CARGO_CFG_WZ_COMMIT_FAULTS")
    {
        println!("cargo:rustc-cfg=wz_rows_late");
    }
    // Whether the queue of a program's link may lie apart from its row: on a target whose system
    // gives pages, a memory of which gives each link past a session's first its queue as it takes
    // its row (`ArenaMemory::link_queues`). Elsewhere the block holds every queue, past the rows.
    println!("cargo:rustc-check-cfg=cfg(wz_queues_parted)");
    if set("CARGO_FEATURE_APP_TRANSPORT") && (set("CARGO_CFG_UNIX") || set("CARGO_CFG_WINDOWS")) {
        println!("cargo:rustc-cfg=wz_queues_parted");
    }
    println!("cargo:rustc-check-cfg=cfg(wz_links_lent)");
    println!("cargo:rustc-check-cfg=cfg(wz_link_pipeline)");
    // Whether the receive buffers the links share past the first lie past the transmit rings
    // (`src/arena.rs`, `TransportRows::rx_rest_at`), so what commits a block in parts may leave them
    // out: lent buffers, where the block's untouched pages are the system's to keep.
    println!("cargo:rustc-check-cfg=cfg(wz_buffers_apart)");
    match link_supply() {
        LinkSupply::Lent => {
            println!("cargo:rustc-cfg=wz_links_lent");
            if set("CARGO_FEATURE_HOST_PAGES") {
                println!("cargo:rustc-cfg=wz_buffers_apart");
            }
        }
        LinkSupply::Pipeline => println!("cargo:rustc-cfg=wz_link_pipeline"),
    }
    // Where the faces' places lie: lent as one run of the session's arena wherever the faces come
    // and go, each set holding no row of its own beside its place and what each peer writes lying
    // in the session's pools; a region of the dial role's face alone keeps its one place in the
    // region.
    let takes_faces = set("CARGO_FEATURE_LISTEN") || set("CARGO_FEATURE_GROUP");
    if takes_faces {
        println!("cargo:rustc-cfg=wz_face_spans");
    }
    // Whether what a peer writes by its own choice lies in pools of the session's arena, held to the
    // bounds its open was given: wherever the faces share them, and where the block is the host's
    // pages, of which a row nothing took is an address, for the dial role's face alone too. So do they
    // where a key's list of rows is read, which names a peer's row by its place in the pool: for a
    // snapshot the session's own tokens answer too and by subscribers told of keys. Elsewhere
    // a session of that face alone holds a few rows of each kind in the face's own tables, each of
    // them memory from the open on.
    println!("cargo:rustc-check-cfg=cfg(wz_peer_pools)");
    let lists_tokens = own_snapshot || set("CARGO_FEATURE_LIVELINESS_BY_KEY");
    if takes_faces || set("CARGO_FEATURE_HOST_PAGES") || lists_tokens {
        println!("cargo:rustc-cfg=wz_peer_pools");
    }
    // Whether a row says what it holds (`FaceMarks`): a session of the dial role's face alone has
    // one row, which holds a face, and keeps no word of it.
    println!("cargo:rustc-check-cfg=cfg(wz_row_marks)");
    if takes_faces {
        println!("cargo:rustc-cfg=wz_row_marks");
    }
    println!("cargo:rerun-if-env-changed={VALUE_LOCKS}");
    // Read whatever the target, so a word the script refuses is refused on every build.
    let withheld = withheld();
    let face_locks = face_locks() && !withheld;
    let threads = set("CARGO_FEATURE_THREADS");
    // The Push (`push`): every form of a put, and what only a put asks of the faces.
    let pushes = set("CARGO_FEATURE_PUSH");
    // A second link to a peer a face is up to joins that face where the session holds faces beside
    // the dial role's: the rows of the link and of the face share the face's kernel.
    let face_joins = set("CARGO_FEATURE_TRANSPORT_MULTILINK") && set("CARGO_FEATURE_LISTEN");
    if face_joins {
        println!("cargo:rustc-cfg=wz_face_joins");
    }
    // The session's close drains its links by turns, waiting between them with nothing held, and in
    // one time with all else it waits for (`Session::drain_links`): where it has several, and where
    // another thread may need the session meanwhile. One thread's one link is ended in one call.
    if threads || takes_faces {
        println!("cargo:rustc-cfg=wz_closes_by_turns");
    }
    let one_lock = threads && !face_locks;
    if one_lock {
        println!("cargo:rustc-cfg=wz_one_lock");
    }
    // Another thread may be in a get's callback while a link's answers to the get are read: one with
    // no room to wait for that call is left where its link holds it (`src/engine/direct/left.rs`).
    if threads && set("CARGO_FEATURE_QUERY") {
        println!("cargo:rustc-cfg=wz_leaves_answers");
        // So may one be in a declaration watch's call while a link's declarations are read.
        if set("CARGO_FEATURE_REMOTE_DECLARATION_WATCH")
            || set("CARGO_FEATURE_DECLARATIONS_SYNCED_EVENT")
        {
            println!("cargo:rustc-cfg=wz_leaves_declares");
        }
    }
    // A step of a row may end between two of the records it hands: for a call that took long, where
    // the session has other rows, and for what waits for a call of a get (`StepCalls`).
    println!("cargo:rustc-check-cfg=cfg(wz_step_ends)");
    if takes_faces || (threads && set("CARGO_FEATURE_QUERY")) {
        println!("cargo:rustc-cfg=wz_step_ends");
    }
    // A face's send place is a lock another thread may hold with nothing of the session held, so
    // a holder of the session's lock only tries it and a placing takes it before that lock. In
    // the one-lock form every take of it is made under the session's lock, and with no other
    // thread no take finds it held: a placing puts the link's parts in at once.
    if threads && !one_lock {
        println!("cargo:rustc-cfg=wz_place_waits");
    }
    // A face's close or let go is asked under the session's lock, and in the one-lock form every
    // hold of the face's place lies under that lock: no hold is ever found by one. With no other
    // thread only the program's own code, run inside a send that holds the place and not the
    // session, could ask one, and a send runs such code over a transport of the program's alone.
    // Between the faces' own locks the place is the host's lock, which says so itself.
    if !threads && set("CARGO_FEATURE_APP_TRANSPORT") {
        println!("cargo:rustc-cfg=wz_place_carries");
    }
    // zenoh-pico's locks where a read task steps the faces under the face's locks and no face keeps
    // a send place of its own: the session's, one transmit lock for every face (the session's send
    // lock, taken before the session's), and each face's read slot. A build of the dial role's face
    // alone whose reader waits for no room keeps that face's place apart (`wz_dial_alone`).
    let never_waits = set("CARGO_FEATURE_READER_NEVER_WAITS");
    let send_lock = threads
        && !one_lock
        && (takes_faces || !never_waits)
        && !set("CARGO_FEATURE_FACE_SEND_PLACES");
    if send_lock {
        println!("cargo:rustc-cfg=wz_send_lock");
    }
    // A send that waits in its link holds what the close needs, and another thread's close can take
    // neither from it: the close says what is left of its time in a word of the session's, which the
    // links read (`wz_session_core::close_time`). With one thread no close is made beside a send.
    if threads && stated(CLOSE_TIME) == Some(true) {
        println!("cargo:rustc-cfg=wz_close_bounds_sends");
    }
    // A close tells the links their end under the session's send lock where the faces share one, so
    // it finds no place held. Where each place is taken with no lock of the session's before it, a
    // send may hold one past the tell, and the close waits for that send before the link goes.
    if threads && !one_lock && !send_lock {
        println!("cargo:rustc-cfg=wz_close_waits_place");
    }
    // A face's sends write on the links that joined it under the face's own place, which another
    // thread's send holds as it waits for nothing of the joined row's: such a link goes under that
    // place. In the one-lock form the session's lock holds both.
    if face_joins && threads && !one_lock {
        println!("cargo:rustc-cfg=wz_joins_apart");
    }
    // Each link's send place is a lock another thread waits on only where the read task reads
    // beside the program's calls under the face's locks.
    if threads && !one_lock && set("CARGO_FEATURE_TRANSMIT_HOLD") {
        println!("cargo:rustc-cfg=wz_transmit_hold");
    }
    // A face's place is a lock of its own only where the face's locks are made: in the one-lock
    // form it is a flag the session's lock keeps, so every face shares that one place.
    let face_places = takes_faces && !one_lock && set("CARGO_FEATURE_FACE_SEND_PLACES");
    // A write's report of its sends is filled where each face's leg is sent apart or under the
    // send lock: the take that decides the write notes the faces it goes to by their places, and
    // each leg settles its own once the take let the session go. The forms whose one leg holds
    // the session send by no face's place and refuse a report.
    let write_reports = set("CARGO_FEATURE_LINK_REPORT") && (face_places || send_lock);
    if write_reports {
        println!("cargo:rustc-cfg=wz_write_reports");
    }
    // The door of a publish refuses by name each statement the build carries none of out, and is
    // one refusal of them all where it carries out none.
    if write_reports
        || set("CARGO_FEATURE_LINK_SETS")
        || set("CARGO_FEATURE_ADMISSION_RETRY")
        || set("CARGO_FEATURE_PUBLISH_TARGET")
        || set("CARGO_FEATURE_ATOMIC_TX")
    {
        println!("cargo:rustc-cfg=wz_publish_statements");
    }
    // The send lock is the one send place of the faces it is taken for, the dial role's alone too.
    let one_send_place = send_lock || (takes_faces && !face_places);
    if face_places {
        println!("cargo:rustc-cfg=wz_face_places");
    } else if one_send_place {
        println!("cargo:rustc-cfg=wz_one_send_place");
    }
    // The Pushes of one publisher on one link are handed as a run, known by their bytes
    // (`src/engine/push/repeats.rs`), in a build that names `push-runs`, where a step hands a link's
    // records with nothing of the session held: a read task's beside the program's calls, but under
    // the one lock, and every step of a build of one thread. How a send holds its face
    // (`face_places`, `send_lock`) is nothing to a run.
    let steps_free = !threads || face_places || send_lock;
    let push_runs = pushes && set("CARGO_FEATURE_PUSH_RUNS") && steps_free;
    if push_runs {
        println!("cargo:rustc-cfg=wz_push_runs");
    }
    // A bare put sent as the last take of its filter's kept it, with nothing of the session taken but
    // the place it is sent under: each face's own, or the session's send lock, which a thread
    // holds beside the session's lock as zenoh-pico's transmit lock.
    let prepared_puts = pushes && (face_places || send_lock);
    if prepared_puts {
        println!("cargo:rustc-cfg=wz_prepared_puts");
        // Such a put may name the nodes it goes to and ask what became of it on each link, both
        // read off what each face tells with no lock: its node, which a face tells in a build that
        // takes links off its ports.
        if set("CARGO_FEATURE_LISTEN") {
            let lists = set("CARGO_FEATURE_PUBLISH_REACHED_TARGETS");
            if lists {
                println!("cargo:rustc-cfg=wz_kept_lists");
            }
            if write_reports {
                println!("cargo:rustc-cfg=wz_kept_reports");
            }
            if lists || write_reports {
                println!("cargo:rustc-cfg=wz_kept_asks");
            }
        }
    }
    // The same for a bare put a take sent to every group of a session none of whose faces is up:
    // under each group row's place where the places are apart, and under the send lock elsewhere.
    if set("CARGO_FEATURE_GROUP") && (face_places || send_lock) {
        println!("cargo:rustc-cfg=wz_prepared_group_puts");
    }
    // A publish to all of its faces or none promises each face's room under the hold every send on
    // that face is made under, and sends it under its promise: the face's own place where the
    // places are apart, the session's lock where the faces share it as their one place. A session
    // that takes faces on its ports carries it in either form. A link's egress gate is asked of
    // each face's Push before its room is.
    if set("CARGO_FEATURE_ATOMIC_TX") && set("CARGO_FEATURE_LISTEN") {
        println!("cargo:rustc-cfg=wz_atomic_tx");
    }
    // The promise of room a publish asks each of its faces for before it sends to any, and the
    // send under it: what the all-or-none form is sent by, and a publish to a set of nodes too,
    // which goes to the face of every node of the set or to none whatever room their links have.
    // Only a session that takes faces on its ports has more than one face to be partial over.
    let promises = pushes
        && (set("CARGO_FEATURE_ATOMIC_TX") || set("CARGO_FEATURE_PUBLISH_TARGETS"))
        && set("CARGO_FEATURE_LISTEN");
    if promises {
        println!("cargo:rustc-cfg=wz_promises");
    }
    // One form of an operation's writes for each form of the locks. Where a writer can stand behind
    // the session's lock (another thread, each face's place a lock of its own), an operation
    // decides what it sends under that lock and writes it to each face after it
    // (`src/engine/plan.rs`). Where none can, it writes to each face under the session's lock,
    // one face's place at a time, none held across faces: one thread has no one behind the lock,
    // so a plan buys nothing there and would cost its room in every session of an image without
    // a heap; in the one-lock form the write is made under that lock.
    let plans = threads && !one_lock && !send_lock;
    if plans {
        println!("cargo:rustc-cfg=wz_plans");
    }
    // Where a group's send place is a lock of its own, which a put keeps for its whole chain, the
    // group's read waits for no holder of it: it leaves what it owes, its own JOIN and KeepAlive
    // among it, for the next holder to say ahead of its own (`Session::pay_group`), as a node's
    // router leaves what it routes to the group.
    println!("cargo:rustc-check-cfg=cfg(wz_read_leaves)");
    if plans && set("CARGO_FEATURE_GROUP") {
        println!("cargo:rustc-cfg=wz_read_leaves");
    }
    // Every send ends in the call that makes it, the read's own among them: one that may not be
    // dropped waits there for its link's room, as zenoh-pico's send waits in its socket's write
    // (`docs/design/reader-stops-for-room.md`, section 7). Not where `reader-never-waits` is
    // named, and not where the wait would hold the lock the read needs: the one-lock form, whose
    // every send is made under the session's lock.
    let in_place = !never_waits && !one_lock;
    if in_place {
        println!("cargo:rustc-cfg=wz_in_place");
    }
    // Where a session takes faces, its read sends the KeepAlives that fall due between two of the
    // records it hands and while a callback waits (`Session::keep_links`). Not where the sends share
    // a lock and end in their calls: one may hold that lock for as long as its link has no room.
    let keeps_between = takes_faces && !(send_lock && in_place);
    if keeps_between {
        println!("cargo:rustc-cfg=wz_keeps_between");
    }
    // Where a group's JOIN and KeepAlive leave beside the step that reads its members too: between
    // two of the records a read hands, or by a thread that sends the session's KeepAlives beside it
    // (`Session::keep_groups`).
    if set("CARGO_FEATURE_GROUP")
        && (keeps_between
            || set("CARGO_FEATURE_LEASE_BESIDE_READ")
            || set("CARGO_FEATURE_PACED_WINDOW"))
    {
        println!("cargo:rustc-cfg=wz_group_beside");
    }
    // Where the thread that keeps the groups beside the read may find one's place held by a send,
    // each face's place a lock of its own: that send rings it as it lets go
    // (`Session::keep_groups_beside`).
    if set("CARGO_FEATURE_GROUP")
        && plans
        && (set("CARGO_FEATURE_LEASE_BESIDE_READ") || set("CARGO_FEATURE_PACED_WINDOW"))
    {
        println!("cargo:rustc-cfg=wz_group_rings");
    }
    // The dial role's one face, whose sends hold its own place (on one thread too): a blocking
    // send holds that place and lets go of it, and not of the session's lock, for its wait for the
    // link's room.
    let dial_alone = !one_lock && !takes_faces && !send_lock;
    if dial_alone {
        println!("cargo:rustc-cfg=wz_dial_alone");
    }
    // One thread sends on that one face: nothing runs beside a send that waits for its room, so
    // the send waits on the face's link and asks it again.
    let one_link = !threads && !takes_faces;
    if one_link {
        println!("cargo:rustc-cfg=wz_one_link");
    }
    // The peer of a link a session closes may be a session of the same thread, which reads and ends
    // its stream only as the program steps it: the close leaves its links to the other sessions'
    // reads (`wz_runtime_coop::reading_out`). Only a session that listens takes another of its
    // program's as a peer over a stream.
    if !threads && set("CARGO_FEATURE_LISTEN") {
        println!("cargo:rustc-cfg=wz_reads_out_beside");
    }
    // A put lets go of what keeps its links between the take that decides it and the last of its
    // legs, so every one of them may be lost to it there: it waits for its links' room with nothing
    // held, pauses between the passes of its admission retry, or asks its faces for promises before
    // it sends to any. The dial role's one face is decided again on each pass.
    let retries = set("CARGO_FEATURE_ADMISSION_RETRY") && set("CARGO_FEATURE_LISTEN");
    let many_legs = !in_place || retries || promises;
    if pushes && !dial_alone && !one_link && many_legs {
        println!("cargo:rustc-cfg=wz_puts_let_go");
    }
    // The drop a put is told of is its links' own, which each counted: the put of a peer goes on past
    // it (`Session::past_its_drop`).
    if pushes && !one_lock && (!dial_alone || one_link) {
        println!("cargo:rustc-cfg=wz_peer_puts_go_on");
    }
    // Where that take is followed by one write to each face, under the send lock, and by nothing
    // else, the write that finds no link is what learns the link lost.
    if pushes && send_lock && !many_legs {
        println!("cargo:rustc-cfg=wz_lane_finds_lost");
    }
    // The links wait for their own room (`SessionRuntime::LINKS_WAIT_FOR_ROOM`).
    if one_link || in_place {
        println!("cargo:rustc-cfg=wz_links_wait");
    }
    // Where a body waits for room with the session's send lock held: each link's send, where sends
    // wait in place, and a put's leg on a group, which asks its room in its call under that lock
    // (`direct::Session::group_ask`). Every such body is named here, and here alone.
    let lock_held_in_room_wait = send_lock && (in_place || set("CARGO_FEATURE_GROUP"));
    if lock_held_in_room_wait {
        println!("cargo:rustc-cfg=wz_lock_held_in_room_wait");
    }
    // A droppable publish that finds the session, or its face's place, held by another send waits
    // its `wait_before_drop` out (`tx-held-wait`): not where one thread runs the one link, whose
    // send no other holds anything from.
    let held_waits = set("CARGO_FEATURE_TX_HELD_WAIT") && !one_link;
    if held_waits {
        println!("cargo:rustc-cfg=wz_held_waits");
    }
    // Where the lock it finds held may be held by a send that waits for room, it waits for its turn
    // in that lock's line, and has for its links and groups what the turn left of its one wait.
    println!("cargo:rustc-check-cfg=cfg(wz_held_turns)");
    let held_turns = pushes && held_waits && ((one_lock && takes_faces) || lock_held_in_room_wait);
    if held_turns {
        println!("cargo:rustc-cfg=wz_held_turns");
    }
    // Where a put's sends end in their call on more than one link, each waits for its link's room in
    // turn, and one that may be dropped has for the next what is left of its one wait
    // (`SendWait::left_in_turn`).
    println!("cargo:rustc-check-cfg=cfg(wz_waits_in_turn)");
    let groups_beside = set("CARGO_FEATURE_MULTICAST_BESIDE_UNICAST");
    if pushes && in_place && (set("CARGO_FEATURE_LISTEN") || groups_beside || held_turns) {
        println!("cargo:rustc-cfg=wz_waits_in_turn");
    }
    // The same of each group a put is sent on under the lock its sends share, which every form asks
    // for room in the call: of several groups, of one beside links, and of one alone behind a turn.
    println!("cargo:rustc-check-cfg=cfg(wz_groups_in_turn)");
    if pushes && set("CARGO_FEATURE_GROUP") && one_send_place && (held_turns || groups_beside) {
        println!("cargo:rustc-cfg=wz_groups_in_turn");
    }
    // A blocking send that waits for a face's room with nothing held marks the face, and a
    // droppable send that reaches a marked face is dropped there, where another thread's sends
    // can take the room the wait is for: a read task beside the program's calls, in every form of
    // its locks. A send that waits in place holds the send lock, which a droppable one tries.
    let behind_waiters = pushes && threads && !in_place;
    if behind_waiters {
        println!("cargo:rustc-cfg=wz_behind_waiters");
    }
    // Where a face's send place is held apart from the session's lock (not one place for every
    // face, not the one-lock form's flag, not one thread's one link), a droppable publish that
    // finds the place held waits for its turn on it (`Session::place_in_turn`): a send that waits
    // for its link's room, or its group's, holds no place, so every holder lets go once its write is
    // done.
    let place_turns = pushes && !one_lock && !one_send_place && (threads || takes_faces);
    if place_turns {
        println!("cargo:rustc-cfg=wz_place_turns");
    }
    // Where another thread may hold the place past that wait, what is kept out of it asks whether the
    // session closed meanwhile before it is dropped (`Session::outlasted`).
    println!("cargo:rustc-check-cfg=cfg(wz_kept_out)");
    let kept_out = place_turns && threads;
    if kept_out {
        println!("cargo:rustc-cfg=wz_kept_out");
    }
    // Where the faces share the session's send lock and no send waits for room with it held, a
    // droppable publish that finds that lock held waits for its turn on it the same way
    // (`Session::send_to_publish`).
    let lock_turns = pushes && send_lock && !lock_held_in_room_wait;
    if lock_turns {
        println!("cargo:rustc-cfg=wz_lock_turns");
    }
    // What a droppable publish waits for on the session's lock is a part of its one wait before a
    // drop too (`Session::live_in_turn`), so a holder that does not run holds it up for no longer:
    // where that lock keeps a line a thread stands in for a time, which the host's does, where the
    // session's clock is read with the lock let go of, and where no wait for room is made with a
    // lock held that the publish takes before it.
    let host_lock = set("CARGO_FEATURE_STD") || set("CARGO_FEATURE_HOST_SYS");
    let session_turns =
        behind_waiters && !one_lock && takes_faces && !lock_held_in_room_wait && host_lock;
    if session_turns {
        println!("cargo:rustc-cfg=wz_session_turns");
    }
    // Where a droppable send dropped behind another sender on one of a session's faces may be
    // dropped on every face instead, as the `held-publish-drop` policy says, each face is judged
    // before any is sent: only where another thread's send can hold a face, and more than one face
    // can be up. Where sends wait in place, the send lock a droppable put finds held drops it on
    // every face whatever the policy, as zenoh-pico's transmit lock does.
    if pushes && threads && takes_faces && !in_place {
        println!("cargo:rustc-cfg=wz_drops_whole");
    }
    // The names below each stand for one part of the send machinery that more than one kind of
    // send shares: the part is built where any send that uses it is, and named by that use.
    let queries = set("CARGO_FEATURE_QUERY");
    let filter_links = set("CARGO_FEATURE_FILTER_LINKS");
    // A send written face by face after the take that decided it, each leg telling what its link
    // made of it (`LegFate`) and naming the send its link keeps a cut chain for: every put, and a
    // get's request where its legs are written after its take (`wz_request_after_take`) or by
    // passes that go on from it (`wz_request_passes`).
    let request_after_take = queries && (send_lock || (face_places && (plans || !in_place)));
    // Where every face is sent under the session's lock, by the one-lock form or by one thread
    // whose faces share that one place, a get's request is sent as a put is there: once to each
    // face in the take that decides it, and to those whose link had no room in passes after it.
    let request_passes = queries && !(face_places || send_lock || dial_alone || in_place);
    let send_legs = pushes || request_passes || request_after_take;
    // A get's issue that waits for its links' room with nothing of the session held, where a link
    // may be taken apart meanwhile, keeps the get standing by a leg of its own.
    // The dial role's one face is told a request by the plan of the take that decides the get.
    let request_planned = queries && dial_alone && plans && !in_place;
    if ((request_passes || request_after_take) && !in_place) || request_planned {
        println!("cargo:rustc-cfg=wz_issue_waits");
    }
    // Such an issue waits by passes with nothing held, within the get's own deadline too
    // (`SendWait::ends_by`): not one whose request is a plan's, nor one that waits on its one link.
    if (request_passes || request_after_take) && !in_place && !one_link {
        println!("cargo:rustc-cfg=wz_request_waits");
    }
    if request_planned {
        println!("cargo:rustc-cfg=wz_request_planned");
    }
    // A get's request is written to each face once the take that decided the get is let go of, as
    // a put's leg is, where another thread can stand behind the session's lock and each face's
    // link is lent apart from it: under the send lock, or under the face's own place, which one
    // thread's sends hold too and wait for their room beside. It then needs no plan: nothing waits
    // for its legs but the get itself.
    if request_after_take {
        println!("cargo:rustc-cfg=wz_request_after_take");
    }
    // Each face's place held alone, not the send lock every face shares.
    let request_places = request_after_take && !send_lock;
    if request_places {
        println!("cargo:rustc-cfg=wz_request_places");
    }
    if request_passes {
        println!("cargo:rustc-cfg=wz_request_passes");
    }
    if send_legs {
        println!("cargo:rustc-cfg=wz_send_legs");
    }
    // A send that may wait for its links' room with nothing held (`Session::until_room`), and
    // writes the changes of the declarations its faces are owed before it: a send written face by
    // face after its take, and every write of a plan. None where each send waits in place.
    let send_waits = (send_legs || plans) && !in_place;
    if send_waits {
        println!("cargo:rustc-cfg=wz_send_waits");
    }
    // What a batch window holds waits so too for the room its link refused it
    // (`Session::end_windows`). A link that waits in its call waits for that batch there.
    if send_waits && !one_link {
        println!("cargo:rustc-cfg=wz_windows_wait");
    }
    // A face's link lent with its place waited for (`DirectRow::lend_actions`): by a send written
    // after its take or the router, and by an order to close and a reading of the counts.
    println!("cargo:rustc-check-cfg=cfg(wz_lends_actions)");
    let sends_lend = (send_waits || in_place)
        && (set("CARGO_FEATURE_ROUTER")
            || (send_lock && (send_legs || set("CARGO_FEATURE_QUERYABLE"))));
    // The second kind walks every face, under the session's lock where it keeps each place
    // (`Session::under_places`).
    println!("cargo:rustc-check-cfg=cfg(wz_reads_links)");
    let reads_links =
        set("CARGO_FEATURE_SESSION_CLOSE_INGRESS") || set("CARGO_FEATURE_TRANSPORT_STATS");
    if reads_links {
        println!("cargo:rustc-cfg=wz_reads_links");
    }
    if sends_lend || reads_links {
        println!("cargo:rustc-cfg=wz_lends_actions");
    }
    // A pass of such a send asks of a face it finds by its place whether another send's wait stands
    // ahead there (`Session::passes_over`). A put's walk over the faces' own places reads what the
    // face owes off the face it holds, so there the plan's writes, the promises and the request
    // written after its take are what ask by the place.
    if send_waits
        && !one_link
        && (pushes || !send_lock)
        && (!face_places || plans || promises || request_places)
    {
        println!("cargo:rustc-cfg=wz_passes_over");
    }
    let queryables = set("CARGO_FEATURE_QUERYABLE");
    // What the session's reader keeps of the answers its links had no room for (`src/engine/owed.rs`,
    // `src/engine/parked.rs`): none where each send, the reader's among them, waits in place.
    let owes_answers = queryables && !in_place;
    // A subscriber's column is told once a link that had no room for its get has some, by the marks
    // the reader's look at what it owes a link walks (`src/engine/unasked.rs`).
    let asks_again = owes_answers && queries && set("CARGO_FEATURE_ADVANCED");
    if asks_again {
        println!("cargo:rustc-cfg=wz_asks_again");
    }
    // What a periodic job puts stands back from a link that owes its stack a write, by the same marks
    // (`src/engine/direct/beats.rs`), where a link of the runtime may be left owing one.
    let beats_wait =
        owes_answers && pushes && set("CARGO_FEATURE_TICKER") && stated(LINK_OWES) == Some(true);
    if beats_wait {
        println!("cargo:rustc-cfg=wz_beats_wait");
    }
    let replays = owes_answers && set("CARGO_FEATURE_REPLAY_CACHE");
    // The marks a face is looked at again by (`owed::OwedAnswers::ask_puts`).
    if replays || asks_again || beats_wait {
        println!("cargo:rustc-cfg=wz_looks_again");
    }
    // A put may go to fewer faces than it reaches (`Session::put_goes_to`).
    if replays || beats_wait {
        println!("cargo:rustc-cfg=wz_put_narrows");
    }
    // Such an answer goes on in the turns of a session whose replays are paced, where its maker is told
    // to come back for the rest (`Session::waits_its_turn`).
    if owes_answers && replies_together {
        println!("cargo:rustc-cfg=wz_replies_paced");
    }
    if owes_answers {
        println!("cargo:rustc-cfg=wz_owes_answers");
        // Each link keeps those replies in a store of its own where the open may reserve the stores'
        // addresses and touch none of their pages; elsewhere the links share the session's one
        // (`src/engine/owed.rs`).
        if set("CARGO_FEATURE_HOST_PAGES") {
            println!("cargo:rustc-cfg=wz_replies_by_link");
        }
    }
    // A send that may not be dropped and waits with nothing held waits for as long as each link's peer
    // takes what it was sent (`Session::progress_left_us`): where the session answers queries, and
    // where a stack may leave its links owing and their send places are held apart from what the
    // session's lock and a lock of every send hold. The one link of a session of one thread waits for
    // its own room.
    let links_owe = stated(LINK_OWES) == Some(true);
    let peer_progress =
        send_waits && !one_link && (owes_answers || (links_owe && (plans || !threads)));
    if peer_progress {
        println!("cargo:rustc-cfg=wz_peer_progress");
    }
    // The tests of a full group step the session's own lease task beside its read
    // (`Session::own_lease_turn`) where the build carries that task and one of them:
    // `tests::group_congested::untold` or `tests::group_congested::own_sends`. Stated once here: the
    // body follows it, and so does each test that steps it where it stands.
    println!("cargo:rustc-check-cfg=cfg(wz_own_lease_tests)");
    let all = |features: &[&str]| features.iter().all(|feature| set(feature));
    let untold = all(&[
        "CARGO_FEATURE_APP_TRANSPORT",
        "CARGO_FEATURE_INTEREST_ANSWER",
        "CARGO_FEATURE_LIVELINESS",
    ]);
    let own_sends = all(&[
        "CARGO_FEATURE_LINK_FACTS",
        "CARGO_FEATURE_LISTEN",
        "CARGO_FEATURE_UDP_LISTEN",
    ]) && face_places
        && peer_progress
        && !set("CARGO_FEATURE_MULTICAST_SEND_HOLD");
    // With `lease-beside-read` a build that joins groups keeps them beside its read
    // (`wz_group_beside`).
    if all(&[
        "CARGO_FEATURE_STD",
        "CARGO_FEATURE_GROUP",
        "CARGO_FEATURE_LEASE_BESIDE_READ",
        "CARGO_FEATURE_MULTICAST_BESIDE_UNICAST",
        "CARGO_FEATURE_PUSH",
        "CARGO_FEATURE_QUERY",
        "CARGO_FEATURE_QUERYABLE",
        "CARGO_FEATURE_THREADS",
    ]) && (untold || own_sends)
    {
        println!("cargo:rustc-cfg=wz_own_lease_tests");
    }
    // The wait on one link of a send may end before the wait on another.
    if peer_progress || set("CARGO_FEATURE_LINK_SETTINGS") {
        println!("cargo:rustc-cfg=wz_links_end_apart");
    }
    // A link that a message that may be dropped waited for in vain keeps where its peer took one
    // message more, until which none waits for it again (`PeerProgress::falls_behind`): read
    // under a send place held apart from what the session's lock and a lock of every send hold.
    if peer_progress && pushes && links_owe && (plans || !threads) {
        println!("cargo:rustc-cfg=wz_drop_marks");
    }
    // A reply waits as such a send does: one its link has no room for and the session no place to
    // hold, made in its query's callback or, where its write is made in the take that decided it, by
    // the program's own thread (`Session::reply_lacks_room`), and each of that thread where the write
    // comes after it.
    let replies_wait = owes_answers && peer_progress;
    let reads_on = replies_wait && stated(LINK_OWES) == Some(true);
    if replies_wait {
        println!("cargo:rustc-cfg=wz_replies_wait");
        // One made in its query's callback reads on the links nothing else reads meanwhile
        // (`Session::read_on`), where a link of the runtime is read ahead of its step.
        if reads_on {
            println!("cargo:rustc-cfg=wz_reads_on");
        }
    }
    // The answers to a link stand in one line: one that waits for the link's room and those the
    // session's reader holds for it take turns at that room, where another thread's sends wait beside
    // the reader (`FaceLine` in `src/engine.rs`).
    if replies_wait && behind_waiters {
        println!("cargo:rustc-cfg=wz_replies_in_line");
    }
    // The replies of an answer wait in an open frame whose link, where each send ends in its call,
    // keeps none it has no room for: a query whose held reply was lost so is ended with no Final.
    if queryables && in_place && set("CARGO_FEATURE_QUERY_REPLIES_WITH_FINAL") {
        println!("cargo:rustc-cfg=wz_holds_in_call");
    }
    // Whether a send of the calling thread may wait for its links' room
    // (`Session::waits_for_no_room`): asked by every send that waits for room with nothing held,
    // by a queryable's reply, by a put, and by a get on the one link of one thread.
    if !in_place && ((send_waits && !one_link) || pushes || owes_answers || (queries && one_link)) {
        println!("cargo:rustc-cfg=wz_room_asks");
    }
    // A flush or a stop of a client waits after its step for what its link still owes its stack
    // (`Session::written_or_wait`), where a link of the runtime may be left owing
    // (`wz_runtime_link_owes`). Where each write ends in its call, the step answers it.
    let window_waits =
        (send_waits || one_link || in_place || owes_answers) && stated(LINK_OWES) == Some(true);
    if window_waits {
        println!("cargo:rustc-cfg=wz_window_waits");
    }
    // The session's table of rooms keeps what each room is waited for by (`RoomPlace::on`) wherever a
    // wait asks for it (`LinkRooms::room_of`): a wait that could not name its room would look for it.
    println!("cargo:rustc-check-cfg=cfg(wz_rooms_named)");
    let window_rooms = set("CARGO_FEATURE_SEND_WAIT") && send_waits && !one_link && window_waits;
    if held_waits || set("CARGO_FEATURE_GROUP") || window_rooms {
        println!("cargo:rustc-cfg=wz_rooms_named");
    }
    // A message its last pass left with no room on a link is lost on that link by no send of the
    // link's own: a sender's that waits for none, and a retried put's or an all-or-none put's, whose
    // offers and askings count nothing.
    let gives_up = pushes
        && set("CARGO_FEATURE_LISTEN")
        && (set("CARGO_FEATURE_ADMISSION_RETRY") || set("CARGO_FEATURE_ATOMIC_TX"));
    let counts_refused = set("CARGO_FEATURE_LINK_FACTS") && !one_link && (send_waits || gives_up);
    if counts_refused {
        println!("cargo:rustc-cfg=wz_counts_refused");
    }
    // A take of the session made for a message that waits for room, or that counts what became of it,
    // says by what wait of the message's it may wait for the session (`StateTurn`).
    let counts_drops = set("CARGO_FEATURE_LINK_FACTS")
        && ((face_places && pushes) || (set("CARGO_FEATURE_GROUP") && (face_places || send_lock)));
    let state_turns = (send_waits && !one_link) || counts_refused || counts_drops;
    // A put that goes on past a wait to faces no pass of that wait asked: those a gateway of its
    // region lets in meanwhile, and those the router sends itself. What the wait's links refused is
    // judged once these are done.
    let goes_past =
        set("CARGO_FEATURE_ROUTER") || (set("CARGO_FEATURE_GOSSIP") && (face_places || send_lock));
    if counts_refused && pushes && goes_past {
        println!("cargo:rustc-cfg=wz_judges_later");
    }
    // A put that passes a face again, after a wait for its room or a retry's pause, may find the
    // link it waited on gone, and is then the send that link failed.
    let waits_find_lost =
        pushes && !one_link && (send_waits || (send_legs && !dial_alone && many_legs));
    if waits_find_lost {
        println!("cargo:rustc-cfg=wz_waits_find_lost");
    }
    // Whether a wait keeps what its passes say of their legs (`SendWait::says`): read where some wait's
    // say nothing, its links' own sends saying it, and where what no link took is counted for the wait's
    // message (`Session::count_refused`).
    let some_unsaid = plans || replies_wait || ((one_lock || send_lock) && behind_waiters);
    if set("CARGO_FEATURE_LINK_FACTS")
        && waits_find_lost
        && ((some_unsaid && !dial_alone) || send_waits)
    {
        println!("cargo:rustc-cfg=wz_legs_said");
    }
    // What the session's policy answers of a write no link took is read with no take of its lock.
    if window_waits
        || waits_find_lost
        || (pushes && send_lock && !many_legs)
        || (pushes && (set("CARGO_FEATURE_LOCAL_SUBSCRIBER") || set("CARGO_FEATURE_GROUP")))
    {
        println!("cargo:rustc-cfg=wz_answers_unsent");
    }
    // A send waits for its link's room with nothing of the session held while another thread may take
    // the link apart: it names the link's socket under a hold of the link (`HeldLinks`), as a send and a
    // close name the socket a full group sends by.
    let sleeps_on_link = threads && (window_waits || (behind_waiters && held_waits));
    // Such a wait on the room of one link (`LinkRooms::sleep_on`).
    if sleeps_on_link {
        println!("cargo:rustc-cfg=wz_sleeps_on_link");
    }
    let waits_beside = sleeps_on_link || (threads && set("CARGO_FEATURE_GROUP"));
    if waits_beside {
        println!("cargo:rustc-cfg=wz_waits_beside");
    }
    // A row's last link may be held past its end, by a send that holds its place or by such a wait: the
    // row takes no link meanwhile, and its dial is left for later.
    if (threads && !one_lock) || waits_beside {
        println!("cargo:rustc-cfg=wz_rows_wait");
    }
    // A try of the session's lock that waits for nothing (`Session::try_lock`): a droppable put's
    // take where another send may hold the session and no send lock is tried before it, and in
    // every build the one its filter is judged under (`Session::way_judged_first`).
    if pushes {
        println!("cargo:rustc-cfg=wz_session_tries");
    }
    // The program's own writes, a put and a get: each names a key of the program's (`sent_wire`)
    // and may be made through a write filter's row (`Session::filter_row`).
    if pushes || queries {
        println!("cargo:rustc-cfg=wz_program_writes");
    }
    // A write filter's match narrowing what a write reaches (`FilterMatch`): a put's, and the
    // links a filter's own row reaches (`filter-links`).
    if pushes || filter_links {
        println!("cargo:rustc-cfg=wz_filter_matches");
    }
    // What a row's links reach (`Reach::new`): a put's, a get's and a filter's row.
    if pushes || queries || filter_links {
        println!("cargo:rustc-cfg=wz_row_reaches");
    }
    // A reach that turns on the node at a face's far end (`Reach::asks_peer`): a write or a get
    // addressed to nodes, and a put a gate of its publisher's holds.
    if set("CARGO_FEATURE_PUBLISH_TARGET")
        || set("CARGO_FEATURE_GET_TO_PEER")
        || set("CARGO_FEATURE_LINK_HISTORY_GATE")
    {
        println!("cargo:rustc-cfg=wz_reach_asks_peer");
    }
    // The session's state taken for a send under its lock (`Session::live_to_send`): a put's where
    // another send may hold the session and the put waits for no turn on it, each send of a form that sends under that lock
    // (`Session::live_on_link`), and what the groups and the registry of the session's transports
    // counted, read under the same hold.
    if (pushes && !one_link && !session_turns)
        || one_send_place
        || (face_places && !plans)
        || (set("CARGO_FEATURE_TRANSPORT_STATS")
            && (set("CARGO_FEATURE_GROUP") || set("CARGO_FEATURE_ADMIN_SPACE")))
    {
        println!("cargo:rustc-cfg=wz_live_sends");
    }
    // A publish sent face by face where each face keeps its own place, a group's leg among them. A
    // session that publishes nothing steps its faces' windows alone (`Session::step_face_windows`).
    let face_writes = face_places && pushes;
    if face_writes {
        println!("cargo:rustc-cfg=wz_face_writes");
    }
    // The faces a reach takes, read before the legs are written apart from the take
    // (`Session::faces_reached`): every write where each face keeps its own place, and a put's
    // and a get's under the send lock.
    if (face_places || send_lock) && (pushes || queries) {
        println!("cargo:rustc-cfg=wz_reached_faces");
    }
    // A fan-out of one write over the session's faces, whose outcome is a `FanoutError`: a send
    // written face by face after its take, and a write where each face keeps its own place.
    if send_legs || face_writes {
        println!("cargo:rustc-cfg=wz_fans_out");
    }
    // A walk of every face that is up (`EngineState::up_wires_at`): a write's under one send place,
    // and the duties that read every face's link.
    let walks_up_wires = !(face_places || send_lock)
        || set("CARGO_FEATURE_PACED_WINDOW")
        || set("CARGO_FEATURE_KEY_WIRE_FORMS")
        || set("CARGO_FEATURE_STATIC_KEY_IDS");
    if walks_up_wires {
        println!("cargo:rustc-cfg=wz_walks_up_wires");
    }
    // A walk of the wires of the faces a reach takes (`EngineState::up_wires_on`): the walk of every
    // face up, a get asked under the take that decides it, and a put sent under one send place, on
    // the dial role's one face, under its promises or to the nodes of a set. A write or a get whose
    // legs go out past its take reads its faces from the kept set (`Session::faces_reached`). A put
    // that goes both on a link and to a group is given its number under that take
    // (`Session::number_both_ways`).
    let two_ways = pushes && set("CARGO_FEATURE_GROUP") && set("CARGO_FEATURE_GROUP_LINK_ONCE");
    if two_ways {
        // A build that joins no group, or puts nothing, says nothing two ways.
        println!("cargo:rustc-cfg=wz_two_ways");
    }
    let asks_in_take = queries && !request_after_take;
    let puts_on_wires = pushes
        && (set("CARGO_FEATURE_PUBLISH_TARGETS")
            || two_ways
            || !(face_places || send_lock)
            || (!face_places
                && set("CARGO_FEATURE_LISTEN")
                && (set("CARGO_FEATURE_ATOMIC_TX") || set("CARGO_FEATURE_ADMISSION_RETRY"))));
    if walks_up_wires || asks_in_take || puts_on_wires {
        println!("cargo:rustc-cfg=wz_walks_reach");
    }
    // What a write or a get reaches of the faces and groups (`filter_scope::Reach`): a put's, a
    // get's, a filter's row's, a group's, a reach addressed to nodes, a put retried on admission,
    // and the walk of every face up.
    if pushes
        || queries
        || filter_links
        || set("CARGO_FEATURE_GROUP")
        || set("CARGO_FEATURE_PUBLISH_TARGET")
        || set("CARGO_FEATURE_GET_TO_PEER")
        || set("CARGO_FEATURE_LINK_HISTORY_GATE")
        || set("CARGO_FEATURE_ADMISSION_RETRY")
        || walks_up_wires
    {
        println!("cargo:rustc-cfg=wz_reaches");
    }
    // A walk of every face's set (`FaceSets::each`): a Push's subscribers' classes, a publish to
    // one node (`publish-target`), and a matching listener's count (`key-matching-listener`).
    if pushes || set("CARGO_FEATURE_PUBLISH_TARGET") || set("CARGO_FEATURE_KEY_MATCHING_LISTENER") {
        println!("cargo:rustc-cfg=wz_walks_face_sets");
    }
    // A set of the session's faces a write names (`DroppedOn`): a send that may wait for room with
    // nothing held, one written face by face after the take that decides it, and every write where
    // each face keeps its own place.
    if ((send_waits || send_legs) && !one_link) || face_places {
        println!("cargo:rustc-cfg=wz_face_sets");
    }
    // The set of a face looked up for a dispatch to lend (`registry::face_set`): what a Push, a
    // reply, a query, an Interest, a member's row or an interceptor reads of the face it came over,
    // and the key a declaration named by its number (`Hand::composed_key_len`).
    let face_set_lends = pushes
        || queries
        || queryables
        || [
            "CARGO_FEATURE_DECLARE",
            "CARGO_FEATURE_INTEREST_ANSWER",
            "CARGO_FEATURE_KEEPS_CLIENT_INTERESTS",
            "CARGO_FEATURE_KEYEXPR_DECLARE_ON_INTEREST",
            "CARGO_FEATURE_INTERCEPTORS",
            "CARGO_FEATURE_GROUP",
        ]
        .into_iter()
        .any(set);
    if face_set_lends {
        println!("cargo:rustc-cfg=wz_face_set_lends");
    }
    // What is handed to the program's subscribers past a walk's pin: a sample, and a token's
    // news (`liveliness`), which stop at the session's close.
    // A sample handed to the subscribers a fan reaches (`Walk::Sample`): a Push's, and a sample a
    // dispatch path hands (`link-dispatch`).
    let hands_samples = pushes || set("CARGO_FEATURE_LINK_DISPATCH");
    if hands_samples {
        println!("cargo:rustc-cfg=wz_hands_samples");
    }
    let hands_news = hands_samples || set("CARGO_FEATURE_LIVELINESS");
    if hands_news {
        println!("cargo:rustc-cfg=wz_hands_news");
    }
    // A pinned walk that hands a record to each call it makes (`Walk`): a sample, a token's news
    // or its history.
    if hands_news {
        println!("cargo:rustc-cfg=wz_walks_records");
    }
    // Reads from several threads lead and follow each other on the reader's seat where the read
    // steps each face under the face's locks (`src/engine/leader_seat.rs`): the one-lock form
    // steps every face under the session's lock, so its reads wait for the seat as one reader's do.
    let mut pushes_apart = false;
    let mut owners = false;
    if set("CARGO_FEATURE_CONCURRENT_READS") && !one_lock {
        println!("cargo:rustc-cfg=wz_leaders");
        // The threads of a read team past its first own faces, each waiting on its own in a
        // readiness set of its stack's (`src/engine/owners.rs`): only a session that takes faces
        // has faces of its own to give them, and only a host's stack (POSIX or Windows) makes a
        // set for them to wait on. An image whose threads are
        // a kernel's may be built for such a family too (a simulated board's), so the build says
        // the threads are the host's (`std` or `host-sys`).
        let family = std::env::var("CARGO_CFG_TARGET_FAMILY").unwrap_or_default();
        let host = (set("CARGO_FEATURE_STD") || set("CARGO_FEATURE_HOST_SYS"))
            && family
                .split(',')
                .any(|family| family == "unix" || family == "windows");
        if set("CARGO_FEATURE_READ_TEAM") && takes_faces && threads && host {
            println!("cargo:rustc-cfg=wz_owners");
            owners = true;
            // A close whose time ran out leaves the rest of it to the thread that keeps it waiting, as
            // that thread lets go: a note in the word of the host's lock, for the session's, or the
            // wake of a face's place, which names the session where each row keeps a record of it.
            if !send_lock && set("CARGO_FEATURE_TASK_DEADLINES") {
                println!("cargo:rustc-cfg=wz_close_hands_on");
            }
            // A path's receive task owns its links' faces.
            if set("CARGO_FEATURE_LINK_TASKS") {
                println!("cargo:rustc-cfg=wz_path_reads");
            }
        }
        // A read team's threads hand the Pushes they know by their bytes with nothing of the session
        // held, over the subscribers' rows the tables publish (`src/engine/push/published.rs`): the
        // team steps faces side by side on every message, where a lock taken for each Push makes a
        // convoy. A program's read beside one read task meets the session's lock seldom.
        if set("CARGO_FEATURE_READ_TEAM") && push_runs {
            println!("cargo:rustc-cfg=wz_pushes_apart");
            pushes_apart = true;
        }
    }
    // A wait that reads on sleeps on the sockets its session's groups receive by too, each under a hold
    // of what receives there (`HeldReads`).
    if reads_on && waits_beside && set("CARGO_FEATURE_GROUP") {
        println!("cargo:rustc-cfg=wz_holds_reads");
    }
    // A link's read keeps the keys its peer's ids name, each with the row it reached: with their texts
    // where a team's threads would meet on the session's lock for them, and else, in a build whose peers
    // name keys by a list every node holds, by where each lies, those its peer declared with them
    // (`src/engine/push/repeats.rs`).
    let listed = set("CARGO_FEATURE_STATIC_KEY_IDS") || set("CARGO_FEATURE_SHARED_KEY_IDS");
    let names_placed = push_runs && listed && !pushes_apart;
    if pushes_apart || names_placed {
        println!("cargo:rustc-cfg=wz_names_kept");
    }
    // A read of a face's set in place (`FaceSets::set`): the synced event, and the text of a name
    // kept by where it lies.
    if set("CARGO_FEATURE_DECLARATIONS_SYNCED_EVENT") || names_placed {
        println!("cargo:rustc-cfg=wz_face_set_reads");
    }
    // The tables of the engine's own whose rows no open writes (`src/engine/table_rows.rs`): the
    // gated publishers, the queries held (where the rows lie apart alone), the periodic jobs, the
    // queries waited for, the plans, the marks of the faces' owners and what the write filters keep.
    // Their rows lie apart from the fields the open writes where the session's block is the system's
    // pages and an arena is reserved in it, which leaves them no page of a session that uses none.
    println!("cargo:rustc-check-cfg=cfg(wz_rows_apart)");
    // Those of them that are tables of rows, made of `UnmadeRows`: the marks and what the write
    // filters keep are not.
    println!("cargo:rustc-check-cfg=cfg(wz_row_tables)");
    let row_tables = plans
        || set("CARGO_FEATURE_TICKER")
        || set("CARGO_FEATURE_REPLAY_CACHE")
        || set("CARGO_FEATURE_LINK_HISTORY_GATE");
    if row_tables {
        println!("cargo:rustc-cfg=wz_row_tables");
    }
    // Those whose rows the open is handed for their makers: every one but the queries held, whose
    // table is made over its rows as they are lent.
    println!("cargo:rustc-check-cfg=cfg(wz_rows_handed)");
    // Only where their rows lie apart: elsewhere the queries held and what the write filters keep
    // hold their rows themselves.
    let host_pages = set("CARGO_FEATURE_HOST_PAGES");
    let rows_handed = row_tables || owners || host_pages;
    if rows_handed {
        println!("cargo:rustc-cfg=wz_rows_handed");
    }
    if host_pages {
        println!("cargo:rustc-cfg=wz_rows_apart");
    }
    println!(
        "cargo:engine_rows={}",
        u8::from(set("CARGO_FEATURE_ENGINE_ROWS"))
    );
    println!("cargo:threads={}", u8::from(set("CARGO_FEATURE_THREADS")));
    println!("cargo:rustc-check-cfg=cfg(wz_interest_answer)");
    println!("cargo:rerun-if-env-changed={INTEREST_ANSWER}");
    let interest_answer = std::env::var(INTEREST_ANSWER).is_ok_and(|answers| answers == "1");
    if interest_answer {
        println!("cargo:rustc-cfg=wz_interest_answer");
    }
    // A verdict of the dispatch counts what the peers of the other faces declared: where the build
    // reads a Declare and holds a face beside the dial role's.
    println!("cargo:rustc-check-cfg=cfg(wz_counts_others)");
    if set("CARGO_FEATURE_DECLARE") && (set("CARGO_FEATURE_LISTEN") || set("CARGO_FEATURE_GROUP")) {
        println!("cargo:rustc-cfg=wz_counts_others");
    }
    println!("cargo:rustc-check-cfg=cfg(wz_initial_final)");
    if set("CARGO_FEATURE_DECLARE")
        && (interest_answer || set("CARGO_FEATURE_LISTEN") || set("CARGO_FEATURE_GROUP"))
    {
        println!("cargo:rustc-cfg=wz_initial_final");
    }
    // Each change of the declarations is sent as it is made, to each face whose link is up, and
    // nothing is kept of what a peer was told (`src/engine/replay/at_once.rs`): wherever every send
    // ends in its call, and, where the reader waits for no room, on one face and one thread, where
    // nothing stands behind a change that waits for the link's. That last not where the program's
    // own steps make the link's room (`app-transport`), where the router speaks for the session
    // (`router`), where the peer's Interests decide what it is told (`interest-answer`), each of
    // which names `reader-never-waits`, or where a refusal excludes the peer.
    let told_at_once = in_place
        || (one_link
            && !interest_answer
            && ![
                "CARGO_FEATURE_ROUTER",
                "CARGO_FEATURE_APP_TRANSPORT",
                "CARGO_FEATURE_INTEREST_ANSWER",
                "CARGO_FEATURE_DECLARATION_REFUSAL_EXCLUDES",
            ]
            .into_iter()
            .any(set));
    if told_at_once {
        println!("cargo:rustc-cfg=wz_told_at_once");
    }
    // A new link's sends stand behind the tokens its peer is to be told (`Replay::tokens_first`): one
    // that hears a put before the token of its publisher holds that publisher for one it knows
    // nothing of, and asks it for no history. Where a put comes back for what it found no room for.
    println!("cargo:rustc-check-cfg=cfg(wz_tokens_first)");
    let tokens_first = set("CARGO_FEATURE_LIVELINESS") && send_waits && !one_link && !told_at_once;
    if tokens_first {
        println!("cargo:rustc-cfg=wz_tokens_first");
    }
    // So do a group's sends behind each JOIN its members know this node anew by
    // (`GroupTx::say_tokens_first`), where that JOIN leaves under the row's own place.
    println!("cargo:rustc-check-cfg=cfg(wz_group_tokens_first)");
    if tokens_first && face_places && set("CARGO_FEATURE_GROUP") {
        println!("cargo:rustc-cfg=wz_group_tokens_first");
    }
    if state_turns || (set("CARGO_FEATURE_GOSSIP") && !told_at_once) {
        println!("cargo:rustc-cfg=wz_state_turns");
    }
    // A face's sends stand behind something its peer is told first (`Replays::sends_first_at`): the
    // tokens, or the topology list of a session that gossips.
    println!("cargo:rustc-check-cfg=cfg(wz_holds_sends)");
    if tokens_first || (set("CARGO_FEATURE_GOSSIP") && !told_at_once) {
        println!("cargo:rustc-cfg=wz_holds_sends");
    }
    // A link that owes its peer the end of the declarations it was told as it came up
    // (`wz_initial_final`) begins no chain of fragments before it: a send of one waits with nothing
    // held, as for its link's room. None where a send waits in its call, whose wait would hold
    // what the end leaves by.
    println!("cargo:rustc-check-cfg=cfg(wz_holds_chains)");
    println!("cargo:rustc-check-cfg=cfg(wz_put_rings)");
    println!("cargo:rustc-check-cfg=cfg(wz_keeps_puts)");
    println!("cargo:rustc-check-cfg=cfg(wz_lays_puts)");
    println!("cargo:rustc-check-cfg=cfg(wz_lays_on_groups)");
    println!("cargo:rustc-check-cfg=cfg(wz_legs_come_back)");
    // A place of the faces has a ring of puts written for whoever sends on it next
    // (`wz_session_core::laid_puts`), where the open may reserve its address and touch none of its pages, each
    // face's leg is sent under its own place and the reader sends what a place is owed.
    let put_rings = owes_answers && pushes && face_places && set("CARGO_FEATURE_HOST_PAGES");
    // A droppable put another thread's hold of a place keeps out past its wait is laid there, and its
    // caller goes on whether that thread runs or not.
    let lays_puts = put_rings && kept_out;
    if lays_puts {
        println!("cargo:rustc-cfg=wz_lays_puts");
        // A governed group judges a put by the parts it is written from, which one laid no longer has.
        if set("CARGO_FEATURE_GROUP") && !set("CARGO_FEATURE_ACCESS_ACL_MULTICAST") {
            println!("cargo:rustc-cfg=wz_lays_on_groups");
        }
    }
    // A droppable put is held to its one wait on the passes after its first too, each of which it makes
    // standing in the lines of the faces it waits on (`DropWait::comes_back`).
    if behind_waiters && face_places && (session_turns || lays_puts) {
        println!("cargo:rustc-cfg=wz_legs_come_back");
    }
    let mut keeps_puts = false;
    if set("CARGO_FEATURE_DECLARE")
        && (interest_answer || set("CARGO_FEATURE_LISTEN") || set("CARGO_FEATURE_GROUP"))
        && send_waits
        && !one_link
        && !told_at_once
    {
        println!("cargo:rustc-cfg=wz_holds_chains");
        // A put its link may not take before that end is kept in its place's ring, and leaves behind it.
        keeps_puts = put_rings;
    }
    if keeps_puts {
        println!("cargo:rustc-cfg=wz_keeps_puts");
    }
    if keeps_puts || lays_puts {
        println!("cargo:rustc-cfg=wz_put_rings");
    }
    // Whether a replay may tell its peer something ahead of its turns: a declaration a cache's
    // replay names, or all of them before the peer's Interest is answered.
    if !told_at_once && (set("CARGO_FEATURE_REPLAY_CACHE") || set("CARGO_FEATURE_INTEREST_ANSWER"))
    {
        println!("cargo:rustc-cfg=wz_tells_ahead");
    }
    // The dial role's one link lent alone to a send (`FaceTx::alone_wire`): a put's, and a change
    // of the declarations told at once where the reader waits for no room.
    let alone_sends = pushes || (told_at_once && !in_place);
    if alone_sends {
        println!("cargo:rustc-cfg=wz_alone_sends");
    }
    // The dial role's wire a hold of its place keeps (`FaceTx::alone_wire`): read where the place
    // is held apart from the session's lock, and by a send that holds that face alone.
    if !takes_faces && !send_lock && (!one_lock || alone_sends) {
        println!("cargo:rustc-cfg=wz_dial_wire");
    }
    println!("cargo:rustc-check-cfg=cfg(wz_interest_future)");
    println!("cargo:rerun-if-env-changed={INTEREST_FUTURE}");
    if std::env::var(INTEREST_FUTURE).is_ok_and(|keeps| keeps == "1")
        && set("CARGO_FEATURE_DECLARE")
    {
        println!("cargo:rustc-cfg=wz_interest_future");
    }
    for statement in &STATEMENTS {
        println!("cargo:rerun-if-env-changed={}", statement.var);
        let Some(cfg) = statement.cfg else {
            continue;
        };
        println!("cargo:rustc-check-cfg=cfg({cfg})");
        if stated(statement.var) == Some(true) {
            println!("cargo:rustc-cfg={cfg}");
        }
    }
    // A face's records are lent with what answers them only where a record is answered, names
    // the face's peer or is read by the shared memory the face's link negotiated; a build of none
    // drops a linked peer's Interest unread and replies to nothing.
    println!("cargo:rustc-check-cfg=cfg(wz_state_planes)");
    if [
        "CARGO_FEATURE_QUERYABLE",
        "CARGO_FEATURE_CONNECTIVITY",
        "CARGO_FEATURE_REMOTE_DECLARATION_WATCH",
        "CARGO_FEATURE_DECLARATIONS_SYNCED_EVENT",
    ]
    .into_iter()
    .any(set)
    {
        println!("cargo:rustc-cfg=wz_state_planes");
    }
}

/// Where the session's links take their buffers (docs/design/link-buffer-supply.md section 3): the build picks it when it is compiled, so a build of one
/// supply links nothing of the others. `src/lib.rs` names the links' kind by its cfg.
enum LinkSupply {
    /// Rows of the session's arena, laid out at the open (`wz_links_lent`): a receive buffer and
    /// one record of the batch for each link, as zenoh-pico keeps one buffer of each.
    Lent,
    /// The allocator, shaped as zenoh's pipeline shapes a link's (`wz_link_pipeline`): the batches of
    /// each priority's queue, made at the open or on traffic as the session's
    /// `transport/link/tx/queue/allocation/mode` says, and a pool of receive buffers as many as its
    /// `transport/link/rx/buffer_size` holds batches.
    Pipeline,
}

/// The supply this build's features choose: the pipeline's where `link-pipeline` is named, else the
/// arena's.
fn link_supply() -> LinkSupply {
    if set("CARGO_FEATURE_LINK_PIPELINE") {
        LinkSupply::Pipeline
    } else {
        LinkSupply::Lent
    }
}

/// Whether cargo set `feature` for this build.
fn set(feature: &str) -> bool {
    std::env::var_os(feature).is_some()
}

/// Whether the form of several threads holds each value a session lends its links under the
/// face's locks: a target with a host's lock (a POSIX or Windows one) and 8- and 64-bit atomics,
/// the terms the runtime builds `wz_runtime_coop::sync::HeldByThreads` by.
fn face_locks() -> bool {
    let host_lock = set("CARGO_CFG_UNIX") || set("CARGO_CFG_WINDOWS");
    let atomics = std::env::var("CARGO_CFG_TARGET_HAS_ATOMIC").unwrap_or_default();
    let has = |width: &str| atomics.split(',').any(|held| held == width);
    host_lock && has("8") && has("64")
}

/// Whether the environment withholds the face's locks (`WZ_COOP_VALUE_LOCKS=off`). Any other
/// value is refused: a misspelt word would otherwise build the host's form under a leg that
/// claims the other.
fn withheld() -> bool {
    match std::env::var(VALUE_LOCKS) {
        Err(std::env::VarError::NotPresent) => false,
        Ok(word) if word == "off" => true,
        other => panic!("{VALUE_LOCKS} is `off` or unset, not {other:?}"),
    }
}
