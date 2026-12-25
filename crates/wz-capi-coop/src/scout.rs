// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Active multicast scouting on the host's own sockets, with no executor.
//!
//! A scouting window needs no session: one Scout is asked of the group, the Hellos that answer are
//! collected for a budget, and the window ends. The rules of it are the session's
//! (`wz_session_core::scouting_host::window`: what a Scout says, which datagrams are answers and
//! which are named and dropped, when it is over), the one stepped scout that drives it is the
//! engine's (`crate::scout_port`, which a session's lookup steps too), and the sockets are the
//! host's (`wz_runtime_posix::scouting`: an ask socket pinned to each interface that can carry
//! multicast, and under the `scout-group-socket` policy the group socket, over either host's
//! sockets). What this module adds is the sockets the scout opens and the clock, on the calling
//! thread, which is what a C program that calls `z_scout` expects, and what zenoh-pico's own scout
//! does. It needs no `std`: a host library built without it scouts as the one with it does.

#[cfg(any(feature = "scout-answer", all(test, feature = "scout-survey", unix)))]
use alloc::vec::Vec;
#[cfg(feature = "scout-survey")]
use core::cell::Cell;
use core::ffi::c_int;

use wz_capi_port::ScoutAsk;
use wz_runtime_coop::udp_link::unspecified_like;
use wz_runtime_coop::ClockSource;
use wz_runtime_posix::group::MulticastSocket;
use wz_runtime_posix::interfaces::MulticastInterface;
use wz_runtime_posix::scouting::{ReadableAmong, ScoutMembers};
use wz_session_core::policy::MulticastLoopback;
use wz_session_core::policy_binding::PolicyValue;
#[cfg(feature = "scout-survey")]
use wz_session_core::scouting_host::hello_list::HelloList;
use wz_session_core::scouting_host::hello_table::{HelloTable, TableHello};
#[cfg(feature = "scout-survey")]
use wz_session_core::scouting_host::window::HelloRecord;
#[cfg(any(feature = "scout-survey", all(test, feature = "std", unix)))]
use wz_session_core::scouting_host::window::ScoutIo;
#[cfg(feature = "scout-survey")]
use wz_session_core::scouting_host::window::ScoutWindow;
#[cfg(feature = "scout-survey")]
use wz_session_core::scouting_host::{SCOUT_INITIAL_PERIOD_MS, SCOUT_MAX_PERIOD_MS};

pub use crate::scout_port::AskSockets;
pub use wz_session_core::scouting_host::{
    ScoutParams, ScoutedHello, MULTICAST_LOCATOR_DEFAULT, SCOUTING_TIMEOUT_DEFAULT_MS,
    SCOUTING_WHAT_DEFAULT,
};

/// A window's members and the clock it is timed by, as a survey's loop reads them.
#[cfg(any(feature = "scout-survey", all(test, feature = "std", unix)))]
struct HostIo<'c, S: ReadableAmong, C> {
    members: ScoutMembers<S>,
    clock: &'c C,
}

#[cfg(any(feature = "scout-survey", all(test, feature = "std", unix)))]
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

/// The host a survey runs its windows over and rests on between them: a window's sockets and
/// clock ([`ScoutIo`]), and a rest that lets the host's clock pass with nothing read, which a
/// survey takes between one window's end and the next one's Scout.
#[cfg(feature = "scout-survey")]
trait SurveyIo: ScoutIo {
    /// Let `ms` milliseconds of the host's clock pass, reading nothing.
    fn rest(&mut self, ms: u32);
}

#[cfg(feature = "scout-survey")]
impl<S: ReadableAmong, C: ClockSource> SurveyIo for HostIo<'_, S, C> {
    // The survey runs on a thread of the host's, which is what rests.
    fn rest(&mut self, ms: u32) {
        wz_host_sync::sleep_ms(u64::from(ms));
    }
}

