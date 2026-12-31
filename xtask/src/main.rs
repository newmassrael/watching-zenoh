// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! xtask — the watching-zenoh codegen SSOT (R311y22).
//!
//! Regenerates the committed generated Rust under `out/**` from the SCXML
//! sources. It is the ONE place codegen is invoked; the per-crate `build.rs`
//! scripts stop running codegen and instead `include!` the committed files,
//! so a plain `cargo build` of the wz stack no longer RUNS the SCE codegen
//! binary.
//!
//! R2105 (open-debt item 526) — that sentence used to end "needs no
//! libxml2/SCE toolchain", and the libxml2 half was FALSE at the SCE pin of
//! the time. `cargo tree -e normal,build -i libxml --workspace` reached
//! `libxml` through the forge runtime's OWN build script, and the forge
//! runtime is the support crate every generated codec links — so native
//! libxml2 was needed whether or not codegen ran. This tree carried the claim
//! twice (here and in `run-ci.sh`'s Layer B2 note) while the `portability`
//! job's vcpkg step said the opposite, and the consumer who hit the wall had
//! believed these two. The build prerequisites now live in README's
//! BUILD-PREREQS block, which `scripts/lib/apt_package_census.py` holds to
//! what CI actually installs.
//!
//! R3009 — the sentence is true. The SCE pin of that round dropped the XML
//! toolchain from the forge runtime's build script, so a plain `cargo build`
//! of the wz stack needs no libxml2/SCE toolchain, and this crate is the one
//! that needs one: it runs the pinned `sce-codegen`, whose build links libxml2, and
//! links no part of SCE itself.
//!
//! The CI regen-diff lane (`scripts/regen-codegen.sh` + `git diff --exit-code`)
//! enforces `committed == regenerated`, making the committed tree a verified
//! cache of the SCXML SSOT rather than a second source of truth.
//!
//! Usage: `cargo run --manifest-path xtask/Cargo.toml -- codecs`
//! (or `regen` / no arg = regenerate everything wired so far).

use std::ffi::OsStr;
use std::path::{Path, PathBuf};

use wz_codegen_build::{run_legs, CodecBuild, Codegen, Leg, LegOut};
use wz_switchboard_codegen::{
    generate, generate_spec_value, parse_codec_facts, parse_event_schema_facts,
    parse_machine_facts, GenInput,
};
use wz_switchboard_schema::SwitchboardSpec;

/// The directory every generated file is written under, one directory a consuming crate below it;
/// what the landing's derivation of it declares (`[actions.regen-codegen]` of bx.toml) is held to
/// this by `scripts/lib/derive_outputs_gate.py`.
const OUT: &str = "out";

/// The roots a received Push is read through: the frame header, the frame and the Push; the
/// codecs their bodies read are hot by those sites alone (docs/adr/0140 of the pinned SCE).
const HOT_DECODE_CODECS: &[&str] = &["transport_frame_header", "frame", "push"];

/// The chains whose loop the read of their codec holds: a token's retraction, whose one extension
/// is the key it names (`wire_expr`), so the call of the shared walk and its judging of an entry
/// are most of the read.
const STRAIGHT_CHAINS: &[&str] = &["undecl_token.extensions"];

/// The parts of the regeneration, each with the directories of [`OUT`] it writes. `regen` runs them
/// beside one another; one alone is run by its name.
static LEGS: [Leg; 4] = [
    Leg {
        name: "codecs",
        writes: &["wz-codecs"],
        run: regen_codecs,
    },
    Leg {
        name: "statecharts",
        writes: &[
            "wz-session-core",
            "wz-keyexpr-match",
            "wz-app-frame",
            "wz-runtime-tokio",
            "wz-runtime-coop",
            "wz-link-lwip",
            "wz-open-plan",
            "wz-plugin-abi",
            "wz-volume-abi",
            "wz-node-time",
            "wz-capi-pico",
        ],
        run: regen_statecharts_and_pools,
    },
    Leg {
        name: "switchboards",
        writes: &[
            "wz-ap-demo-app",
            "wz-switchboard-example",
            "mcu-noheap-probe",
        ],
        run: regen_switchboards,
    },
    Leg {
        name: "conformance",
        writes: &["wz-conformance-ut"],
        run: regen_conformance,
    },
];

/// The checkout this is run in, at any depth, which is not the one it was compiled in: a build of it
/// serves every checkout of a machine, and bx lays one in a copy of its own
/// (`scripts/build-xtask.sh`).
fn repo_root() -> PathBuf {
    let here = std::env::current_dir().unwrap_or_else(|e| panic!("the working directory: {e}"));
    wz_codegen_build::checkout_above(&here)
        .unwrap_or_else(|| panic!("xtask: {} is in no checkout of wz", here.display()))
}

/// The documents of the codecs, every one of which is generated: the feature a codec is compiled
/// under gates its module in `wz-codecs/src/lib.rs`, so a build without the feature holds none of
/// its code though `out/` holds the file.
const CODEC_DOCUMENTS: &str = "sources/codecs";

