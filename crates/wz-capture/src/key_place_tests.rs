// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A key id names what the declaration before the reference said, wherever the
//! two stand: in one batch, in messages of one packet, or in packets of their own.
//! Every document that names a key is held to it.

use alloc::string::String;
use alloc::vec::Vec;
use alloc::{format, vec};

use crate::census_json::census_json_where;
use crate::datagram_tests::{frame_carrying, push, sender_space, tcp_packet};
use crate::e2e_row_tests::{Wire, LINKS};
use crate::fields_json::fields_json;
use crate::filter::Filter;
use crate::link::LINKTYPE_ETHERNET;
use crate::Dissection;

/// A declaration of `id` as the key `scope` names with `suffix` after it.
fn declare(id: u64, scope: u16, suffix: &str) -> Vec<u8> {
    wz_codecs::lent::Declare {
        body: wz_codecs::lent::DeclareVariant::CodecZenohDeclKexpr(wz_codecs::lent::DeclKexpr {
            header: wz_session_core::wire_const::D_MID_KEXPR
                | wz_session_core::wire_const::FLAG_D_N,
            id,
            keyexpr: sender_space(scope, Some(suffix)),
            extensions: Default::default(),
        }),
        ..Default::default()
    }
    .encode_to_vec()
}

/// A key declared, used, declared anew under the same id and used again.
fn declared_twice() -> [Vec<u8>; 4] {
    [
        declare(7, 0, "demo/a"),
        push(sender_space(7, None), b"1"),
        declare(7, 0, "demo/b"),
        push(sender_space(7, None), b"2"),
    ]
}

const READ_AS: [&str; 4] = ["demo/a", "demo/a", "demo/b", "demo/b"];

/// The key of each record of `doc`, a field document, in order.
fn keys(doc: &str) -> Vec<&str> {
    doc.split("\"keyexpr\":\"")
        .skip(1)
        .filter_map(|rest| rest.split('"').next())
        .collect()
}

/// The puts the census counts under `key`.
fn puts(d: &Dissection, key: &str) -> usize {
    let doc = census_json_where(d, &Filter::any());
    let row = format!("{{\"keyexpr\":\"{key}\",\"a_to_b\":{{\"puts\":");
    let rest = doc.split(&row).nth(1).unwrap_or_default();
    rest.split(',')
        .next()
        .and_then(|n| n.parse().ok())
        .unwrap_or(0)
}

#[test]
fn an_id_declared_anew_in_one_batch_names_each_record_s_own_key() {
    for link in LINKS {
        let mut wire = Wire::new(link, false);
        wire.send(true, None, &frame_carrying(&declared_twice().concat()));
        let doc = fields_json(&wire.d, &wire.file(), None, None);
        assert_eq!(keys(&doc), READ_AS, "{link:?}: {doc}");
        assert_eq!([puts(&wire.d, "demo/a"), puts(&wire.d, "demo/b")], [1, 1]);
    }
}

#[test]
fn an_id_declared_anew_in_one_packet_names_each_message_s_own_key() {
    let mut bytes = Vec::new();
    for record in declared_twice() {
        let message = frame_carrying(&record);
        let len = u16::try_from(message.len()).expect("a short message");
        bytes.extend_from_slice(&len.to_le_bytes());
        bytes.extend_from_slice(&message);
    }
    let mut d = Dissection::new();
    let packet = tcp_packet(1000, &bytes);
    d.push_packet(LINKTYPE_ETHERNET, 0, &packet);
    let file = crate::pcap::write(LINKTYPE_ETHERNET, &[(0, 0, &packet)]);
    let doc = fields_json(&d, &file, None, None);
    assert_eq!(keys(&doc), READ_AS, "{doc}");
    assert_eq!([puts(&d, "demo/a"), puts(&d, "demo/b")], [1, 1]);
}

/// The key a declaration gives is read against what stood before it, its own id
/// included.
#[test]
fn an_id_declared_under_its_own_former_key_is_read_against_that_key() {
    for link in LINKS {
        let mut wire = Wire::new(link, false);
        for record in [
            declare(7, 0, "demo/a"),
            declare(7, 7, "/x"),
            push(sender_space(7, None), b"1"),
        ] {
            wire.send(true, None, &frame_carrying(&record));
        }
        let doc = fields_json(&wire.d, &wire.file(), None, None);
        let read_as: Vec<String> = vec!["demo/a".into(), "demo/a/x".into(), "demo/a/x".into()];
        assert_eq!(keys(&doc), read_as, "{link:?}: {doc}");
        assert_eq!(puts(&wire.d, "demo/a/x"), 1, "{link:?}");
    }
}
