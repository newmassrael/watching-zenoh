// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Messages zenoh defines and zenoh-pico does not read as it does, sent to a subscriber on wz's pico
//! ABI and on the real `libzenohpico.so`: a cell for each, `z_declare_subscriber 0 scene-…`.
//!
//! The test is the peer the program dials.

use wz_integration_tests::two_libraries::JudgedCell;
use wz_session_wire_fixtures::{craft_frame_wire, craft_frame_wire_with_priority};

use super::pico_missing_fragment_twice_and_diff::{each_answers, CLOSED, HANDED_WHOLE, WHOLE};

/// `message` in a Frame of the number `sn`.
fn framed(sn: u64, message: &[u8]) -> Vec<u8> {
    [&craft_frame_wire(sn, true), message].concat()
}

/// A transport OAM of an id neither library knows, one of each encoding of its body, ahead of a put
/// in one batch: wz leaves the three, as zenoh does, and hands the put; zenoh-pico has no transport
/// message of the id and ends the session. Turned red by a wz that ends the session or loses its
/// place in the batch over a transport OAM.
// wz-proves: api-compat-pico wz->pico partial
#[test]
#[ignore = "links the CMake-built libzenohpico.so oracle; run by run-ci Layer E, \
            whose ignored-test sweep carries no --skip token this file matches"]
fn a_transport_oam_costs_nothing_on_wz() {
    // The id 0x7000, and no body, a number and five bytes; the last beside the QoS extension.
    let unit = b"\x00\x80\xE0\x01";
    let number = b"\x20\x80\xE0\x01\xAC\x02";
    let bytes = b"\xC0\x80\xE0\x01\x31\x05\x05\x01\x02\x03\x04\x05";
    each_answers(
        JudgedCell::named("z_declare_subscriber 0 scene-transport-oam"),
        &[[&unit[..], number, bytes, &framed(0, WHOLE)].concat()],
        CLOSED,
        HANDED_WHOLE,
    );
}

/// The attachment of a delete is read under a delete's id of it on wz, as on zenoh, and under a put's
/// on zenoh-pico, whose subscriber is told of none. Turned red by a wz that reads the two bodies'
/// extensions as one table.
// wz-proves: api-compat-pico wz->pico partial
#[test]
#[ignore = "links the CMake-built libzenohpico.so oracle; run by run-ci Layer E, \
            whose ignored-test sweep carries no --skip token this file matches"]
fn a_deletes_attachment_is_handed_on_by_wz_alone() {
    let delete = b"\x3D\x00\x03a/b\x82\x42\x06beside";
    each_answers(
        JudgedCell::named("z_declare_subscriber 0 scene-delete-attachment"),
        &[framed(0, delete)],
        b"deleted beside 0",
        b"deleted beside 6",
    );
}

/// An Interest that states the node id 0, which says no more than one without it does, costs wz
/// nothing, as it does zenoh; zenoh-pico refuses the extension, which must be understood, and ends the
/// session. Turned red by a wz that does not know the extension.
// wz-proves: api-compat-pico wz->pico partial
#[test]
#[ignore = "links the CMake-built libzenohpico.so oracle; run by run-ci Layer E, \
            whose ignored-test sweep carries no --skip token this file matches"]
fn an_interests_node_id_costs_nothing_on_wz() {
    // Of the subscribers of `a/**`, now and from now on.
    let interest = b"\xF9\x09\x32\x00\x04a/**\x33\x00";
    each_answers(
        JudgedCell::named("z_declare_subscriber 0 scene-interest-node-id"),
        &[framed(0, interest), framed(1, WHOLE)],
        CLOSED,
        HANDED_WHOLE,
    );
}

/// A Frame that states the priority its messages have without it is read by wz, as by zenoh;
/// zenoh-pico refuses the extension, which must be understood, and ends the session. Turned red by a
/// wz that does not know the extension.
// wz-proves: api-compat-pico wz->pico partial
#[test]
#[ignore = "links the CMake-built libzenohpico.so oracle; run by run-ci Layer E, \
            whose ignored-test sweep carries no --skip token this file matches"]
fn a_frames_priority_costs_nothing_on_wz() {
    let data = 5;
    each_answers(
        JudgedCell::named("z_declare_subscriber 0 scene-frame-qos"),
        &[[&craft_frame_wire_with_priority(0, true, data), WHOLE].concat()],
        CLOSED,
        HANDED_WHOLE,
    );
}
