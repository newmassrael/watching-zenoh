// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The defaults a node's configuration states where its document does not: the upstream values
//! of the session bound, the accept loop's two bounds and the scouting group, and the one reading
//! of `scouting/multicast/address`. Read by the configuration's reader and by every runtime that
//! opens what it plans, so they sit with the reader and not with any runtime.

/// R2758 — zenoh's shipped `transport/unicast/max_sessions`.
///
/// ONE literal for the whole tree: the same number is needed by the tokio runtime's `WzConfig`'s
/// default, by the zenoh-config ingest's default, and by `accept_loop`'s
/// accept-only entry, and a value reached by three paths drifts (this repo's
/// own R311y589 lesson). Read off a running zenohd's resolved config —
/// `zenoh_config_emit_zenohd_interop.rs` captures
/// `"unicast":{...,"max_sessions":1000,...}` — rather than off prose.
///
/// Declared with the configuration's reader rather than beside its consumer: the accept loop is
/// feature-gated and this default is not, and a constant that disappears with a feature cannot be
/// a config layer's default.
pub const DEFAULT_MAX_SESSIONS: usize = 1_000;

/// Upstream's default `transport/unicast/accept_timeout`, in milliseconds
/// (`commons/zenoh-config/src/defaults.rs` @ `accept_timeout: 10_000,`): how long an inbound link
/// gets to complete its whole handshake. Here, and not beside the accept loop that applies it,
/// for the reason [`DEFAULT_MAX_SESSIONS`] is: the config layer states it in builds that do not
/// have the loop.
pub const ACCEPT_TIMEOUT_MS: u64 = 10_000;

/// Upstream's default `transport/unicast/accept_pending`
/// (`commons/zenoh-config/src/defaults.rs` @ `accept_pending: 100,`): how many inbound links may
/// be mid-handshake at once.
pub const ACCEPT_PENDING: usize = 100;

/// Upstream's default `routing/interests/timeout`, in milliseconds
/// (`commons/zenoh-config/src/defaults.rs` @ `pub const timeout: u64 = 10000;`): how long a
/// current interest waits for its end.
pub const INTERESTS_TIMEOUT_MS: u64 = 10_000;

/// Upstream's `scouting/multicast/address`, the group and port a config that states none scouts
/// on (`commons/zenoh-config/src/defaults.rs` @
/// `pub const address: ([u8; 4], u16) = ([224, 0, 0, 224], 7446);`).
pub const UPSTREAM_SCOUT_MULTICAST_ADDRESS: std::net::SocketAddr = std::net::SocketAddr::V4(
    std::net::SocketAddrV4::new(std::net::Ipv4Addr::new(224, 0, 0, 224), 7446),
);

/// The socket `scouting/multicast/address` names: the text `stated`, upstream's default
/// ([`UPSTREAM_SCOUT_MULTICAST_ADDRESS`]) where the config states none, or the text itself
/// (`Err`) where it names no socket, which a reader refuses rather than scouting somewhere the
/// config did not ask about.
///
/// The one reading of the key, for every reader of it: the ingest of a node's document, the
/// scouting of a session the open plans, the zenoh-c ABI's `z_scout`, and every argument or
/// document key that names a scouting socket by the key's spelling. Unconditional, because a
/// reader that only checks a value is compiled in builds that cannot scout. Upstream types the
/// field as a socket address (`commons/zenoh-config/src/lib.rs` @ `address: Option<SocketAddr>,`)
/// and its own scout reads it so (`zenoh/src/api/scouting.rs` @
/// `let default_addr = SocketAddr::from(zenoh_config::defaults::scouting::multicast::address);`):
/// `<ipv4>:<port>` or `[<ipv6>]:<port>`, and not the `udp/<ip>:<port>` locator a zenoh-pico
/// config names its group by, which is another library's key.
pub fn scout_multicast_socket(stated: Option<&str>) -> Result<std::net::SocketAddr, &str> {
    match stated {
        None => Ok(UPSTREAM_SCOUT_MULTICAST_ADDRESS),
        Some(text) => text.parse().map_err(|_| text),
    }
}

/// The batch size a session advertises when its config states none: zenoh's own default
/// (`transport/link/tx/batch_size`, 65535).
pub const DEFAULT_BATCH_SIZE: u16 = 65535;

/// The lease a session advertises when nothing states another: zenoh's own default
/// (`transport/link/tx/lease`, 10000 ms), which is also zenoh-pico's `Z_TRANSPORT_LEASE`.
pub const DEFAULT_LEASE_MS: u64 = 10_000;

#[cfg(test)]
mod tests {
    use super::*;

    /// The one reading of `scouting/multicast/address` every reader of the key shares: a socket in
    /// upstream's form, upstream's default where none is stated, and the text itself handed back
    /// where it names no socket, a zenoh-pico locator among them. Turned red by a reader that falls
    /// back to the default for a text it cannot read, or takes a locator for a socket.
    #[test]
    fn the_scouting_address_is_read_as_upstreams_socket_or_its_default() {
        let socket = |text: &str| text.parse::<std::net::SocketAddr>().expect("a socket");
        assert_eq!(
            scout_multicast_socket(None),
            Ok(socket("224.0.0.224:7446")),
            "upstream's default"
        );
        assert_eq!(
            scout_multicast_socket(Some("224.0.0.231:7511")),
            Ok(socket("224.0.0.231:7511"))
        );
        assert_eq!(
            scout_multicast_socket(Some("[ff05::231]:7511")),
            Ok(socket("[ff05::231]:7511"))
        );
        for refused in ["udp/224.0.0.231:7511", "224.0.0.231", "ff05::231:7511", ""] {
            assert_eq!(scout_multicast_socket(Some(refused)), Err(refused));
        }
    }
}
