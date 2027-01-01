// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The build's conformance digest and the cfgs of its forms. The artifact a C program links, and
//! its SONAME, are `wz-capi-pico-lib`'s.

// `wz_script_alone` is no build's: `scripts/lib/leg_forms.py` compiles this script with it, by rustc
// and without the build dependencies, to ask which cfgs a form sets. Only what needs a build
// dependency, and states no cfg, stands under its absence.
#![allow(unexpected_cfgs)]

/// The cooperative engine's metadata saying whether it keeps the process's table of engines.
const ENGINE_ROWS: &str = "DEP_WZ_CAPI_COOP_ENGINE_ROWS";

/// The cooperative engine's metadata saying whether its sessions run a read task of their own.
const ENGINE_THREADS: &str = "DEP_WZ_CAPI_COOP_THREADS";

/// The session core's metadata saying whether the scheme of the link of QUIC datagrams is a tag
/// of its grammar (`link-quic-datagram`).
const QUIC_DATAGRAM: &str = "DEP_WZ_SESSION_CORE_QUIC_DATAGRAM";

/// The session core's metadata saying whether the scheme of the DTLS link is a tag of its grammar
/// (`link-dtls`).
const DTLS: &str = "DEP_WZ_SESSION_CORE_DTLS";

/// The features with a door that reads a struct the program sized whole (`src/sized_in.rs`,
/// `read_in`). `publish-retry` is not one: the write doors it opens judge their options and read
/// them in one body of their own, over the two halves of the same rule.
const READS_SIZED: [&str; 23] = [
    "ADVANCED_LENT_STORAGE",
    "APP_TRANSPORT",
    "PUBLICATION_OPTIONS",
    "PUBLISHER_SETTINGS",
    "ENTITY_SETTINGS",
    "KEY_SET_CLOSED",
    "LOG_SINK",
    "PLACED_CHANNELS",
    "LINK_SETTINGS",
    "SESSION_GROUPS",
    "TIME_BASE",
    "ENTROPY_SOURCE",
    "SEGMENT_SENDER",
    "SEND_WAIT",
    "GET_OPTIONS",
    "GET_TO_PEER",
    "SWITCH_DOORS",
    "REMOTE_DECLARATION_WATCH",
    "DECLARATIONS_SYNCED_EVENT",
    "OPEN_DECLARED",
    "MEMORY_PROVIDER",
    "OBJECT_POOL",
    "TASK_ATTRIBUTES",
];

/// [`READS_SIZED`]'s of the additional features, whose doors a library of their own may carry.
const ADDITIONAL_READS_SIZED: [&str; 6] = [
    "E2E_SENDER",
    "E2E_RECEIVER",
    "INSTANCE_KEY",
    "MESSAGE_PAYLOAD",
    "REPLAY_CACHE",
    "TRANSFER_ENDPOINT",
];

