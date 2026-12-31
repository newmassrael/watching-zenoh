// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The base of each struct of the C ABIs that a program sizes (its first field is `struct_size`):
//! the bytes a program must state for a door to take the struct.
//!
//! A base is the struct's size at this major of the ABI, less the optional calls and members at the
//! end of the few rows that say so; a member a minor of it adds lies past the base. It is a number
//! and never `size_of` of the struct or an offset in it: a base read from the layout would grow with
//! such a member and refuse every program built before it. Each is written here once, and a door of
//! either ABI reads it here.
//!
//! A row is the struct's C name and its base where a pointer has 64 bits, then where it has 32. Two
//! numbers are all the widths have because a struct a program sizes names its own padding: a
//! 64-bit field lies at a multiple of 8 and the struct ends at one, so a target that aligns
//! `uint64_t` to 4 (i386 System V) lays it out as one that aligns it to 8.
#![allow(non_upper_case_globals)]

/// One constant for each row, by the struct's C name, and the rows themselves for the check of them.
macro_rules! struct_bases {
    ($($name:ident: $wide:literal, $narrow:literal;)*) => {
        $(
            #[doc = concat!("The base of `", stringify!($name), "`.")]
            pub const $name: usize = if usize::BITS == 64 { $wide } else { $narrow };
        )*

        #[cfg(test)]
        const ROWS: &[(&str, usize, usize)] = &[$((stringify!($name), $wide, $narrow)),*];
    };
}

