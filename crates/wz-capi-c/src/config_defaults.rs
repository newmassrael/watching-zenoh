// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a config holds where the program stated nothing: zenoh's default config, which a zenoh-c
//! config begins as, so a get of a key never stated answers its default and a get of a subtree
//! answers every member of it, in upstream's order.
//!
//! The defaults are read when a get asks for them and are no statement of the program's: the
//! document a config is written as, and the one its session is opened by, hold what was stated.

use core::fmt::Write as _;

use wz_session_core::bounded::CapacityFull;
use wz_session_core::json5::{self, Json5Value};
use wz_session_core::text_out::HeapText;

use crate::config::{first_segment, is_below, path_below, set_below};

/// The default config of the pinned zenoh, as zenoh-c writes a config nothing was stated in, laid
/// out one member a line where a line does not hold it. The number of transmit threads is `null`
/// here: upstream counts it on the host ([`tx_threads`]).
const DOCUMENT: &str = include_str!("default_config.json");

/// The member of [`DOCUMENT`] counted on the host.
const TX_THREADS: &str = "transport/link/tx/threads";

/// The one value by the node's role whose default states roles
/// (`commons/zenoh-config/src/lib.rs` @ `pub endpoints: ModeDependentValue<Vec<EndPoint>>,`).
const LISTEN_ENDPOINTS: &str = "listen/endpoints";

/// The section upstream holds as a value of its own type, and not as members of the config
/// (`commons/zenoh-config/src/lib.rs` @ `pub gateway: gateway::GatewayConf,`).
const GATEWAY: &str = "gateway";

/// The members upstream holds and writes in no subtree, stated or not: a get of the member itself
/// alone answers one. Five are key material, which it keeps out of what is printed, and two have
/// no effect any more (`commons/zenoh-config/src/lib.rs` @
/// `// Skip serializing field because they contain secrets`, and the `skip_serializing` of
/// `peers_failover_brokering: DeprecatedPeersFailoverBrokering,` and
/// `peer: DeprecatedRoutingPeer,`).
const UNWRITTEN: [&str; 7] = [
    "routing/peer",
    "routing/router/peers_failover_brokering",
    "transport/link/tls/connect_certificate_base64",
    "transport/link/tls/connect_private_key_base64",
    "transport/link/tls/listen_certificate_base64",
    "transport/link/tls/listen_private_key_base64",
    "transport/link/tls/root_ca_certificate_base64",
];

/// The node's roles, in the order upstream writes a value by them
/// (`commons/zenoh-config/src/mode_dependent.rs` @ `pub struct ModeValues<T> {`).
const ROLES: [&str; 3] = ["router", "peer", "client"];

/// What upstream's default config has at a key.
pub(crate) enum DefaultAt {
    /// This value: one member's, or an object of members.
    Held(Json5Value),
    /// No member can be there: the key goes on below one whose value upstream answers whole, so
    /// it names nothing whatever was stated.
    BelowAValue,
    /// No member of that name.
    Unnamed,
}

/// What upstream's default config has at `key`, or the refusal of the heap.
pub(crate) fn default_at(key: &str) -> Result<DefaultAt, CapacityFull<()>> {
    if [GATEWAY, LISTEN_ENDPOINTS]
        .iter()
        .chain(&UNWRITTEN)
        .any(|whole| is_below(key, whole))
    {
        return Ok(DefaultAt::BelowAValue);
    }
    if UNWRITTEN.contains(&key) {
        return Ok(DefaultAt::Held(Json5Value::Null));
    }
    // The text is this crate's own and parses, so the heap's is the one refusal there is.
    let mut at = json5::parse(DOCUMENT).map_err(|_| CapacityFull(()))?;
    let mut rest = Some(key);
    while let Some(path) = rest {
        let (step, deeper) = first_segment(path);
        let Json5Value::Object(members) = at else {
            return Ok(DefaultAt::BelowAValue);
        };
        let Some((_, member)) = members.into_iter().find(|(name, _)| name == step) else {
            return Ok(DefaultAt::Unnamed);
        };
        at = member;
        rest = deeper;
    }
    if key == TX_THREADS {
        at = tx_threads()?;
    } else if let Some(below) = path_below(TX_THREADS, key) {
        set_below(&mut at, below, tx_threads()?).map_err(|_| CapacityFull(()))?;
    }
    Ok(DefaultAt::Held(at))
}

/// The [`UNWRITTEN`] member that `stored` is at or below.
fn unwritten(stored: &str) -> Option<&'static str> {
    UNWRITTEN
        .into_iter()
        .find(|member| stored == *member || is_below(stored, member))
}

/// Whether an answer at `key` writes what was stated at `stored`, a key at it or below it: all but
/// the [`UNWRITTEN`] members below it.
pub(crate) fn writes(key: &str, stored: &str) -> bool {
    !unwritten(stored).is_some_and(|member| is_below(member, key))
}

/// Whether the document of a whole config writes what was stated at `stored`: all but the
/// [`UNWRITTEN`] members.
pub(crate) fn document_writes(stored: &str) -> bool {
    unwritten(stored).is_none()
}

/// The turn in which a statement at `stored` is placed among others in key order, so that the
/// roles of a value by role come in the order of [`ROLES`]. A key below another has its turn or a
/// later one, never an earlier.
pub(crate) fn turn_of(stored: &str) -> usize {
    stored
        .split('/')
        .find_map(|step| ROLES.iter().position(|role| *role == step))
        .unwrap_or(0)
}

/// The turns [`turn_of`] gives.
pub(crate) const TURNS: core::ops::Range<usize> = 0..ROLES.len();

/// Take out of `at`, the default at `key`, the value that a statement at `stored` replaces whole:
/// the first on the way to it that is no object, or [`LISTEN_ENDPOINTS`], of whose roles only the
/// stated ones are left.
pub(crate) fn give_way(at: &mut Json5Value, key: &str, stored: &str) {
    let mut at = at;
    let mut place = key.len();
    while stored.get(..place) != Some(LISTEN_ENDPOINTS) {
        let Some(below) = stored.get(place.saturating_add(1)..) else {
            return;
        };
        let Json5Value::Object(members) = at else {
            break;
        };
        let (step, _) = first_segment(below);
        let Some((_, member)) = members.iter_mut().find(|(name, _)| name == step) else {
            return;
        };
        at = member;
        place = place.saturating_add(1).saturating_add(step.len());
    }
    *at = Json5Value::Null;
}

/// The transmit threads upstream gives a transport on this host
/// (`commons/zenoh-config/src/defaults.rs` @ `let num = 1 + ((num_cpus::get() - 1) / 4);`).
fn tx_threads() -> Result<Json5Value, CapacityFull<()>> {
    let cores = std::thread::available_parallelism().map_or(1, usize::from);
    let threads = (cores.saturating_sub(1) / 4).saturating_add(1);
    let mut text = HeapText::new();
    // A refusal of the heap is held by the text and answered as it is finished.
    let _ = write!(text, "{threads}");
    text.finish().map(Json5Value::Number)
}
