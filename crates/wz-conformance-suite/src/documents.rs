// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The SCE documents of the abstract test suite as this crate carries them, so that what runs the
//! suite reads no file.

macro_rules! documents {
    ($($path:literal,)+) => {
        &[$(($path, include_str!(concat!("../../../conformance/suite/", $path)))),+]
    };
}

/// Every SCE document under `conformance/suite/`, by its path there, in the order of the paths.
pub const DOCUMENTS: &[(&str, &str)] = documents![
    "ac/ac_link_closed.scxml",
    "ac/ac_link_closed_how.scxml",
    "ac/ac_split_next_write.scxml",
    "ats/cases/tp_batch_1.scxml",
    "ats/cases/tp_batch_2.scxml",
    "ats/cases/tp_batch_3.scxml",
    "ats/cases/tp_close_1.scxml",
    "ats/cases/tp_close_2.scxml",
    "ats/cases/tp_close_3.scxml",
    "ats/cases/tp_decl_1.scxml",
    "ats/cases/tp_decl_2.scxml",
    "ats/cases/tp_decl_3.scxml",
    "ats/cases/tp_decl_4.scxml",
    "ats/cases/tp_decl_5.scxml",
    "ats/cases/tp_decl_6.scxml",
    "ats/cases/tp_decl_7.scxml",
    "ats/cases/tp_ext_1.scxml",
    "ats/cases/tp_ext_2.scxml",
    "ats/cases/tp_frag_1.scxml",
    "ats/cases/tp_frag_2.scxml",
    "ats/cases/tp_frag_3.scxml",
    "ats/cases/tp_frag_4.scxml",
    "ats/cases/tp_frag_5.scxml",
    "ats/cases/tp_init_1.scxml",
    "ats/cases/tp_init_2.scxml",
    "ats/cases/tp_init_3.scxml",
    "ats/cases/tp_int_1.scxml",
    "ats/cases/tp_join_1.scxml",
    "ats/cases/tp_join_2.scxml",
    "ats/cases/tp_ka_2.scxml",
    "ats/cases/tp_ka_3.scxml",
    "ats/cases/tp_ka_4.scxml",
    "ats/cases/tp_ke_1.scxml",
    "ats/cases/tp_open_1.scxml",
    "ats/cases/tp_open_2.scxml",
    "ats/cases/tp_push_1.scxml",
    "ats/cases/tp_push_2.scxml",
    "ats/cases/tp_req_1.scxml",
    "ats/cases/tp_req_2.scxml",
    "ats/cases/tp_req_3.scxml",
    "ats/cases/tp_req_4.scxml",
    "ats/cases/tp_req_5.scxml",
    "ats/cases/tp_req_6.scxml",
    "ats/cases/tp_req_7.scxml",
    "ats/cases/tp_route_1.scxml",
    "ats/cases/tp_route_2.scxml",
    "ats/cases/tp_route_3.scxml",
    "ats/cases/tp_sn_1.scxml",
    "ats/cases/tp_sn_2.scxml",
    "ats/cases/tp_sn_3.scxml",
    "ats/cases/tp_sn_4.scxml",
    "ats/cases/tp_sn_5.scxml",
    "ats/cases/tp_sn_6.scxml",
    "ats/components/tp_batch_1_lt.scxml",
    "ats/components/tp_batch_2_lt.scxml",
    "ats/components/tp_batch_3_lt.scxml",
    "ats/components/tp_close_1_lt.scxml",
    "ats/components/tp_close_2_lt.scxml",
    "ats/components/tp_close_3_lt.scxml",
    "ats/components/tp_decl_1_lt.scxml",
    "ats/components/tp_decl_2_lt.scxml",
    "ats/components/tp_decl_3_lt.scxml",
    "ats/components/tp_decl_4_lt.scxml",
    "ats/components/tp_decl_5_lt.scxml",
    "ats/components/tp_decl_6_lt.scxml",
    "ats/components/tp_decl_7_lt.scxml",
    "ats/components/tp_ext_1_lt.scxml",
    "ats/components/tp_ext_2_lt.scxml",
    "ats/components/tp_frag_1_lt.scxml",
    "ats/components/tp_frag_2_lt.scxml",
    "ats/components/tp_frag_3_lt.scxml",
    "ats/components/tp_frag_4_lt.scxml",
    "ats/components/tp_frag_5_lt.scxml",
    "ats/components/tp_init_1_lt.scxml",
    "ats/components/tp_init_2_lt.scxml",
    "ats/components/tp_init_3_lt.scxml",
    "ats/components/tp_int_1_lt.scxml",
    "ats/components/tp_join_1_lt.scxml",
    "ats/components/tp_join_2_lt.scxml",
    "ats/components/tp_ka_2_lt.scxml",
    "ats/components/tp_ka_3_lt.scxml",
    "ats/components/tp_ka_4_lt.scxml",
    "ats/components/tp_ke_1_lt.scxml",
    "ats/components/tp_open_1_lt.scxml",
    "ats/components/tp_open_2_lt.scxml",
    "ats/components/tp_push_1_lt.scxml",
    "ats/components/tp_push_2_lt.scxml",
    "ats/components/tp_req_1_lt.scxml",
    "ats/components/tp_req_2_lt.scxml",
    "ats/components/tp_req_3_lt.scxml",
    "ats/components/tp_req_4_lt.scxml",
    "ats/components/tp_req_5_lt.scxml",
    "ats/components/tp_req_6_lt.scxml",
    "ats/components/tp_req_7_lt.scxml",
    "ats/components/tp_route_1_lt.scxml",
    "ats/components/tp_route_2_lt.scxml",
    "ats/components/tp_route_3_lt.scxml",
    "ats/components/tp_sn_1_lt.scxml",
    "ats/components/tp_sn_2_lt.scxml",
    "ats/components/tp_sn_3_lt.scxml",
    "ats/components/tp_sn_4_lt.scxml",
    "ats/components/tp_sn_5_lt.scxml",
    "ats/components/tp_sn_6_lt.scxml",
    "ats/configurations/tp_batch_1_configuration.scxml",
    "ats/configurations/tp_batch_2_configuration.scxml",
    "ats/configurations/tp_batch_3_configuration.scxml",
    "ats/configurations/tp_close_1_configuration.scxml",
    "ats/configurations/tp_close_2_configuration.scxml",
    "ats/configurations/tp_close_3_configuration.scxml",
    "ats/configurations/tp_decl_1_configuration.scxml",
    "ats/configurations/tp_decl_2_configuration.scxml",
    "ats/configurations/tp_decl_3_configuration.scxml",
    "ats/configurations/tp_decl_4_configuration.scxml",
    "ats/configurations/tp_decl_5_configuration.scxml",
    "ats/configurations/tp_decl_6_configuration.scxml",
    "ats/configurations/tp_decl_7_configuration.scxml",
    "ats/configurations/tp_ext_1_configuration.scxml",
    "ats/configurations/tp_ext_2_configuration.scxml",
    "ats/configurations/tp_frag_1_configuration.scxml",
    "ats/configurations/tp_frag_2_configuration.scxml",
    "ats/configurations/tp_frag_3_configuration.scxml",
    "ats/configurations/tp_frag_4_configuration.scxml",
    "ats/configurations/tp_frag_5_configuration.scxml",
    "ats/configurations/tp_init_1_configuration.scxml",
    "ats/configurations/tp_init_2_configuration.scxml",
    "ats/configurations/tp_init_3_configuration.scxml",
    "ats/configurations/tp_int_1_configuration.scxml",
    "ats/configurations/tp_join_1_configuration.scxml",
    "ats/configurations/tp_join_2_configuration.scxml",
    "ats/configurations/tp_ka_2_configuration.scxml",
    "ats/configurations/tp_ka_3_configuration.scxml",
    "ats/configurations/tp_ka_4_configuration.scxml",
    "ats/configurations/tp_ke_1_configuration.scxml",
    "ats/configurations/tp_open_1_configuration.scxml",
    "ats/configurations/tp_open_2_configuration.scxml",
    "ats/configurations/tp_push_1_configuration.scxml",
    "ats/configurations/tp_push_2_configuration.scxml",
    "ats/configurations/tp_req_1_configuration.scxml",
    "ats/configurations/tp_req_2_configuration.scxml",
    "ats/configurations/tp_req_3_configuration.scxml",
    "ats/configurations/tp_req_4_configuration.scxml",
    "ats/configurations/tp_req_5_configuration.scxml",
    "ats/configurations/tp_req_6_configuration.scxml",
    "ats/configurations/tp_req_7_configuration.scxml",
    "ats/configurations/tp_route_1_configuration.scxml",
    "ats/configurations/tp_route_2_configuration.scxml",
    "ats/configurations/tp_route_3_configuration.scxml",
    "ats/configurations/tp_sn_1_configuration.scxml",
    "ats/configurations/tp_sn_2_configuration.scxml",
    "ats/configurations/tp_sn_3_configuration.scxml",
    "ats/configurations/tp_sn_4_configuration.scxml",
    "ats/configurations/tp_sn_5_configuration.scxml",
    "ats/configurations/tp_sn_6_configuration.scxml",
    "ats/pics_features.scxml",
    "ats/ports/ac_port.scxml",
    "ats/ports/coord_port.scxml",
    "ats/ports/group_port.scxml",
    "ats/ports/tmp_port.scxml",
    "ats/ports/wire_port.scxml",
    "ats/templates/batch_any.scxml",
    "ats/templates/close_any.scxml",
    "ats/templates/close_of.scxml",
    "ats/templates/confirm_made_of.scxml",
    "ats/templates/confirm_not_ok_of.scxml",
    "ats/templates/confirm_of.scxml",
    "ats/templates/confirm_ok_of.scxml",
    "ats/templates/group_batch_any.scxml",
    "ats/templates/hello_accepted.scxml",
    "ats/templates/init_ack_any.scxml",
    "ats/templates/init_syn.scxml",
    "ats/templates/init_syn_of_client.scxml",
    "ats/templates/init_syn_sizes_of.scxml",
    "ats/templates/init_syn_unsized.scxml",
    "ats/templates/observations_lost.scxml",
    "ats/templates/open_ack_any.scxml",
    "ats/templates/open_syn_any.scxml",
    "ats/templates/open_syn_of.scxml",
    "ats/templates/push_of_qos.scxml",
    "ats/templates/query_of.scxml",
    "ats/templates/reply_end_of.scxml",
    "ats/templates/reply_error_of.scxml",
    "ats/templates/reply_of.scxml",
    "ats/templates/sample_of.scxml",
    "ats/templates/sample_of_3000.scxml",
    "ats/templates/send_close.scxml",
    "ats/templates/send_declare_keyexpr.scxml",
    "ats/templates/send_declare_queryable.scxml",
    "ats/templates/send_declare_subscriber.scxml",
    "ats/templates/send_declare_subscriber_of.scxml",
    "ats/templates/send_fragment.scxml",
    "ats/templates/send_fragment_drop.scxml",
    "ats/templates/send_frames_in_batch.scxml",
    "ats/templates/send_get.scxml",
    "ats/templates/send_group_push.scxml",
    "ats/templates/send_hello.scxml",
    "ats/templates/send_init_ack.scxml",
    "ats/templates/send_init_ack_patch.scxml",
    "ats/templates/send_init_ack_unknown_ext.scxml",
    "ats/templates/send_init_syn.scxml",
    "ats/templates/send_interest_queryables.scxml",
    "ats/templates/send_interest_subscribers.scxml",
    "ats/templates/send_join.scxml",
    "ats/templates/send_keep_alive.scxml",
    "ats/templates/send_keep_alive_unknown_ext.scxml",
    "ats/templates/send_keyexpr_declare.scxml",
    "ats/templates/send_open_ack.scxml",
    "ats/templates/send_open_ack_at.scxml",
    "ats/templates/send_open_client.scxml",
    "ats/templates/send_open_peer.scxml",
    "ats/templates/send_open_router.scxml",
    "ats/templates/send_open_syn.scxml",
    "ats/templates/send_publisher_declare.scxml",
    "ats/templates/send_publisher_put.scxml",
    "ats/templates/send_push.scxml",
    "ats/templates/send_push_3000_1.scxml",
    "ats/templates/send_push_3000_2.scxml",
    "ats/templates/send_push_3000_3.scxml",
    "ats/templates/send_push_best_effort.scxml",
    "ats/templates/send_push_cut.scxml",
    "ats/templates/send_push_cut_first.scxml",
    "ats/templates/send_push_scoped.scxml",
    "ats/templates/send_query_end.scxml",
    "ats/templates/send_query_reply.scxml",
    "ats/templates/send_queryable_declare.scxml",
    "ats/templates/send_queryable_undeclare.scxml",
    "ats/templates/send_request.scxml",
    "ats/templates/send_request_after_id.scxml",
    "ats/templates/send_request_by_id.scxml",
    "ats/templates/send_request_to.scxml",
    "ats/templates/send_reset.scxml",
    "ats/templates/send_response.scxml",
    "ats/templates/send_response_err.scxml",
    "ats/templates/send_response_final.scxml",
    "ats/templates/send_session_close.scxml",
    "ats/templates/send_session_put_2000.scxml",
    "ats/templates/send_session_put_block.scxml",
    "ats/templates/send_split.scxml",
    "ats/templates/send_subscriber_declare.scxml",
    "ats/templates/send_subscriber_undeclare.scxml",
    "ats/templates/send_token_declare.scxml",
    "ats/templates/send_token_undeclare.scxml",
    "ats/templates/send_two_pushes.scxml",
    "ats/templates/send_undeclare_subscriber.scxml",
    "ats/templates/send_undeclare_subscriber_keyed.scxml",
    "ats/types/coord_sync.scxml",
    "ats/zenoh_conformance.scxml",
    "codecs/wire/batch.scxml",
    "codecs/wire/body_by_enc.scxml",
    "codecs/wire/body_unit.scxml",
    "codecs/wire/body_z64.scxml",
    "codecs/wire/body_zbuf.scxml",
    "codecs/wire/close.scxml",
    "codecs/wire/data_body.scxml",
    "codecs/wire/decl_final.scxml",
    "codecs/wire/decl_keyexpr.scxml",
    "codecs/wire/decl_queryable.scxml",
    "codecs/wire/decl_subscriber.scxml",
    "codecs/wire/decl_token.scxml",
    "codecs/wire/declaration.scxml",
    "codecs/wire/declare.scxml",
    "codecs/wire/encoding.scxml",
    "codecs/wire/err.scxml",
    "codecs/wire/ext_entry.scxml",
    "codecs/wire/ext_join_qos.scxml",
    "codecs/wire/ext_timestamp.scxml",
    "codecs/wire/ext_wire_expr.scxml",
    "codecs/wire/fragment.scxml",
    "codecs/wire/frame.scxml",
    "codecs/wire/interest.scxml",
    "codecs/wire/interest_spec.scxml",
    "codecs/wire/join.scxml",
    "codecs/wire/join_ext_entry.scxml",
    "codecs/wire/join_qos_sns.scxml",
    "codecs/wire/keep_alive.scxml",
    "codecs/wire/msg_del.scxml",
    "codecs/wire/net_ext_entry.scxml",
    "codecs/wire/network_message.scxml",
    "codecs/wire/network_oam.scxml",
    "codecs/wire/open.scxml",
    "codecs/wire/priority_sn.scxml",
    "codecs/wire/push.scxml",
    "codecs/wire/put.scxml",
    "codecs/wire/query.scxml",
    "codecs/wire/reply.scxml",
    "codecs/wire/request.scxml",
    "codecs/wire/request_body.scxml",
    "codecs/wire/response.scxml",
    "codecs/wire/response_body.scxml",
    "codecs/wire/response_final.scxml",
    "codecs/wire/size_params.scxml",
    "codecs/wire/stream_batch.scxml",
    "codecs/wire/timestamp.scxml",
    "codecs/wire/transport_init.scxml",
    "codecs/wire/transport_message.scxml",
    "codecs/wire/transport_oam.scxml",
    "codecs/wire/undecl_ext_entry.scxml",
    "codecs/wire/undecl_keyexpr.scxml",
    "codecs/wire/undecl_queryable.scxml",
    "codecs/wire/undecl_subscriber.scxml",
    "codecs/wire/undecl_token.scxml",
    "codecs/wire/wire_expr.scxml",
    "codecs/wire/wire_expr_ext_body.scxml",
    "codecs/wire/zid_info.scxml",
    "tmp/tmp_compound.scxml",
    "tmp/tmp_compound_kind.scxml",
    "tmp/tmp_ind_query.scxml",
    "tmp/tmp_ind_reply.scxml",
    "tmp/tmp_ind_reply_end.scxml",
    "tmp/tmp_ind_sample.scxml",
    "tmp/tmp_ind_sample_sample_kind.scxml",
    "tmp/tmp_lower.scxml",
    "tmp/tmp_lower_pdu.scxml",
    "tmp/tmp_lower_pdu_kind.scxml",
    "tmp/tmp_msg_command.scxml",
    "tmp/tmp_msg_confirm.scxml",
    "tmp/tmp_msg_hello.scxml",
    "tmp/tmp_msg_hello_reply.scxml",
    "tmp/tmp_msg_indication.scxml",
    "tmp/tmp_msg_observations_lost.scxml",
    "tmp/tmp_msg_reset.scxml",
    "tmp/tmp_msg_run_procedure.scxml",
    "tmp/tmp_pics.scxml",
    "tmp/tmp_proc_periodic_put.scxml",
    "tmp/tmp_report.scxml",
    "tmp/tmp_report_kind.scxml",
    "tmp/tmp_req_get.scxml",
    "tmp/tmp_req_get_consolidation.scxml",
    "tmp/tmp_req_get_target.scxml",
    "tmp/tmp_req_keyexpr_declare.scxml",
    "tmp/tmp_req_keyexpr_undeclare.scxml",
    "tmp/tmp_req_publisher_declare.scxml",
    "tmp/tmp_req_publisher_declare_congestion.scxml",
    "tmp/tmp_req_publisher_declare_reliability.scxml",
    "tmp/tmp_req_publisher_delete.scxml",
    "tmp/tmp_req_publisher_put.scxml",
    "tmp/tmp_req_publisher_undeclare.scxml",
    "tmp/tmp_req_query_end.scxml",
    "tmp/tmp_req_query_reply.scxml",
    "tmp/tmp_req_queryable_declare.scxml",
    "tmp/tmp_req_queryable_undeclare.scxml",
    "tmp/tmp_req_session_close.scxml",
    "tmp/tmp_req_session_delete.scxml",
    "tmp/tmp_req_session_open.scxml",
    "tmp/tmp_req_session_open_session_mode.scxml",
    "tmp/tmp_req_session_put.scxml",
    "tmp/tmp_req_session_put_congestion.scxml",
    "tmp/tmp_req_session_zid.scxml",
    "tmp/tmp_req_subscriber_declare.scxml",
    "tmp/tmp_req_subscriber_declare_locality.scxml",
    "tmp/tmp_req_subscriber_undeclare.scxml",
    "tmp/tmp_req_token_declare.scxml",
    "tmp/tmp_req_token_undeclare.scxml",
    "tmp/tmp_request.scxml",
    "tmp/tmp_request_kind.scxml",
    "tmp/tmp_result.scxml",
    "tmp/tmp_stream_frame.scxml",
    "tmp/tmp_upper.scxml",
    "tmp/tmp_upper_pdu.scxml",
    "tmp/tmp_upper_pdu_kind.scxml",
];

