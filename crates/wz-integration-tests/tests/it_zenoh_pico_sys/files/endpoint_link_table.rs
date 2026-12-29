// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The link an endpoint's text selects, and the text its link keeps, judged by zenoh-pico's own
//! code.
//!
//! Every endpoint of a table (to listen on and to dial; a unicast and a group's address of either
//! family; an `iface` key in the config span, after another key of the link, after a key the link
//! does not know, after an empty pair, in the metadata span or nowhere, and spans pico's parser
//! refuses; `udp/` and `tcp/`) is read by pico's endpoint parser and judged by the validators
//! its open and its listen select a link with, in their order
//! (`vendor/zenoh-pico/src/link/link.c` @ `z_result_t _z_open_link(` and
//! @ `z_result_t _z_listen_link(`), and by wz's reader of the link a `udp/` endpoint opens
//! (`wz_session_core::group_locator::udp_link`) beside the reading that refuses a config pico's
//! parser refuses (`wz_session_core::locator_grammar::read_link_config`). The answers agree row by row, but
//! in the cells `z_open 0 scene-unread-key` and `z_open 0 scene-sealed-unread-key`, and where wz goes
//! past pico by a name: a unicast `udp/` endpoint to listen on, which pico's listen
//! has no link for and a build with `udp-listen` opens. Pico is asked a row without
//! the keys those cells are of ([`as_pico_is_asked`]). What each link keeps of the text, pico's
//! `_z_endpoint_to_string`, is the text wz's reading keeps.
//!
//! A `tls/` endpoint's config is read by pico's `tls/` link's own reading, which the library is
//! built without (its link needs an Mbed TLS this build does not carry) and is compiled apart for
//! (`zenoh_pico_sys::tls_config_header`), and by wz's reading of every link's config with pico's
//! `tls/` keys.
//!
//! No row's answer is written here: pico's is its code at the pin, so a pin that moves moves it.
//!
//! The code pico's open and its listen answer a row no validator of the side takes is asked of
//! pico itself, and a row it refuses as unread is one wz's reading finds unread; the number the
//! pico ABI answers each with is the ABI's (`crates/wz-capi-pico/src/endpoint.rs`).

use std::ffi::CString;

use wz_integration_tests::two_libraries::{each_its_own, Answer, JudgedCell};
use wz_session_core::endpoint::{read_endpoint, AddressText, ConfigText, EndpointText, Scheme};
use wz_session_core::group_locator::{udp_link, OpenSide, UdpLink};
use wz_session_core::locator_grammar::{
    read_link_config, LinkKey, LinkKeys, PairRule, TLS_MATERIAL,
};
use wz_session_core::text_out::FixedText;
use zenoh_pico_sys as pico;

/// The link an open or a listen takes for an endpoint, in words both sides answer in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Link {
    Tcp,
    UdpUnicast,
    UdpGroup,
    Refused,
}

/// `endpoint` as zenoh-pico's parser reads it, handed to `judge`; `None` where the parser refuses
/// it.
fn pico_read<T>(endpoint: &str, judge: impl FnOnce(&mut pico::_z_endpoint_t) -> T) -> Option<T> {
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
        let judged =
            (pico::_z_endpoint_from_string(&mut ep, &locator) == 0).then(|| judge(&mut ep));
        pico::_z_endpoint_clear(&mut ep);
        judged
    }
}

/// zenoh-pico's answer: its parser reads the text, and the validators of the side are asked in the
/// order its open, or its listen, asks them. A text the parser refuses is refused.
fn pico_link(endpoint: &str, side: OpenSide) -> Link {
    // SAFETY: the validators read the endpoint the parser made, which `pico_read` holds.
    pico_read(endpoint, |ep| unsafe {
        if pico::_z_endpoint_tcp_valid(ep) == 0 {
            return Link::Tcp;
        }
        match side {
            OpenSide::Connect if pico::_z_endpoint_udp_unicast_valid(ep) == 0 => Link::UdpUnicast,
            OpenSide::Listen if pico::_z_endpoint_udp_multicast_valid(ep) == 0 => Link::UdpGroup,
            OpenSide::Connect | OpenSide::Listen => Link::Refused,
        }
    })
    .unwrap_or(Link::Refused)
}

