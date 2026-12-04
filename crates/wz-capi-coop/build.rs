// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The one statement of which builds keep the session's round of deliveries (`src/round.rs`) and
//! the work form that steps the faces as tasks of one set, as the cfg `wz_round` every use reads
//! (the engine's form among them: `src/form.rs`, `LockForm::SessionLock`), and of which storage
//! policy the session's tables take ([`TablePolicy`]), as the cfg of its name.
//!
//! The read that hands each record out as it is read (`direct`), the faces a session listening
//! takes and the groups it joins among them, hands out every sample, token, query, reply and
//! declaration watch's event itself, and puts nothing in the round: its text keeps none of what
//! hands a round out. A read task beside the program's calls (`threads`) reads that way too where
//! its values are held under the face's locks: it reaches a face's values with no session's lock
//! held, and a group's, of one thread's types, under that lock. A `threads` build keeps the round
//! where its target has no host's lock to make the face's locks of.
//!
//! The environment may withhold those locks from a build whose target would give them
//! (`WZ_COOP_VALUE_LOCKS=off`): the form of a `threads` image with no host lock, which keeps the
//! round, is then built on a host, whose tests have `std`. No feature can say it, since the
//! target is what gives the locks; a leg of the non-default tests gate builds the crate's tests
//! so, and it is the one host build that compiles the round.
//!
//! And of how the direct form's sends hold the faces they send on, where the read takes faces
//! past the dial role's (`listen`, `group`): each face's send place apart, taken before the
//! session's lock, as the cfg `wz_face_places` reads it, where `face-send-places` is named or a
//! read task beside the program's calls sends from another thread (`threads`); else one place for
//! every face, the session's lock on the one thread of the form, as the cfg `wz_one_send_place`
//! reads it (`src/engine/direct.rs`). A build whose only face is the dial role's has neither.
//! A hold of every face's send place kept across the program's calls (`transmit-hold`) is built,
//! as the cfg `wz_transmit_hold` reads it, where those places are locks a read task beside the
//! program's calls waits on: a `threads` build without the round.
//! Where a read task beside the program's calls steps the faces (`threads`, the round not kept),
//! an operation writes its sends to the faces after the session's lock, from a plan decided under
//! it, as the cfg `wz_plans` reads it (`src/engine/plan.rs`). Where such a build answers queries
//! (`queryable`), a Final a link has no room for stays in its query's row and is sent again, as
//! the cfg `wz_finals_kept` reads it. Where a blocking send's wait for a link's room is made with
//! nothing held, by the one wait every such send makes (`src/engine/room_wait.rs`): a build whose
//! read steps the dial role's one face itself, one that writes plans, and one that holds each
//! face's send place apart and listens, as the cfg `wz_room_waits` reads it. Where another thread's droppable send could take the room such a
//! wait is for (`threads`: a build that writes plans, or one that keeps the round and listens), a
//! droppable send is dropped on a face a blocking send waits on, as the cfg `wz_behind_waiters`
//! reads it.
//!
//! And of whether the build keeps the process's table of engines (`engine-rows`), through which
//! an `EngineHandle` reaches an engine, as the metadata key `engine_rows` of
//! `links = "wz_capi_coop"` (`1` kept, `0` not): a dependent reads it as
//! `DEP_WZ_CAPI_COOP_ENGINE_ROWS`. A feature of the dependent cannot say it, since Cargo unifies
//! this crate's features across the graph and any crate in it can turn the table on.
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
//! zenoh-pico's peer ends its push to a new peer with it.
//! Whether the core keeps a peer's Interest to answer what is declared later (`interest-future`)
//! is stated the same way, as the cfg `wz_interest_future`, from
//! `DEP_WZ_SESSION_CORE_INTEREST_FUTURE`: the engine reconciles a face's kept Interests with what
//! the application declared only where the core keeps them.

/// The environment word that withholds the face's locks a host's target would give ([`withheld`]).
const VALUE_LOCKS: &str = "WZ_COOP_VALUE_LOCKS";

/// The session core's statement of whether it answers a peer's Interest (`1` it does).
const INTEREST_ANSWER: &str = "DEP_WZ_SESSION_CORE_INTEREST_ANSWER";

/// The session core's statement of whether it keeps a peer's Interest to answer what is declared
/// later (`1` it does).
const INTEREST_FUTURE: &str = "DEP_WZ_SESSION_CORE_INTEREST_FUTURE";

