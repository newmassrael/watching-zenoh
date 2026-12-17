// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The document over [`crate::proto_schema::declarations_from_proto_many`], for a
//! consumer that links this library through the C ABI.
//!
//! It lives beside the writer of the text and not in the C boundary, so its
//! refusals are spelled by the one function the other `.proto` documents use
//! ([`crate::proto_describe_json::push_diagnostic`]).
//!
//! # `declarations_from_proto_many`
//!
//! ```json
//! {"document":{"name":"declarations_from_proto_many","revision":1},"ok":true,
//!  "declarations":"#@a.proto=\"...\"\ndemo/a=protobuf@pkg.A\ndemo/a:1=value\n",
//!  "installed":3,
//!  "refused":[{"pair":1,"file":"a.proto","line":9,"column":3,
//!              "reason":"...","message":"a.proto: line 9: ..."}]}
//! ```
//!
//! `ok` is about the schema: false says no pair can be declared, with the place
//! the schema was refused, and true says the files were read. Each pair that was
//! not declared has a row in `refused`, `pair` being its index in the list
//! given. The position keys are present where they apply and absent where they do
//! not, in a row as at the top level.

use alloc::format;
use alloc::string::String;

use crate::doc_revision::{envelope, DECLARATIONS_FROM_PROTO_MANY};
use crate::proto_describe_json::push_diagnostic;
use crate::proto_schema::{declarations_from_proto_many, ProtoBinding, ProtoFile};
use wz_session_core::json::escape_into;

/// The `declarations_from_proto_many` document for `bindings` over the schema in
/// `files`.
pub fn declarations_from_proto_many_json(
    bindings: &[ProtoBinding<'_>],
    files: &[ProtoFile<'_>],
    root_file: usize,
) -> String {
    let head = envelope(DECLARATIONS_FROM_PROTO_MANY);
    match declarations_from_proto_many(bindings, files, root_file) {
        Ok(declared) => {
            let mut out = format!("{{{head},\"ok\":true,\"declarations\":");
            escape_into(&declared.text, &mut out);
            out.push_str(&format!(
                ",\"installed\":{},\"refused\":[",
                declared.installed
            ));
            for (at, refused) in declared.refused.iter().enumerate() {
                if at > 0 {
                    out.push(',');
                }
                out.push_str(&format!("{{\"pair\":{}", refused.index));
                push_diagnostic(&refused.why, &mut out);
                out.push('}');
            }
            out.push_str("]}");
            out
        }
        Err(bad) => {
            let mut out = format!("{{{head},\"ok\":false");
            push_diagnostic(&bad, &mut out);
            out.push('}');
            out
        }
    }
}