/// The code zenoh-pico's open (`Connect`) or its listen (`Listen`) answers `endpoint` with: asked
/// only of a row no validator of the side takes, which the open refuses before it makes a link.
fn pico_refusal_code(endpoint: &str, side: OpenSide) -> pico::z_result_t {
    let text = CString::new(endpoint).expect("a row holds no NUL");
    // SAFETY: as `pico_read`'s string, and a link whose all-zero value is its empty one: a refused
    // endpoint makes no link, and the open clears the endpoint it read on every path.
    unsafe {
        let mut locator: pico::_z_string_t = core::mem::zeroed();
        locator._slice.len = endpoint.len();
        locator._slice.start = text.as_ptr().cast();
        let mut link: pico::_z_link_t = core::mem::zeroed();
        match side {
            OpenSide::Connect => pico::_z_open_link(&mut link, &locator, core::ptr::null()),
            OpenSide::Listen => pico::_z_listen_link(&mut link, &locator, core::ptr::null()),
        }
    }
}

/// The text zenoh-pico keeps of `endpoint` (`_z_endpoint_to_string`): its locator and the config
/// its link read, in the link's order of its keys, joined to the locator with no separator;
/// `None` where the parser refuses it.
fn pico_kept(endpoint: &str) -> Option<String> {
    // SAFETY: the string is pico's, allocated by `z_malloc` as `_z_string_preallocate` does, and
    // read for its length before it is freed once.
    pico_read(endpoint, |ep| unsafe {
        let kept = pico::_z_endpoint_to_string(ep);
        let bytes = std::slice::from_raw_parts(kept._slice.start, kept._slice.len);
        let text = String::from_utf8(bytes.to_vec()).expect("pico keeps the text it was given");
        pico::z_free(kept._slice.start.cast_mut().cast());
        text
    })
}

/// The text wz's reading keeps of `endpoint`, with pico's link's keys and no separator before
/// the config, as pico writes it; `None` where that reading refuses it.
fn wz_kept(endpoint: &str) -> Option<String> {
    let keys = read_endpoint(endpoint)
        .scheme
        .pico_config_keys()
        .unwrap_or_default();
    let mut out: FixedText<128> = FixedText::new();
    pico_text(endpoint, keys, &mut out)?;
    Some(String::from(out.finish().expect("128 bytes hold a row")))
}

/// `endpoint` written into `out` as zenoh-pico writes what its link read of it: its locator, then
/// the pairs of `keys` it states in the order of `keys`, with no separator before them; `None`
/// where pico's reading refuses the config or the metadata.
fn pico_text<const N: usize>(
    endpoint: &str,
    keys: &[LinkKey],
    out: &mut FixedText<N>,
) -> Option<()> {
    let view = read_endpoint(endpoint);
    let read = read_link_config(view.config, LinkKeys::of(keys), PairRule::PICO);
    if read.malformed || view.metadata_unread() {
        return None;
    }
    EndpointText {
        scheme: "",
        address: AddressText::Text(view.locator),
        metadata: "",
        config: ConfigText::Pairs {
            separator: "",
            keys,
            words: &read.words,
        },
    }
    .write(out);
    Some(())
}

