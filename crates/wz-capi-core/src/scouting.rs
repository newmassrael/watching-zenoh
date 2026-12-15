// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The scouting DRIVE zenoh-pico's `z_scout` runs on this engine.
//!
//! ## Why it is here
//!
//! zenoh-pico's `z_scout` binds the multicast group, drives the scouting FSM
//! for the caller's budget, and reports each peer once the window has closed.
//! That drive is what lives here, expressed over [`ScoutedHello`], which is
//! already an ABI-neutral type. zenoh-c's `z_scout` is upstream's scout, which
//! hands each Hello over as it arrives and scouts again at its own cadence, so
//! it runs [`crate::scouting_node::scout_for`] and not this.
//!
//! Nothing here has a `z_` in its name, per this crate's contract; the ABI
//! crates map a hello onto their own `z_owned_hello_t`.
//!
//! ## One window, the survey arm
//!
//! `ScoutParams::exit_on_first` is `false` here — pico's `_z_scout` passes
//! exactly that (`src/net/primitives.c:81`), so its loop keeps reading until
//! the budget expires and every responder reaches the closure. The window IS
//! the caller's budget, and one Scout goes out for it.
//!
//! This module used to re-enter whole scouting CYCLES instead, because the
//! statechart left `AwaitingHello` on the first Hello, and then had to key
//! delivery on the zid to suppress the duplicate answers its own re-scouting
//! provoked. The FSM carries the survey arm now, so both are gone: a peer that
//! answers twice is delivered twice, which is what upstream's
//! `_z_hello_slist_t` drain does.
//!
//! ## When and in what order the closure is called
//!
//! Both are zenoh-pico's, and both are easy to get wrong in wz's favour — see
//! `deliver_in_upstream_order` (the session's, re-exported below). zenoh-pico calls
//! the closure AFTER the window
//! (`_z_scout_inner` returns a list; only then is it drained) and in REVERSE
//! arrival order (the list is built by prepending). A per-Hello, arrival-order
//! delivery would be nicer and would still be a divergence.

use wz_runtime_tokio::policy::SessionPolicy;
use wz_runtime_tokio::runtime_impl::TokioTime;
use wz_runtime_tokio::scouting_glue::{HelloList, ScoutParams, ScoutWindow, ScoutedHello};
use wz_runtime_tokio::{McastSocketConfig, UdpDriver};

// The locator grammar, the defaults and the delivery order of a scouting window are the session's
// (`wz_session_core::scouting_host`): the cooperative host reads the same ones. Re-exported here
// so the paths of the two C ABIs stay.
pub use wz_session_core::scouting_host::{
    deliver_in_upstream_order, parse_multicast_locator, MULTICAST_LOCATOR_DEFAULT,
    SCOUTING_TIMEOUT_DEFAULT_MS, SCOUTING_WHAT_DEFAULT, SCOUT_TICK_MS,
};
// What a scout asks of its window is the port's, one value for zenoh-pico's ABI on both engines.
pub use wz_capi_port::ScoutAsk;

/// One discovery cycle, for a caller that wants a FIRST-ANSWER lookup rather
/// than a survey and re-enters until it gets one (the `wz-ap-demo` `--scout`
/// path). `z_scout` does not use it: its window is the caller's whole budget.
pub const SCOUT_CYCLE_MS: u64 = 1000;