/// Regenerate `out/wz-codecs`, every codec of [`CODEC_DOCUMENTS`] and the profile that stores them.
fn regen_codecs(root: &Path, tree: &LegOut<'_>) {
    let build = CodecBuild {
        hot: HOT_DECODE_CODECS,
        straight_chains: STRAIGHT_CHAINS,
        deploy: Path::new(NODE_DEPLOYMENT),
        profile: "Node",
        gates: CODEC_GATES,
    };
    regen_set(
        root,
        CODEC_DOCUMENTS,
        &tree.dir("wz-codecs"),
        |codegen, stems, sources, out| codegen.emit_codecs(stems, sources, &build, out),
    );
}

/// The deploy input of the `Node` profile, what a wz node stores of each codec
/// field whose bound is the protocol's (SCE ADR 0077 section 7).
const NODE_DEPLOYMENT: &str = "deploy/codec_node.yaml";

/// The `cfg` each codec module of `wz-codecs/src/lib.rs` is compiled under,
/// for the codecs that have one. The deployment file names every codec of the
/// set as `super::<codec>`, so a module the build leaves out must be left out
/// of the file by the same predicate, or the file names a module that is not
/// there. A gate for a codec the set does not hold is refused by the
/// generator, and a module gated in `lib.rs` but missing here fails the
/// reduced-feature lanes, so the two cannot drift silently.
const CODEC_GATES: &[(&str, &str)] = &[
    ("serial_envelope", "codec-serial"),
    ("close", "codec-close"),
    ("frame", "codec-frame"),
    ("fragment", "codec-fragment"),
    ("scout", "codec-scout"),
    ("init_body", "codec-init-body"),
    ("open_body", "codec-open-body"),
    ("join", "codec-join"),
    ("hello", "codec-hello"),
    ("keep_alive", "codec-keep-alive"),
    ("transport_init", "codec-init-body"),
    ("transport_open", "codec-open-body"),
    ("transport_close", "codec-close"),
    ("transport_keep_alive", "codec-keep-alive"),
    ("transport_fragment_header", "codec-fragment"),
    ("transport_join", "codec-join"),
    ("join_life", "codec-join"),
    ("scouting_scout", "codec-scout"),
    ("scouting_hello", "codec-hello"),
    ("push", "codec-push"),
    ("response_final", "codec-response-final"),
    ("query_value", "request-query"),
    ("query_value_zbuf", "request-query"),
    ("query_ext_body", "request-query"),
    ("query_ext_entry", "request-query"),
    ("query", "request-query"),
    ("request", "codec-request"),
    ("responder_ext", "codec-response"),
    ("reply", "codec-response"),
    ("err", "codec-response"),
    ("response", "codec-response"),
    ("wire_expr_ext_body", "codec-declare"),
    ("wire_expr_ext", "codec-declare"),
    ("decl_final", "codec-declare"),
    ("decl_kexpr", "codec-declare"),
    ("undecl_kexpr", "codec-declare"),
    ("decl_subscriber", "codec-declare"),
    ("decl_queryable", "codec-declare"),
    ("decl_token", "codec-declare"),
    ("undecl_subscriber", "codec-declare"),
    ("undecl_queryable", "codec-declare"),
    ("undecl_token", "codec-declare"),
    ("declare", "codec-declare"),
    ("linkstate_link", "codec-linkstate"),
    ("linkstate_weight", "codec-linkstate"),
    ("linkstate", "codec-linkstate"),
    ("linkstate_list", "codec-linkstate"),
];

/// The codecs of the test management protocol the upper tester reads and writes
/// (`crates/wz-conformance-ut`): every document of [`TMP_CODEC_DOCUMENTS`] as one set, into the
/// crate's own directory, which holds that set alone, so a file the set no longer makes is
/// removed. The documents are written by `wz-conformance-suite` (`tmp_codec`) from the
/// protocol's definition, and its tests hold the committed ones to it.
fn regen_conformance(root: &Path, tree: &LegOut<'_>) {
    regen_set(
        root,
        TMP_CODEC_DOCUMENTS,
        &tree.dir("wz-conformance-ut"),
        |codegen, stems, sources, out| codegen.emit_set(stems, sources, out),
    );
}

/// Regenerate `out` from every document of the directory `documents`, by `emit`, which answers the
/// files it wrote. `out` holds that set alone, so a file `emit` did not write belongs to a document
/// or a vector that is gone, and is removed.
fn regen_set(
    root: &Path,
    documents: &str,
    out: &Path,
    emit: impl FnOnce(&Codegen, &[&str], &Path, &Path) -> Vec<String>,
) {
    let mut stems: Vec<String> = std::fs::read_dir(root.join(documents))
        .unwrap_or_else(|e| panic!("read {documents}: {e}"))
        .map(|entry| {
            entry
                .unwrap_or_else(|e| panic!("read {documents}: {e}"))
                .path()
        })
        .filter(|path| path.extension().and_then(OsStr::to_str) == Some("scxml"))
        .filter_map(|path| Some(path.file_stem()?.to_str()?.to_owned()))
        .collect();
    stems.sort();
    assert!(!stems.is_empty(), "xtask: {documents} holds no document");
    let stems: Vec<&str> = stems.iter().map(String::as_str).collect();
    let codegen = Codegen::at_sce_workspace(&root.join("vendor/sce"));
    let written = emit(&codegen, &stems, Path::new(documents), out);
    let entries = std::fs::read_dir(out).unwrap_or_else(|e| panic!("read {}: {e}", out.display()));
    for entry in entries {
        let path = entry
            .unwrap_or_else(|e| panic!("read {}: {e}", out.display()))
            .path();
        let name = path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned());
        if name.is_some_and(|name| !written.contains(&name)) {
            std::fs::remove_file(&path)
                .unwrap_or_else(|e| panic!("remove {}: {e}", path.display()));
        }
    }
    println!(
        "xtask: regenerated {} files of {} documents into {}",
        written.len(),
        stems.len(),
        out.display()
    );
}