/// wz's answer: an endpoint whose text the reading refuses is refused, a `tcp/` endpoint is its
/// stream link, and a `udp/` one the link `udp_link` reads with pico's keys, a group's address
/// to listen on that names no interface refused as `multicast-link-requires-iface` refuses it at
/// zenoh-pico's own value.
fn wz_link(endpoint: &str, side: OpenSide) -> Link {
    if wz_kept(endpoint).is_none() {
        return Link::Refused;
    }
    match udp_link(endpoint, side, PairRule::PICO) {
        Some(UdpLink::Unicast) => Link::UdpUnicast,
        Some(UdpLink::Group) => Link::UdpGroup,
        Some(UdpLink::UnpinnedGroup) => Link::Refused,
        None if read_endpoint(endpoint).scheme == Scheme::Tcp => Link::Tcp,
        None => Link::Refused,
    }
}

/// The row zenoh-pico is asked in place of `endpoint`: the row without the empty pairs and the pairs
/// of a key its link does not know (cell `z_open 0 scene-unread-key`), and a word with no `=` last,
/// where pico's reading finds it: before another pair pico takes the two for one key.
pub(crate) fn as_pico_is_asked(endpoint: &str) -> String {
    let Some((head, config)) = endpoint.split_once('#') else {
        return endpoint.to_owned();
    };
    let keys = match read_endpoint(endpoint).scheme {
        Scheme::Tls => &TLS_MATERIAL[..],
        scheme => scheme.pico_config_keys().unwrap_or_default(),
    };
    let (pairs, words): (Vec<&str>, Vec<&str>) = config
        .split(';')
        .filter(|pair| !pair.is_empty())
        .partition(|pair| pair.contains('='));
    let known = |pair: &&str| {
        let key = pair.split('=').next();
        keys.iter().any(|known| Some(known.name()) == key)
    };
    let kept: Vec<&str> = pairs.into_iter().filter(known).chain(words).collect();
    if kept.is_empty() {
        head.to_owned()
    } else {
        format!("{head}#{}", kept.join(";"))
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
            for tail in [
                "",
                "#iface=lo",
                "#tout=5;iface=lo",
                "?iface=lo",
                "#iface=",
                "#iface",
                "#ttl=1;iface=lo",
                "#iface=lo;ttl=1",
                "#n=x;iface=lo",
                "#x;iface=lo",
                "#;iface=lo",
                "#iface=lo;;tout=5",
                "#iface=lo;bad",
                "#tout=5;;tout=6",
                "#tout=5;tout=6;iface=lo",
                "?rel=1#iface=lo",
                "?rel=1#ttl=x;iface=lo",
                "?rel#iface=lo",
                "#iface=lo;join=224.0.0.225|224.0.0.226;join=224.0.0.227",
            ] {
                rows.push(format!("{scheme}/{address}{tail}"));
            }
        }
    }
    rows
}

/// Whether wz goes past zenoh-pico at a row by a name: a `udp/` endpoint to listen on that names
/// no interface pico's link reads, which pico's listen refuses and `udp-listen` opens as a unicast
/// listener.
fn listens_past_pico(side: OpenSide, pico: Link, wz: Link) -> bool {
    side == OpenSide::Listen && pico == Link::Refused && wz == Link::UdpUnicast
}

/// Whether a row's address is a group's.
fn group_address(endpoint: &str) -> bool {
    endpoint.contains("224.0.0.224") || endpoint.contains("ff02::1")
}