/// Drive scouting for the ask's budget, then invoke `on_hello` once per peer that
/// answered, in `deliver_in_upstream_order` — after the window, last responder
/// first, which is what zenoh-pico's `z_scout` does.
///
/// Returns how many peers were delivered. A bind failure is 0 rather than an
/// error: zenoh-pico's `z_scout` reports success and simply finds nothing, which
/// is also what a scout onto a group with no responders does.
///
/// The ask's `zid` is the asker the Scout names, `None` for a Scout that names none. It
/// is already a zid: refusing a configured one that is not is the ABI's, which
/// knows the error code its caller reads.
///
/// `ask` is the window as the scout's policies state it ([`ScoutAsk::under`]), and `policy` the
/// snapshot the ABI's scout resolved from its config, which the window's sockets are opened under.
/// `clock` times the window: the system's, or the time base the program supplies that the scout's
/// config names.
pub fn run_scout(
    clock: TokioTime,
    ask: ScoutAsk,
    policy: &SessionPolicy,
    on_hello: impl FnMut(&ScoutedHello),
) -> usize {
    // The survey arm — report every responder, do not stop at one.
    let hellos = scout_window(clock, ask, false, policy);
    deliver_in_upstream_order(&hellos, on_hello)
}

/// Scout for `budget_ms` and answer the FIRST node that replies, or `None` when none does in
/// the window: zenoh-pico's open-time lookup, which `_z_open` runs when its config names no
/// locator (`vendor/zenoh-pico/src/net/session.c` @
/// `_z_hello_slist_t *hellos = _z_scout_inner(what, *zid, &mcast_locator, timeout, true);`).
/// The `true` is `exit_on_first`: the window ends at the first Hello, which is this function's
/// whole answer. A bind failure is `None`, as a window nobody answers is.
///
/// `ask` and `policy` are the window and the snapshot of the open that scouts, and `clock` times
/// the window, as [`run_scout`]'s are.
pub fn scout_first(
    clock: TokioTime,
    ask: ScoutAsk,
    policy: &SessionPolicy,
) -> Option<ScoutedHello> {
    scout_window(clock, ask, true, policy).into_iter().next()
}

/// One scouting window: bind the group, send one Scout, and collect the Hellos that answer
/// within the ask's budget of `clock`, in arrival order, ending at the first when `exit_on_first`.
/// Every socket is opened under `policy`.
fn scout_window(
    clock: TokioTime,
    ask: ScoutAsk,
    exit_on_first: bool,
    policy: &SessionPolicy,
) -> Vec<ScoutedHello> {
    use wz_runtime_tokio::scouting_fanout::{
        asks_on_the_wildcard, bind_scout_sockets, scout_interface_addresses, ScoutFanOut,
    };
    use wz_runtime_tokio::scouting_glue::drive_scouting_until_resolved;

    let Ok(runtime) = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .enable_all()
        .build()
    else {
        return Vec::new();
    };

    runtime.block_on(async move {
        // `None`: the scouting group is deliberately NOT interface-narrowed — a
        // discovery beacon must reach every interface a peer could answer on.
        //
        // The group socket is an EXTRA receive member and not a condition of the
        // window: neither reference binds one to scout (upstream's `scout` receives on
        // its per-interface sockets alone, `zenoh/src/api/scouting.rs` @
        // `Runtime::bind_ucast_port(iface, multicast_ttl).ok()`), so a window
        // whose group socket cannot be bound goes on with the ask sockets, and is empty
        // only when there is nothing to ask or listen with.
        let group_socket = group_member(&ask, policy).await;
        // R2611 — and that sentence is only true if the Scout LEAVES by every
        // one of them, which one socket on the default route does not do. pico's
        // `z_scout` opens a link per interface when the config names none
        // (`vendor/zenoh-pico/src/session/scout.c` @
        // `_z_udp_unicast_interface_iterator_next(&iter)`), and this is the same
        // window, so it asks the same way. A build that cannot enumerate or
        // cannot pin offers nothing and the group socket asks alone, which is
        // the pre-R2611 behaviour kept as a floor. A walk that found no interface asks on the
        // wildcard only where the ask says (`scout-wildcard-ask`): zenoh's scout takes `[::]`
        // (`zenoh/src/net/runtime/orchestrator.rs` @ `vec![Ipv6Addr::UNSPECIFIED.into()]`),
        // zenoh-pico's finds nobody.
        let walked = scout_interface_addresses();
        let wildcard = asks_on_the_wildcard(walked.as_deref(), ask.wildcard);
        let locals = walked.unwrap_or_default();
        let (asking, refused) =
            bind_scout_sockets(ask.group, ask.port, &locals, None, policy, wildcard).await;
        // The shape `over` returns is REPORTED by `over` itself, at the one
        // place that knows it — this crate carries no logger, and a value
        // dropped here would make "the survey found nothing" and "the Scout
        // left by one interface of four" the same observation to everyone
        // downstream.
        let Some((mut driver, _shape)) = ScoutFanOut::over_optional(group_socket, asking, refused)
        else {
            return Vec::new();
        };
        let (mut window, mut hellos) = window_of(&ask, exit_on_first);
        let _ = drive_scouting_until_resolved(
            &mut driver,
            &mut window,
            &mut hellos,
            &clock,
            None,
            SCOUT_TICK_MS,
        )
        .await;
        hellos.into_hellos()
    })
}

