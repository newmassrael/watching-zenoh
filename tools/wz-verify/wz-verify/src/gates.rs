// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The gates, one module per file of `src/gates/`; `build.rs` declares them and lists them in
//! [`ALL`].

include!(concat!(env!("OUT_DIR"), "/gates.rs"));

#[cfg(test)]
mod tests {
    use super::{ALL, FILES};
    use crate::gate::{Origin, Reads, COMMAND};
    use regex::Regex;

    #[test]
    fn every_gate_is_named_by_its_file_and_its_python_module() {
        assert_eq!(ALL.len(), FILES.len());
        for (gate, file) in ALL.iter().zip(FILES) {
            assert_eq!(
                gate.name(),
                *file,
                "{file}: a gate lives in the file of another"
            );
            match gate.origin() {
                Origin::Script(script) => assert_eq!(script, format!("scripts/lib/{file}.py")),
                Origin::Retired(command) => {
                    assert_eq!(command, format!("{COMMAND}{file}"));
                    // Red if a gate replaces a script while every hook and lane still runs it.
                    assert!(gate.wired(), "{file}: retired but not wired");
                }
            }
        }
        let mut names: Vec<&str> = ALL.iter().map(|gate| gate.name()).collect();
        names.dedup();
        assert_eq!(names.len(), ALL.len());
        assert!(names.contains(&"policy_read_gate") && names.contains(&"limit_read_gate"));
    }