/// The directory of the test management protocol's codec documents.
const TMP_CODEC_DOCUMENTS: &str = "conformance/suite/tmp";

/// Regenerate the binary-path statecharts + buffer-pools (R311y22b) via the
/// SAME `wz_codegen_build::Codegen` the per-crate build.rs scripts used, so the
/// committed bytes are byte-identical to the old build-time emit (same
/// sce-codegen binary, same `emit_statechart` strip_inner_attrs /
/// `emit_buffer_pool` strip+cut_generated_tests). Requires the vendored
/// sce-codegen binary (run `scripts/build-sce.sh`); `Codegen::from_manifest`
/// panics with that directive if absent.
///
/// Emits the FULL superset (every feature-gated statechart/pool), one
/// directory per consuming crate, mirroring each build.rs's emits:
///   wz-session-core  : reassembly_slot, scouting, session_fsm_unicast,
///                      session_fsm_multicast, multicast_peer, group_member,
///                      peer_connection, clock_quality, supervision,
///                      stream_activation, app_link, replay_round,
///                      replay_serving, unicast_link, transfer_peer,
///                      transfer_sending, transfer_receiving (statecharts);
///                      tick_elapsed, tick_until_due, stream_deadline, declaration_stall_deadline,
///                      take_generation, capacity_quotient, capacity_liveness_bound,
///                      capacity_service_bound, capacity_lateness_limit,
///                      capacity_cost_with_margin, capacity_calibrated_emission,
///                      judge_second_link, link_rival, member_life, member_join (algorithms);
///                      reset_peer_schema, take_generation_duplicate
///                      (event-schemas); take_generation_kind, put_outcome,
///                      second_link, link_state, link_rival_verdict,
///                      member_life_verdict (enums);
///                      take_generation_result (union)
///   wz-keyexpr-match : key_facts, the keyexpr matcher (algorithms); key_facts_schema,
///                      keyexpr_step_schema, keyexpr_tail_schema (event-schemas)
///   wz-app-frame     : e2e_counter_step, e2e_counter_verdict, drop_report_due,
///                      replay_reply_admission, counter_after (algorithms)
///   wz-runtime-tokio : reassembly_pool_ap, session_rx_pool_ap,
///                      session_rx_pool_ap_small, session_tx_pool_ap,
///                      session_tx_pool_ap_small (buffer-pools)
///   wz-session-core  : also session_slot_pool_mcu (buffer-pool)
///   wz-runtime-coop  : reassembly_pool_mcu (buffer-pool)
///   wz-link-lwip     : scout_rx_pool_mcu, session_rx_pool_mcu,
///                      session_rx_pool_mcu_minimal,
///                      session_rx_pool_mcu_multicast,
///                      session_tx_pool_mcu, eth_rx_pool_mcu (buffer-pools)
///   wz-open-plan     : accept_window_after (algorithm)
///   wz-plugin-abi    : abi_gate_verdict (algorithm)
///   wz-volume-abi    : abi_gate_verdict, volume_abi_verdict (algorithms)
///   wz-node-time     : timestamping_enabled_for (algorithm)
///   wz-capi-pico     : pico_link_properties (algorithm); pico_link_reported (event-schema)
///   wz-session-core  : also fragment_pacing_wait (algorithm), fragment_pacing_step
///                      (event-schema)
///   wz-session-core  : also the serialization format: serde_leb128_length,
///                      serde_leb128_byte, serde_leb128_value, serde_bool_byte,
///                      serde_bool_value (algorithms), serde_leb128_read (event-schema),
///                      and serde_unsigned_byte, serde_unsigned_value at uint8 to
///                      uint64 (instances of generic algorithms)
fn regen_statecharts_and_pools(root: &Path, tree: &LegOut<'_>) {
    // `Codegen::from_manifest` derives the SCE workspace as
    // <manifest>/../../vendor/sce; any crates/* dir resolves to repo/vendor/sce.
    let codegen = wz_codegen_build::Codegen::from_manifest(&root.join("crates/wz-session-core"));
    // R311y517 — REPO-RELATIVE: these dirs are handed to SCE, which stamps the
    // path verbatim into the `// From:` header. See [`repo_relative`].
    let network = repo_relative(root, &root.join("sources/network"));
    let session = repo_relative(root, &root.join("sources/session"));

    // wz-session-core statecharts. reassembly_slot lives under sources/network;
    // the session FSMs under sources/session (mirrors build.rs resource_dirs).
    let sc_out = tree.dir("wz-session-core");
    codegen.emit_statechart("reassembly_slot", &network, &sc_out);
    for stem in [
        "scouting",
        "session_fsm_unicast",
        "session_fsm_multicast",
        "multicast_peer",
        // Decision D5 of docs/session-lifecycle-intent.md — the per-peer
        // connection machine the lifecycle verbs drive.
        "peer_connection",
        // The observation plane's time — how far the node's clock may be trusted.
        "clock_quality",
        // The observation plane's supervision — a deadline the application feeds.
        "supervision",
        // Reception supervision per stream — when a receiver judges its periodic streams.
        "stream_activation",
        // The lifecycle of one link over a transport the program supplies.
        "app_link",
        // The replay cache: a subscriber's round of asking the publishers, and whether a
        // publisher is answering one (and so holding its message's sends).
        "replay_round",
        "replay_serving",
        // The life of the one link of a session that holds one face: dialled, up, lost and
        // dialled again, or given up.
        "unicast_link",
        // A message moved over a transfer protocol: each of its receivers, the message, and a
        // place one received is joined in.
        "transfer_peer",
        "transfer_sending",
        "transfer_receiving",
    ] {
        codegen.emit_statechart(stem, &session, &sc_out);
    }
    // The member of a multicast group: the life its node is in and what this node knows of the
    // tokens it declares.
    codegen.emit_statechart("group_member", &session.join("proposed"), &sc_out);

    // wz-session-core algorithms: pure functions of their arguments, written as
    // documents so the arithmetic they state (the wrapping and saturating
    // primitives of SCE's ADR 0063) is the generator's and not hand-written twice.
    let algorithms = repo_relative(root, &root.join("sources/algorithms"));
    let session_core_algorithms: &[&str] = &[
        // Supervision and the resource snapshot — whether a span of ticks has passed.
        "tick_elapsed",
        // The resource snapshot's sampler — how long until a period is over.
        "tick_until_due",
        // Reception supervision per stream — a stream's deadline, `period x factor` in range.
        "stream_deadline",
        // The declaration-sync watch — when a peer's initial declarations have stalled.
        "declaration_stall_deadline",
        // The lifecycle reset's duplicate suppression (decision D6): a peer's reset
        // generation taken into the table of the latest ones, which the caller lends in place.
        "take_generation",
        // The router's capacity model (`capacity`): its two bounds, the lateness a lease allows,
        // and the costs they are computed from, each dividing by the model's one rule of division,
        // `capacity_quotient`, which they name as a sibling.
        "capacity_quotient",
        "capacity_liveness_bound",
        "capacity_service_bound",
        "capacity_lateness_limit",
        "capacity_cost_with_margin",
        "capacity_calibrated_emission",
        // A datagram writer's fragment pacing (wz-session-core `fragment_pacing`): how long the
        // writer waits before a datagram, the pacer's run taken and given back.
        "fragment_pacing_wait",
        // The serialization format's `VarInt` and `bool` (wz-session-core `serde_codec`,
        // docs/design/sce-generic-instances.md section 6): the bytes written one at a time and
        // read back, the `VarInt`'s read as its record, `serde_leb128_read`.
        "serde_leb128_length",
        "serde_leb128_byte",
        "serde_leb128_value",
        "serde_bool_byte",
        "serde_bool_value",
        // The replay cache's subscriber: the cell a held-back live sample goes in, or none.
        "held_sample_cell",
        // A value per instance (wz-session-core `instance_admission`): whether a value is recorded
        // for an instance, which the instance keyer's last values and the replay cache's rings ask.
        "instance_value_admission",
        // The publication caches (wz-session-core `publication_cache_store`): what a cache does
        // with a sample its session published, which zenoh-ext's and zenoh-c's caches ask.
        "publication_cache_store",
        // The locator directory (wz-session-core `locator_directory`): when a source's
        // confirmation of a hint ends, and which source may confirm for which lifetime.
        "locator_hint_end",
        // The second link to a held node (`link_admission`): which of two links is kept, and
        // what a link of a node's link book says of another being admitted.
        "judge_second_link",
        "link_rival",
        // A group's members (`multicast_dispatch`): whether one goes on in the life it was heard
        // in last, by the numbers of its channel and by what its JOIN says of its life.
        "member_life",
        "member_join",
    ];
    // One set, as the C11 lane generates them: the generator reads which of these call which,
    // and hints `#[inline]` only on the leaves no other document of the set calls
    // (`emit_algorithm_set`).
    codegen.emit_algorithm_set(session_core_algorithms, &algorithms, &sc_out);
    // The serialization format's fixed-width numbers (docs/design/sce-generic-instances.md,
    // section 5): two generic documents, each instantiated at the four unsigned widths, which
    // `serde_codec` calls for every number of 64 bits or fewer. The generator names each unit by
    // its generic and its argument (`serde_unsigned_byte_t1_wn6_uint16`).
    for stem in ["serde_unsigned_byte", "serde_unsigned_value"] {
        for width in ["uint8", "uint16", "uint32", "uint64"] {
            codegen.emit_instance(stem, &[("W", width)], &algorithms, &sc_out);
        }
    }
    // The record types the algorithms above take and return, emitted beside them: an
    // algorithm names its record's schema as the sibling module `super::<schema>`.
    for stem in [
        "reset_peer_schema",
        "take_generation_duplicate",
        "fragment_pacing_step",
        "serde_leb128_read",
    ] {
        codegen.emit_event_schema(stem, &algorithms, &sc_out);
    }
    // The enums and unions they name, emitted beside them for the same reason: the answer of
    // `take_generation` and its tag, and the standard answer of a map's put, which comes from
    // SCE's standard library at the pin.
    codegen.emit_enum("take_generation_kind", &algorithms, &sc_out);
    // The answers of the link rules above and the states of a link in a node's link book.
    // The last is what `member_life` and `member_join` answer.
    for stem in [
        "second_link",
        "link_state",
        "link_rival_verdict",
        "member_life_verdict",
    ] {
        codegen.emit_enum(stem, &algorithms, &sc_out);
    }
    codegen.emit_union("take_generation_result", &algorithms, &sc_out);
    let std_collection = repo_relative(root, &root.join("vendor/sce/stdlib/collection"));
    codegen.emit_enum("put_outcome", &std_collection, &sc_out);
    // The keyexpr wildcard matcher (wz-keyexpr-match): the three relations over two key texts as
    // one walk over their chunks and one chunk step, and the facts of a key's text read once
    // (docs/query-answer-path.md L0). A set of its own, in the matcher's crate, which reads no
    // build configuration. Each document names those it calls, and the records it returns, as
    // sibling modules (`super::<name>`), so they are emitted into one directory and included as
    // siblings.
    let keyexpr_out = tree.dir("wz-keyexpr-match");
    codegen.emit_algorithm_set(
        &[
            "key_facts",
            "keyexpr_relation",
            "keyexpr_walk",
            "keyexpr_tail",
            "keyexpr_chunks_on",
            "keyexpr_chunk_relate",
            "keyexpr_dsl_matches",
            "keyexpr_range_equal",
            "keyexpr_has_dsl",
            "keyexpr_chunk_end",
            "keyexpr_chunk_kind",
        ],
        &algorithms,
        &keyexpr_out,
    );
    for stem in [
        "key_facts_schema",
        "keyexpr_step_schema",
        "keyexpr_tail_schema",
    ] {
        codegen.emit_event_schema(stem, &algorithms, &keyexpr_out);
    }
    // The receiving judge of end-to-end protected frames (wz-app-frame `e2e_judge`): the step of
    // a counter from its baseline in the counter's own width, and what that step is. And the
    // instance keys' (`instance_key`): whether the drops held are reported now.
    let app_frame_out = tree.dir("wz-app-frame");
    // The replay cache's admission of a reply to that judge (wz-app-frame `replay_admission`):
    // whether a reply is judged, a duplicate of the baseline, or a frame the judge has passed.
    // And the number the next message of either sender carries after one it sent, the rollover
    // rule the end-to-end stream sender and the segment sender share (`counter_after`).
    for stem in [
        "e2e_counter_step",
        "e2e_counter_verdict",
        "drop_report_due",
        "replay_reply_admission",
        "counter_after",
    ] {
        codegen.emit_algorithm(stem, &algorithms, &app_frame_out);
    }

    // Buffer-pools — (stem, consuming-crate). All sourced from sources/network.
    let pools: &[(&str, &str)] = &[
        ("reassembly_pool_ap", "wz-runtime-tokio"),
        ("session_rx_pool_ap", "wz-runtime-tokio"),
        ("session_rx_pool_ap_small", "wz-runtime-tokio"),
        ("session_tx_pool_ap", "wz-runtime-tokio"),
        ("session_tx_pool_ap_small", "wz-runtime-tokio"),
        ("reassembly_pool_mcu", "wz-runtime-coop"),
        ("scout_rx_pool_mcu", "wz-link-lwip"),
        ("session_rx_pool_mcu", "wz-link-lwip"),
        ("session_rx_pool_mcu_minimal", "wz-link-lwip"),
        ("session_rx_pool_mcu_multicast", "wz-link-lwip"),
        ("session_tx_pool_mcu", "wz-link-lwip"),
        ("eth_rx_pool_mcu", "wz-link-lwip"),
        // Round 3278 — the session-slot table: MAX_SESSIONS and one slot's
        // byte ceiling. It is session-tier, so it lands beside the session
        // statecharts rather than with the link pools.
        ("session_slot_pool_mcu", "wz-session-core"),
    ];
    for (stem, krate) in pools {
        codegen.emit_buffer_pool(stem, &network, &tree.dir(krate));
    }

    // Algorithms a crate other than the two above holds a rule of, each emitted into that crate's
    // own directory: (stem, consuming crate). Each is a pure function that names no runtime; one
    // of scalars adds no dependency to the crate that includes it, and a record one returns is
    // emitted beside it (`crate_schemas` below).
    let crate_algorithms: &[(&str, &str)] = &[
        // The window an accepted link's session handshake is given: what the link's own
        // handshake left of the accept's one bound, never nothing (wz-open-plan
        // `accept_bounds`).
        ("accept_window_after", "wz-open-plan"),
        // The compatibility gate of a C ABI loaded by `dlopen`: what a plugin declares against
        // what its host knows (wz-plugin-abi). Plain integers, so the ABI crate, which every
        // third-party plugin links, gains no dependency.
        ("abi_gate_verdict", "wz-plugin-abi"),
        // The storage volume ABI's gate (wz-volume-abi): the same gate over the volume's call
        // table, which it names as its sibling `super::abi_gate_verdict`, then the layout of the
        // record a volume and its host pass by pointer.
        ("abi_gate_verdict", "wz-volume-abi"),
        ("volume_abi_verdict", "wz-volume-abi"),
        // The entry of the per-role timestamping map a node's role reads (wz-node-time
        // `node_clock`), over the role's API byte.
        ("timestamping_enabled_for", "wz-node-time"),
        // What pico's link of a kind reports about itself: its MTU, stream and reliability
        // (wz-capi-pico `link_properties`).
        ("pico_link_properties", "wz-capi-pico"),
    ];
    for (stem, krate) in crate_algorithms {
        codegen.emit_algorithm(stem, &algorithms, &tree.dir(krate));
    }
    // The records those algorithms return, each named by its algorithm as the sibling module
    // `super::<stem>`: (stem, consuming crate).
    let crate_schemas: &[(&str, &str)] = &[("pico_link_reported", "wz-capi-pico")];
    for (stem, krate) in crate_schemas {
        codegen.emit_event_schema(stem, &algorithms, &tree.dir(krate));
    }

    // sce-codegen drops a `sce_sourcemap.json` side-artifact into the
    // --output-dir (overwritten per emit, emit-order-dependent, never
    // include!'d). The old build.rs left it in the ephemeral OUT_DIR
    // harmlessly; the committed tree must not carry it (it is not a consumed
    // artifact and its content depends on which stem was emitted last).
    for krate in [
        "wz-session-core",
        "wz-keyexpr-match",
        "wz-runtime-tokio",
        "wz-runtime-coop",
        "wz-link-lwip",
        "wz-app-frame",
        "wz-plugin-abi",
        "wz-volume-abi",
        "wz-node-time",
        "wz-open-plan",
        "wz-capi-pico",
    ] {
        let _ = std::fs::remove_file(tree.dir(krate).join("sce_sourcemap.json"));
    }

    println!(
        "xtask: regenerated 12 statecharts + 2 algorithms + {} buffer-pools into out/{{wz-session-core,wz-runtime-tokio,wz-runtime-coop,wz-link-lwip}}",
        pools.len()
    );
}