/// The socket joined to the scouting group that a window reads beside its ask sockets, and asks
/// on when it has none: only under the ask's `scout-group-socket` policy. Off, as zenoh-pico's
/// scout, the window has its ask sockets alone, so a Hello sent to the group rather than to the
/// asker is not heard and a host that lists no interface finds nobody. `None` as well for a group
/// socket that cannot be bound, which is no condition of the window.
async fn group_member(ask: &ScoutAsk, policy: &SessionPolicy) -> Option<UdpDriver> {
    if !ask.on_group {
        return None;
    }
    UdpDriver::bind_scouting_group(ask.group, ask.port, McastSocketConfig::of_policy(policy))
        .await
        .ok()
}

/// The window of one scout and the record its Hellos are kept in, as its ask states them: the
/// window reads a datagram it does not take for its verdict only under the ask's
/// `scout-rx-verdicts` policy, and the record reads each Hello's chain by the ask's rule and
/// judges it by the ask's rules (`scouting-ext-read-past`, `ext-body-rules`), zenoh-pico's when
/// they are off.
fn window_of(ask: &ScoutAsk, exit_on_first: bool) -> (ScoutWindow, HelloList) {
    let mut window = ScoutWindow::new(ScoutParams {
        what: ask.what,
        zid: ask.zid,
        // The caller's whole budget IS the window: upstream hands its
        // `timeout` straight to `__z_scout_loop`'s `while elapsed <
        // period` (`src/session/scout.c:60-63`).
        timeout_ms: ask.budget_ms,
        exit_on_first,
    });
    window.read_verdicts(ask.rx_verdicts);
    let mut hellos = HelloList::new();
    hellos.read_chains_by(ask.chains, ask.chain_rules);
    (window, hellos)
}

#[cfg(test)]
mod tests {
    use super::*;

    use wz_session_core::ext_admit::{ChainRules, ScoutingExtRule};

    /// An ask of a survey of routers and peers for a second, with each of what the policies state
    /// off, as zenoh-pico's scout leaves them.
    fn ask() -> ScoutAsk {
        ScoutAsk {
            group: std::net::IpAddr::from([224, 0, 0, 224]),
            port: 7446,
            what: 0x03,
            zid: None,
            budget_ms: 1000,
            on_group: false,
            rx_verdicts: false,
            chains: ScoutingExtRule::Refuse,
            chain_rules: ChainRules::PICO,
            wildcard: false,
            multicast_interfaces: false,
        }
    }

    /// The window and record of `ask`, opened and awaiting a Hello.
    fn awaiting(ask: &ScoutAsk) -> (ScoutWindow, HelloList) {
        let (mut window, hellos) = window_of(ask, false);
        assert!(window.open().is_some(), "the window stages its Scout");
        window.sent(0, true);
        (window, hellos)
    }

