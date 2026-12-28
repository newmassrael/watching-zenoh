// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A UDP group endpoint read by wz's group reader and by zenoh-pico's endpoint reader on the same
//! text. zenoh-pico reads a link's config through its key table
//! (`vendor/zenoh-pico/src/protocol/config.c` @ `z_result_t _z_str_intmap_from_strn(`): a pair
//! with no `=` refuses the endpoint, and a key read twice keeps its last value. A key the table does
//! not name ends its reading, and wz's goes on past it, so zenoh-pico is asked the text without it
//! (`endpoint_link_table::as_pico_is_asked`). Its metadata is read with no
//! keys, so only metadata with no `=` at all is refused
//! (`vendor/zenoh-pico/src/link/endpoint.c` @ `return _Z_ERR_CONFIG_LOCATOR_INVALID;`). What
//! zenoh-pico kept is written back by the same table, and wz's reader, the zenoh-pico preset's,
//! must keep the same interface and the same joins and refuse the same texts.

use std::ffi::CStr;
use std::net::IpAddr;

use wz_session_core::group_locator::{parse_group_locator, PairRule};
use zenoh_pico_sys::{
    _z_delete_context_t, _z_endpoint_clear, _z_endpoint_config_to_string, _z_endpoint_from_string,
    _z_endpoint_t, _z_slice_t, _z_string_t, z_free,
};

/// The texts both readers are given. Each is one zenoh-pico accepts or refuses at reading, not
/// at the open of its sockets, so the two readers are compared where both decide.
const TEXTS: &[&str] = &[
    "udp/224.0.0.224:7447",
    "udp/224.0.0.224:7447#",
    "udp/224.0.0.224:7447#iface=lo",
    "udp/224.0.0.224:7447#iface=eth0;iface=lo",
    "udp/224.0.0.224:7447#iface=lo;join=224.0.0.1|224.0.0.2",
    "udp/224.0.0.224:7447#join=224.0.0.1;join=224.0.0.2",
    "udp/224.0.0.224:7447#tout=500;iface=lo",
    "udp/224.0.0.224:7447#other=1;iface=lo",
    "udp/224.0.0.224:7447#iface=lo;other=1;join=224.0.0.1",
    "udp/224.0.0.224:7447#iface=lo;bare",
    "udp/224.0.0.224:7447#iface=lo;bare;join=224.0.0.1",
    "udp/224.0.0.224:7447#;iface=lo",
    "udp/224.0.0.224:7447#iface=lo;;join=224.0.0.1",
    "udp/224.0.0.224:7447#iface=lo=eth0",
    "udp/224.0.0.224:7447?rel=0#iface=lo",
    "udp/224.0.0.224:7447?rel=1#iface=lo",
    "udp/224.0.0.224:7447?bare#iface=lo",
    "udp/224.0.0.224:7447?bare;rel=1#iface=lo",
    "udp/224.0.0.224:7447?;#iface=lo",
    "udp/[ff02::1]:7447#iface=lo;join=ff02::2|ff02::3",
];

/// What a reader kept of a group endpoint: the interface it names and the addresses it joins.
#[derive(Debug, PartialEq)]
struct Kept {
    iface: Option<String>,
    joins: Vec<IpAddr>,
}

/// zenoh-pico's reading of `text`, `None` when it refuses it. Its `join` is one value a group's
/// open splits at `|` into the addresses it joins
/// (`vendor/zenoh-pico/src/link/transport/udp/udp_multicast_posix.c` @
/// `for (char *ip = strsep(&joins_cursor, "|"); ip != NULL; ip = strsep(&joins_cursor, "|")) {`).
fn pico_reads(text: &str) -> Option<Kept> {
    let view = _z_string_t {
        _slice: _z_slice_t {
            len: text.len(),
            start: text.as_ptr(),
            _delete_context: _z_delete_context_t {
                deleter: None,
                context: std::ptr::null_mut(),
            },
        },
    };
    // SAFETY: every field of an endpoint is an integer, a pointer or an optional function, for
    // which zero is a value; `_z_endpoint_from_string` initialises it before it reads.
    let mut endpoint: _z_endpoint_t = unsafe { std::mem::zeroed() };
    // SAFETY: `view` borrows `text` for the call and has no deleter; a refused endpoint is
    // cleared by the reader itself.
    if unsafe { _z_endpoint_from_string(&mut endpoint, &view) } != 0 {
        return None;
    }
    // SAFETY: `endpoint` was read above; the returned string is pico's to free with `z_free`.
    let written = unsafe {
        let config = _z_endpoint_config_to_string(&endpoint._config, &endpoint._locator._protocol);
        let written = if config.is_null() {
            String::new()
        } else {
            CStr::from_ptr(config)
                .to_str()
                .expect("the config pico writes back is the text it was given")
                .to_owned()
        };
        z_free(config.cast());
        _z_endpoint_clear(&mut endpoint);
        written
    };
    let mut kept = Kept {
        iface: None,
        joins: Vec::new(),
    };
    for pair in written.split(';').filter(|pair| !pair.is_empty()) {
        let (key, value) = pair
            .split_once('=')
            .expect("pico writes each pair it kept as key=value");
        match key {
            "iface" => kept.iface = Some(value.to_owned()),
            "join" => {
                kept.joins = value
                    .split('|')
                    .map(|address| address.parse().expect("a join address of the corpus"))
                    .collect()
            }
            _ => {}
        }
    }
    Some(kept)
}

/// wz's reading of `text`, `None` when it refuses it.
fn wz_reads(text: &str) -> Option<Kept> {
    let group = parse_group_locator(text, PairRule::PICO).ok()?;
    let udp = group.udp().expect("a udp text reads as a udp group");
    Some(Kept {
        iface: udp.iface().map(str::to_owned),
        joins: udp.joins().to_vec(),
    })
}

// wz-proves: locator-udp codec-parity partial
#[test]
fn layer3_udp_group_endpoint_keeps_what_pico_keeps() {
    let differ: Vec<_> = TEXTS
        .iter()
        .map(|text| {
            let asked = super::endpoint_link_table::as_pico_is_asked(text);
            (*text, pico_reads(&asked), wz_reads(text))
        })
        .filter(|(_, pico, wz)| pico != wz)
        .collect();
    assert!(
        differ.is_empty(),
        "texts wz reads otherwise than zenoh-pico (text, pico, wz): {differ:#?}"
    );
}
