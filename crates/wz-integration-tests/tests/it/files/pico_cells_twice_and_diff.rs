// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The cells of the functions named below, each run against the real libzenohpico and against
//! wz's pico ABI (docs/capi-pico-differential.md, sections 4.1 and 4.2).
//!
//! The program and the judgement are `scripts/lib/capi_pico_differential.py`'s (`--program`,
//! `--compare`), which read the inventory, the families and the cell rows, so the cells run here
//! are the cells its check counts. This file compiles the program once, links it twice, runs both
//! and hands the two records to the judgement. A cell whose row says compared, stronger or
//! pico-defect is held to that row; a cell of a function still in not-compared/ is told with
//! both records and judges nothing, which is what its rows are written from.
//!
//! A cell whose row says pico-defect has zenoh-pico's place and the promise it breaks in the row
//! (docs/capi-pico-differential.md, 4.5). Those whose arbiter takes more words than a row, each
//! with both answers:
//!
//! - `z_slice_copy_from_buf 3 zero`: zenoh-pico answers `_Z_ERR_SYSTEM_OUT_OF_MEMORY` (-78) and
//!   leaves the gravestone, as its copy of no byte is the null slice its check then reads as an
//!   allocation that failed; wz answers 0 and an empty slice. The header documents only "0 if
//!   creation is successful"; zenoh-c at its pin documents the call as failing for a NULL start
//!   with a length above zero only, and 0 otherwise, so an empty copy succeeds, and answers that 0.
//!   Its check then answers false, which its text says of any empty slice; wz's answers true, as
//!   zenoh-pico's own does of the empty slice `z_slice_from_buf` makes.
//! - `z_string_copy_from_str 2 empty`: zenoh-pico answers `_Z_ERR_SYSTEM_OUT_OF_MEMORY` (-78) and
//!   leaves the gravestone, as its copy of no byte is the null slice its check reads as a failed
//!   allocation; wz answers 0 and an empty string. The header documents only "0 if creation is
//!   successful"; zenoh-c at its pin answers -1 for a NULL text alone, and 0 otherwise. Its check of
//!   the string it then made answers false, as zenoh-pico's does: that wz's answers true is where wz
//!   differs from both.
//! - cell `z_bytes_from_buf 3 zero`, cell `z_bytes_from_str 2 empty` and cell
//!   `z_string_from_str 2 empty`: zenoh-pico answers 0, which its header says of a creation or a
//!   conversion that is successful, and its check of what it made answers false: it contradicts
//!   itself, and that is the first ground. The second is zenoh-c's text at its pin: 0 is success, the check is true of a valid
//!   value and false of a gravestone, and a string is made a gravestone of a NULL text alone. What
//!   zenoh-c answers is no ground, for it is what zenoh-pico answers: its check too is false of a
//!   value of no bytes. wz answers 0 and true, by the text and apart from both libraries.
//! - cell `z_reply_err_clone 2 live-empty` and cell `z_reply_err_take_from_loaned 2 live-empty`: the
//!   same contradiction on an error reply of no byte. zenoh-pico answers 0 and its check, which its
//!   header calls one of validity, answers false of the reply it handed over; wz answers 0 and true.
//! - cell `z_reply_err 1 typical`, its other three and cell `z_reply_ok 1 loan-of-gravestone`:
//!   zenoh-pico answers a pointer to a member the reply does not hold, read as an empty one. Its
//!   header leaves the call to a program that asked `z_reply_is_ok` first; zenoh-c at its pin
//!   promises NULL for a reply that holds no such member, which wz answers. Cell
//!   `z_reply_is_ok 1 loan-of-gravestone` is what a program asks first: zenoh-pico answers true of a
//!   reply no queryable made.
//! - cell `z_query_reply 2 live-empty` and cell `z_query_reply_del 2 live-empty`, with their
//!   `loan-of-gravestone`: to a query that takes a reply on any key zenoh-pico answers 0 and sends one
//!   under expression id 0 with no suffix, which names no key; wz answers `Z_ERR_KEYEXPR_NOT_MATCH`
//!   and sends nothing.
//! - `zp_config_insert 3 invalid-utf8`: zenoh-pico answers 0 and keeps bytes that are no text; wz
//!   answers `Z_EINVAL` (-75) and keeps the value it held. The header says no more of the value than
//!   "Property value to be inserted"; zenoh-c at its pin refuses the insert of one with the same
//!   code: "Config value is not a valid utf-8 string".
//!
//! Run by name: `cargo test -p wz-integration-tests --test wz_integration_tests_it
//! cells_of_the_named_functions -- --ignored --nocapture`.

use std::ffi::OsStr;
use std::path::Path;
use std::process::{Command, Output};

use wz_integration_tests::bounded::BoundedOutput as _;
use wz_integration_tests::common::{
    compile_pico_source, zenoh_pico_integration_library_dir, zenoh_pico_library_dir,
    zenoh_pico_shared_library, PicoHeaderArm,
};