    /// A Hello of a router naming the zid `0A 0B` with no locator, whose chain is the one entry
    /// `ext`.
    fn hello_with_ext(ext: u8) -> [u8; 6] {
        [
            wz_codecs::wire_const::S_MID_HELLO | 0x80,
            0x09,
            0x11,
            0x0A,
            0x0B,
            ext,
        ]
    }

    /// The datagrams of verdicts that a window reads, all in one.
    fn classified(window: &ScoutWindow) -> usize {
        let counts = window.ignored_counts();
        counts.undecodable
            + counts.self_echo
            + counts.foreign_scout
            + counts.unknown_mid
            + counts.locatorless_hello
    }

    /// A window reads a datagram it does not take for its verdict only where its ask says
    /// (`scout-rx-verdicts`): off, as zenoh-pico's scout, it is counted in one count. Turned red by
    /// a window that reads verdicts whatever its ask says (`window_of`).
    #[test]
    fn a_window_reads_verdicts_only_where_its_ask_says() {
        let unknown = [0x1E_u8, 0x00];
        for rx_verdicts in [false, true] {
            let ask = ScoutAsk {
                rx_verdicts,
                ..ask()
            };
            let (mut window, mut hellos) = awaiting(&ask);
            window.datagram(&mut hellos, &unknown);
            assert_eq!(window.ignored_counts().total(), 1, "{rx_verdicts}");
            assert_eq!(
                classified(&window),
                usize::from(rx_verdicts),
                "{rx_verdicts}"
            );
        }
    }

    /// A window takes a Hello whose chain carries an unknown mandatory extension only where its
    /// ask reads past it (`scouting-ext-read-past`), and one whose chain carries no mandatory
    /// entry under either rule. Turned red by a record that reads by the build's rule rather than
    /// the ask's (`window_of`).
    #[test]
    fn a_window_takes_a_hello_past_a_mandatory_extension_only_where_its_ask_says() {
        for chains in [ScoutingExtRule::Refuse, ScoutingExtRule::ReadPast] {
            let ask = ScoutAsk { chains, ..ask() };
            let (mut window, mut hellos) = awaiting(&ask);
            window.datagram(&mut hellos, &hello_with_ext(0x05));
            assert_eq!(
                hellos.hellos().len(),
                1,
                "{chains:?}: a plain entry is read"
            );
            window.datagram(&mut hellos, &hello_with_ext(0x15));
            assert_eq!(
                hellos.hellos().len(),
                1 + usize::from(chains == ScoutingExtRule::ReadPast),
                "{chains:?}"
            );
        }
    }

    /// A window judges a Hello's chain by the rules its ask states (`ext-body-rules`): an entry of
    /// the reserved encoding is taken under zenoh-pico's rules and refused under C33's. Turned red
    /// by a record that judges by the build's rules rather than the ask's (`window_of`).
    #[test]
    fn a_window_judges_a_hellos_chain_by_the_rules_its_ask_states() {
        for chain_rules in [ChainRules::PICO, ChainRules::BUILD] {
            let ask = ScoutAsk {
                chain_rules,
                ..ask()
            };
            let (mut window, mut hellos) = awaiting(&ask);
            window.datagram(&mut hellos, &hello_with_ext(0x6F));
            assert_eq!(
                hellos.hellos().len(),
                usize::from(!chain_rules.adds_body_rules()),
                "{chain_rules:?}"
            );
        }
    }

    /// A window joins the scouting group only where its ask says (`scout-group-socket`): off, as
    /// zenoh-pico's scout, it binds no group socket and has its ask sockets alone. Turned red by a
    /// window that binds the group whatever its ask says (`group_member`).
    #[test]
    fn a_window_binds_no_group_socket_where_its_ask_says_off() {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("a runtime for the bind");
        let policy = SessionPolicy::defaults();
        let ask = ScoutAsk { port: 0, ..ask() };
        assert!(runtime.block_on(group_member(&ask, &policy)).is_none());
    }
}