/// The document at `path`, below `conformance/suite/`.
pub fn document(path: &str) -> Option<&'static str> {
    DOCUMENTS
        .binary_search_by(|(held, _)| (*held).cmp(path))
        .ok()
        .map(|at| DOCUMENTS[at].1)
}

/// The path the import `src` of the document at `from` names: `src` is read from the directory of
/// the document. None when it leaves the suite.
pub fn imported(from: &str, src: &str) -> Option<String> {
    let mut path: Vec<&str> = from.split('/').collect();
    path.pop();
    for part in src.split('/') {
        match part {
            "." => {}
            ".." => {
                path.pop()?;
            }
            part => path.push(part),
        }
    }
    Some(path.join("/"))
}

#[cfg(test)]
pub(crate) mod tests {
    use std::path::Path;

    use super::*;

    fn below(dir: &Path, at: &str, found: &mut Vec<String>) {
        for entry in std::fs::read_dir(dir).unwrap() {
            let entry = entry.unwrap();
            let path = format!("{at}{}", entry.file_name().to_str().unwrap());
            if entry.file_type().unwrap().is_dir() {
                below(&entry.path(), &format!("{path}/"), found);
            } else {
                found.push(path);
            }
        }
    }

    /// Every file committed under `conformance/suite/`, by its path there, in their order.
    pub(crate) fn committed() -> Vec<String> {
        let mut found = Vec::new();
        let dir = wz_codegen_build::data_dir("conformance/suite");
        below(&dir, "", &mut found);
        found.sort_unstable();
        found
    }

    #[test]
    fn every_document_of_the_suite_is_carried_in_the_order_of_the_paths() {
        let mut committed = committed();
        committed.retain(|path| path.ends_with(".scxml"));
        let carried: Vec<&str> = DOCUMENTS.iter().map(|(path, _)| *path).collect();
        assert_eq!(carried, committed);
        for (path, text) in DOCUMENTS {
            assert_eq!(document(path), Some(*text), "{path}");
        }
        assert_eq!(document("ats/cases/none.scxml"), None);
    }

    #[test]
    fn an_import_is_read_from_the_directory_of_its_document() {
        let from = "ats/ports/wire_port.scxml";
        let path = imported(from, "../../codecs/wire/stream_batch.scxml");
        assert_eq!(path.as_deref(), Some("codecs/wire/stream_batch.scxml"));
        assert_eq!(
            imported(from, "./tmp_port.scxml").as_deref(),
            Some("ats/ports/tmp_port.scxml")
        );
        assert_eq!(imported(from, "../../../Cargo.toml"), None);
    }
}