/// Every row opens the link zenoh-pico's open or listen selects for it: a dialled group's address
/// is dialled over the unicast link, from the interface it names, an endpoint to listen on that
/// names an interface is a group whatever its address, and a text pico's parser refuses is refused.
/// wz goes past pico only where it listens on a unicast address whose text pico reads, and so
/// dials; pico is asked each row as [`as_pico_is_asked`] writes it. The CONTROLS count the rows pico
/// itself answers with each link, so a pico build that refuses every row cannot agree with wz by
/// refusing. Turned red by a dialled endpoint read as a group, by an interface read off the
/// metadata span or lost behind a key the link does not know, by a config or a metadata span pico
/// refuses read as one it takes, and by a listened unicast address naming an interface read as a
/// unicast listener.
// wz-proves: locator-udp codec-parity partial
// wz-proves: locator-tcp codec-parity partial
#[test]
fn every_endpoint_opens_the_link_zenoh_pico_selects_for_it() {
    let mut past = Vec::new();
    let mut seen = Vec::new();
    for endpoint in endpoints() {
        for side in [OpenSide::Connect, OpenSide::Listen] {
            let pico = pico_link(&as_pico_is_asked(&endpoint), side);
            let wz = wz_link(&endpoint, side);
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
    let unicast_listens: Vec<String> = endpoints()
        .into_iter()
        .filter(|endpoint| {
            endpoint.starts_with("udp/")
                && !group_address(endpoint)
                && pico_link(&as_pico_is_asked(endpoint), OpenSide::Connect) == Link::UdpUnicast
                && pico_link(&as_pico_is_asked(endpoint), OpenSide::Listen) == Link::Refused
        })
        .collect();
    assert_eq!(
        past, unicast_listens,
        "wz goes past zenoh-pico only where it listens on a unicast address"
    );
    assert!(
        past.iter().any(|endpoint| endpoint == "udp/127.0.0.1:7447"),
        "CONTROL: a bare unicast address is listened on"
    );
}

/// The text each row's link keeps is the text zenoh-pico keeps of the row it is asked
/// ([`as_pico_is_asked`]): the locator and the keys its link knows, in the link's order, the metadata
/// left out, and none where pico's parser refuses the row; behind a key a link does not know each
/// keeps its own (cell `z_open 0 scene-unread-key`). The CONTROL is a row whose kept text is not its
/// written one, and a group's `join` list, of which pico keeps the last value. Turned red by a reading that
/// loses a key behind one the link does not know, or keeps a key's first value, the pairs in the
/// order written, or the metadata.
// wz-proves: locator-udp codec-parity partial
// wz-proves: locator-tcp codec-parity partial
#[test]
fn every_endpoint_keeps_the_text_zenoh_pico_keeps() {
    for endpoint in endpoints() {
        assert_eq!(
            wz_kept(&endpoint),
            pico_kept(&as_pico_is_asked(&endpoint)),
            "{endpoint}"
        );
    }
    let behind = "udp/127.0.0.1:7447#n=x;iface=lo";
    each_its_own(
        &[JudgedCell::named("z_open 0 scene-unread-key")],
        Answer {
            said: pico_kept(behind).as_deref(),
            own: Some("udp/127.0.0.1:7447"),
        },
        Answer {
            said: wz_kept(behind).as_deref(),
            own: Some("udp/127.0.0.1:7447iface=lo"),
        },
    );
    assert_eq!(
        pico_kept("udp/127.0.0.1:7447?rel=1#tout=5;iface=lo;ttl=1").as_deref(),
        Some("udp/127.0.0.1:7447iface=lo;tout=5"),
        "CONTROL: pico keeps its own order and drops what it does not read"
    );
    let joins =
        pico_kept("udp/224.0.0.224:7447#iface=lo;join=224.0.0.225|224.0.0.226;join=224.0.0.227")
            .expect("pico reads a join list");
    assert!(
        joins.contains("join=224.0.0.227") && !joins.contains("224.0.0.225"),
        "CONTROL: pico keeps the last `join` whole, the list its link cuts at `|`: {joins}"
    );
}

/// A row zenoh-pico's open or listen refuses as unread, before it asks a validator, is a row wz's
/// reading finds unread, and every other row either takes refuses as a scheme it has no link for
/// (`vendor/zenoh-pico/src/link/link.c` @ `ret = _Z_ERR_CONFIG_LOCATOR_INVALID;`). The two codes
/// are pico's own, read off a CONTROL row of each, and must differ. Turned red by a reading that
/// takes a config pico's parser refuses, or refuses one it reads.
// wz-proves: locator-udp codec-parity partial
// wz-proves: locator-tcp codec-parity partial
#[test]
fn every_endpoint_zenoh_pico_refuses_unread_is_one_wz_reads_as_unread() {
    let unread = pico_refusal_code("tcp/127.0.0.1:7447#tout", OpenSide::Connect);
    let unknown = pico_refusal_code("nope/127.0.0.1:7447", OpenSide::Connect);
    assert_ne!(
        unread, unknown,
        "CONTROL: an unread row and an unknown scheme differ"
    );
    let mut asked = 0;
    for endpoint in endpoints() {
        for side in [OpenSide::Connect, OpenSide::Listen] {
            // A row a validator takes would make a link: its code is the link's, not the reading's.
            if pico_link(&as_pico_is_asked(&endpoint), side) != Link::Refused {
                continue;
            }
            asked += 1;
            let pico = pico_refusal_code(&as_pico_is_asked(&endpoint), side);
            assert!(
                pico == unread || pico == unknown,
                "{endpoint} {side:?}: {pico}"
            );
            assert_eq!(
                pico == unread,
                wz_kept(&endpoint).is_none(),
                "{endpoint} {side:?}"
            );
        }
    }
    assert!(asked > 0, "CONTROL: rows are refused");
    // A scheme no link takes: pico reads its metadata, and no config of it, before it finds no
    // link, and the pico ABI answers it so (`checked_endpoint`).
    for endpoint in [
        "nope/127.0.0.1:7447?rel",
        "nope/127.0.0.1:7447#iface",
        "nope/127.0.0.1:7447?rel=1#iface",
    ] {
        assert_eq!(
            pico_refusal_code(endpoint, OpenSide::Connect) == unread,
            read_endpoint(endpoint).metadata_unread(),
            "{endpoint}"
        );
    }
}

/// What zenoh-pico keeps of a `tls/` endpoint with its `tls/` link on: the locator its parser
/// keeps and the config its `tls/` link reads (`vendor/zenoh-pico/src/link/endpoint.c` @
/// `return _z_tls_config_from_strn(strint, p_start, cfg_size);`), written back by that link with
/// no separator (`_z_tls_config_to_str`), as `_z_endpoint_to_string` joins them; `None` where the
/// parser or the link's reading refuses it. The library is built with the link off, so its parser
/// reads no `tls/` config and the link's reading is asked here of the config after the first `#`,
/// as the parser hands it over.
fn pico_tls_kept(endpoint: &str) -> Option<String> {
    let config = endpoint.split_once('#').map(|(_, config)| config);
    // SAFETY: the config is a view of `endpoint`, read for its length; the strings handed back
    // are pico's, allocated by `z_malloc`, read for their length and freed once.
    pico_read(endpoint, |ep| unsafe {
        if let Some(config) = config {
            if pico::_z_tls_config_from_strn(&mut ep._config, config.as_ptr().cast(), config.len())
                != 0
            {
                return None;
            }
        }
        let kept = pico::_z_endpoint_to_string(ep);
        let bytes = std::slice::from_raw_parts(kept._slice.start, kept._slice.len);
        let mut text = String::from_utf8(bytes.to_vec()).expect("pico keeps the text it was given");
        pico::z_free(kept._slice.start.cast_mut().cast());
        let pairs = pico::_z_tls_config_to_str(&ep._config);
        if !pairs.is_null() {
            text.push_str(
                std::ffi::CStr::from_ptr(pairs)
                    .to_str()
                    .expect("pico writes the pairs it read"),
            );
            pico::z_free(pairs.cast());
        }
        Some(text)
    })
    .flatten()
}

/// What wz keeps of a `tls/` endpoint: the reading every link's config is read by, with
/// zenoh-pico's `tls/` keys (`TLS_MATERIAL`), which the pico ABI reads a `tls/` endpoint's
/// material by; `None` where it refuses the endpoint.
fn wz_tls_kept(endpoint: &str) -> Option<String> {
    let mut out: FixedText<512> = FixedText::new();
    pico_text(endpoint, &TLS_MATERIAL, &mut out)?;
    Some(String::from(out.finish().expect("512 bytes hold a row")))
}

/// Every `tls/` endpoint of a table is read by zenoh-pico's own reading of its `tls/` link's config
/// and by wz's with pico's keys, and the two keep one text and refuse the same rows, pico asked each
/// as [`as_pico_is_asked`] writes it: a key of each
/// of the twelve, the keys in another order than the link's, a key given twice, a key the link
/// does not know before and after the link's keys, an empty pair before a key, a value holding an
/// `=`, a pair with no `=`, metadata, and no config. Turned red by a key of the list misspelt or
/// out of the link's order, or a check of the link lost behind a key the link does not know, as
/// pico's reading of that row as written loses it.
// wz-proves: locator-tls codec-parity partial
#[test]
fn every_tls_endpoint_keeps_the_config_zenoh_picos_tls_link_reads() {
    let every_key = TLS_MATERIAL
        .iter()
        .rev()
        .enumerate()
        .map(|(at, key)| format!("{}=v{at}", key.name()))
        .collect::<Vec<_>>()
        .join(";");
    let rows = [
        "tls/127.0.0.1:7447".to_owned(),
        "tls/127.0.0.1:7447#".to_owned(),
        "tls/127.0.0.1:7447#root_ca_certificate=ca.pem".to_owned(),
        format!("tls/127.0.0.1:7447#{every_key}"),
        "tls/localhost:7447#verify_name_on_connect=0;enable_mtls=1;root_ca_certificate_base64=QUJD"
            .to_owned(),
        "tls/127.0.0.1:7447#listen_certificate=a;so_sndbuf=1;listen_private_key=b".to_owned(),
        "tls/127.0.0.1:7447#iface=lo;enable_mtls=1".to_owned(),
        "tls/127.0.0.1:7447#enable_mtls=1;enable_mtls=0".to_owned(),
        "tls/127.0.0.1:7447#;;enable_mtls=1".to_owned(),
        "tls/127.0.0.1:7447#root_ca_certificate=a=b".to_owned(),
        "tls/127.0.0.1:7447#enable_mtls".to_owned(),
        "tls/127.0.0.1:7447#enable_mtls=1;garbage".to_owned(),
        "tls/127.0.0.1:7447?rel=1#connect_certificate=c;connect_private_key=k".to_owned(),
        "tls/127.0.0.1:7447?rel#enable_mtls=1".to_owned(),
    ];
    let mut kept = 0;
    for row in &rows {
        let pico = pico_tls_kept(&as_pico_is_asked(row));
        assert_eq!(wz_tls_kept(row), pico, "{row}");
        kept += usize::from(pico.as_deref().is_some_and(|text| text.contains('=')));
    }
    // The text a link is opened with, where the endpoint's open takes its keys: pico's listener
    // loses the check of its clients it was told to make.
    let behind = "tls/127.0.0.1:7447#iface=lo;enable_mtls=1";
    let admitted = |endpoint: &str| {
        let link = LinkKeys::of(&TLS_MATERIAL);
        read_endpoint(endpoint).admits_keys(link, &|pair: &str| link.reads(pair))
    };
    each_its_own(
        &[JudgedCell::named("z_open 0 scene-sealed-unread-key")],
        Answer {
            said: pico_tls_kept(behind),
            own: Some("tls/127.0.0.1:7447".to_owned()),
        },
        Answer {
            said: wz_tls_kept(behind).filter(|_| admitted(behind)),
            own: None,
        },
    );
    assert!(admitted("tls/127.0.0.1:7447#enable_mtls=1"), "CONTROL");
    // CONTROL: pico's reading kept pairs of rows, so the table compares texts and not refusals.
    assert!(kept >= 6, "pico kept pairs of {kept} rows");
}