/// R311y517 — hand SCE a REPO-RELATIVE SCXML source dir, so the `// From:`
/// provenance line it stamps into `out/**` is machine-independent.
///
/// Under SCE 43695e572 the header path is emitted **verbatim as the caller
/// named it**: `header_source_path` returns the argument unchanged when
/// `source_root` is `None` (`vendor/sce/sce-build/src/lib.rs:330-334`), and the
/// in-tree call site passes `None` (`:229`). The pre-bump SCE stripped the
/// process CWD instead — which is what R311y22e's CWD pin was built against.
/// That pin is still necessary (relative paths must resolve) but it is no
/// longer SUFFICIENT, and the y510 pin bump silently reverted every `// From:`
/// line to an absolute path. Two consequences, both landed: the author's home
/// directory was committed into 8 generated files, and Layer B2 (committed
/// `out/**` == regenerated) went permanently red on any checkout whose path
/// differs from the one that last regenerated — i.e. every hosted CI run.
///
/// Safe because [`main`] pins the process CWD to the repo root before any
/// codegen runs; a path outside the root is passed through unchanged.
fn repo_relative(root: &Path, p: &Path) -> PathBuf {
    p.strip_prefix(root)
        .map_or_else(|_| p.to_path_buf(), Path::to_path_buf)
}

