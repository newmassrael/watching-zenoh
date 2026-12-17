// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The fixed client's `dtls/` link (`dtls`, `CONFIG_WZ_DTLS`): DTLS 1.2 with a pre-shared key
//! (RFC 6347, RFC 4279) over Zephyr's UDP sockets, through the one DTLS engine `wz-tls-mbedtls` runs
//! on every platform. The client dials its router with the one key the build states
//! (`CONFIG_WZ_DTLS_PSK_KEY`, `CONFIG_WZ_DTLS_PSK_IDENTITY`) and listens on no `dtls/` port. The
//! sealed socket of its link is held in the session's slot (`wz_runtime_coop::dtls_slot`), so the
//! image still has no allocator; the handshake's retransmissions are timed on the node's clock
//! and the session's opening waits for it, with no thread or timer of its own. The channel's memory
//! is the arena Zephyr gives Mbed TLS at boot (`CONFIG_MBEDTLS_HEAP_SIZE`), and its C side
//! (`wz_tls.c`) is compiled by the image's CMake against Zephyr's own Mbed TLS.
//!
//! The node's zid is the one the board derives, as over `udp/`: a pre-shared key names no node.
//! The key is read when the image is compiled, so it is in the image's flash.

use core::ffi::CStr;
use core::net::IpAddr;

use wz::runtime_zephyr::net::{ZephyrStack, ZephyrUdpSocket};
use wz_runtime_coop::dtls_slot::DtlsStack;
use wz_runtime_coop::stream_link::NoDial;
use wz_tls_mbedtls::channel::{start_on_platform_arena, Psk, PSK_IDENTITY_MAX, PSK_KEY_MAX};
use wz_tls_mbedtls::datagram::PskDial;

use crate::fixed_client::Clock;

/// Zephyr's sockets as a stack that also dials `dtls/` with the build's key.
pub type Stack =
    DtlsStack<ZephyrUdpSocket, NoDial, NoDial, PskDial<'static, ZephyrUdpSocket, Clock>>;

/// The fewest bytes of a key the build may state: 128 bits, as a host's `dtls/` endpoint requires.
const KEY_MIN: usize = 16;

/// The key's bytes, as many as the build's text spells.
struct Key {
    bytes: [u8; PSK_KEY_MAX],
    len: usize,
}

/// The key the build states (`CONFIG_WZ_DTLS_PSK_KEY`, handed to cargo as `WZ_DTLS_PSK_KEY`).
const KEY: Key = key(env!("WZ_DTLS_PSK_KEY"));

/// The key and its identity, lent to every dial for the program.
static PSK: Psk = match Psk::new(KEY.bytes.split_at(KEY.len).0, IDENTITY.as_bytes()) {
    Ok(psk) => psk,
    Err(_) => panic!("the channel refuses the build's pre-shared key"),
};

/// The identity the key is named by (`CONFIG_WZ_DTLS_PSK_IDENTITY`).
const IDENTITY: &str = {
    let identity = env!("WZ_DTLS_PSK_IDENTITY");
    assert!(
        !identity.is_empty() && identity.len() <= PSK_IDENTITY_MAX,
        "WZ_DTLS_PSK_IDENTITY is empty or longer than a key's identity"
    );
    identity
};

/// The bytes the hex text `text` spells, two lowercase digits a byte; a text of anything else, or
/// of a key shorter than [`KEY_MIN`] or longer than [`PSK_KEY_MAX`] bytes, stops the build.
const fn key(text: &str) -> Key {
    let digits = text.as_bytes();
    assert!(
        digits.len() % 2 == 0,
        "WZ_DTLS_PSK_KEY is not a whole number of bytes of hex"
    );
    let len = digits.len() / 2;
    assert!(len >= KEY_MIN, "WZ_DTLS_PSK_KEY is shorter than 16 bytes");
    assert!(
        len <= PSK_KEY_MAX,
        "WZ_DTLS_PSK_KEY is longer than 32 bytes"
    );
    let mut bytes = [0u8; PSK_KEY_MAX];
    let mut at = 0;
    while at < len {
        bytes[at] = (nibble(digits[2 * at]) << 4) | nibble(digits[2 * at + 1]);
        at += 1;
    }
    Key { bytes, len }
}

/// The value of one lowercase hex digit.
const fn nibble(digit: u8) -> u8 {
    match digit {
        b'0'..=b'9' => digit - b'0',
        b'a'..=b'f' => digit - b'a' + 10,
        _ => panic!("WZ_DTLS_PSK_KEY is not lowercase hex"),
    }
}

/// `ip`, the stack of a node at `address`, with its `dtls/` dials sealed by the build's key: the
/// channel library started on the arena Zephyr gave Mbed TLS first. `Err` is the console line of a
/// node that cannot start.
pub fn stack(ip: ZephyrStack, address: IpAddr) -> Result<Stack, &'static CStr> {
    start_on_platform_arena().map_err(|_| c"wz: FAIL - the secure channel could not start")?;
    Ok(ip.with_dtls(PskDial::new((), address, &PSK, Clock::default())))
}
