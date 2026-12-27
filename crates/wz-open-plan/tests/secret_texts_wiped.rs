// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! No block a document's secret lay in is given back holding it, from the text's reading to the
//! drop of what was read. The allocator that looks is this executable's own, which is why the file
//! is an executable of its own.

#![cfg(feature = "zenoh-config")]

use wz_test_panics as _;

#[path = "../../wz-platform/tests/support/freed_secret.rs"]
mod freed_secret;

use freed_secret::{left_by, FreedSecrets};
use wz_open_plan::zenoh_config::{SecretEndpoints, SecretText, ZenohNodeConfig};

#[global_allocator]
static GLOBAL: FreedSecrets = FreedSecrets;

const SECRETS: &[&[u8]] = &[b"0badc0de-key", b"0badc0de-word"];

/// A credential and an endpoint's key are wiped where they were read, and in every type that holds
/// them. Turned red by a document dropped as it is (`WipedDocument`), a `Drop` left off
/// `SecretText` or `SecretEndpoints`, or a decoded text that grows (`HeapText::with_room`).
#[test]
fn a_document_read_and_dropped_leaves_no_secret() {
    let text = r#"{
        connect: { endpoints: ["tls/h:1#connect_private_key_raw=0badc0de-key\n\n\n\n", "tcp/h:2"] },
        listen: { endpoints: ["tls/h:3#listen_private_key_base64=0badc0de-key"] },
        transport: { auth: { usrpwd: { user: "u", password: "0badc0de-word" } } },
    }"#;
    let left = left_by(SECRETS, || {
        let read = ZenohNodeConfig::from_json5(text).expect("a document wz reads");
        assert_eq!(read.config.connect.len(), 2);
        let copy = read.config.clone();
        drop(read);
        assert!(copy.listen[0].ends_with("0badc0de-key"));
        assert_eq!(
            copy.usrpwd_password.as_ref().map(SecretText::expose),
            Some("0badc0de-word")
        );
    });
    assert_eq!(left, 0);
}

/// A list handed on as plain texts keeps them: they are the taker's. Turned red by a conversion
/// that wipes what it hands over.
#[test]
fn a_list_taken_apart_keeps_its_texts() {
    let texts = SecretEndpoints::from(vec![String::from("tcp/h:1"), String::from("udp/h:2")]);
    assert_eq!(texts, texts.clone().into_iter().collect::<Vec<_>>());
    assert_eq!(Vec::<String>::from(texts), ["tcp/h:1", "udp/h:2"]);
}

/// A document written out to be read again lies in one block, wiped with it. CONTROL: a `String`
/// written the same way leaves it. Turned red by a text that grows as it is written
/// (`SecretText::of`).
#[test]
fn a_document_written_out_leaves_no_secret() {
    /// A document whose secret is written first and what follows it in many pieces.
    struct Document;
    impl std::fmt::Display for Document {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("0badc0de-key")?;
            (0..100).try_for_each(|n| write!(f, ",{n}"))
        }
    }
    let left = left_by(SECRETS, || {
        let text = SecretText::of(&Document);
        assert!(text.expose().starts_with("0badc0de-key,0,") && text.expose().ends_with(",99"));
    });
    assert_eq!(left, 0);
    assert!(
        left_by(SECRETS, || drop(Document.to_string())) > 0,
        "CONTROL"
    );
}