struct_bases! {
    wz_capi_c_advanced_publisher_ext_t: 16, 12;
    // Up to `source`, which a group's datagram requires.
    wz_capi_c_datagram_meta_t: 16, 8;
    wz_capi_c_entity_ext_t: 16, 16;
    wz_capi_c_event_t: 32, 32;
    wz_capi_c_identity_t: 64, 52;
    wz_capi_c_lifecycle_read_t: 96, 80;
    wz_capi_c_lifecycle_words_t: 64, 40;
    wz_capi_c_link_cause_t: 16, 12;
    wz_capi_c_member_options_t: 40, 32;
    wz_capi_c_offload_options_t: 16, 12;
    wz_capi_c_offload_stats_t: 96, 96;
    wz_capi_c_publish_ext_t: 32, 32;
    wz_capi_c_query_ext_t: 40, 40;
    wz_capi_c_segment_put_options_t: 16, 8;
    wz_capi_c_segment_result_t: 32, 24;
    wz_capi_c_session_step_report_t: 24, 20;
    // Up to its required call, `now_ns`: `drop` may be absent.
    wz_capi_c_time_base_t: 24, 12;
    // Up to its last required call, `close`: `drained` and `drop` may be absent.
    wz_capi_c_transport_t: 40, 20;
    zext_advanced_publisher_options_t: 56, 36;
    zext_advanced_subscriber_losses_t: 16, 16;
    zext_advanced_subscriber_options_t: 56, 36;
    zext_call_cause_t: 24, 20;
    zext_channel_counts_t: 88, 64;
    zext_channel_options_t: 40, 24;
    zext_close_options_t: 40, 28;
    zext_config_plan_t: 696, 588;
    // Up to `source`, which a group's datagram requires.
    zext_datagram_meta_t: 16, 8;
    zext_declaration_listener_options_t: 16, 8;
    zext_declaration_t: 48, 32;
    zext_delete_options_t: 88, 64;
    zext_e2e_cell_t: 40, 40;
    zext_e2e_receiver_counts_t: 24, 24;
    zext_e2e_receiver_options_t: 48, 32;
    zext_e2e_sender_options_t: 32, 24;
    zext_e2e_verdict_t: 88, 72;
    zext_encoding_parts_t: 80, 44;
    zext_endpoint_facts_t: 24, 20;
    zext_entity_links_t: 24, 24;
    zext_entity_settings_t: 16, 12;
    // Up to its required call, `fill`: `drop` may be absent.
    zext_entropy_t: 24, 12;
    zext_event_t: 32, 32;
    zext_get_options_t: 48, 32;
    zext_group_binding_t: 96, 84;
    zext_group_options_t: 16, 12;
    zext_instance_key_t: 32, 24;
    zext_instance_keyer_counts_t: 32, 32;
    zext_instance_keyer_options_t: 16, 8;
    zext_interface_version_t: 16, 12;
    zext_key_set_t: 88, 44;
    zext_keyexpr_options_t: 16, 16;
    zext_link_cause_t: 16, 12;
    zext_link_report_t: 48, 28;
    zext_link_settings_t: 112, 112;
    zext_liveliness_get_options_t: 40, 32;
    zext_liveliness_subscriber_options_t: 16, 16;
    zext_liveliness_token_options_t: 24, 24;
    zext_liveliness_token_state_t: 24, 24;
    // Up to its required call, `write`: `drop` may be absent.
    zext_log_sink_t: 24, 12;
    zext_matching_links_t: 32, 32;
    zext_memory_t: 48, 24;
    zext_message_entry_t: 40, 32;
    zext_message_payload_options_t: 24, 12;
    zext_object_pool_class_t: 64, 32;
    zext_object_pool_counts_t: 200, 100;
    zext_object_pool_kind_t: 72, 36;
    zext_open_device_t: 96, 60;
    zext_open_options_t: 32, 20;
    zext_path_tasks_t: 32, 32;
    zext_publisher_capacity_t: 24, 20;
    zext_publisher_delete_options_t: 88, 64;
    zext_publisher_metadata_t: 48, 28;
    zext_publisher_options_t: 40, 32;
    zext_publisher_put_options_t: 88, 64;
    zext_publisher_settings_t: 32, 28;
    zext_put_options_t: 88, 64;
    zext_querier_options_t: 24, 24;
    zext_queryable_options_t: 24, 24;
    zext_receive_place_t: 48, 32;
    zext_replay_publisher_counts_t: 48, 48;
    zext_replay_serve_options_t: 40, 32;
    zext_replay_shape_t: 24, 16;
    zext_replay_subscriber_counts_t: 120, 120;
    zext_replay_subscriber_options_t: 80, 44;
    zext_runtime_facts_t: 56, 28;
    zext_segment_put_options_t: 16, 8;
    zext_segment_result_t: 32, 24;
    zext_send_report_t: 16, 12;
    zext_send_wait_options_t: 32, 32;
    zext_send_wait_report_t: 32, 32;
    zext_session_counts_t: 128, 128;
    zext_session_facts_t: 40, 28;
    zext_session_memory_row_t: 56, 32;
    zext_session_memory_t: 40, 24;
    zext_session_region_state_t: 16, 8;
    zext_session_state_t: 16, 12;
    zext_session_step_report_t: 24, 20;
    zext_subscriber_options_t: 24, 24;
    zext_task_attributes_t: 56, 56;
    // Up to its required call, `now_ns`: `drop` may be absent.
    zext_time_base_t: 24, 12;
    zext_transfer_binding_options_t: 16, 8;
    zext_transfer_counts_t: 88, 88;
    zext_transfer_endpoint_counts_t: 16, 16;
    zext_transfer_endpoint_event_t: 112, 104;
    zext_transfer_endpoint_options_t: 96, 96;
    zext_transfer_endpoint_shape_t: 40, 20;
    zext_transfer_put_t: 56, 40;
    zext_transfer_receipt_t: 72, 56;
    zext_transfer_receiver_options_t: 16, 12;
    zext_transfer_result_t: 32, 24;
    zext_transfer_send_options_t: 24, 24;
    zext_transfer_sender_options_t: 32, 24;
    zext_transfer_shape_t: 32, 16;
    // Up to its last required call, `close`: `drained` and `drop` may be absent.
    zext_transport_t: 40, 20;
    zext_version_info_t: 24, 20;
    zext_link_facts_t: 48, 48;
    zext_session_links_t: 64, 48;
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Each struct has one row, whose numbers hold `struct_size` at least and end where the longest
    /// field of the ABIs may end. Turned red by a struct written twice, or by a number of the wrong
    /// width's column.
    #[test]
    fn each_struct_has_one_row_of_whole_words() {
        for (at, (name, wide, narrow)) in ROWS.iter().enumerate() {
            assert!(
                ROWS.iter().skip(at + 1).all(|(other, ..)| other != name),
                "{name} is written twice"
            );
            assert!(
                narrow <= wide,
                "{name}: {narrow} bytes of 32 bits, {wide} of 64"
            );
            assert!(*wide >= 8 && wide % 8 == 0, "{name}: {wide}");
            assert!(*narrow >= 4 && narrow % 4 == 0, "{name}: {narrow}");
        }
        assert_eq!(
            zext_session_links_t,
            if usize::BITS == 64 { 64 } else { 48 }
        );
    }
}