/// The functions whose cells run here. One leaves not-compared/ when every cell of it has a
/// row in cells.toml that names this file's test.
const FUNCTIONS: [&str; 271] = [
    "z_keyexpr_is_canon",
    "z_reply_err_clone",
    "z_reply_err_loan",
    "z_reply_err_loan_mut",
    "z_reply_err_take",
    "z_reply_err_take_from_loaned",
    "z_bytes_get_contiguous_view",
    "z_entity_global_id_new",
    "z_string_copy_from_str",
    "z_slice_copy_from_buf",
    "z_delete_options_default",
    "z_get_options_default",
    "z_info_links_options_default",
    "z_link_events_listener_options_default",
    "z_liveliness_get_options_default",
    "z_liveliness_subscriber_options_default",
    "z_liveliness_token_options_default",
    "z_open_options_default",
    "z_publisher_delete_options_default",
    "z_publisher_options_default",
    "z_publisher_put_options_default",
    "z_put_options_default",
    "z_querier_get_options_default",
    "z_querier_options_default",
    "z_query_reply_del_options_default",
    "z_query_reply_err_options_default",
    "z_query_reply_options_default",
    "z_queryable_options_default",
    "z_subscriber_options_default",
    "z_transport_events_listener_options_default",
    "ze_advanced_publisher_cache_options_default",
    "ze_advanced_publisher_delete_options_default",
    "ze_advanced_publisher_options_default",
    "ze_advanced_publisher_put_options_default",
    "ze_advanced_publisher_sample_miss_detection_options_default",
    "ze_advanced_subscriber_history_options_default",
    "ze_advanced_subscriber_last_sample_miss_detection_options_default",
    "ze_advanced_subscriber_options_default",
    "ze_advanced_subscriber_recovery_options_default",
    "zp_task_lease_options_default",
    "zp_task_read_options_default",
    "z_config_clone",
    "z_config_default",
    "z_config_drop",
    "z_config_loan",
    "z_config_loan_mut",
    "z_config_move",
    "z_config_take",
    "z_config_take_from_loaned",
    "z_internal_config_check",
    "z_internal_config_null",
    "zp_config_get",
    "zp_config_insert",
    "z_close",
    "z_declare_background_link_events_listener",
    "z_declare_background_queryable",
    "z_declare_background_subscriber",
    "z_declare_background_transport_events_listener",
    "z_declare_link_events_listener",
    "z_declare_publisher",
    "z_declare_querier",
    "z_declare_queryable",
    "z_declare_subscriber",
    "z_declare_transport_events_listener",
    "z_delete",
    "z_get",
    "z_get_with_parameters_substr",
    "z_info_links",
    "z_liveliness_declare_background_subscriber",
    "z_liveliness_declare_subscriber",
    "z_liveliness_declare_token",
    "z_liveliness_get",
    "z_open",
    "z_publisher_delete",
    "z_publisher_put",
    "z_put",
    "z_querier_get",
    "z_querier_get_with_parameters_substr",
    "z_query_reply",
    "z_query_reply_del",
    "z_query_reply_err",
    "z_scout",
    "ze_advanced_publisher_delete",
    "ze_advanced_publisher_put",
    "ze_advanced_subscriber_detect_publishers",
    "ze_advanced_subscriber_detect_publishers_background",
    "ze_declare_advanced_publisher",
    "ze_declare_advanced_subscriber",
    "ze_declare_background_advanced_subscriber",
    "zp_start_lease_task",
    "zp_start_read_task",
    "z_bytes_from_buf",
    "z_bytes_from_str",
    "z_closure_hello",
    "z_closure_hello_call",
    "z_closure_hello_drop",
    "z_closure_hello_loan",
    "z_closure_hello_move",
    "z_closure_hello_take",
    "z_closure_link",
    "z_closure_link_call",
    "z_closure_link_drop",
    "z_closure_link_event",
    "z_closure_link_event_call",
    "z_closure_link_event_drop",
    "z_closure_link_event_loan",
    "z_closure_link_event_move",
    "z_closure_link_event_take",
    "z_closure_link_loan",
    "z_closure_link_move",
    "z_closure_link_take",
    "z_closure_matching_status",
    "z_closure_matching_status_call",
    "z_closure_matching_status_drop",
    "z_closure_matching_status_loan",
    "z_closure_matching_status_move",
    "z_closure_matching_status_take",
    "z_closure_query",
    "z_closure_query_call",
    "z_closure_query_drop",
    "z_closure_query_loan",
    "z_closure_query_move",
    "z_closure_query_take",
    "z_closure_reply",
    "z_closure_reply_call",
    "z_closure_reply_drop",
    "z_closure_reply_loan",
    "z_closure_reply_move",
    "z_closure_reply_take",
    "z_closure_sample",
    "z_closure_sample_call",
    "z_closure_sample_drop",
    "z_closure_sample_loan",
    "z_closure_sample_move",
    "z_closure_sample_take",
    "z_closure_transport",
    "z_closure_transport_call",
    "z_closure_transport_drop",
    "z_closure_transport_event",
    "z_closure_transport_event_call",
    "z_closure_transport_event_drop",
    "z_closure_transport_event_loan",
    "z_closure_transport_event_move",
    "z_closure_transport_event_take",
    "z_closure_transport_loan",
    "z_closure_transport_move",
    "z_closure_transport_take",
    "z_closure_zid",
    "z_closure_zid_call",
    "z_closure_zid_drop",
    "z_closure_zid_loan",
    "z_closure_zid_move",
    "z_closure_zid_take",
    "z_info_peers_zid",
    "z_info_routers_zid",
    "z_info_transports",
    "z_internal_closure_hello_check",
    "z_internal_closure_hello_null",
    "z_internal_closure_link_check",
    "z_internal_closure_link_event_check",
    "z_internal_closure_link_event_null",
    "z_internal_closure_link_null",
    "z_internal_closure_matching_status_check",
    "z_internal_closure_matching_status_null",
    "z_internal_closure_query_check",
    "z_internal_closure_query_null",
    "z_internal_closure_reply_check",
    "z_internal_closure_reply_null",
    "z_internal_closure_sample_check",
    "z_internal_closure_sample_null",
    "z_internal_closure_transport_check",
    "z_internal_closure_transport_event_check",
    "z_internal_closure_transport_event_null",
    "z_internal_closure_transport_null",
    "z_internal_closure_zid_check",
    "z_internal_closure_zid_null",
    "z_publisher_declare_background_matching_listener",
    "z_publisher_declare_matching_listener",
    "z_querier_declare_background_matching_listener",
    "z_querier_declare_matching_listener",
    "z_slice_from_buf",
    "z_string_from_str",
    "ze_advanced_publisher_declare_background_matching_listener",
    "ze_advanced_publisher_declare_matching_listener",
    "ze_advanced_subscriber_declare_background_sample_miss_listener",
    "ze_advanced_subscriber_declare_sample_miss_listener",
    "ze_closure_miss",
    "ze_closure_miss_call",
    "ze_closure_miss_drop",
    "ze_closure_miss_loan",
    "ze_closure_miss_move",
    "ze_closure_miss_take",
    "ze_internal_closure_miss_check",
    "ze_internal_closure_miss_null",
    "z_cancellation_token_cancel",
    "z_cancellation_token_is_cancelled",
    "z_entity_global_id_eid",
    "z_entity_global_id_zid",
    "z_hello_locators",
    "z_hello_whatami",
    "z_hello_zid",
    "z_link_auth_identifier",
    "z_link_dst",
    "z_link_event_kind",
    "z_link_event_link",
    "z_link_event_link_mut",
    "z_link_group",
    "z_link_interfaces",
    "z_link_is_reliable",
    "z_link_is_streamed",
    "z_link_mtu",
    "z_link_priorities",
    "z_link_reliability",
    "z_link_src",
    "z_link_zid",
    "z_publisher_get_matching_status",
    "z_publisher_id",
    "z_publisher_keyexpr",
    "z_querier_get_matching_status",
    "z_querier_id",
    "z_querier_keyexpr",
    "z_query_accepts_replies",
    "z_query_attachment",
    "z_query_consolidation_auto",
    "z_query_consolidation_latest",
    "z_query_consolidation_monotonic",
    "z_query_consolidation_none",
    "z_query_encoding",
    "z_query_keyexpr",
    "z_query_parameters",
    "z_query_payload",
    "z_query_source_info",
    "z_queryable_id",
    "z_queryable_keyexpr",
    "z_reply_err",
    "z_reply_err_encoding",
    "z_reply_err_payload",
    "z_reply_is_ok",
    "z_reply_ok",
    "z_reply_replier_id",
    "z_sample_attachment",
    "z_sample_congestion_control",
    "z_sample_encoding",
    "z_sample_express",
    "z_sample_keyexpr",
    "z_sample_kind",
    "z_sample_payload",
    "z_sample_priority",
    "z_sample_reliability",
    "z_sample_source_info",
    "z_sample_timestamp",
    "z_source_info_id",
    "z_source_info_sn",
    "z_subscriber_id",
    "z_subscriber_keyexpr",
    "z_timestamp_id",
    "z_timestamp_ntp64_time",
    "z_transport_event_kind",
    "z_transport_event_transport",
    "z_transport_event_transport_mut",
    "z_transport_is_multicast",
    "z_transport_is_qos",
    "z_transport_is_shm",
    "z_transport_whatami",
    "z_transport_zid",
    "ze_advanced_publisher_get_matching_status",
    "ze_advanced_publisher_id",
    "ze_advanced_publisher_keyexpr",
    "ze_advanced_subscriber_id",
    "ze_advanced_subscriber_keyexpr",
    "zp_hello_locators",
];

