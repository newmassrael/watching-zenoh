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

#[cfg(feature = "scout-survey")]
use alloc::vec::Vec;
#[cfg(feature = "scout-survey")]
use core::cell::Cell;
use core::ffi::c_int;
#[cfg(any(feature = "scout-survey", feature = "lookup-walk"))]
use core::net::IpAddr;

use wz_capi_port::ScoutAsk;
#[cfg(any(feature = "scout-survey", feature = "lookup-walk"))]
use wz_runtime_coop::udp_link::unspecified_like;
use wz_runtime_coop::ClockSource;
use wz_runtime_posix::group::MulticastSocket;
use wz_runtime_posix::scouting::{ReadableAmong, ScoutMembers};
#[cfg(any(feature = "scout-survey", feature = "lookup-walk"))]
use wz_session_core::policy::MulticastLoopback;
#[cfg(feature = "scout-survey")]
use wz_session_core::scouting_host::hello_list::HelloList;
use wz_session_core::scouting_host::hello_table::{HelloTable, TableHello};
#[cfg(feature = "scout-survey")]
use wz_session_core::scouting_host::window::HelloRecord;
use wz_session_core::scouting_host::window::{ScoutIo, ScoutWindow};
#[cfg(feature = "scout-survey")]
use wz_session_core::scouting_host::{SCOUT_INITIAL_PERIOD_MS, SCOUT_MAX_PERIOD_MS};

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
        std::thread::sleep(core::time::Duration::from_millis(u64::from(ms)));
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
    let members = members_of::<S>(&ask);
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

/// The sockets a window of `ask` reads: one asking by the first IPv4 address of every interface
/// that is up and can carry multicast, walked where the host holds its list, and the IPv4
/// wildcard in their stead as `asks_by_the_wildcard` rules (`members_over`).
#[inline(always)]
fn members_of<S: MulticastSocket + ReadableAmong>(ask: &ScoutAsk) -> ScoutMembers<S> {
    wz_runtime_posix::interfaces::walk_multicast_interface_addresses(|locals| {
        // Read as for a walk that found none: the stand-in is asked only where it gave nothing.
        members_over::<S>(ask, locals, asks_by_the_wildcard(Some(false), ask.wildcard))
    })
    .unwrap_or_else(|| {
        let stand_in = asks_by_the_wildcard(None, ask.wildcard);
        members_over::<S>(
            ask,
            &mut core::iter::empty::<core::net::Ipv4Addr>(),
            stand_in,
        )
    })
}

/// The sockets a window of `ask` reads over the addresses `walked` gives, and, where it gives
/// none and `stand_in`, over the IPv4 wildcard, its egress the system's choice: zenoh-pico's
/// scout opens its one link on no interface where its platform has no interface iterator
/// (`vendor/zenoh-pico/src/session/scout.c` @
/// `z_result_t ret = _z_scout_add_link(scout, locator, NULL);`), so a window with no list to walk
/// still asks. IPv4 alone, as the walk is: an IPv6 group is asked by no window. Every case opens
/// through the one `ScoutMembers::open` of a `dyn` iterator, so the stand-in costs the window
/// no second copy of it.
fn members_over<S: MulticastSocket + ReadableAmong>(
    ask: &ScoutAsk,
    walked: &mut dyn Iterator<Item = core::net::Ipv4Addr>,
    stand_in: bool,
) -> ScoutMembers<S> {
    let mut stand_in = stand_in.then_some(core::net::Ipv4Addr::UNSPECIFIED);
    let mut asked = core::iter::from_fn(|| match walked.next() {
        Some(local) => {
            stand_in = None;
            Some(local)
        }
        None => stand_in.take(),
    });
    let asked: &mut dyn Iterator<Item = core::net::Ipv4Addr> = &mut asked;
    ScoutMembers::<S>::open(ask.group, ask.port, asked, ask.on_group)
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
    let members = survey_members::<S>(&ask, &sockets);
    survey_over(&mut HostIo { members, clock }, ask, buffer, on_hello);
}

/// [`survey`] that ends as well once `stop` answers true, looked at every [`STOP_LOOK_MS`] at
/// least, between windows as within one: a survey for a session's life (its autoconnect), whose
/// budget is none and which ends with the session.
#[cfg(feature = "scout-survey")]
pub fn survey_until<S: MulticastSocket + ReadableAmong, C: ClockSource>(
    clock: &C,
    ask: ScoutAsk,
    sockets: AskSockets<'_>,
    buffer: &mut [u8],
    on_hello: impl FnMut(&ScoutedHello) -> bool,
    stop: &dyn Fn() -> bool,
) {
    let members = survey_members::<S>(&ask, &sockets);
    survey_over_until::<true, _>(&mut HostIo { members, clock }, ask, buffer, on_hello, stop);
}

/// The longest a survey that can be stopped ([`survey_until`]) goes without looking whether it is
/// to stop: what the end of a session waits for its autoconnect at most.
#[cfg(feature = "scout-survey")]
pub const STOP_LOOK_MS: u32 = 100;