/// R2716 — the session FSM's stem, under the repo's own `sources/session/`.
///
/// Named ONCE here rather than per target: it is not a property of any
/// switchboard, it is the machine whose lifecycle verbs a sidecar may declare
/// rows for, and every profile has exactly this one.
const SESSION_MACHINE: &str = "session_fsm_unicast";

/// One switchboard 2-stage codegen target (R311y22c), mirroring each
/// switchboard build.rs: stage 1 = sce-codegen `--emit-ast` per source doc
/// (machine + schemas + codecs); stage 2 = `wz_switchboard_codegen::generate`
/// over the forge-ASTs + the `wz-switchboard.yaml` sidecar -> dispatch.
struct Switchboard {
    /// out/<krate> directory + the consuming crate's identity.
    krate: &'static str,
    /// Repo-relative manifest dir (holds sources/ + wz-switchboard.yaml).
    manifest: &'static str,
    /// `--no-std` emit (the heap-free mcu-noheap-probe profile).
    no_std: bool,
    /// Machine stem; emits the consumed `<machine>_sm.rs` + its forge-AST.
    machine: &'static str,
    /// Event-schema stems; contribute only their forge-AST (no consumed .rs).
    schemas: &'static [&'static str],
    /// Codec stems; each emits a consumed `<codec>.rs` + its forge-AST, and
    /// `parse_codec_facts` keys on the same stem.
    codecs: &'static [&'static str],
    /// Census W10 -- also write `switchboard_spec.rs`, the sidecar as the value
    /// an AP host hands to `SwitchboardRegistry::apply_spec`. Only for a
    /// consumer that registers the document on a dynamic registry; the others
    /// would carry a file nothing includes.
    spec_value: bool,
}