/// The functions of a session and of what it declares: made null, checked, lent, moved, taken, dropped
/// and undeclared, and its tasks.
const SESSIONS: [&str; 105] = [
    "z_info_zid",
    "z_internal_link_events_listener_check",
    "z_internal_link_events_listener_null",
    "z_internal_liveliness_token_check",
    "z_internal_liveliness_token_null",
    "z_internal_matching_listener_check",
    "z_internal_matching_listener_null",
    "z_internal_publisher_check",
    "z_internal_publisher_null",
    "z_internal_querier_check",
    "z_internal_querier_null",
    "z_internal_queryable_check",
    "z_internal_queryable_null",
    "z_internal_session_check",
    "z_internal_session_null",
    "z_internal_subscriber_check",
    "z_internal_subscriber_null",
    "z_internal_transport_events_listener_check",
    "z_internal_transport_events_listener_null",
    "z_link_events_listener_drop",
    "z_link_events_listener_loan",
    "z_link_events_listener_loan_mut",
    "z_link_events_listener_move",
    "z_link_events_listener_take",
    "z_liveliness_token_drop",
    "z_liveliness_token_loan",
    "z_liveliness_token_loan_mut",
    "z_liveliness_token_move",
    "z_liveliness_token_take",
    "z_liveliness_undeclare_token",
    "z_matching_listener_drop",
    "z_matching_listener_loan",
    "z_matching_listener_loan_mut",
    "z_matching_listener_move",
    "z_matching_listener_take",
    "z_publisher_drop",
    "z_publisher_loan",
    "z_publisher_loan_mut",
    "z_publisher_move",
    "z_publisher_take",
    "z_querier_drop",
    "z_querier_loan",
    "z_querier_loan_mut",
    "z_querier_move",
    "z_querier_take",
    "z_queryable_drop",
    "z_queryable_loan",
    "z_queryable_loan_mut",
    "z_queryable_move",
    "z_queryable_take",
    "z_session_drop",
    "z_session_id",
    "z_session_is_closed",
    "z_session_loan",
    "z_session_loan_mut",
    "z_session_move",
    "z_session_take",
    "z_subscriber_drop",
    "z_subscriber_loan",
    "z_subscriber_loan_mut",
    "z_subscriber_move",
    "z_subscriber_take",
    "z_transport_events_listener_drop",
    "z_transport_events_listener_loan",
    "z_transport_events_listener_loan_mut",
    "z_transport_events_listener_move",
    "z_transport_events_listener_take",
    "z_undeclare_link_events_listener",
    "z_undeclare_matching_listener",
    "z_undeclare_publisher",
    "z_undeclare_querier",
    "z_undeclare_queryable",
    "z_undeclare_subscriber",
    "z_undeclare_transport_events_listener",
    "ze_advanced_publisher_drop",
    "ze_advanced_publisher_loan",
    "ze_advanced_publisher_loan_mut",
    "ze_advanced_publisher_move",
    "ze_advanced_publisher_take",
    "ze_advanced_subscriber_drop",
    "ze_advanced_subscriber_loan",
    "ze_advanced_subscriber_loan_mut",
    "ze_advanced_subscriber_move",
    "ze_advanced_subscriber_take",
    "ze_internal_advanced_publisher_check",
    "ze_internal_advanced_publisher_null",
    "ze_internal_advanced_subscriber_check",
    "ze_internal_advanced_subscriber_null",
    "ze_internal_sample_miss_listener_check",
    "ze_internal_sample_miss_listener_null",
    "ze_sample_miss_listener_drop",
    "ze_sample_miss_listener_loan",
    "ze_sample_miss_listener_loan_mut",
    "ze_sample_miss_listener_move",
    "ze_sample_miss_listener_take",
    "ze_undeclare_advanced_publisher",
    "ze_undeclare_advanced_subscriber",
    "ze_undeclare_sample_miss_listener",
    "zp_batch_flush",
    "zp_batch_start",
    "zp_batch_stop",
    "zp_lease_task_is_running",
    "zp_read_task_is_running",
    "zp_stop_lease_task",
    "zp_stop_read_task",
];