/// Scout `group:port` for `budget_ms` over the host's sockets `S`, recording the peers that
/// answered in `table`, and lend each to `on_hello` as the table holds it, in the order upstream
/// delivers them (after the window, last responder first), as both C ABIs' `z_scout` does. The
/// number delivered. `table`, whose bytes each datagram is read into after the peers recorded, is
/// the caller's, where it keeps the scout's state.
///
/// A socket that cannot be bound is a smaller window, and no window at all is a window nobody
/// answers: `0`, not an error, as both C ABIs report success and simply find nothing.
///
/// `ask.zid` is the asker the Scout names, `None` for none; a configured zid that is not one is
/// the ABI's to refuse before it scouts. The Scout leaves as `sockets` states.
pub fn run_scout<S, C: ClockSource>(
    clock: &C,
    ask: ScoutAsk,
    sockets: AskSockets<'_>,
    table: &mut HelloTable<'_>,
    on_hello: impl FnMut(TableHello<'_>),
) -> usize
where
    S: MulticastSocket + ReadableAmong + Send + 'static,
    S::Entry: Send,
{
    let _ = scout_window::<S, C>(clock, ask, sockets, table);
    table.deliver_in_upstream_order(on_hello)
}

/// One window over the host's sockets `S` for `ask`, recording the Hellos that answer in `table`,
/// which it clears, each datagram read into its bytes after the Hellos recorded, to the end of its budget, as zenoh-pico's
/// scout runs `_z_scout_inner` (`vendor/zenoh-pico/src/session/scout.c` @
/// `_z_hello_slist_t *_z_scout_inner(const z_what_t what, _z_id_t zid, const _z_string_t *locator, const uint32_t timeout,`).
/// The Scout leaves by the sockets `members_by` opens for `sockets`, held on this call's frame and
/// read by the one stepped scout (`crate::scout_port`), which a session's lookup steps too.
/// Whether one opened: a window with none asked nobody.
pub fn scout_window<S, C: ClockSource>(
    clock: &C,
    ask: ScoutAsk,
    sockets: AskSockets<'_>,
    table: &mut HelloTable<'_>,
) -> bool
where
    S: MulticastSocket + ReadableAmong + Send + 'static,
    S::Entry: Send,
{
    table.clear();
    // The table reads each Hello's chain, and the window each datagram it does not take, as the
    // session's policies ask.
    table.read_chains_by(ask.chains, ask.chain_rules);
    crate::scout_port::scout_once::<LookMembers<S>>(clock, &ask, &sockets, table)
}

/// The sockets a scout of `ask` asks by, each set as `sockets` states, and one that will not
/// take its options left out: one for each interface `sockets` names, as
/// zenoh's `scouting/multicast/interface` names them and zenoh-pico's `#iface=` names one;
/// else one for each interface that holds an address of the group's family and that the
/// session's `scout-multicast-interfaces` policy takes: on, those that are up, running and can
/// carry multicast, as zenoh's `auto` asks by (`commons/zenoh-util/src/net/mod.rs` @
/// `pub fn get_multicast_interfaces() -> Vec<IpAddr> {`); off, every one that is up, as
/// zenoh-pico's scout opens a link on each interface its iterator walks
/// (`vendor/zenoh-pico/src/session/scout.c` @
/// `ret = _z_scout_add_link(scout, locator, iface_name);`); and the family's wildcard where
/// [`asks_by_the_wildcard`] rules. An interface is asked by its address of the group's family
/// alone: a group leaves by no address of the other, where zenoh's socket of the other family fails
/// its send (`zenoh/src/net/runtime/orchestrator.rs` @
/// `if let Err(err) = socket.send_multicast(wbuf.as_slice(), *mcast_addr).await {`). The window,
/// the survey and a session's lookup each open their sockets here, so the three ask by one rule.
fn members_by<S: MulticastSocket + ReadableAmong>(
    ask: &ScoutAsk,
    sockets: &AskSockets<'_>,
) -> ScoutMembers<S> {
    let rule = wz_runtime_posix::interfaces::InterfaceRule::of(ask.multicast_interfaces);
    members_walked(ask, sockets, |v6, each| {
        wz_runtime_posix::interfaces::walk_interfaces(rule, v6, each)
    })
}

/// [`members_by`] over the walk `walk` makes of the host's interfaces, told whether the group is an
/// IPv6 one, which hands each interface that holds an address of that family to the call it is
/// given: whether the walk could be made.
fn members_walked<S: MulticastSocket + ReadableAmong>(
    ask: &ScoutAsk,
    sockets: &AskSockets<'_>,
    walk: impl FnOnce(bool, &mut dyn FnMut(MulticastInterface)) -> bool,
) -> ScoutMembers<S> {
    let group = ask.group;
    let mut members = ScoutMembers::<S>::empty();
    let mut found = false;
    let mut ask_by = |interface| {
        found = true;
        members.open_asker(group, ask.port, interface);
    };
    let asks_anyhow = match sockets.interface {
        Some(text) => {
            each_named_interface(text, group.is_ipv6(), &mut ask_by);
            false
        }
        None => {
            let walked = walk(group.is_ipv6(), &mut ask_by);
            asks_by_the_wildcard(walked.then_some(found), ask.wildcard)
        }
    };
    if asks_anyhow {
        let systems = MulticastInterface {
            index: 0,
            address: unspecified_like(group),
        };
        members.open_asker(group, ask.port, systems);
    }
    let mut members = members.opened(group, ask.port, ask.on_group);
    members.keep_askers(|socket| takes_options(socket, sockets));
    members
}

/// Whether a window asks by its group family's wildcard, given whether the walk of the host's
/// interfaces `found` an address of that family (`None`: the walk could not be made). Always
/// where the walk could not be made, the wildcard standing in for it; where it found none, only
/// under the session's `scout-wildcard-ask` policy (`wildcard`), on as zenoh's scout asks on
/// `[::]` (`zenoh/src/net/runtime/orchestrator.rs` @ `vec![Ipv6Addr::UNSPECIFIED.into()]`), off
/// as zenoh-pico's, which finds nobody with no interface; never beside an address it found.
fn asks_by_the_wildcard(found: Option<bool>, wildcard: bool) -> bool {
    match found {
        None => true,
        Some(found) => !found && wildcard,
    }
}

/// Scout `ask.group:ask.port` over the host's sockets `S` for `ask.budget_ms`, as zenoh's scout
/// does and zenoh-pico's does not: a Scout at the start of each window, the first window
/// [`SCOUT_INITIAL_PERIOD_MS`] and each next one twice the last up to [`SCOUT_MAX_PERIOD_MS`]
/// (`zenoh/src/net/runtime/orchestrator.rs` @ `if delay * SCOUT_PERIOD_INCREASE_FACTOR <= SCOUT_MAX_PERIOD {`),
/// and every Hello of a role `ask.what` names lent to `on_hello` as the window takes it
/// (`zenoh/src/net/runtime/orchestrator.rs` @ `if matcher.matches(hello.whatami) {`), a node that
/// answers several Scouts once for each. Each datagram is read into `buffer`.
///
/// `on_hello` answers whether the survey goes on: `false` ends it at once, as zenoh's scout ends
/// when its callback breaks the loop (a client's lookup, once it has opened a session to the node
/// that answered). Otherwise it returns once the budget has passed and not before, as zenoh-c's
/// `z_scout` sleeps its timeout whatever its scout finds: a host with no socket, or whose sockets
/// are lost, finds nobody for the rest of it.
///
/// The Scout leaves by the interfaces and with the hop limit and loopback `sockets` states.
#[cfg(feature = "scout-survey")]
pub fn survey<S: MulticastSocket + ReadableAmong, C: ClockSource>(
    clock: &C,
    ask: ScoutAsk,
    sockets: AskSockets<'_>,
    buffer: &mut [u8],
    on_hello: impl FnMut(&ScoutedHello) -> bool,
) {
    let members = members_by::<S>(&ask, &sockets);
    survey_over(&mut HostIo { members, clock }, ask, buffer, on_hello);
}

/// [`survey`] that ends as well once `stop` answers true, looked at every [`STOP_LOOK_MS`] at
/// least, between windows as within one: a survey for a session's life (its autoconnect), whose
/// budget is none and which ends with the session. `asking_from` is handed the address each
/// socket the Scouts leave by is bound to ([`ScoutMembers::each_asking_from`]) before the first
/// Scout leaves, so a session that answers its group as well can pass over its own.
#[cfg(feature = "scout-survey")]
pub fn survey_until<S: MulticastSocket + ReadableAmong, C: ClockSource>(
    clock: &C,
    ask: ScoutAsk,
    sockets: AskSockets<'_>,
    buffer: &mut [u8],
    asking_from: impl FnOnce(&[core::net::SocketAddr]),
    on_hello: impl FnMut(&ScoutedHello) -> bool,
    stop: &dyn Fn() -> bool,
) {
    let members = members_by::<S>(&ask, &sockets);
    let mut askers = alloc::vec::Vec::new();
    members.each_asking_from(|at| askers.push(at));
    asking_from(&askers);
    survey_over_until::<true, _>(&mut HostIo { members, clock }, ask, buffer, on_hello, stop);
}

/// The longest a survey that can be stopped ([`survey_until`]) goes without looking whether it is
/// to stop: what the end of a session waits for its autoconnect at most.
#[cfg(feature = "scout-survey")]
pub const STOP_LOOK_MS: u32 = 100;

/// The interfaces `text` (`scouting/multicast/interface`) names for a group of the family `v6`
/// names ([`each_named_interface`]), collected for a node's answer, which keeps the interfaces it
/// answers on.
#[cfg(any(feature = "scout-answer", all(test, feature = "scout-survey", unix)))]
pub(crate) fn named(text: &str, v6: bool) -> Vec<MulticastInterface> {
    let mut named = Vec::new();
    each_named_interface(text, v6, &mut |interface| named.push(interface));
    named
}

/// Hand `each` the interfaces `text` names for a group of the family `v6` names, as
/// [`AskSockets::interface`] reads it: each comma-separated item an interface's name, which stands
/// for its first address of the family, or with `wz-runtime-posix`'s `interface-by-address` an
/// address of the family, as zenoh reads the key (`zenoh/src/net/runtime/orchestrator.rs` @
/// `.filter_map(|name| match name.trim().parse::<IpAddr>() {`). One that names no interface of the
/// host names none, with a warning, as zenoh's names none. Read one item at a time, with nothing
/// collected: `str::trim`'s Unicode tables would be linked for a key that is ASCII text.
fn each_named_interface(text: &str, v6: bool, each: &mut dyn FnMut(MulticastInterface)) {
    for name in wz_session_core::locator_grammar::split_byte(text, b',') {
        let name = name.trim_ascii();
        match wz_runtime_posix::multicast::named_interface(name, v6) {
            Some(interface) => each(interface),
            None => wz_session_core::diag_warn!("scout: no interface {name} to ask by"),
        }
    }
}

/// Whether `socket` took the hop limit and the loopback `sockets` states.
fn takes_options<S: MulticastSocket>(socket: &S, sockets: &AskSockets<'_>) -> bool {
    let hops = sockets.ttl.is_none_or(|ttl| {
        u8::try_from(ttl).is_ok_and(|hops| socket.set_multicast_hops(hops).is_ok())
    });
    let looped =
        loopback_set(sockets.loopback).is_none_or(|on| socket.set_multicast_loopback(on).is_ok());
    hops && looped
}

/// What `loopback` sets an ask socket's loopback to: `None` leaves the socket as the system made
/// it.
fn loopback_set(loopback: MulticastLoopback) -> Option<bool> {
    match loopback.in_build() {
        MulticastLoopback::OsDefault => None,
        MulticastLoopback::On => Some(true),
        MulticastLoopback::Off => Some(false),
    }
}

/// [`survey`] over `io`, its sockets, its clock and its rest.
#[cfg(feature = "scout-survey")]
fn survey_over(
    io: &mut dyn SurveyIo,
    ask: ScoutAsk,
    buffer: &mut [u8],
    on_hello: impl FnMut(&ScoutedHello) -> bool,
) {
    survey_over_until::<false, _>(io, ask, buffer, on_hello, || false);
}

/// [`survey_over`] that ends as well once `stop` answers true, where it `STOPS`: a survey that
/// cannot be stopped is built with no look at it at all.
#[cfg(feature = "scout-survey")]
fn survey_over_until<const STOPS: bool, F: Fn() -> bool>(
    io: &mut dyn SurveyIo,
    ask: ScoutAsk,
    buffer: &mut [u8],
    mut on_hello: impl FnMut(&ScoutedHello) -> bool,
    stop: F,
) {
    let stopped = || STOPS && stop();
    // Read rounded up, as a window reads its start, so the budget is the least time it runs.
    let deadline_ms = io.now_us().div_ceil(1000).saturating_add(ask.budget_ms);
    let declined = Cell::new(false);
    let mut period_ms = SCOUT_INITIAL_PERIOD_MS;
    loop {
        let now_ms = io.now_us() / 1000;
        let left_ms = deadline_ms.saturating_sub(now_ms);
        if left_ms == 0 || stopped() {
            return;
        }
        let window_ms = period_ms.min(left_ms);
        if !io.gone() {
            let mut window = ScoutWindow::new(ScoutParams {
                what: ask.what,
                zid: ask.zid,
                timeout_ms: window_ms,
                exit_on_first: false,
            });
            window.read_verdicts(ask.rx_verdicts);
            let mut record = Handing::new(&ask, &mut on_hello, &declined);
            let mut until = UntilDeclined::<STOPS, _> {
                io: &mut *io,
                declined: &declined,
                stop: &stop,
            };
            window.run(&mut until, &mut record, buffer);
            if declined.get() || stopped() {
                return;
            }
        }
        // A window ends early only when its Scout could not be sent or its sockets are gone; the
        // next Scout still waits for the end of its period, as zenoh's does after a failed send.
        rest_until::<STOPS>(&mut *io, now_ms.saturating_add(window_ms), &stop);
        period_ms = period_ms.saturating_mul(2).min(SCOUT_MAX_PERIOD_MS);
    }
}

/// Rest on `io` until its clock reads `until_ms`, or, where it `STOPS`, until `stop` answers
/// true, looked at every [`STOP_LOOK_MS`].
#[cfg(feature = "scout-survey")]
fn rest_until<const STOPS: bool>(io: &mut dyn SurveyIo, until_ms: u64, stop: &impl Fn() -> bool) {
    loop {
        let now_ms = io.now_us() / 1000;
        if now_ms >= until_ms || (STOPS && stop()) {
            return;
        }
        let mut ms = until_ms.saturating_sub(now_ms);
        if STOPS {
            ms = ms.min(u64::from(STOP_LOOK_MS));
        }
        io.rest(u32::try_from(ms).unwrap_or(u32::MAX));
    }
}

/// A survey's sockets as one window reads them, gone once the survey's hand-off has declined, so
/// the window ends after the round of reads it declined in.
#[cfg(feature = "scout-survey")]
struct UntilDeclined<'i, const STOPS: bool, F> {
    io: &'i mut dyn SurveyIo,
    declined: &'i Cell<bool>,
    /// Whether the survey is to stop, for one that `STOPS` ([`survey_until`]): the window is
    /// gone once it answers true, and waits no longer than [`STOP_LOOK_MS`] at a time to see it.
    stop: &'i F,
}