/// What a survey's ask sockets are opened with beyond its ask, as zenoh's scout reads them from
/// its config (`zenoh/src/api/scouting.rs` @ `Runtime::bind_ucast_port(iface, multicast_ttl).ok()`).
#[cfg(feature = "scout-survey")]
#[derive(Clone, Copy, Debug)]
pub struct AskSockets<'a> {
    /// `scouting/multicast/interface`: the interfaces the Scout leaves by, each an address or an
    /// interface's name, comma-separated; `None` for upstream's `auto`, every interface that is
    /// up and can carry multicast.
    pub interface: Option<&'a str>,
    /// `scouting/multicast/ttl`: the Scout's hop limit, `None` for the system's.
    pub ttl: Option<u32>,
    /// Whether the Scout is looped back to this host's own sockets: the session's
    /// `multicast-loopback` policy.
    pub loopback: MulticastLoopback,
}

/// The sockets a survey of `ask` reads: one asking by each address [`asked_by`] gives, each set
/// as `sockets` states, and one it will not take left out.
#[cfg(feature = "scout-survey")]
fn survey_members<S: MulticastSocket + ReadableAmong>(
    ask: &ScoutAsk,
    sockets: &AskSockets<'_>,
) -> ScoutMembers<S> {
    let mut members = ScoutMembers::<S>::open(
        ask.group,
        ask.port,
        asked_by(sockets.interface, ask.group, ask.wildcard),
        ask.on_group,
    );
    members.keep_askers(|socket| takes_options(socket, sockets.ttl, sockets.loopback));
    members
}

/// The addresses a survey of `group` asks by. Named by `interface`, those [`named`] gives; else
/// each interface's that is up and can carry multicast, as zenoh's `auto` asks by
/// (`commons/zenoh-util/src/net/mod.rs` @ `pub fn get_multicast_interfaces() -> Vec<IpAddr> {`),
/// or [`ask_locals`]'s wildcard where there are none. Only the addresses of the group's family:
/// a group leaves by no interface of the other family, where zenoh's socket of the other family
/// fails its send (`zenoh/src/net/runtime/orchestrator.rs` @
/// `if let Err(err) = socket.send_multicast(wbuf.as_slice(), *mcast_addr).await {`).
#[cfg(feature = "scout-survey")]
fn asked_by(interface: Option<&str>, group: IpAddr, wildcard: bool) -> Vec<IpAddr> {
    match interface {
        Some(text) => of_family(named(text), group),
        None => ask_locals(
            wz_runtime_posix::interfaces::walk_multicast_interface_addresses(|locals| {
                locals.map(IpAddr::V4).collect::<Vec<_>>()
            }),
            group,
            wildcard,
        ),
    }
}

/// The addresses of `addresses` of `group`'s family, in their order.
#[cfg(feature = "scout-survey")]
fn of_family(addresses: Vec<IpAddr>, group: IpAddr) -> Vec<IpAddr> {
    addresses
        .into_iter()
        .filter(|address| address.is_ipv4() == group.is_ipv4())
        .collect()
}

/// The addresses a survey of `group` asks by from the interfaces `walked` found, those of the
/// group's family; where there are none, the family's wildcard, whose egress the system picks,
/// when the walk could not be made at all or `wildcard` (the session's `scout-wildcard-ask`
/// policy), as zenoh's scout asks on `[::]`
/// (`zenoh/src/net/runtime/orchestrator.rs` @ `vec![Ipv6Addr::UNSPECIFIED.into()]`), whose
/// dual-stack socket reaches an IPv4 group by the system's interface too; else none, as zenoh-pico's
/// scout finds nobody with no interface.
#[cfg(feature = "scout-survey")]
fn ask_locals(walked: Option<Vec<IpAddr>>, group: IpAddr, wildcard: bool) -> Vec<IpAddr> {
    let locals = walked.map(|walked| of_family(walked, group));
    let found = locals.as_ref().map(|locals| !locals.is_empty());
    if asks_by_the_wildcard(found, wildcard) {
        vec![unspecified_like(group)]
    } else {
        locals.unwrap_or_default()
    }
}

/// The addresses `text` (`scouting/multicast/interface`) names, each comma-separated item an
/// address of either family or an interface's name, as zenoh reads the key
/// (`zenoh/src/net/runtime/orchestrator.rs` @ `.filter_map(|name| match name.trim().parse::<IpAddr>() {`):
/// a name stands for its interface's first IPv4 address
/// ([`wz_runtime_posix::interfaces::interface_ipv4_of_name`]), and one the host does not know
/// names none, with a warning, as zenoh's names none.
#[cfg(feature = "scout-survey")]
pub(crate) fn named(text: &str) -> Vec<IpAddr> {
    named_addresses(text).collect()
}