/// The two calls of zenoh-pico's admin space, which its library has where it is built with
/// `Z_FEATURE_ADMIN_SPACE`: run on the arm of upstream's integration workflow.
const ADMIN_SPACE: [&str; 2] = ["zp_start_admin_space", "zp_stop_admin_space"];

/// The functions of what names a thing: key expressions, encodings, identifiers and timestamps.
const NAMES: [&str; 107] = [
    "z_declare_keyexpr",
    "z_encoding_application_cbor",
    "z_encoding_application_cdr",
    "z_encoding_application_coap_payload",
    "z_encoding_application_java_serialized_object",
    "z_encoding_application_json",
    "z_encoding_application_json_patch_json",
    "z_encoding_application_json_seq",
    "z_encoding_application_jsonpath",
    "z_encoding_application_jwt",
    "z_encoding_application_mp4",
    "z_encoding_application_octet_stream",
    "z_encoding_application_openmetrics_text",
    "z_encoding_application_protobuf",
    "z_encoding_application_python_serialized_object",
    "z_encoding_application_soap_xml",
    "z_encoding_application_sql",
    "z_encoding_application_x_www_form_urlencoded",
    "z_encoding_application_xml",
    "z_encoding_application_yaml",
    "z_encoding_application_yang",
    "z_encoding_audio_aac",
    "z_encoding_audio_flac",
    "z_encoding_audio_mp4",
    "z_encoding_audio_ogg",
    "z_encoding_audio_vorbis",
    "z_encoding_clone",
    "z_encoding_drop",
    "z_encoding_equals",
    "z_encoding_from_str",
    "z_encoding_from_substr",
    "z_encoding_image_bmp",
    "z_encoding_image_gif",
    "z_encoding_image_jpeg",
    "z_encoding_image_png",
    "z_encoding_image_webp",
    "z_encoding_loan",
    "z_encoding_loan_default",
    "z_encoding_loan_mut",
    "z_encoding_move",
    "z_encoding_set_schema_from_str",
    "z_encoding_set_schema_from_substr",
    "z_encoding_take",
    "z_encoding_take_from_loaned",
    "z_encoding_text_css",
    "z_encoding_text_csv",
    "z_encoding_text_html",
    "z_encoding_text_javascript",
    "z_encoding_text_json",
    "z_encoding_text_json5",
    "z_encoding_text_markdown",
    "z_encoding_text_plain",
    "z_encoding_text_xml",
    "z_encoding_text_yaml",
    "z_encoding_to_string",
    "z_encoding_video_h261",
    "z_encoding_video_h263",
    "z_encoding_video_h264",
    "z_encoding_video_h265",
    "z_encoding_video_h266",
    "z_encoding_video_mp4",
    "z_encoding_video_ogg",
    "z_encoding_video_raw",
    "z_encoding_video_vp8",
    "z_encoding_video_vp9",
    "z_encoding_zenoh_bytes",
    "z_encoding_zenoh_serialized",
    "z_encoding_zenoh_string",
    "z_id_to_string",
    "z_internal_encoding_check",
    "z_internal_encoding_null",
    "z_internal_keyexpr_check",
    "z_internal_keyexpr_null",
    "z_keyexpr_as_view_string",
    "z_keyexpr_canonize",
    "z_keyexpr_canonize_null_terminated",
    "z_keyexpr_clone",
    "z_keyexpr_concat",
    "z_keyexpr_drop",
    "z_keyexpr_equals",
    "z_keyexpr_from_str",
    "z_keyexpr_from_str_autocanonize",
    "z_keyexpr_from_substr",
    "z_keyexpr_from_substr_autocanonize",
    "z_keyexpr_includes",
    "z_keyexpr_intersects",
    "z_keyexpr_join",
    "z_keyexpr_loan",
    "z_keyexpr_loan_mut",
    "z_keyexpr_move",
    "z_keyexpr_relation_to",
    "z_keyexpr_take",
    "z_keyexpr_take_from_loaned",
    "z_source_info_new",
    "z_timestamp_new",
    "z_undeclare_keyexpr",
    "z_view_keyexpr_empty",
    "z_view_keyexpr_from_str",
    "z_view_keyexpr_from_str_autocanonize",
    "z_view_keyexpr_from_str_unchecked",
    "z_view_keyexpr_from_substr",
    "z_view_keyexpr_from_substr_autocanonize",
    "z_view_keyexpr_from_substr_unchecked",
    "z_view_keyexpr_is_empty",
    "z_view_keyexpr_loan",
    "z_view_keyexpr_loan_mut",
    "z_whatami_to_view_string",
];