#[cfg(feature = "scout-survey")]
impl<const STOPS: bool, F: Fn() -> bool> ScoutIo for UntilDeclined<'_, STOPS, F> {
    fn send(&mut self, scout: &[u8]) -> bool {
        self.io.send(scout)
    }

    fn drain(&mut self, buffer: &mut [u8], on_datagram: &mut dyn FnMut(&[u8])) -> bool {
        self.io.drain(buffer, on_datagram)
    }

    fn gone(&self) -> bool {
        self.declined.get() || (STOPS && (self.stop)()) || self.io.gone()
    }

    fn wait(&mut self, ms: u32) {
        self.io.wait(if STOPS { ms.min(STOP_LOOK_MS) } else { ms });
    }

    fn now_us(&self) -> u64 {
        self.io.now_us()
    }
}

/// The record of one window of a [`survey`]: every Hello the window takes, the ones of a role
/// asked for lent on as the window takes each, until the hand-off declines.
#[cfg(feature = "scout-survey")]
struct Handing<'f, F> {
    hellos: HelloList,
    what: u8,
    handed: usize,
    on_hello: &'f mut F,
    declined: &'f Cell<bool>,
}

#[cfg(feature = "scout-survey")]
impl<'f, F: FnMut(&ScoutedHello) -> bool> Handing<'f, F> {
    fn new(ask: &ScoutAsk, on_hello: &'f mut F, declined: &'f Cell<bool>) -> Self {
        let mut hellos = HelloList::new();
        hellos.read_chains_by(ask.chains, ask.chain_rules);
        Self {
            hellos,
            what: ask.what,
            handed: 0,
            on_hello,
            declined,
        }
    }
}

