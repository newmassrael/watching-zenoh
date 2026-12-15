// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The link an endpoint's text selects, judged by zenoh-pico's own code.
//!
//! Every endpoint of a table (to listen on and to dial; a unicast and a group's address of either
//! family; an `iface` key in the config span, after another key of the link, in the metadata span
//! or nowhere; `udp/` and `tcp/`) is read by pico's endpoint parser and judged by the validators
//! its open and its listen select a link with, in their order
//! (`vendor/zenoh-pico/src/link/link.c` @ `z_result_t _z_open_link(` and
//! @ `z_result_t _z_listen_link(`), and by wz's reader of the link a `udp/` endpoint opens
//! (`wz_session_core::group_locator::udp_link`). The answers agree row by row, but where wz goes
//! past pico by a name: a unicast `udp/` endpoint to listen on, which pico's listen has no link for
//! and a build with `udp-listen` opens, and a group's address to dial under the policy
//! `connect-multicast-joins` on.
//!
//! No row's answer is written here: pico's is its code at the pin, so a pin that moves moves it.
//!
//! Not judged here: what a key the link does not know does to the keys after it, and the code an
//! open answers a refusal with; those are the reading's (`crates/wz-capi-pico/src/endpoint.rs`).

use std::ffi::CString;

use wz_session_core::endpoint::{read_endpoint, Scheme};
use wz_session_core::group_locator::{udp_link, OpenSide, UdpLink};
use zenoh_pico_sys as pico;

/// The link an open or a listen takes for an endpoint, in words both sides answer in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Link {
    Tcp,
    UdpUnicast,
    UdpGroup,
    Refused,
}

/// zenoh-pico's answer: its parser reads the text, and the validators of the side are asked in the
/// order its open, or its listen, asks them. A text the parser refuses is refused.
fn pico_link(endpoint: &str, side: OpenSide) -> Link {
    let text = CString::new(endpoint).expect("a row holds no NUL");
    // SAFETY: `_z_string_t` and `_z_endpoint_t` are plain C structs whose all-zero value is
    // their empty one. The string aliases `text`, which outlives every call, and the parser copies
    // what it keeps. The endpoint is cleared once on every path, as `_z_open_link` clears it,
    // after a refusal of the parser's too.
    unsafe {
        let mut locator: pico::_z_string_t = core::mem::zeroed();
        locator._slice.len = endpoint.len();
        locator._slice.start = text.as_ptr().cast();
        let mut ep: pico::_z_endpoint_t = core::mem::zeroed();
        let link = if pico::_z_endpoint_from_string(&mut ep, &locator) != 0 {
            Link::Refused
        } else if pico::_z_endpoint_tcp_valid(&mut ep) == 0 {
            Link::Tcp
        } else {
            match side {
                OpenSide::Connect if pico::_z_endpoint_udp_unicast_valid(&mut ep) == 0 => {
                    Link::UdpUnicast
                }
                OpenSide::Listen if pico::_z_endpoint_udp_multicast_valid(&mut ep) == 0 => {
                    Link::UdpGroup
                }
                OpenSide::Connect | OpenSide::Listen => Link::Refused,
            }
        };
        pico::_z_endpoint_clear(&mut ep);
        link
    }
}

/// wz's answer, under `connect-multicast-joins` at `joins`: a `tcp/` endpoint is its stream
/// link, and a `udp/` one the link `udp_link` reads, a group's address to listen on that names no
/// interface refused as `multicast-link-requires-iface` refuses it at zenoh-pico's own value.
fn wz_link(endpoint: &str, side: OpenSide, joins: bool) -> Link {
    match udp_link(endpoint, side, joins) {
        Some(UdpLink::Unicast) => Link::UdpUnicast,
        Some(UdpLink::Group) => Link::UdpGroup,
        Some(UdpLink::UnpinnedGroup) => Link::Refused,
        None if read_endpoint(endpoint).scheme == Scheme::Tcp => Link::Tcp,
        None => Link::Refused,
    }
}

