// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Active multicast scouting on the host's own sockets, with no executor.
//!
//! A scouting window needs no session: one Scout is asked of the group, the Hellos that answer are
//! collected for a budget, and the window ends. The rules of it, and the one loop that pumps it,
//! are the session's (`wz_session_core::scouting_host::window`: what a Scout says, which datagrams
//! are answers and which are named and dropped, when it is over) and the sockets are the host's
//! (`wz_runtime_posix::scouting`: an ask socket pinned to each interface that can carry multicast,
//! and under the `scout-group-socket` policy the group socket, over either host's sockets). What
//! this module adds is the host the loop reads: the sockets it opens and the clock, on the calling
//! thread, which is what a C program that calls `z_scout` expects, and what zenoh-pico's own scout
//! does. It needs no `std`: a host library built without it scouts as the one with it does.

use core::ffi::c_int;

use wz_capi_port::ScoutAsk;
use wz_runtime_coop::ClockSource;
use wz_runtime_posix::group::MulticastSocket;
use wz_runtime_posix::scouting::{ReadableAmong, ScoutMembers};
use wz_session_core::scouting_host::hello_table::{HelloTable, TableHello};
use wz_session_core::scouting_host::window::{ScoutIo, ScoutWindow};

pub use wz_session_core::scouting_host::{
    parse_multicast_locator, ScoutParams, ScoutedHello, MULTICAST_LOCATOR_DEFAULT,
    SCOUTING_TIMEOUT_DEFAULT_MS, SCOUTING_WHAT_DEFAULT,
};

/// A window's members and the clock it is timed by, as its loop reads them.
struct HostIo<'c, S: ReadableAmong, C> {
    members: ScoutMembers<S>,
    clock: &'c C,
}

impl<S: ReadableAmong, C: ClockSource> ScoutIo for HostIo<'_, S, C> {
    fn send(&mut self, scout: &[u8]) -> bool {
        self.members.send(scout)
    }

    fn drain(&mut self, buffer: &mut [u8], on_datagram: &mut dyn FnMut(&[u8])) -> bool {
        self.members.drain(buffer, on_datagram)
    }

    fn gone(&self) -> bool {
        self.members.is_empty()
    }

    fn wait(&mut self, ms: u32) {
        self.members.wait(c_int::try_from(ms).unwrap_or(c_int::MAX));
    }

    fn now_us(&self) -> u64 {
        self.clock.now_us()
    }
}

/// Scout `group:port` for `budget_ms` over the host's sockets `S`, recording the peers that
/// answered in `table`, and lend each to `on_hello` as the table holds it, in the order upstream
/// delivers them (after the window, last responder first), as both C ABIs' `z_scout` does. The
/// number delivered. `table` and `buffer`, which each datagram is read into, are the caller's,
/// where it keeps the scout's state: zenoh-pico reads a scout into a buffer of its multicast
/// batch.
///
/// A socket that cannot be bound is a smaller window, and no window at all is a window nobody
/// answers: `0`, not an error, as both C ABIs report success and simply find nothing.
///
/// `ask.zid` is the asker the Scout names, `None` for none; a configured zid that is not one is
/// the ABI's to refuse before it scouts.
pub fn run_scout<S: MulticastSocket + ReadableAmong, C: ClockSource>(
    clock: &C,
    ask: ScoutAsk,
    table: &mut HelloTable,
    buffer: &mut [u8],
    on_hello: impl FnMut(TableHello<'_>),
) -> usize {
    scout_window::<S, C>(clock, ask, false, table, buffer);
    table.deliver_in_upstream_order(on_hello)
}

/// Scout for `budget_ms` and answer the FIRST node that replies, as `table` keeps it, or `None`
/// when none does in the window: zenoh-pico's open-time lookup, which `_z_open` runs when its
/// config names no locator (`vendor/zenoh-pico/src/net/session.c` @
/// `_z_hello_slist_t *hellos = _z_scout_inner(what, *zid, &mcast_locator, timeout, true);`). The
/// `true` is `exit_on_first`: the window ends at the first Hello. `table` is where the window
/// records it and `buffer` what it reads into, as [`run_scout`]'s. The Hello is read where the
/// table keeps it, so its locators are copied once, by whoever writes them where they go.
pub fn scout_first<'t, S: MulticastSocket + ReadableAmong, C: ClockSource>(
    clock: &C,
    ask: ScoutAsk,
    table: &'t mut HelloTable,
    buffer: &mut [u8],
) -> Option<TableHello<'t>> {
    scout_window::<S, C>(clock, ask, true, table, buffer);
    table.first()
}

/// One window over the host's sockets `S` for `ask`, recording the Hellos that answer in `table`,
/// which it clears, each datagram read into `buffer`: the one body a scout and an open's lookup
/// both run, ending at the first Hello when `exit_on_first`, as both of zenoh-pico's run
/// `_z_scout_inner` (`vendor/zenoh-pico/src/session/scout.c` @
/// `_z_hello_slist_t *_z_scout_inner(const z_what_t what, _z_id_t zid, const _z_string_t *locator, const uint32_t timeout,`).
pub fn scout_window<S: MulticastSocket + ReadableAmong, C: ClockSource>(
    clock: &C,
    ask: ScoutAsk,
    exit_on_first: bool,
    table: &mut HelloTable,
    buffer: &mut [u8],
) {
    table.clear();
    // The window asks by the first IPv4 address of every interface that is up and can carry
    // multicast, walked where the host holds its list; a list that cannot be read is a window
    // asked by no interface.
    let members = wz_runtime_posix::interfaces::walk_multicast_interface_addresses(|locals| {
        ScoutMembers::<S>::open(ask.group, ask.port, locals, ask.on_group)
    })
    .unwrap_or_else(|| {
        ScoutMembers::<S>::open(ask.group, ask.port, core::iter::empty(), ask.on_group)
    });
    let params = ScoutParams {
        what: ask.what,
        zid: ask.zid,
        // The caller's whole budget IS the window: upstream hands its `timeout` straight to its
        // scout's `while elapsed < timeout`.
        timeout_ms: ask.budget_ms,
        exit_on_first,
    };
    // The table reads each Hello's chain, and the window each datagram it does not take, as the
    // session's policies ask.
    table.read_chains_by(ask.chains, ask.chain_rules);
    let mut window = ScoutWindow::new(params);
    window.read_verdicts(ask.rx_verdicts);
    window.run(&mut HostIo { members, clock }, table, buffer);
}

// The tests run responders on threads of `std`.
#[cfg(all(test, feature = "std", unix))]
mod tests;