#[cfg(feature = "scout-survey")]
impl<F: FnMut(&ScoutedHello) -> bool> HelloRecord for Handing<'_, F> {
    fn stage(&mut self, bytes: &[u8], exit_on_first: bool) -> bool {
        self.hellos.stage(bytes, exit_on_first)
    }

    fn commit(&mut self) {
        self.hellos.commit();
        for hello in self.hellos.hellos().iter().skip(self.handed) {
            self.handed = self.handed.saturating_add(1);
            let asked = self.what & hello.whatami.to_api() != 0;
            if asked && !self.declined.get() && !(self.on_hello)(hello) {
                self.declined.set(true);
            }
        }
    }
}

/// The bytes each datagram of a survey is read into: the most a UDP datagram's 16-bit length field
/// can state (RFC 768), so no Hello is cut short whatever the link carries, as zenoh's scout reads
/// into a buffer of that size (`zenoh/src/net/runtime/orchestrator.rs` @
/// `const RCV_BUF_SIZE: usize = u16::MAX as usize;`). The one size every survey's buffer is made
/// with: a session's autoconnect, zenoh-c's `z_scout` and the Rust preset's `scout`, and a found
/// node's read of the Scouts it answers.
#[cfg(feature = "scout-survey")]
pub const DATAGRAM_BYTES: usize = u16::MAX as usize;