/// The functions of what a session hands over whole, a sample, a reply, a query, a Hello, a node, a
/// link and an event of either, of a cancellation token, and of the defaults of the enums.
const VALUES: [&str; 90] = [
    "z_cancellation_token_clone",
    "z_cancellation_token_drop",
    "z_cancellation_token_loan",
    "z_cancellation_token_loan_mut",
    "z_cancellation_token_move",
    "z_cancellation_token_new",
    "z_cancellation_token_take",
    "z_hello_clone",
    "z_hello_drop",
    "z_hello_loan",
    "z_hello_loan_mut",
    "z_hello_move",
    "z_hello_take",
    "z_hello_take_from_loaned",
    "z_internal_cancellation_token_check",
    "z_internal_cancellation_token_null",
    "z_internal_hello_check",
    "z_internal_hello_null",
    "z_internal_link_check",
    "z_internal_link_event_check",
    "z_internal_link_event_null",
    "z_internal_link_null",
    "z_internal_query_check",
    "z_internal_query_null",
    "z_internal_reply_check",
    "z_internal_reply_err_check",
    "z_internal_reply_err_null",
    "z_internal_reply_null",
    "z_internal_sample_check",
    "z_internal_sample_null",
    "z_internal_transport_check",
    "z_internal_transport_event_check",
    "z_internal_transport_event_null",
    "z_internal_transport_null",
    "z_link_clone",
    "z_link_drop",
    "z_link_event_clone",
    "z_link_event_drop",
    "z_link_event_loan",
    "z_link_event_loan_mut",
    "z_link_event_move",
    "z_link_event_take",
    "z_link_event_take_from_loaned",
    "z_link_loan",
    "z_link_loan_mut",
    "z_link_move",
    "z_link_take",
    "z_link_take_from_loaned",
    "z_priority_default",
    "z_query_clone",
    "z_query_consolidation_default",
    "z_query_drop",
    "z_query_loan",
    "z_query_loan_mut",
    "z_query_move",
    "z_query_take",
    "z_query_take_from_loaned",
    "z_query_target_default",
    "z_reliability_default",
    "z_reply_clone",
    "z_reply_drop",
    "z_reply_err_drop",
    "z_reply_err_move",
    "z_reply_keyexpr_default",
    "z_reply_loan",
    "z_reply_loan_mut",
    "z_reply_move",
    "z_reply_take",
    "z_reply_take_from_loaned",
    "z_sample_clone",
    "z_sample_drop",
    "z_sample_loan",
    "z_sample_loan_mut",
    "z_sample_move",
    "z_sample_take",
    "z_sample_take_from_loaned",
    "z_transport_clone",
    "z_transport_drop",
    "z_transport_event_clone",
    "z_transport_event_drop",
    "z_transport_event_loan",
    "z_transport_event_loan_mut",
    "z_transport_event_move",
    "z_transport_event_take",
    "z_transport_event_take_from_loaned",
    "z_transport_loan",
    "z_transport_loan_mut",
    "z_transport_move",
    "z_transport_take",
    "z_transport_take_from_loaned",
];