/// The table: each scheme, address and place of the `iface` key.
fn endpoints() -> Vec<String> {
    let mut rows = Vec::new();
    for scheme in ["udp", "tcp"] {
        for address in [
            "127.0.0.1:7447",
            "224.0.0.224:7447",
            "[::1]:7447",
            "[ff02::1]:7447",
        ] {
            for tail in ["", "#iface=lo", "#tout=5;iface=lo", "?iface=lo"] {
                rows.push(format!("{scheme}/{address}{tail}"));
            }
        }
    }
    rows
}

/// Whether wz goes past zenoh-pico at a row by a name: a unicast `udp/` endpoint to listen on,
/// which pico's listen refuses and `udp-listen` opens.
fn listens_past_pico(side: OpenSide, pico: Link, wz: Link) -> bool {
    side == OpenSide::Listen && pico == Link::Refused && wz == Link::UdpUnicast
}

/// Every row opens the link zenoh-pico's open or listen selects for it, at zenoh-pico's own value
/// of `connect-multicast-joins`: a dialled group's address is dialled over the unicast link, from
/// the interface it names, and an endpoint to listen on that names an interface is a group whatever
/// its address. The CONTROLS count the rows pico itself answers with each link, so a pico build
/// that refuses every row cannot agree with wz by refusing. Turned red by a dialled endpoint read
/// as a group, by an interface read off the metadata span, and by a listened unicast address
/// naming an interface read as a unicast listener.
#[test]
fn every_endpoint_opens_the_link_zenoh_pico_selects_for_it() {
    let mut past = Vec::new();
    let mut seen = Vec::new();
    for endpoint in endpoints() {
        for side in [OpenSide::Connect, OpenSide::Listen] {
            let pico = pico_link(&endpoint, side);
            let wz = wz_link(&endpoint, side, false);
            seen.push(pico);
            if listens_past_pico(side, pico, wz) {
                past.push(endpoint.clone());
                continue;
            }
            assert_eq!(
                wz, pico,
                "{endpoint} {side:?}: wz {wz:?}, zenoh-pico {pico:?}"
            );
        }
    }
    for link in [Link::Tcp, Link::UdpUnicast, Link::UdpGroup, Link::Refused] {
        assert!(
            seen.contains(&link),
            "CONTROL: zenoh-pico answers {link:?} at some row"
        );
    }
    assert_eq!(
        past,
        [
            "udp/127.0.0.1:7447",
            "udp/127.0.0.1:7447?iface=lo",
            "udp/[::1]:7447",
            "udp/[::1]:7447?iface=lo",
        ],
        "wz goes past zenoh-pico only where it listens on a unicast address"
    );
}

/// A session that joins dialled groups parts from zenoh-pico at the rows the policy names and
/// nowhere else: a group's address to dial that names its interface in the config span, which pico
/// dials over its unicast link and the session joins. Turned red by a policy that reaches a
/// unicast address, a group naming no interface, or the listen side.
#[test]
fn joining_dialled_groups_parts_from_zenoh_pico_only_at_a_dialled_group_naming_its_interface() {
    let mut parted = Vec::new();
    for endpoint in endpoints() {
        for side in [OpenSide::Connect, OpenSide::Listen] {
            let pico = pico_link(&endpoint, side);
            let wz = wz_link(&endpoint, side, true);
            if wz != pico && !listens_past_pico(side, pico, wz) {
                assert_eq!(
                    (side, pico, wz),
                    (OpenSide::Connect, Link::UdpUnicast, Link::UdpGroup)
                );
                parted.push(endpoint.clone());
            }
        }
    }
    assert_eq!(
        parted,
        [
            "udp/224.0.0.224:7447#iface=lo",
            "udp/224.0.0.224:7447#tout=5;iface=lo",
            "udp/[ff02::1]:7447#iface=lo",
            "udp/[ff02::1]:7447#tout=5;iface=lo",
        ]
    );
}