/// The addresses `text` names ([`named`]), read one item at a time, with nothing collected.
#[cfg(any(feature = "scout-survey", feature = "lookup-walk"))]
fn named_addresses(text: &str) -> impl Iterator<Item = IpAddr> + '_ {
    text.split(',')
        .map(str::trim)
        .filter_map(|name| match name.parse::<IpAddr>() {
            Ok(address) => Some(address),
            Err(_) => {
                let found = wz_runtime_posix::interfaces::interface_ipv4_of_name(name);
                if found.is_none() {
                    wz_session_core::diag_warn!("scout: no interface {name} to ask by");
                }
                found.map(IpAddr::V4)
            }
        })
}

/// Whether `socket` took the hop limit `ttl` and the `loopback` its sockets are stated with.
#[cfg(any(feature = "scout-survey", feature = "lookup-walk"))]
fn takes_options<S: MulticastSocket>(
    socket: &S,
    ttl: Option<u32>,
    loopback: MulticastLoopback,
) -> bool {
    let hops = ttl.is_none_or(|ttl| {
        u8::try_from(ttl).is_ok_and(|hops| socket.set_multicast_hops(hops).is_ok())
    });
    let looped = match loopback {
        MulticastLoopback::OsDefault => true,
        MulticastLoopback::On => socket.set_multicast_loopback(true).is_ok(),
        MulticastLoopback::Off => socket.set_multicast_loopback(false).is_ok(),
    };
    hops && looped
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
        let mut ms = until_ms - now_ms;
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
            self.handed += 1;
            let asked = hello
                .whatami
                .is_some_and(|role| self.what & role.to_api() != 0);
            if asked && !self.declined.get() && !(self.on_hello)(hello) {
                self.declined.set(true);
            }
        }
    }
}

/// The bytes a datagram of a survey is read into: the most one UDP datagram carries.
#[cfg(feature = "scout-survey")]
pub(crate) const DATAGRAM_BYTES: usize = 65_535;

#[cfg(feature = "scout-autoconnect")]
pub mod autoconnect;
/// The host's sockets a dial walk's lookup asks by (`crate::look_up`): the ask sockets of a
/// survey's, opened as a survey opens them, by the addresses `scouting/multicast/interface` names
/// or else each interface's of the group's family and the wildcard as [`ask_locals`] rules, each
/// set as the look's sockets are stated; read with nothing allocated, so a look after the open takes
/// no memory but the place it lies in.
#[cfg(feature = "lookup-walk")]
pub struct LookMembers<S: MulticastSocket + ReadableAmong>(ScoutMembers<S>);

#[cfg(feature = "lookup-walk")]
impl<S: MulticastSocket + ReadableAmong + Send + 'static> crate::look_up::LookupSockets
    for LookMembers<S>
{
    fn open(ask: &crate::look_up::LookAsk) -> Option<Self> {
        let members = look_members::<S>(ask);
        (!members.is_empty()).then_some(Self(members))
    }

    fn send(&mut self, scout: &[u8]) -> bool {
        self.0.send(scout)
    }

    fn drain(&mut self, buffer: &mut [u8], on_datagram: &mut dyn FnMut(&[u8])) {
        self.0.drain(buffer, on_datagram);
    }

    fn gone(&self) -> bool {
        self.0.is_empty()
    }
}

/// The calls of the host's lookup sockets, which a host ABI's sessions that look their node up
/// name (`crate::look_up::LookAsk::port`) and lay out the place of (`HeldPlaces::with_lookup`).
#[cfg(feature = "lookup-walk")]
pub static HOST_LOOKUP: crate::look_up::LookupPort =
    crate::look_up::LookupPort::of::<LookMembers<wz_runtime_posix::host::UdpSocket>>();

/// The sockets of [`LookMembers`] for `ask`.
#[cfg(feature = "lookup-walk")]
fn look_members<S: MulticastSocket + ReadableAmong>(
    ask: &crate::look_up::LookAsk,
) -> ScoutMembers<S> {
    let scout = &ask.scout;
    let group = scout.group;
    let of_family = |address: &IpAddr| address.is_ipv4() == group.is_ipv4();
    let open = |asked: &mut dyn Iterator<Item = IpAddr>| {
        ScoutMembers::<S>::open(group, scout.port, asked, scout.on_group)
    };
    let mut members = match ask.sockets.interface.as_deref() {
        Some(text) => open(&mut named_addresses(text).filter(of_family)),
        None => {
            let mut found = false;
            let walked =
                wz_runtime_posix::interfaces::walk_multicast_interface_addresses(|locals| {
                    let mut asked = locals
                        .map(IpAddr::V4)
                        .filter(of_family)
                        .inspect(|_| found = true);
                    open(&mut asked)
                });
            match walked {
                Some(members) if !asks_by_the_wildcard(Some(found), scout.wildcard) => members,
                _ => open(&mut core::iter::once(unspecified_like(group))),
            }
        }
    };
    members.keep_askers(|socket| takes_options(socket, ask.sockets.ttl, ask.sockets.loopback));
    members
}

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