/// The functions of payloads, texts and slices, and of what serializes into and out of them.
const PAYLOADS: [&str; 145] = [
    "z_bytes_clone",
    "z_bytes_copy_from_buf",
    "z_bytes_copy_from_slice",
    "z_bytes_copy_from_str",
    "z_bytes_copy_from_string",
    "z_bytes_drop",
    "z_bytes_empty",
    "z_bytes_from_slice",
    "z_bytes_from_static_buf",
    "z_bytes_from_static_str",
    "z_bytes_from_string",
    "z_bytes_get_reader",
    "z_bytes_get_slice_iterator",
    "z_bytes_is_empty",
    "z_bytes_len",
    "z_bytes_loan",
    "z_bytes_loan_mut",
    "z_bytes_move",
    "z_bytes_reader_read",
    "z_bytes_reader_remaining",
    "z_bytes_reader_seek",
    "z_bytes_reader_tell",
    "z_bytes_slice_iterator_next",
    "z_bytes_take",
    "z_bytes_take_from_loaned",
    "z_bytes_to_slice",
    "z_bytes_to_string",
    "z_bytes_writer_append",
    "z_bytes_writer_drop",
    "z_bytes_writer_empty",
    "z_bytes_writer_finish",
    "z_bytes_writer_loan",
    "z_bytes_writer_loan_mut",
    "z_bytes_writer_move",
    "z_bytes_writer_take",
    "z_bytes_writer_take_from_loaned",
    "z_bytes_writer_write_all",
    "z_internal_bytes_check",
    "z_internal_bytes_null",
    "z_internal_bytes_writer_check",
    "z_internal_bytes_writer_null",
    "z_internal_slice_check",
    "z_internal_slice_null",
    "z_internal_string_array_check",
    "z_internal_string_array_null",
    "z_internal_string_check",
    "z_internal_string_null",
    "z_slice_clone",
    "z_slice_data",
    "z_slice_drop",
    "z_slice_empty",
    "z_slice_is_empty",
    "z_slice_len",
    "z_slice_loan",
    "z_slice_loan_mut",
    "z_slice_move",
    "z_slice_take",
    "z_slice_take_from_loaned",
    "z_string_array_clone",
    "z_string_array_drop",
    "z_string_array_get",
    "z_string_array_is_empty",
    "z_string_array_len",
    "z_string_array_loan",
    "z_string_array_loan_mut",
    "z_string_array_move",
    "z_string_array_new",
    "z_string_array_push_by_alias",
    "z_string_array_push_by_copy",
    "z_string_array_take",
    "z_string_array_take_from_loaned",
    "z_string_as_slice",
    "z_string_clone",
    "z_string_copy_from_substr",
    "z_string_data",
    "z_string_drop",
    "z_string_empty",
    "z_string_is_empty",
    "z_string_len",
    "z_string_loan",
    "z_string_loan_mut",
    "z_string_move",
    "z_string_take",
    "z_string_take_from_loaned",
    "z_view_slice_empty",
    "z_view_slice_from_buf",
    "z_view_slice_is_empty",
    "z_view_slice_loan",
    "z_view_slice_loan_mut",
    "z_view_string_empty",
    "z_view_string_from_str",
    "z_view_string_from_substr",
    "z_view_string_is_empty",
    "z_view_string_loan",
    "z_view_string_loan_mut",
    "ze_deserialize_bool",
    "ze_deserialize_double",
    "ze_deserialize_float",
    "ze_deserialize_int16",
    "ze_deserialize_int32",
    "ze_deserialize_int64",
    "ze_deserialize_int8",
    "ze_deserialize_slice",
    "ze_deserialize_string",
    "ze_deserialize_uint16",
    "ze_deserialize_uint32",
    "ze_deserialize_uint64",
    "ze_deserialize_uint8",
    "ze_deserializer_deserialize_sequence_length",
    "ze_deserializer_deserialize_slice",
    "ze_deserializer_deserialize_string",
    "ze_deserializer_from_bytes",
    "ze_deserializer_is_done",
    "ze_internal_serializer_check",
    "ze_internal_serializer_null",
    "ze_serialize_bool",
    "ze_serialize_buf",
    "ze_serialize_double",
    "ze_serialize_float",
    "ze_serialize_int16",
    "ze_serialize_int32",
    "ze_serialize_int64",
    "ze_serialize_int8",
    "ze_serialize_slice",
    "ze_serialize_str",
    "ze_serialize_string",
    "ze_serialize_substr",
    "ze_serialize_uint16",
    "ze_serialize_uint32",
    "ze_serialize_uint64",
    "ze_serialize_uint8",
    "ze_serializer_drop",
    "ze_serializer_empty",
    "ze_serializer_finish",
    "ze_serializer_loan",
    "ze_serializer_loan_mut",
    "ze_serializer_move",
    "ze_serializer_serialize_buf",
    "ze_serializer_serialize_sequence_length",
    "ze_serializer_serialize_slice",
    "ze_serializer_serialize_str",
    "ze_serializer_serialize_string",
    "ze_serializer_serialize_substr",
    "ze_serializer_take",
    "ze_serializer_take_from_loaned",
];

/// The functions zenoh-pico's platform answers: its clocks, sleeps, random numbers and memory.
const SYSTEM: [&str; 26] = [
    "z_clock_advance_ms",
    "z_clock_advance_s",
    "z_clock_advance_us",
    "z_clock_elapsed_ms",
    "z_clock_elapsed_s",
    "z_clock_elapsed_us",
    "z_clock_now",
    "z_free",
    "z_malloc",
    "z_random_fill",
    "z_random_u16",
    "z_random_u32",
    "z_random_u64",
    "z_random_u8",
    "z_realloc",
    "z_sleep_ms",
    "z_sleep_s",
    "z_sleep_us",
    "z_time_elapsed_ms",
    "z_time_elapsed_s",
    "z_time_elapsed_us",
    "z_time_now",
    "z_time_now_as_str",
    "zp_clock_elapsed_ms_since",
    "zp_clock_elapsed_s_since",
    "zp_clock_elapsed_us_since",
];

