// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The codecs of the test management protocol: what the lower tester sends ([`tmp_lower`]), what
//! the upper tester sends ([`tmp_upper`]), and the framing of one message on a stream link
//! ([`tmp_stream_frame`]), with every record, union and enum they name.
//!
//! SCE generates them from the documents in `conformance/suite/tmp/`, which
//! `wz-conformance-suite` writes from the protocol's definition; the Rust is committed at
//! `out/wz-conformance-ut/` (`scripts/regen-codegen.sh`) and included here, each unit as the
//! sibling module the others name it by (`super::<stem>`).

/// One module per generated unit, and in tests the list of them, so a unit the generator writes
/// and no module includes is found.
macro_rules! generated {
    ($($stem:ident),* $(,)?) => {
        $(
            pub mod $stem {
                include!(concat!(
                    env!("CARGO_MANIFEST_DIR"),
                    "/../../out/wz-conformance-ut/",
                    stringify!($stem),
                    ".rs"
                ));
            }
        )*

        #[cfg(test)]
        const STEMS: &[&str] = &[$(stringify!($stem)),*];
    };
}

generated!(
    tmp_compound,
    tmp_compound_kind,
    tmp_ind_query,
    tmp_ind_reply,
    tmp_ind_reply_end,
    tmp_ind_sample,
    tmp_ind_sample_sample_kind,
    tmp_lower,
    tmp_lower_pdu,
    tmp_lower_pdu_kind,
    tmp_msg_command,
    tmp_msg_confirm,
    tmp_msg_hello,
    tmp_msg_hello_reply,
    tmp_msg_indication,
    tmp_msg_observations_lost,
    tmp_msg_reset,
    tmp_msg_run_procedure,
    tmp_pics,
    tmp_proc_periodic_put,
    tmp_report,
    tmp_report_kind,
    tmp_req_get,
    tmp_req_get_consolidation,
    tmp_req_get_target,
    tmp_req_keyexpr_declare,
    tmp_req_keyexpr_undeclare,
    tmp_req_publisher_declare,
    tmp_req_publisher_declare_congestion,
    tmp_req_publisher_declare_reliability,
    tmp_req_publisher_delete,
    tmp_req_publisher_put,
    tmp_req_publisher_undeclare,
    tmp_req_query_end,
    tmp_req_query_reply,
    tmp_req_query_reply_sample_kind,
    tmp_req_queryable_declare,
    tmp_req_queryable_undeclare,
    tmp_req_session_close,
    tmp_req_session_delete,
    tmp_req_session_open,
    tmp_req_session_open_session_mode,
    tmp_req_session_put,
    tmp_req_session_put_congestion,
    tmp_req_session_zid,
    tmp_req_subscriber_declare,
    tmp_req_subscriber_declare_locality,
    tmp_req_subscriber_undeclare,
    tmp_req_timestamp_new,
    tmp_req_token_declare,
    tmp_req_token_undeclare,
    tmp_request,
    tmp_request_kind,
    tmp_result,
    tmp_stream_frame,
    tmp_upper,
    tmp_upper_pdu,
    tmp_upper_pdu_kind,
);

#[cfg(test)]
mod tests {
    extern crate std;

    use std::string::String;
    use std::vec::Vec;

    use sce_forge_runtime::codec::{CodecError, SceCursor};

    use super::tmp_lower::TmpLower;
    use super::tmp_lower_pdu::TmpLowerPdu;
    use super::tmp_msg_reset::TmpMsgResetPayload;
    use super::STEMS;

    #[test]
    fn every_generated_unit_is_a_module() {
        let dir = wz_codegen_build::data_dir("out/wz-conformance-ut");
        let mut written: Vec<String> = std::fs::read_dir(dir)
            .expect("read the generated units")
            .map(|entry| {
                let name = entry.expect("an entry").file_name();
                let name = name.to_str().expect("a UTF-8 name");
                name.strip_suffix(".rs").expect("a Rust file").into()
            })
            .collect();
        written.sort();
        let mut included: Vec<&str> = STEMS.to_vec();
        included.sort_unstable();
        assert_eq!(written, included);
    }

    /// A reset is the map `{0: {"reset": {"sequence_number": n}}}`: the message under key 0, the
    /// union a map of one entry keyed by its case, the record a map keyed by its fields' names.
    #[test]
    fn a_reset_is_written_as_the_protocol_states_and_read_back() {
        let reset = TmpLower {
            pdu: TmpLowerPdu::Reset(TmpMsgResetPayload { sequence_number: 7 }),
        };
        let bytes = reset.encode_to_vec().expect("encode");
        let mut want = std::vec![0xa1, 0x00, 0xa1, 0x65];
        want.extend_from_slice(b"reset");
        want.extend_from_slice(&[0xa1, 0x6f]);
        want.extend_from_slice(b"sequence_number");
        want.push(0x07);
        assert_eq!(bytes, want);
        let mut cursor = SceCursor::new(&bytes);
        assert_eq!(TmpLower::decode(&mut cursor).expect("decode"), reset);
    }

    #[test]
    fn a_message_without_its_key_is_refused() {
        let mut cursor = SceCursor::new(&[0xa0]);
        assert_eq!(
            TmpLower::decode(&mut cursor),
            Err(CodecError::CborRequiredKeyMissing)
        );
    }
}