fn main() {
    // The conformance digest of this build, read from the configuration it was built with, which
    // `zext_library_get_conformance_digest` hands out (`src/conformance.rs`).
    #[cfg(not(wz_script_alone))]
    wz_conformance_build::emit("pico");
    // The features of the build by name, for the test that reads the headers a program of this
    // build compiles against (`src/owned_rows.rs`): a feature's variable is its name in capitals.
    let mut features: Vec<String> = std::env::vars()
        .filter_map(|(name, _)| {
            let feature = name.strip_prefix("CARGO_FEATURE_")?;
            Some(feature.to_ascii_lowercase().replace('_', "-"))
        })
        .collect();
    features.sort();
    println!(
        "cargo:rustc-env=WZ_CAPI_PICO_FEATURES={}",
        features.join(",")
    );
    // The core alone, without the doors of the additional features, which a library of their own
    // carries (`wz-capi-pico-ext`): set by the build of that form on this crate's own compile
    // (`cargo rustc -- --cfg wz_additional_apart`), never by a feature, since it takes doors out.
    println!("cargo:rustc-check-cfg=cfg(wz_additional_apart)");
    // The library of the additional doors (`wz-capi-pico-ext`), which compiles this crate's door
    // files under that same `cfg` and states itself by this one; never set for this crate.
    println!("cargo:rustc-check-cfg=cfg(wz_additional_library)");
    // Whether the cooperative engine of this build keeps the process's table of engines, through
    // which a holder's `downgrade` reaches its engine: stated by that crate's build script
    // (`links = "wz_capi_coop"`), since Cargo unifies its `engine-rows` across the graph and no
    // feature of this crate can say what it was built with. Absent with no cooperative engine.
    // Whether a config of the build may state what a session's arena is laid out by: a limit
    // (`config-limits`, `config-document`) or group rows (`session-groups`), which shape the
    // session as a limit does. Such a build carries the walk that lays a session out from its
    // config at the open (`wz-capi-coop`'s `runtime-plan`).
    println!("cargo:rustc-check-cfg=cfg(wz_config_lays_out)");
    let config_lays_out = ["CONFIG_LIMITS", "CONFIG_DOCUMENT", "SESSION_GROUPS"]
        .iter()
        .any(|feature| std::env::var_os(format!("CARGO_FEATURE_{feature}")).is_some());
    if config_lays_out {
        println!("cargo:rustc-cfg=wz_config_lays_out");
    }
    // Whether the build lays regions out when it is compiled, which its sessions open by
    // (`src/session.rs`, `PRESET_OPEN`). Where no config lays a session out, every session does.
    // Where one may, a region is a session's whose config lays out what the build laid out, and
    // any other walks its config: only on a host that pages its library in, where the regions of
    // a build that carries the walk too are read as an open asks one. An image that loads its
    // whole library keeps the walk alone.
    println!("cargo:rustc-check-cfg=cfg(wz_preset_regions)");
    let pages_in = std::env::var_os("CARGO_FEATURE_OS_HOST").is_some()
        && (std::env::var_os("CARGO_CFG_UNIX").is_some()
            || std::env::var_os("CARGO_CFG_WINDOWS").is_some());
    if !config_lays_out || pages_in {
        println!("cargo:rustc-cfg=wz_preset_regions");
    }
    // Whether the door that reports a session's facts tells of its limits (`src/ext_interface.rs`),
    // which the session's state then keeps the numbers of (`src/session_ext.rs`): the door is one
    // of the capabilities below, and what it tells is of the session's gets.
    println!("cargo:rustc-check-cfg=cfg(wz_limits_told)");
    let facts_door = [
        "E2E_SENDER",
        "E2E_RECEIVER",
        "E2E_SUPERVISION",
        "INSTANCE_KEY",
        "MESSAGE_CATALOG",
        "REPLAY_CACHE",
        "TRANSFER_ENDPOINT",
    ]
    .iter()
    .any(|feature| std::env::var_os(format!("CARGO_FEATURE_{feature}")).is_some());
    if facts_door && std::env::var_os("CARGO_FEATURE_QUERY").is_some() {
        println!("cargo:rustc-cfg=wz_limits_told");
    }
    // Whether the threads inside a body `zext_interface_run_in_callback` runs are noted for the
    // engine's waits (`src/ext_interface.rs`, `runs_body_here`): the door is built with those
    // capabilities, and a session of one thread waits for no callback.
    println!("cargo:rustc-check-cfg=cfg(wz_bodies_noted)");
    if facts_door && std::env::var_os("CARGO_FEATURE_MULTI_THREAD").is_some() {
        println!("cargo:rustc-cfg=wz_bodies_noted");
    }
    // Whether an open takes its session's block before it reads its config (`src/session.rs`,
    // `ahead_of`): where the build's memory is the host's pages, as the engine's own build asks
    // (`wz-capi-coop`'s `wz_open_ahead`).
    println!("cargo:rustc-check-cfg=cfg(wz_open_ahead)");
    if pages_in {
        println!("cargo:rustc-cfg=wz_open_ahead");
    }
    // A test build whose host's pages fault until they are committed (`wz-host-sync`): its sessions
    // commit their blocks in parts, which `tests/it/files/session_memory_door.rs` counts.
    println!("cargo:rustc-check-cfg=cfg(wz_commit_faults)");
    // Whether the process pools commit their pages in parts (`src/process_pool.rs`,
    // `Reserved::lay_late`): as asked (`commit-rows`), and on Windows, whose commit limit a page is
    // charged to as it is committed, where a POSIX host's is as it is written.
    println!("cargo:rustc-check-cfg=cfg(wz_pools_late)");
    if std::env::var_os("CARGO_FEATURE_COMMIT_ROWS").is_some()
        || std::env::var_os("CARGO_CFG_WINDOWS").is_some()
    {
        println!("cargo:rustc-cfg=wz_pools_late");
    }
    // Whether the build has a door that answers what an open takes (`src/open_measure.rs`): the plan
    // of a config, or the bytes of a region for its session.
    println!("cargo:rustc-check-cfg=cfg(wz_open_measured)");
    if ["CONFIG_PLAN", "OBJECT_POOL_REGION"]
        .iter()
        .any(|feature| std::env::var_os(format!("CARGO_FEATURE_{feature}")).is_some())
    {
        println!("cargo:rustc-cfg=wz_open_measured");
    }
    // Whether the objects of the target are ELF's, which alone have the section the build states
    // its plan in (`src/config_plan/record.rs`); nothing reads the record of any other target's.
    println!("cargo:rustc-check-cfg=cfg(wz_plan_record)");
    if elf_target() {
        println!("cargo:rustc-cfg=wz_plan_record");
    }
    println!("cargo:rustc-check-cfg=cfg(wz_engine_rows)");
    println!("cargo:rerun-if-env-changed={ENGINE_ROWS}");
    if std::env::var(ENGINE_ROWS).is_ok_and(|kept| kept == "1") {
        println!("cargo:rustc-cfg=wz_engine_rows");
    }
    // Whether that engine runs its sessions' reads on a task of theirs, which any crate of the
    // graph turns on: the single-threaded arm has no such engine to step (`src/lib.rs`).
    println!("cargo:rustc-check-cfg=cfg(wz_engine_threads)");
    println!("cargo:rerun-if-env-changed={ENGINE_THREADS}");
    if std::env::var(ENGINE_THREADS).is_ok_and(|threads| threads == "1") {
        println!("cargo:rustc-cfg=wz_engine_threads");
    }
    // Whether the session core names the scheme of the link of QUIC datagrams, which a crate of
    // the build that carries that link turns on: Cargo unifies the core's features across the
    // graph, so no feature of this crate can say it, and a match of the tags names it exactly
    // where it is one.
    println!("cargo:rustc-check-cfg=cfg(wz_core_quic_datagram)");
    println!("cargo:rerun-if-env-changed={QUIC_DATAGRAM}");
    if std::env::var(QUIC_DATAGRAM).is_ok_and(|named| named == "1") {
        println!("cargo:rustc-cfg=wz_core_quic_datagram");
    }
    // The same for the scheme of the DTLS link, which this library's `link-dtls` turns on and
    // another crate of the graph may.
    println!("cargo:rustc-check-cfg=cfg(wz_core_dtls)");
    println!("cargo:rerun-if-env-changed={DTLS}");
    if std::env::var(DTLS).is_ok_and(|named| named == "1") {
        println!("cargo:rustc-cfg=wz_core_dtls");
    }
    // Whether the build is one of a sanitizer (`-Zsanitizer=`, the lanes of `scripts/verify.sh`),
    // whose runtime stands its own allocator in front of the C library's and starts before
    // `main`, from the loader: an executable that stands its own `malloc` there
    // (`tests/client_put_heap.rs`) is entered by the loader while the sanitizer starts, before
    // the shadow memory its instrumented code reads is mapped, and has no allocator of the C
    // library to count afterwards.
    // Whether a live publisher keeps a record beside its word (`src/publisher_record.rs`): for its
    // metadata, or for the retry its settings may give it, which takes both capabilities.
    println!("cargo:rustc-check-cfg=cfg(wz_publisher_record)");
    let feature = |name: &str| std::env::var_os(format!("CARGO_FEATURE_{name}")).is_some();
    if feature("PUBLISHER_METADATA") || (feature("PUBLISHER_SETTINGS") && feature("PUBLISH_RETRY"))
    {
        println!("cargo:rustc-cfg=wz_publisher_record");
    }
    // Whether a door of the build reads a sized struct whole, the core's own doors and the
    // additional features' apart: the crate alone knows whether it carries the latter's.
    println!("cargo:rustc-check-cfg=cfg(wz_reads_sized)");
    if READS_SIZED.iter().any(|name| feature(name)) {
        println!("cargo:rustc-cfg=wz_reads_sized");
    }
    println!("cargo:rustc-check-cfg=cfg(wz_additional_reads_sized)");
    if ADDITIONAL_READS_SIZED.iter().any(|name| feature(name)) {
        println!("cargo:rustc-cfg=wz_additional_reads_sized");
    }
    // Whether the build has the extension interface's facts of a session
    // (`zext_interface_session_facts`): for a door that asks a query of it, and for a transfer
    // endpoint's binding to a session, which reads there what the session lets it put and receive.
    println!("cargo:rustc-check-cfg=cfg(wz_session_facts)");
    if feature("QUERY")
        || (feature("TRANSFER_ENDPOINT")
            && feature("PUBLICATION_OPTIONS")
            && feature("LINK_PEER")
            && feature("CONNECTIVITY"))
    {
        println!("cargo:rustc-cfg=wz_session_facts");
    }
    // Whether the build has a door that states something of a config (`src/config.rs`, `stating`)
    // beside zenoh-pico's own insert.
    println!("cargo:rustc-check-cfg=cfg(wz_states_configs)");
    if [
        "APP_TRANSPORT",
        "CONFIG_DRIVE",
        "CONFIG_POLICY",
        "ENTITY_LINK_TABLE",
        "ENTROPY_SOURCE",
        "KEY_SET_CLOSED",
        "KEY_WIRE_FORMS",
        "LINK_SETTINGS",
        "OBJECT_POOL_REGION",
        "PEER_SLOTS",
        "SESSION_GROUPS",
        "TIME_BASE",
    ]
    .iter()
    .any(|name| feature(name))
    {
        println!("cargo:rustc-cfg=wz_states_configs");
    }
    // Whether a document has a member with a grammar of its own (`src/config_members.rs`,
    // `RowsForm`): one of the capabilities below is what reads each.
    println!("cargo:rustc-check-cfg=cfg(wz_document_rows)");
    if [
        "KEY_WIRE_FORMS",
        "ENTITY_LINK_TABLE",
        "SESSION_GROUPS",
        "CONFIG_E2E",
        "GOSSIP",
    ]
    .iter()
    .any(|name| feature(name))
    {
        println!("cargo:rustc-cfg=wz_document_rows");
    }
    println!("cargo:rustc-check-cfg=cfg(wz_sanitized)");
    if sanitized() {
        println!("cargo:rustc-cfg=wz_sanitized");
    }
    refuse_discarded_unwind_tables_with_std();
}