/// The functions of a program's own threads: a mutex, a condvar and a task.
const THREADS: [&str; 29] = [
    "z_condvar_drop",
    "z_condvar_init",
    "z_condvar_loan",
    "z_condvar_loan_mut",
    "z_condvar_move",
    "z_condvar_signal",
    "z_condvar_take",
    "z_condvar_wait",
    "z_condvar_wait_until",
    "z_internal_condvar_null",
    "z_internal_mutex_null",
    "z_internal_task_null",
    "z_mutex_drop",
    "z_mutex_init",
    "z_mutex_loan",
    "z_mutex_loan_mut",
    "z_mutex_lock",
    "z_mutex_move",
    "z_mutex_take",
    "z_mutex_try_lock",
    "z_mutex_unlock",
    "z_task_detach",
    "z_task_drop",
    "z_task_init",
    "z_task_join",
    "z_task_loan",
    "z_task_loan_mut",
    "z_task_move",
    "z_task_take",
];

/// zenoh-pico's own functions a program calls through the inline code of its headers: a count of
/// references, the queue of a channel, and what lets go of a get's cancellation.
const INTERNALS: [&str; 19] = [
    "_z_cancellation_token_clear",
    "_z_cancellation_token_remove_on_cancel_handler",
    "_z_fifo_mt_clear",
    "_z_fifo_mt_close",
    "_z_fifo_mt_init",
    "_z_fifo_mt_pull",
    "_z_fifo_mt_push",
    "_z_fifo_mt_try_pull",
    "_z_rc_decrease_strong",
    "_z_rc_increase_strong",
    "_z_rc_init",
    "_z_rc_strong_count",
    "_z_ring_mt_clear",
    "_z_ring_mt_close",
    "_z_ring_mt_init",
    "_z_ring_mt_pull",
    "_z_ring_mt_push",
    "_z_ring_mt_try_pull",
    "_z_sync_group_notifier_drop",
];

/// A function whose cells run in every program: a canon key is canon on the reference, so a run that
/// does not say so is of no cell.
const CONTROL: &str = "z_keyexpr_is_canon";

/// `capi_pico_differential.py` with `args`, run to its end.
fn differential(args: &[&OsStr]) -> Output {
    // What the program and the judgement read of the tree, besides the module itself.
    wz_codegen_build::data("deploy/capi-pico-differential/families.toml");
    wz_codegen_build::data("deploy/capi-pico-differential/cells.toml");
    wz_codegen_build::data_dir("deploy/capi-pico-differential/not-compared");
    wz_codegen_build::data_dir("docs/abi/capi-pico");
    Command::new("python3")
        .arg("-I")
        .arg("-B")
        .arg(wz_codegen_build::data(
            "scripts/lib/capi_pico_differential.py",
        ))
        .args(args)
        .output_bounded()
        .unwrap_or_else(|e| panic!("python3 could not be started: {e}"))
}

/// The cell program of `functions` and [`CONTROL`], compiled once against `headers` and linked twice, to
/// wz's build of that arm and to the real library in `ref_libdir`, both run: the two stdouts.
fn run_both_arms(
    dir: &Path,
    headers: PicoHeaderArm,
    ref_libdir: &Path,
    functions: &[&str],
) -> (String, String) {
    let src = dir.join("pico_cells.c");
    let mut args = vec![OsStr::new("--program"), src.as_os_str()];
    let others = functions.iter().filter(|name| **name != CONTROL);
    args.extend(std::iter::once(&CONTROL).chain(others).map(OsStr::new));
    let written = differential(&args);
    assert!(
        written.status.success(),
        "capi_pico_differential.py --program did not write the cell program:\n{}",
        String::from_utf8_lossy(&written.stderr)
    );

    let includes = headers.include_dirs();
    let cdylib = headers.wz_cdylib();
    let wz_libdir = cdylib.parent().expect("cdylib has a parent").to_path_buf();
    let on_wz = compile_pico_source(&src, dir, &includes, &wz_libdir, "wz_capi_pico")
        .unwrap_or_else(|diag| {
            panic!("the cell program does not link against wz's pico cdylib:\n{diag}")
        });
    let ref_dir = dir.join("reference");
    std::fs::create_dir_all(&ref_dir).expect("reference build dir");
    let on_ref = compile_pico_source(&src, &ref_dir, &includes, ref_libdir, "zenohpico")
        .unwrap_or_else(|diag| {
            panic!("the cell program does not link against the REAL libzenohpico.so:\n{diag}")
        });

    let run = |exe: &Path, libdir: &Path| -> (bool, String) {
        let out = Command::new(exe)
            .env("LD_LIBRARY_PATH", libdir)
            .output_bounded()
            .unwrap_or_else(|why| panic!("spawn {}: {why}", exe.display()));
        (
            out.status.success(),
            String::from_utf8_lossy(&out.stdout).into_owned(),
        )
    };
    let (ref_ok, ref_stdout) = run(&on_ref, ref_libdir);
    let (wz_ok, wz_stdout) = run(&on_wz, &wz_libdir);
    // A cell that crashes ends its own child; the program itself ends 0 on both arms.
    assert!(
        ref_ok,
        "the REFERENCE arm's program failed, so the oracle cannot serve here.\n{ref_stdout}"
    );
    assert!(
        wz_ok,
        "the wz arm's program failed. Its stdout up to the failure:\n{wz_stdout}"
    );
    (ref_stdout, wz_stdout)
}

/// Each row of a cell of `functions` holds on wz's pico ABI against the real library, and the records
/// of the cells no row names yet are told. A group of functions is a list and a test that hands it
/// here, so the groups are run beside each other and a red one names its own.
fn functions_hold_their_rows(functions: &[&str]) {
    // Through the registered resolver, not a path join: Layer A4 reads a file's foreign class
    // off the resolver functions it names.
    let reference = zenoh_pico_shared_library();
    assert!(
        reference.is_file(),
        "the reference libzenohpico.so vanished between resolution and use"
    );
    hold_their_rows_on(
        PicoHeaderArm::MultiThreaded,
        &zenoh_pico_library_dir(),
        functions,
    );
}

