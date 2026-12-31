// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

mod bsd_af_tcpdump_adjudicator;
mod conformance_answers_on_the_wire;
#[cfg(target_os = "linux")]
mod conformance_cases_netns;
mod conformance_upper_tester_on_pico;
mod conformance_upper_tester_on_zenoh_c;
#[cfg(target_os = "linux")]
mod droppable_twice_and_diff;
mod four_libraries;
mod group_leave_twice_and_diff;
mod ip_protocol_opinion_split;
mod layer3_keyexpr_canon;
mod one_dialled_peer;
mod pico_batch_window_twice_and_diff;
mod pico_bytes_alias_twice_and_diff;
mod pico_callback_past_its_call_twice_and_diff;
mod pico_close_beside_an_open_session;
mod pico_close_told_twice_and_diff;
mod pico_close_unread_twice_and_diff;
mod pico_closed_session_get_twice_and_diff;
mod pico_dropped_facts_twice_and_diff;
mod pico_encoding_values_twice_and_diff;
mod pico_key_canon_twice_and_diff;
mod pico_key_inclusion_twice_and_diff;
mod pico_key_past_session_twice_and_diff;
#[cfg(target_os = "linux")]
mod pico_library_loaded_again;
mod pico_link_timeout_twice_and_diff;
#[cfg(target_os = "linux")]
mod pico_listener_reads_no_joined_chains;
mod pico_listening_peer_twice_and_diff;
mod pico_lost_link_options_twice_and_diff;
mod pico_lost_link_redial_twice_and_diff;
mod pico_misread_messages_twice_and_diff;
mod pico_missing_fragment_twice_and_diff;
mod pico_node_lists_twice_and_diff;
mod pico_open_answers_twice_and_diff;
mod pico_option_defaults_twice_and_diff;
mod pico_option_values_twice_and_diff;
mod pico_owned_gravestone_twice_and_diff;
mod pico_peer_full_link_twice_and_diff;
mod pico_query_target_twice_and_diff;
mod pico_redeclared_id_twice_and_diff;
mod pico_refused_makers_leave_null;
mod pico_refused_values_twice_and_diff;
mod pico_single_read_twice_and_diff;
mod pico_string_array_alias_twice_and_diff;
mod pico_unsaid_number_twice_and_diff;
mod pico_untold_peer_twice_and_diff;
mod pico_wall_time_twice_and_diff;
mod r300_outbound_keyexpr_gate;
mod raweth_framing_pico_layout;
mod reply_ext_chain_twice_and_diff;
#[cfg(target_os = "linux")]
mod tcp_queues;
mod upper_tester;
mod upper_tester_programs;
mod wz_fs_backend_shares_a_directory_with_upstream;
mod wz_peer_reject_without_feature;
mod wz_router_reject_without_feature;
mod zenoh_c_bytes_to_string_twice_and_diff;
mod zenoh_c_config_document_oracle;
mod zenoh_c_option_defaults_twice_and_diff;
mod zenoh_c_owned_gravestone_twice_and_diff;
mod zenoh_c_pure_function_oracle;
mod zenoh_c_shm_orphan_cleanup_twice_and_diff;
mod zenoh_c_shm_provider_allocation_twice_and_diff;
