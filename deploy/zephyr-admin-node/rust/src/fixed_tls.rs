// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The fixed-memory nodes' secure channel (`tls`, `fixed-admin`, `CONFIG_WZ_TLS`): the fixed-memory
//! profile's TLS 1.3 with mutual authentication (decision D9 of
//! `docs/session-lifecycle-intent.md`), from `wz-tls-mbedtls` over Zephyr's TCP
//! (`wz_runtime_zephyr::stream`). The client dials with it, the admin node accepts with it.
//!
//! At start the node generates its identity, a P-256 key in the PSA key store and a certificate
//! self-signed over it, and prints the certificate as PEM: what the router's operator pins. The
//! node's zid is the one its key names (decision D1), in place of the one the board derives from
//! its MAC. The channel's memory is the arena Zephyr gives Mbed TLS at boot
//! (`CONFIG_MBEDTLS_HEAP_SIZE`), and its C side (`wz_tls.c`) is compiled by the image's CMake
//! against Zephyr's own Mbed TLS.

use core::ffi::CStr;

use wz::runtime_zephyr::net::ZephyrUdpSocket;
use wz::runtime_zephyr::stream::ZephyrTcpDial;
use wz_runtime_coop::ip_stack::IpStack;
use wz_session_core::byte_cells::ByteSource;
use wz_tls_mbedtls::channel::{start_on_platform_arena, Identity, IdentitySlot};
#[cfg(feature = "fixed-admin")]
use wz_tls_mbedtls::stream::AcceptBudget;
use wz_tls_mbedtls::stream::TlsDial;

/// The node's identity, for the program.
static IDENTITY: IdentitySlot = IdentitySlot::new();

/// Zephyr's sockets as a stack that also opens `tls/` links, dialled or accepted.
pub type Stack = IpStack<ZephyrUdpSocket, ZephyrTcpDial, TlsDial<ZephyrTcpDial>>;

/// The bytes of the arena Mbed TLS allocates from (`CONFIG_MBEDTLS_HEAP_SIZE`), as the build states
/// them: what the `tls arena: peak` line is a share of. Zero when the build does not say.
pub const TLS_ARENA_BYTES: usize = match option_env!("WZ_TLS_ARENA_BYTES") {
    Some(text) => decimal(text),
    None => 0,
};

/// The number a decimal text spells; a text of anything else stops the build.
const fn decimal(text: &str) -> usize {
    let bytes = text.as_bytes();
    assert!(!bytes.is_empty(), "the arena size is empty");
    let mut n = 0usize;
    let mut i = 0;
    while i < bytes.len() {
        assert!(
            bytes[i] >= b'0' && bytes[i] <= b'9',
            "the arena size is not a decimal number"
        );
        n = n * 10 + (bytes[i] - b'0') as usize;
        i += 1;
    }
    n
}

/// The arena's peak and size, when the peak has grown past `reported` (which then takes it): the
/// node prints a line for it, and a lane reads the last.
pub fn arena_peak_growth(reported: &mut usize) -> Option<(usize, usize)> {
    let (peak, _blocks) = wz_tls_mbedtls::channel::arena_peak()?;
    if peak > *reported {
        *reported = peak;
        Some((peak, TLS_ARENA_BYTES))
    } else {
        None
    }
}

/// Start the channel on the arena Zephyr gave Mbed TLS and make the node's identity, a key whose
/// certificate carries `subject`.
pub fn identity(subject: &CStr) -> Result<&'static Identity, &'static CStr> {
    start_on_platform_arena().map_err(|_| c"wz: FAIL - the secure channel could not start")?;
    IDENTITY
        .generate(subject)
        .map_err(|_| c"wz: FAIL - the node could not make its identity")
}

/// The stack of a node at `address` whose links take their buffers from `rx` and `tx`, whose
/// streams `dial` opens (kept alive as the session's `tcp-keepalive` states), and whose `tls/`
/// links present `identity`, each stream's two rings a cell of `rings`.
#[cfg(feature = "tls")]
pub fn stack(
    address: core::net::IpAddr,
    rx: &'static dyn ByteSource,
    tx: &'static dyn ByteSource,
    rings: &'static (dyn ByteSource + Sync),
    identity: &'static Identity,
    dial: ZephyrTcpDial,
) -> Stack {
    IpStack::new(address, rx, tx, dial).with_tls(TlsDial::new(dial, identity).with_rings(rings))
}

/// The stack of a node at `address` that also LISTENS for `tls/`: the same stack, whose secure dial
/// carries the budget a listener gives one inbound handshake (`TlsDial::listener` refuses a dial
/// that has none).
#[cfg(feature = "fixed-admin")]
pub fn accepting_stack(
    address: core::net::IpAddr,
    rx: &'static dyn ByteSource,
    tx: &'static dyn ByteSource,
    rings: &'static (dyn ByteSource + Sync),
    identity: &'static Identity,
    accept: AcceptBudget,
    dial: ZephyrTcpDial,
) -> Stack {
    IpStack::new(address, rx, tx, dial).with_tls(
        TlsDial::new(dial, identity)
            .with_accept(accept)
            .with_rings(rings),
    )
}