fn main() {
    println!("cargo:rustc-check-cfg=cfg(wz_round)");
    println!("cargo:rustc-check-cfg=cfg(wz_face_places)");
    println!("cargo:rustc-check-cfg=cfg(wz_one_send_place)");
    println!("cargo:rustc-check-cfg=cfg(wz_transmit_hold)");
    println!("cargo:rustc-check-cfg=cfg(wz_plans)");
    println!("cargo:rustc-check-cfg=cfg(wz_finals_kept)");
    println!("cargo:rustc-check-cfg=cfg(wz_behind_waiters)");
    println!("cargo:rustc-check-cfg=cfg(wz_room_waits)");
    println!("cargo:rustc-check-cfg=cfg(wz_on_use)");
    println!("cargo:rustc-check-cfg=cfg(wz_face_spans)");
    let policy = table_policy();
    if matches!(policy, TablePolicy::OnUse) {
        println!("cargo:rustc-cfg=wz_on_use");
    }
    // Where the faces' sets lie: lent their rows from spans of the session's arena, and what each
    // peer writes from the session's pools, wherever the faces come and go (the region's head holds
    // their sets' headers, the arena their rows); a region of the dial role's face alone keeps its
    // one set's rows in the region.
    let takes_faces = set("CARGO_FEATURE_LISTEN") || set("CARGO_FEATURE_GROUP");
    if matches!(policy, TablePolicy::Region) && takes_faces {
        println!("cargo:rustc-cfg=wz_face_spans");
    }
    println!("cargo:rerun-if-env-changed={VALUE_LOCKS}");
    // Read whatever the target, so a word the script refuses is refused on every build.
    let withheld = withheld();
    let face_locks = face_locks() && !withheld;
    let threads = set("CARGO_FEATURE_THREADS");
    let round = threads && !face_locks;
    if round {
        println!("cargo:rustc-cfg=wz_round");
    }
    // Each link's send place is a lock another thread waits on only where the read task reads
    // beside the program's calls without the round.
    if threads && !round && set("CARGO_FEATURE_TRANSMIT_HOLD") {
        println!("cargo:rustc-cfg=wz_transmit_hold");
    }
    // A form that keeps the round reaches each link under the session's lock and holds no face's
    // send place at all.
    let face_places = !round && takes_faces && (threads || set("CARGO_FEATURE_FACE_SEND_PLACES"));
    if face_places {
        println!("cargo:rustc-cfg=wz_face_places");
    } else if !round && takes_faces {
        println!("cargo:rustc-cfg=wz_one_send_place");
    }
    // An operation decides what it sends under the session's lock and writes it to each face after
    // the lock (`src/engine/plan.rs`) where another thread may be kept waiting for that lock by a
    // face's write: one thread has no one behind it, and the round reaches each link under the
    // lock.
    if threads && !round {
        println!("cargo:rustc-cfg=wz_plans");
        if set("CARGO_FEATURE_QUERYABLE") {
            println!("cargo:rustc-cfg=wz_finals_kept");
        }
    }
    // A blocking send waits for its links' room with nothing held, the one way every such send
    // waits, where it can let go of what it holds: where the read steps the dial role's one face
    // itself (on one thread too), where a plan is written after the session's lock, and where
    // each face's send place is held apart.
    let dial_alone = !round && !takes_faces;
    if dial_alone || (threads && !round) || (face_places && set("CARGO_FEATURE_LISTEN")) {
        println!("cargo:rustc-cfg=wz_room_waits");
    }
    // A blocking send that waits for a face's room with nothing held marks the face, and a
    // droppable send that reaches a marked face is dropped there, where another thread's sends
    // can take the room the wait is for: a read task beside the program's calls with plans, the
    // dial role's face alone among them, or with the round where the session listens.
    if threads && (!round || set("CARGO_FEATURE_LISTEN")) {
        println!("cargo:rustc-cfg=wz_behind_waiters");
    }
    println!(
        "cargo:engine_rows={}",
        u8::from(set("CARGO_FEATURE_ENGINE_ROWS"))
    );
    println!("cargo:rustc-check-cfg=cfg(wz_interest_answer)");
    println!("cargo:rerun-if-env-changed={INTEREST_ANSWER}");
    let interest_answer = std::env::var(INTEREST_ANSWER).is_ok_and(|answers| answers == "1");
    if interest_answer {
        println!("cargo:rustc-cfg=wz_interest_answer");
    }
    println!("cargo:rustc-check-cfg=cfg(wz_initial_final)");
    if interest_answer || set("CARGO_FEATURE_LISTEN") || set("CARGO_FEATURE_GROUP") {
        println!("cargo:rustc-cfg=wz_initial_final");
    }
    println!("cargo:rustc-check-cfg=cfg(wz_interest_future)");
    println!("cargo:rerun-if-env-changed={INTEREST_FUTURE}");
    if std::env::var(INTEREST_FUTURE).is_ok_and(|keeps| keeps == "1") {
        println!("cargo:rustc-cfg=wz_interest_future");
    }
}

/// The storage policy of the session's tables (`wz_session_core::bounded::Storage`), chosen by when
/// the tables take their memory: at the open, as fields of the region the build lays out, whether
/// the arena after it is laid out when the build is compiled or from the config at the open
/// (`runtime-plan`); or at each table's first row (`tables-on-use`). `src/lib.rs` names the
/// policy's type by the cfg of its name, and every item that differs by it reads that cfg
/// (`wz_on_use`) and not a feature.
enum TablePolicy {
    /// Placed in the region the build lays out, at the open (`Region`), whether the arena after it
    /// is laid out when the build is compiled or from the config at the open (`runtime-plan`).
    Region,
    /// Taken from the allocator at each table's first row (`OnUse`, `wz_on_use`).
    OnUse,
}

/// The policy this build's features choose. `tables-on-use` takes the tables on use whichever way
/// their counts come, the build's region or the config, and whatever faces the session takes: the
/// sets of the faces beside its dial role's (`listen`, `group`) are counted with the dial face's
/// and built as each face first comes. A build that names none of the four is the region's.
fn table_policy() -> TablePolicy {
    if set("CARGO_FEATURE_TABLES_ON_USE") {
        TablePolicy::OnUse
    } else {
        TablePolicy::Region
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