/// [`functions_hold_their_rows`] on the arm `headers`, whose real library is in `ref_libdir`.
fn hold_their_rows_on(headers: PicoHeaderArm, ref_libdir: &Path, functions: &[&str]) {
    let dir = tempfile::tempdir().expect("tempdir for the cell program");
    let (ref_stdout, wz_stdout) = run_both_arms(dir.path(), headers, ref_libdir, functions);

    // Before the judgement: a canon key is canon on the reference, so the cells ran and their
    // records are read. Two empty runs would otherwise agree on every cell.
    assert!(
        ref_stdout
            .lines()
            .any(|line| line == "z_keyexpr_is_canon 2 typical\trc=0"),
        "the reference does not say a canon key is canon, so no record below is informative.\n\
         {ref_stdout}"
    );

    let reference = dir.path().join("reference.txt");
    let wz = dir.path().join("wz.txt");
    std::fs::write(&reference, &ref_stdout).expect("write the reference records");
    std::fs::write(&wz, &wz_stdout).expect("write the wz records");
    let judged = differential(&[
        OsStr::new("--compare"),
        reference.as_os_str(),
        wz.as_os_str(),
    ]);
    let said = String::from_utf8_lossy(&judged.stdout);
    println!("{said}");
    assert!(
        judged.status.success(),
        "the cells' rows do not hold on wz's pico ABI:\n{said}\n{}",
        String::from_utf8_lossy(&judged.stderr)
    );
}

/// The gate of the cells of `FUNCTIONS`, judged as [`functions_hold_their_rows`] says.
// wz-proves: api-compat-pico wz->pico partial
#[test]
#[ignore = "reads the CMake-built libzenohpico.so oracle; run by run-ci Layer E"]
fn cells_of_the_named_functions_on_wz_capi_pico_hold_their_rows_against_real_libzenohpico() {
    functions_hold_their_rows(&FUNCTIONS);
}

/// The gate of the cells of `SESSIONS`, judged as [`functions_hold_their_rows`] says.
// wz-proves: api-compat-pico wz->pico partial
#[test]
#[ignore = "reads the CMake-built libzenohpico.so oracle; run by run-ci Layer E"]
fn cells_of_the_sessions_functions_hold_their_rows_against_real_libzenohpico() {
    functions_hold_their_rows(&SESSIONS);
}

/// The gate of the cells of `ADMIN_SPACE`, judged as [`functions_hold_their_rows`] says.
// wz-proves: api-compat-pico wz->pico partial
#[test]
#[ignore = "reads the CMake-built libzenohpico.so oracle; run by run-ci Layer E"]
fn cells_of_the_admin_spaces_functions_hold_their_rows_against_real_libzenohpico() {
    hold_their_rows_on(
        PicoHeaderArm::Integration,
        &zenoh_pico_integration_library_dir(),
        &ADMIN_SPACE,
    );
}

/// The gate of the cells of `NAMES`, judged as [`functions_hold_their_rows`] says.
// wz-proves: api-compat-pico wz->pico partial
#[test]
#[ignore = "reads the CMake-built libzenohpico.so oracle; run by run-ci Layer E"]
fn cells_of_the_names_functions_hold_their_rows_against_real_libzenohpico() {
    functions_hold_their_rows(&NAMES);
}

/// The gate of the cells of `VALUES`, judged as [`functions_hold_their_rows`] says.
// wz-proves: api-compat-pico wz->pico partial
#[test]
#[ignore = "reads the CMake-built libzenohpico.so oracle; run by run-ci Layer E"]
fn cells_of_the_values_functions_hold_their_rows_against_real_libzenohpico() {
    functions_hold_their_rows(&VALUES);
}

/// The gate of the cells of `THREADS`, judged as [`functions_hold_their_rows`] says.
// wz-proves: api-compat-pico wz->pico partial
#[test]
#[ignore = "reads the CMake-built libzenohpico.so oracle; run by run-ci Layer E"]
fn cells_of_the_threads_functions_hold_their_rows_against_real_libzenohpico() {
    functions_hold_their_rows(&THREADS);
}

/// The gate of the cells of `INTERNALS`, judged as [`functions_hold_their_rows`] says.
// wz-proves: api-compat-pico wz->pico partial
#[test]
#[ignore = "reads the CMake-built libzenohpico.so oracle; run by run-ci Layer E"]
fn cells_of_the_internals_functions_hold_their_rows_against_real_libzenohpico() {
    functions_hold_their_rows(&INTERNALS);
}

/// The gate of the cells of `PAYLOADS`, judged as [`functions_hold_their_rows`] says.
// wz-proves: api-compat-pico wz->pico partial
#[test]
#[ignore = "reads the CMake-built libzenohpico.so oracle; run by run-ci Layer E"]
fn cells_of_the_payloads_functions_hold_their_rows_against_real_libzenohpico() {
    functions_hold_their_rows(&PAYLOADS);
}

/// The gate of the cells of `SYSTEM`, judged as [`functions_hold_their_rows`] says.
// wz-proves: api-compat-pico wz->pico partial
#[test]
#[ignore = "reads the CMake-built libzenohpico.so oracle; run by run-ci Layer E"]
fn cells_of_the_system_functions_hold_their_rows_against_real_libzenohpico() {
    functions_hold_their_rows(&SYSTEM);
}