    #[test]
    fn a_gate_names_its_script_while_this_repository_holds_it_and_only_then() {
        let root = crate::gate::this_repository();
        for (gate, file) in ALL.iter().zip(FILES) {
            #[expect(
                clippy::disallowed_methods,
                reason = "the test reads which scripts this repository holds, in no run of a gate"
            )]
            let held = root.join(format!("scripts/lib/{file}.py")).is_file();
            // Red when a port names a script the tree no longer holds, or is retired while the
            // script is still here.
            assert_eq!(
                matches!(gate.origin(), Origin::Script(_)),
                held,
                "{file}: {:?}",
                gate.origin()
            );
        }
    }

    /// The wired gates whose ports do not yet declare what a run of them reads, by name: what a
    /// lane captures of a run of one is keyed by nothing it reads, so it is run again by every
    /// plan. The list only shrinks; each gate leaves it with the declaration its runs over this
    /// repository are held to (`over_this_repository`).
    const NOT_YET_DECLARED: &[&str] = &[
        "accept_deadline_lint",
        "allfeat_clippy_plan",
        "analysis_surface_config_free",
        "analysis_surface_parity",
        "anyke_reader_gate",
        "armed_oracle_census",
        "armed_skip_guard",
        "artifact_root",
        "artifact_root_lint",
        "attachment_capacity_witness_gate",
        "barrier_needle_gate",
        "bounded_output_parity",
        "build_evidence_lint",
        "c1cn_part_binding",
        "capi_abi_pin",
        "capi_c_abi_provenance",
        "capi_c_config_verdict_population",
        "capi_c_wz_door_header",
        "capi_replay_vocabulary",
        "census_arm_gate_lint",
        "census_shard_plan",
        "claude_md_upstream_pin_gate",
        "close_reason_gate",
        "completeness_gate",
        "config_key_fixture_gate",
        "cookie_carrier_gate",
        "coop_critical_section_gate",
        "coverage_floor_gate",
        "crossimpl_corpus",
        "datagram_half_lint",
        "decline_arming_gate",
        "denied_term_lane_gate",
        "deny_diagnostic_gate",
        "depth_axis_census",
        "deterministic_test_layer_gate",
        "differential_literal_gate",
        "discard_site_lint",
        "discarded_evidence_lint",
        "dissect_feature_census",
        "dissect_label_census",
        "dissect_name_census",
        "doc_feature_sets",
        "doc_merge_gate",
        "doc_revision_consumer_pin",
        "doclink_dependents",
        "duplicate_module_lint",
        "expired_blocker_lint",
        "ext_identity_gate",
        "flag_precondition_gate",
        "foreign_query_readiness_gate",
        "framing_refusal_reachability_gate",
        "fuzz_seeds",
        "gate_reason_claims",
        "gate_test_pin_lint",
        "genuine_axis_witness_gate",
        "grading_pin_ratchet",
        "home_path_range_gate",
        "hook_gate_boundary_gate",
        "hook_graded_surface_gate",
        "hook_script_reference_gate",
        "job_budget_binding",
        "json_integer_cell_gate",
        "lane_build_restore_gate",
        "lane_decline_read",
        "lane_feature_membership_gate",
        "lane_locality_claim_gate",
        "lane_reach_gate",
        "layer_direction_gate",
        "link_drop_disposition_gate",
        "literal_key_gate",
        "literal_wire_flag_lint",
        "logic_census_coverage_gate",
        "mcast_egress_callers_gate",
        "message_producer_lint",
        "multicast_address_collision_gate",
        "multicast_stop_wiring_gate",
        "mutation_ratchet_gate",
        "narrow_vle_read_census",
        "negotiated_axis_witness_gate",
        "no_heap_ratchet_gate",
        "nondefault_feature_legs_gate",
        "one_sided_wait_lint",
        "oracle_pin_gate",
        "oracle_provenance_gate",
        "own_space_witness_lint",
        "packet_fixture_lint",
        "payload_measurement_lint",
        "platform_surface_matrix",
        "platform_trigger_paths_gate",
        "prose_build_closure_gate",
        "prose_named_identifier_gate",
        "publish_selector_paths",
        "python_selftest_layer_gate",
        "qemu_guest_clock_gate",
        "reduced_docs_gate",
        "released_port_gate",
        "relicense_spdx",
        "replication_fingerprint_recipe_gate",
        "replication_log_funnel_gate",
        "resource_budget_gate",
        "root_relative_exclusion_lint",
        "round_prose_shape",
        "router_interest_qos_gate",
        "runci_leg_ledger_gate",
        "rust_comments",
        "sce_codegen_spawn_lint",
        "sce_feature_model",
        "scouting_socket_axis_census",
        "self_counted_table_gate",
        "self_report_lint",
        "serde_format_surface_gate",
        "shard_matrix_binding",
        "silent_skip_gate",
        "sn_resolution_words",
        "soft_job_gate",
        "solo_plane_page_lint",
        "stack_bound_gate",
        "stack_frame_gate",
        "store_reader_lane_lint",
        "store_reason_citation_gate",
        "store_reasons_resolve",
        "tcp_tuning_seam_gate",
        "test_double_knob_gate",
        "text_owner_gate",
        "totality_debt_gate",
        "transport_stats_surface_gate",
        "tree_citation_gate",
        "unguarded_test_filter_lint",
        "unhonoured_kind_evidence_gate",
        "unsequenced_probe_lint",
        "upstream_citation_anchor_gate",
        "upstream_feature_census",
        "upstream_link_axis_gate",
        "upstream_link_config_keys_gate",
        "verdict_assertion_lint",
        "verdict_reason_lint",
        "windows_longpaths_gate",
        "witness_boundary_gate",
        "workflow_cache_budget_gate",
        "workflow_cache_save_gate",
        "workspace_exclude_lane_gate",
        "z8_expectation_gate",
        "zenoh_c_archive_arm",
        "zenoh_c_oracle_arms",
        "zenoh_stats_golden",
        "zephyr_board_table_gate",
    ];

    #[test]
    fn every_wired_gate_declares_what_a_run_reads_but_those_not_yet_declared() {
        let undeclared: Vec<&str> = ALL
            .iter()
            .filter(|gate| gate.wired() && gate.reads().is_none())
            .map(|gate| gate.name())
            .collect();
        // Red when a gate is wired without READS, or when one listed declares and stays listed.
        assert_eq!(undeclared, NOT_YET_DECLARED);
    }

    /// A declaration as the plan reads it: the graph, the paths, the variables, what is outside.
    type Declared = (bool, Vec<String>, Vec<String>, Vec<String>);

    /// The declaration of what a run of a gate reads as `lane_digest.gate_reads` and `wz-plan`
    /// read it from the port's file: whether it asks about the graph, the paths, the variables
    /// of the environment and what it reads outside the tree.
    fn declared(text: &str) -> Option<Declared> {
        let form = Regex::new(
            r#"\bconst READS: Reads = Reads \{\s*graph: (true|false),\s*paths: &\[((?:\s*"[^"\\\n]*",?)*)\s*\],\s*env: &\[((?:\s*"[^"\\\n]*",?)*)\s*\],\s*outside: &\[((?:\s*"[^"\\\n]*",?)*)\s*\],?\s*\};"#,
        )
        .expect("the declaration's form");
        let item = Regex::new(r#""([^"\\\n]*)""#).expect("an item's form");
        let found = form.captures(text)?;
        let items = |group: usize| {
            item.captures_iter(&found[group])
                .map(|p| p[1].to_string())
                .collect()
        };
        Some((&found[1] == "true", items(2), items(3), items(4)))
    }

    #[test]
    fn every_declared_read_is_written_as_the_plan_reads_it() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/gates");
        let mut declaring = 0;
        for (gate, file) in ALL.iter().zip(FILES) {
            let path = dir.join(format!("{file}.rs"));
            #[expect(
                clippy::disallowed_methods,
                reason = "the test reads the crate's own sources, in no run of a gate"
            )]
            let text = std::fs::read_to_string(&path).expect("a gate's file");
            let read = declared(&text);
            let held = gate.reads().map(|reads: Reads| {
                let list = |items: &[&str]| -> Vec<String> {
                    items.iter().map(|p| p.to_string()).collect()
                };
                (
                    reads.graph,
                    list(reads.paths),
                    list(reads.env),
                    list(reads.outside),
                )
            });
            // Red if a port declares READS in a form the plan does not read, or returns another
            // value than its file declares: the plan would key a run by reads it does not have.
            assert_eq!(read, held, "{file}: READS as the plan reads it");
            declaring += usize::from(held.is_some());
        }
        assert!(declaring > 0, "no gate declares what a run of it reads");
        let rustfmt = "pub const READS: Reads = Reads {\n    graph: false,\n    paths: &[\n        \"a/b\",\n        \"c\",\n    ],\n    env: &[\"WZ_A\"],\n    outside: &[\"the upstream checkout\"],\n};\n";
        let strings = |items: &[&str]| items.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(
            declared(rustfmt),
            Some((
                false,
                strings(&["a/b", "c"]),
                strings(&["WZ_A"]),
                strings(&["the upstream checkout"])
            ))
        );
        assert_eq!(
            declared("const READS: Reads = Reads { paths: &[], graph: true };"),
            None
        );
        // Red when a declaration without the variables or what is outside is read as one that
        // reads neither.
        assert_eq!(
            declared("const READS: Reads = Reads { graph: true, paths: &[] };"),
            None
        );
    }
}