/// Whether the target's object files are ELF's: every target's but Windows', Apple's and wasm's.
fn elf_target() -> bool {
    let target = |key: &str| std::env::var(key).unwrap_or_default();
    target("CARGO_CFG_TARGET_OS") != "windows"
        && target("CARGO_CFG_TARGET_VENDOR") != "apple"
        && !target("CARGO_CFG_TARGET_FAMILY")
            .split(',')
            .any(|family| family == "wasm")
}

/// Whether the flags this crate is compiled with name a sanitizer, as one token
/// (`-Zsanitizer=address`) or as the value after `-Z`.
fn sanitized() -> bool {
    std::env::var("CARGO_ENCODED_RUSTFLAGS")
        .unwrap_or_default()
        .split('\x1f')
        .any(|flag| flag.trim_start_matches("-Z").starts_with("sanitizer="))
}

/// The linker script that discards the unwind tables (`link/discard-unwind-tables.ld`, given by
/// `.cargo/capi-discard-unwind-tables.toml`).
const DISCARD_SCRIPT: &str = "discard-unwind-tables.ld";

/// Only the host's library (`os-host`), which never unwinds, may be linked with the script that
/// discards the unwind tables; any other build keeps them.
fn refuse_discarded_unwind_tables_with_std() {
    println!("cargo:rerun-if-env-changed=CARGO_ENCODED_RUSTFLAGS");
    let discards = std::env::var("CARGO_ENCODED_RUSTFLAGS")
        .unwrap_or_default()
        .split('\x1f')
        .any(|flag| flag.contains(DISCARD_SCRIPT));
    if discards && std::env::var_os("CARGO_FEATURE_OS_HOST").is_none() {
        panic!(
            "this build links with {DISCARD_SCRIPT} (.cargo/capi-discard-unwind-tables.toml), which \
             discards the unwind tables, and is not the library without std (os-host): a build \
             with std unwinds a panic, so it keeps its tables"
        );
    }
}