#[cfg(feature = "scout-autoconnect")]
pub mod autoconnect;
/// The host's sockets a scout asks by (`crate::scout_port`), a window's and a dial walk's lookup's:
/// the ask sockets opened by `members_by`, each set as `sockets` states; read with nothing
/// allocated, so a look after the open takes no memory but the place it lies in.
pub struct LookMembers<S: MulticastSocket + ReadableAmong>(ScoutMembers<S>);

impl<S> crate::scout_port::LookupSockets for LookMembers<S>
where
    S: MulticastSocket + ReadableAmong + Send + 'static,
    S::Entry: Send,
{
    fn open(ask: &ScoutAsk, sockets: &AskSockets<'_>) -> Option<Self> {
        let members = members_by::<S>(ask, sockets);
        (!members.is_empty()).then_some(Self(members))
    }

    fn send(&mut self, scout: &[u8]) -> bool {
        self.0.send(scout)
    }

    fn drain(&mut self, buffer: &mut [u8], taker: &mut crate::scout_port::Taker<'_>) {
        self.0.drain_while(buffer, |read| taker.take(read));
    }

    fn gone(&self) -> bool {
        self.0.is_empty()
    }

    fn wait(&mut self, ms: u32) {
        self.0.wait(c_int::try_from(ms).unwrap_or(c_int::MAX));
    }
}