const SWITCHBOARDS: &[Switchboard] = &[
    Switchboard {
        krate: "wz-ap-demo-app",
        manifest: "crates/wz-ap-demo-app",
        no_std: false,
        machine: "sensor_monitor",
        schemas: &["temp_update_schema"],
        codecs: &["temp_payload"],
        spec_value: true,
    },
    Switchboard {
        krate: "wz-switchboard-example",
        manifest: "crates/wz-switchboard-example",
        no_std: false,
        machine: "sensor_monitor",
        schemas: &["temp_update_schema", "humidity_update_schema"],
        codecs: &["temp_payload", "humidity_payload"],
        spec_value: false,
    },
    Switchboard {
        krate: "mcu-noheap-probe",
        manifest: "deploy/mcu-noheap-probe",
        no_std: true,
        machine: "thermostat",
        schemas: &["temp_reading_schema"],
        codecs: &["temp_reading_codec"],
        spec_value: false,
    },
];

/// Regenerate the switchboard 2-stage codegen for all 3 consumers into
/// out/<krate>/. Intermediates (the `.ast.json`, schema emits, sourcemap) go
/// to a directory of this run's own; only the consumed `<machine>_sm.rs` + `<codec>.rs` +
/// `dispatch_switchboard.rs` land under out/. Byte-faithful to the build.rs:
/// same sce-codegen `--emit-ast` invocation (+ the same `#![...]` strip) and
/// the same `wz_switchboard_codegen::generate` call. SOURCE_DATE_EPOCH=0 (set
/// in `main`) keeps the machine/codec emit's `generated-at` byte-stable.
fn regen_switchboards(root: &Path, tree: &LegOut<'_>) {
    let sce_workspace = root
        .join("vendor/sce")
        .canonicalize()
        .expect("canonicalize vendor/sce");
    let sce_codegen = wz_codegen_build::SceCodegen::locate(&sce_workspace);

    for sb in SWITCHBOARDS {
        let manifest = root.join(sb.manifest);
        // R311y517 — REPO-RELATIVE for the same reason as the statechart leg:
        // `emit_ast` passes this straight to sce-codegen, which stamps it
        // verbatim into the `// From:` header. See [`repo_relative`].
        let src = repo_relative(root, &manifest.join("sources"));
        let sidecar = manifest.join("wz-switchboard.yaml");
        // Intermediates land in a directory of this run's own so only the
        // consumed files reach out/, and a regeneration in another checkout
        // (or a second one in this) cannot remove or overwrite them mid-run.
        let scratch = wz_codegen_build::ScratchDir::new(&format!("wz-xtask-sb-{}", sb.krate));
        let tmp = scratch.path();

        // Stage 1 — --emit-ast each doc. Machine + codecs also emit a consumed
        // .rs (stripped for mid-module include!); schemas contribute only AST.
        let machine_ast = emit_ast(sb.machine, &src, tmp, &sce_codegen, sb.no_std);
        wz_codegen_build::strip_inner_attrs_file(&tmp.join(format!("{}_sm.rs", sb.machine)));
        let schema_asts: Vec<PathBuf> = sb
            .schemas
            .iter()
            .map(|s| emit_ast(s, &src, tmp, &sce_codegen, sb.no_std))
            .collect();
        let codec_asts: Vec<PathBuf> = sb
            .codecs
            .iter()
            .map(|c| {
                let ast = emit_ast(c, &src, tmp, &sce_codegen, sb.no_std);
                wz_codegen_build::strip_inner_attrs_file(&tmp.join(format!("{c}.rs")));
                ast
            })
            .collect();

        // Stage 2 — parse facts + sidecar, run the pure generator.
        let facts = parse_machine_facts(&read(&machine_ast)).expect("parse machine facts");
        let schemas: Vec<_> = schema_asts
            .iter()
            .map(|a| parse_event_schema_facts(&read(a)).expect("parse event-schema facts"))
            .collect();
        let codecs: Vec<_> = sb
            .codecs
            .iter()
            .zip(&codec_asts)
            // name is &&str from the slice iterator; parse_codec_facts takes &str.
            .map(|(name, a)| parse_codec_facts(&read(a), *name).expect("parse codec facts"))
            .collect();
        let spec: SwitchboardSpec =
            serde_yaml_ng::from_str(&read(&sidecar)).expect("parse wz-switchboard.yaml");

        // R2716 — a `lifecycle:` row names an event of the SESSION FSM, not of
        // this sidecar's `machine:`, so the generator needs that machine's facts
        // too. Emitted ONLY when the document declares such a row: a sidecar
        // with none should not compile a machine it does not use, and the
        // generator refuses a lifecycle section with no facts rather than
        // dropping it, so the two conditions cannot drift apart.
        //
        // ⚠ A DIFFERENT SOURCE ROOT. Every other doc in this stage lives under
        // the target's own `sources/`; the session machine is wz's own and lives
        // once, at the repo's `sources/session/`, which is exactly why no
        // sidecar names it.
        let session_facts = if spec.lifecycle.is_empty() {
            None
        } else {
            let session_src = repo_relative(root, &root.join("sources/session"));
            let ast = emit_ast(SESSION_MACHINE, &session_src, tmp, &sce_codegen, sb.no_std);
            Some(parse_machine_facts(&read(&ast)).expect("parse session machine facts"))
        };

        let dispatch = generate(&GenInput {
            spec: &spec,
            facts: &facts,
            session_facts: session_facts.as_ref(),
            schemas: &schemas,
            codecs: &codecs,
            machine_module: sb.machine,
        })
        .expect("generate switchboard dispatch");

        // Write ONLY the consumed files to out/<krate>.
        let out = tree.dir(sb.krate);
        let machine_rs = format!("{}_sm.rs", sb.machine);
        std::fs::copy(tmp.join(&machine_rs), out.join(&machine_rs))
            .unwrap_or_else(|e| panic!("copy {machine_rs}: {e}"));
        for c in sb.codecs {
            let cr = format!("{c}.rs");
            std::fs::copy(tmp.join(&cr), out.join(&cr))
                .unwrap_or_else(|e| panic!("copy {cr}: {e}"));
        }
        std::fs::write(out.join("dispatch_switchboard.rs"), &dispatch)
            .unwrap_or_else(|e| panic!("write dispatch_switchboard.rs: {e}"));
        // Written only after `generate` accepted the same spec above.
        if sb.spec_value {
            std::fs::write(out.join("switchboard_spec.rs"), generate_spec_value(&spec))
                .unwrap_or_else(|e| panic!("write switchboard_spec.rs: {e}"));
        }
    }
    println!("xtask: regenerated 3 switchboards into out/{{wz-ap-demo-app,wz-switchboard-example,mcu-noheap-probe}}");
}

/// `sce-codegen generate -l rust [--no-std] --emit-ast <ast>` for `<stem>.scxml`
/// (the SAME invocation the switchboard build.rs used). Returns the AST path.
fn emit_ast(
    stem: &str,
    src: &Path,
    out_dir: &Path,
    codegen: &wz_codegen_build::SceCodegen,
    no_std: bool,
) -> PathBuf {
    let scxml = src.join(format!("{stem}.scxml"));
    let ast = out_dir.join(format!("{stem}.ast.json"));
    let mut args = vec![
        OsStr::new("generate"),
        OsStr::new("--language"),
        OsStr::new("rust"),
    ];
    if no_std {
        args.push(OsStr::new("--no-std"));
    }
    args.extend([
        OsStr::new("--emit-ast"),
        ast.as_os_str(),
        OsStr::new("--output-dir"),
        out_dir.as_os_str(),
        scxml.as_os_str(),
    ]);
    if let Err(refusal) = codegen.run(args) {
        panic!("sce-codegen --emit-ast for {stem}: {refusal}");
    }
    ast
}

fn read(path: &Path) -> String {
    std::fs::read_to_string(path).unwrap_or_else(|e| panic!("read {}: {e}", path.display()))
}

fn main() {
    // Deterministic codegen (R311y22b): sce-codegen's statechart/buffer-pool
    // emit stamps a `// generated-at: <unix secs>` provenance line that honors
    // SOURCE_DATE_EPOCH (vendor/sce/sce-build/src/forge/drift.rs:120 — the
    // reproducible-builds convention; the timestamp is informational and feeds
    // neither the source-hash nor the template-hash). Pinning it to 0 makes the
    // committed out/** byte-stable across regenerations so the CI regen-diff
    // gate (Layer B2) compares equal — this is SCE's intended determinism knob,
    // not a wz-side strip. The child sce-codegen process inherits this var.
    std::env::set_var("SOURCE_DATE_EPOCH", "0");

    let root = repo_root();

    // R311y22e — anchor the process CWD to the repo root before any codegen.
    // sce-codegen derives the `// From: <path>` provenance line by stripping the
    // current working directory from the (absolute) SCXML path
    // (vendor/sce/sce-build/src/lib.rs `resolve_source_path`). Pinning CWD to the
    // repo root makes that From-line a stable repo-relative path
    // (`sources/...`, `crates/...`, `deploy/...`) regardless of where the xtask
    // was launched — so the committed out/** regenerates byte-identically on any
    // contributor's machine + CI (the Layer B2 regen-diff gate cannot
    // false-positive), and no absolute checkout path leaks into committed source.
    // The child sce-codegen processes inherit this CWD.
    std::env::set_current_dir(&root)
        .unwrap_or_else(|e| panic!("set cwd to repo root {}: {e}", root.display()));

    let what = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "regen".to_string());
    let legs = match LEGS.iter().position(|leg| leg.name == what) {
        Some(at) => &LEGS[at..=at],
        None if what == "regen" => &LEGS[..],
        None => {
            let names: Vec<&str> = LEGS.iter().map(|leg| leg.name).collect();
            eprintln!(
                "xtask: unknown target '{what}' (expected: {} | regen)",
                names.join(" | ")
            );
            std::process::exit(2);
        }
    };
    run_legs(&root, &root.join(OUT), legs);
}