/// The calls of the host's lookup sockets, which a host ABI's sessions that look their node up
/// name (`crate::look_up::LookAsk::port`) and lay out the place of (`HeldPlaces::with_lookup`).
#[cfg(feature = "lookup-walk")]
pub const HOST_LOOKUP: crate::look_up::LookupPort =
    crate::look_up::LookupPort::of::<LookMembers<wz_runtime_posix::host::UdpSocket>>();

/// The sockets the Scouts of a survey of `scouting` leave by under `policy`: the interfaces and
/// the hop limit the plan states, and the session's `multicast-loopback` policy.
#[cfg(all(feature = "scout-survey", feature = "open-plan"))]
pub fn sockets_of<'a>(
    scouting: &'a wz_open_plan::scouting_plan::ScoutingPlan,
    policy: &wz_session_core::policy::SessionPolicy,
) -> AskSockets<'a> {
    AskSockets {
        interface: scouting.interface.as_deref(),
        ttl: scouting.ttl,
        loopback: policy.multicast_loopback(),
    }
}
// What a session opened from its plan starts behind its open: its autoconnect and its start window.
#[cfg(all(feature = "scout-autoconnect", feature = "open-plan"))]
pub mod scouted;

// The tests run responders on threads of `std`.
#[cfg(all(test, feature = "std", unix))]
mod tests;

// A survey over a host the test scripts, on the script's clock, with no socket and no thread.
#[cfg(all(test, feature = "scout-survey"))]
mod survey_tests;
