// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Room on the links of a session, and the bell of the sends that wait for it: waited for beside the
//! session's completion port, so what arrives on that port wakes its reader and no send that waits.
//!
//! Each port has one manual-reset event. One that waits for room gives it to the socket of its link
//! each time it is about to sleep (`WSAEventSelect` with `FD_WRITE`): the system signals it at once where
//! the socket has room, and else once it has. A send sleeps on the events of its links' ports and on an
//! alarm of its own ([`wz_host_sync::Alarm`]). The port's reader, where it waits for room as well,
//! ties the event to the port and sleeps in its dequeue.
//!
//! The signal is a hint and the look at the socket (`WSAPoll`) the truth. The system keeps what it tells
//! by the sends it refused: a stream filled by a send it took whole owes no refusal, and is told at once
//! to have room it has not, each time it is given the event. A wait the event tells so of a socket the
//! look finds full has that socket looked at each millisecond from then on, and gives it the event no
//! more ([`Asked::goes_round`]); else it would go round for as long as the stream is full.
//!
//! The event is shared, so one that clears it may clear another's signal. Each sleeper is therefore
//! named on the port it sleeps on, with the lock of the names held, and whoever clears the event rings
//! every other: it looks again. The order, clear, give the event to the socket, sleep, is the
//! eventcount's (Reed and Kanodia, 1979). `docs/formal/port-waits/` holds the model of the steps and
//! what each part keeps.
//!
//! The lock of the names is taken with the port's own lock held where both are, never the other way
//! round, and the lock of the slots' sockets with it held.

use core::cell::Cell;
use core::ptr;
use core::sync::atomic::Ordering;

use windows_sys::Win32::Foundation::{GetLastError, HANDLE, WAIT_OBJECT_0};
use windows_sys::Win32::Networking::WinSock as ws;
use windows_sys::Win32::System::Threading::{
    CreateEventW, ResetEvent, WaitForMultipleObjects, WaitForSingleObject, INFINITE,
};
use wz_host_sync::Alarm;
use wz_runtime_coop::session_drive::{LINKS_OWE, LOOK_US};

use super::super::completion::{Object, WaitPacket};
use super::super::{poll, room_told};
use super::{Port, Ready, TAKEN};

/// The key of the packets that have the port's own waits look for room again, which no socket's key,
/// no wake's and no timer's is.
pub(super) const ROOMS_KEY: usize = usize::MAX - 2;

/// How many links one wait has the event tell of: the room a wait names past them is looked at.
const MOST_ROOMS: usize = 8;

/// How many ports a send's links lie on: each may be on an owner's of its own, beside the session's.
#[cfg(feature = "owner-ports")]
const MOST_PORTS: usize = MOST_ROOMS + 1;
/// How many ports a send's links lie on: the session's.
#[cfg(not(feature = "owner-ports"))]
const MOST_PORTS: usize = 1;

/// The event of a port, which the system signals once a socket it was given has room, and the packet
/// its signal queues to the port where the port's reader waits for room.
struct Event {
    // Dropped first: it is tied to the event.
    packet: WaitPacket,
    event: Object,
}

impl Event {
    /// An event not set, tied to no port: the system's code where it makes none.
    fn new() -> Result<Self, u32> {
        // SAFETY: no attributes and no name; a refusal is a null handle.
        let event = Object(unsafe { CreateEventW(ptr::null(), 1, 0, ptr::null()) });
        if event.0.is_null() {
            // SAFETY: reads the calling thread's own error slot.
            return Err(unsafe { GetLastError() });
        }
        Ok(Self {
            packet: WaitPacket::new()?,
            event,
        })
    }

    fn is_set(&self) -> bool {
        // SAFETY: a live handle, and a wait of no time.
        unsafe { WaitForSingleObject(self.event.0, 0) == WAIT_OBJECT_0 }
    }

    fn clear(&self) {
        // SAFETY: a live handle.
        unsafe { ResetEvent(self.event.0) };
    }

    /// Have the system signal the event once `socket` can do one of `what` (`FD_WRITE` and the like), at
    /// once where it can, and no other event it was given before: whether it will.
    fn give(&self, socket: ws::SOCKET, what: i32) -> bool {
        // SAFETY: a socket and an event by value.
        unsafe { ws::WSAEventSelect(socket, self.event.0 as ws::WSAEVENT, what) == 0 }
    }
}

/// What a port tells of room by, and who waits for that.
pub(super) struct Rooms {
    /// None in a build no link of which owes its stack anything, whose waits ask for no room; a test
    /// build has it in every form.
    event: Option<Event>,
    names: wz_host_sync::Mutex<Names>,
}

// SAFETY: the event and its packet are kernel objects, whose calls the system makes safe from any
// thread, each closed once; everything else is the lock's.
unsafe impl Send for Rooms {}
// SAFETY: as for `Send`.
unsafe impl Sync for Rooms {}

impl Rooms {
    /// Made with the port, so no wait makes anything: the system's code where it gives no event.
    pub(super) fn new() -> Result<Self, u32> {
        Ok(Self {
            event: (LINKS_OWE || cfg!(test)).then(Event::new).transpose()?,
            names: wz_host_sync::Mutex::new(Names {
                first: ptr::null(),
                rung: false,
                tied: false,
                posted: false,
            }),
        })
    }
}

/// The sleepers named on a port, linked through them, and what is owed them.
struct Names {
    first: *const Sleeper<'static>,
    /// The bell was rung and no wait that names it took that yet.
    rung: bool,
    /// The event's next signal queues a packet to the port, or queued one not yet taken off it.
    tied: bool,
    /// A packet that has the port's own waits look again was posted and is not yet taken off it.
    posted: bool,
}

/// One wait, named on a port for as long as it sleeps there ([`Port::name`]). It lies on the frame of
/// the wait.
struct Sleeper<'a> {
    next: Cell<*const Sleeper<'static>>,
    prev: Cell<*const Sleeper<'static>>,
    /// What wakes it: its own alarm, or, for a wait that sleeps in the port's dequeue, a packet.
    alarm: Option<&'a Alarm>,
    /// Whether it waits for the bell.
    bell: bool,
    /// It took a ring of the bell.
    rung: Cell<bool>,
    /// The socket whose input ends its wait as well; `INVALID_SOCKET` for none.
    input: ws::SOCKET,
}

impl<'a> Sleeper<'a> {
    fn new(alarm: Option<&'a Alarm>, asked: &Asked) -> Self {
        Self {
            next: Cell::new(ptr::null()),
            prev: Cell::new(ptr::null()),
            alarm,
            bell: asked.bell,
            rung: Cell::new(false),
            input: asked
                .asked()
                .find(|at| at.events & ws::POLLRDNORM != 0)
                .map_or(ws::INVALID_SOCKET, |at| at.fd),
        }
    }

    /// Its name in a list, which a [`Named`] takes out of it before the sleeper goes.
    fn name(&self) -> *const Sleeper<'static> {
        ptr::from_ref(self).cast()
    }
}

impl Names {
    /// Each sleeper in turn.
    fn each(&self) -> impl Iterator<Item = &Sleeper<'static>> {
        let mut next = self.first;
        core::iter::from_fn(move || {
            // SAFETY: a sleeper is taken out before it goes ([`Named`]), with the lock held that this
            // borrow is of.
            let sleeper = unsafe { next.as_ref() }?;
            next = sleeper.next.get();
            Some(sleeper)
        })
    }

    fn put(&mut self, sleeper: &Sleeper<'_>) {
        sleeper.prev.set(ptr::null());
        sleeper.next.set(self.first);
        // SAFETY: as in [`Self::each`].
        if let Some(first) = unsafe { self.first.as_ref() } {
            first.prev.set(sleeper.name());
        }
        self.first = sleeper.name();
    }

    fn take_out(&mut self, sleeper: &Sleeper<'_>) {
        let (prev, next) = (sleeper.prev.get(), sleeper.next.get());
        // SAFETY: as in [`Self::each`].
        match unsafe { prev.as_ref() } {
            Some(prev) => prev.next.set(next),
            None => self.first = next,
        }
        // SAFETY: as above.
        if let Some(next) = unsafe { next.as_ref() } {
            next.prev.set(prev);
        }
    }

    /// Clear `event` for `by`, whose sockets are given it after: every other send named here looks
    /// again, since the signal cleared may be its own. A wait in the port's dequeue was told by the
    /// packet that signal queued.
    fn clear(&self, event: &Event, by: &Sleeper<'_>) {
        if ptr::eq(self.first, by.name()) && by.next.get().is_null() {
            event.clear();
        } else if event.is_set() {
            event.clear();
            for other in self.each().filter(|other| !ptr::eq(*other, by.name())) {
                if let Some(alarm) = other.alarm {
                    alarm.ring();
                }
            }
        }
    }

    /// Have `by` take the bell's ring where it waits for it.
    fn hear(&mut self, by: &Sleeper<'_>) {
        if by.bell && core::mem::take(&mut self.rung) {
            by.rung.set(true);
        }
    }
}

/// A sleeper named on `port`, out of its names once this goes.
struct Named<'a> {
    port: &'a Port,
    sleeper: &'a Sleeper<'a>,
    /// How many of the sockets asked for were given the port's event.
    given: usize,
    /// The event was signalled as it was given, to a wait that went round before.
    told: bool,
}

impl Drop for Named<'_> {
    fn drop(&mut self) {
        let mut names = self.port.rooms.names.lock();
        names.take_out(self.sleeper);
        names.hear(self.sleeper);
    }
}

/// What a wait asks for beside what the port's completions tell, and what it found.
pub(crate) struct Asked {
    rooms: [ws::WSAPOLLFD; MOST_ROOMS],
    count: usize,
    /// It waits for the bell.
    bell: bool,
    /// The bell's ring was taken for it.
    rung: bool,
    /// The end of a peer's half of the stream ends the wait, as room does.
    ends: bool,
    /// A bit for each of `rooms` whose peer ended its half with no room made since.
    ended: u8,
    /// A bit for each of `rooms` the event told of with no room there ([`Self::goes_round`]).
    doubted: u8,
    /// The wait went round before: a look found nothing.
    again: bool,
}

const _: () = assert!(MOST_ROOMS <= u8::BITS as usize);

impl Asked {
    /// Nothing.
    pub(crate) const fn nothing() -> Self {
        Self {
            rooms: [ws::WSAPOLLFD {
                fd: ws::INVALID_SOCKET,
                events: 0,
                revents: 0,
            }; MOST_ROOMS],
            count: 0,
            bell: false,
            rung: false,
            ends: false,
            ended: 0,
            doubted: 0,
            again: false,
        }
    }

    /// Room on `socket` as well: `false` where this holds as many as it can, whose room the caller's
    /// own look finds.
    pub(crate) fn room(&mut self, socket: ws::SOCKET) -> bool {
        self.stream(socket, ws::POLLWRNORM)
    }

    /// One of `events` on `socket`, or, where `ends`, its peer's end.
    pub(super) fn of_one(socket: ws::SOCKET, events: i16, ends: bool) -> Self {
        let mut asked = Self {
            ends,
            ..Self::nothing()
        };
        asked.stream(socket, events);
        asked
    }

    fn stream(&mut self, socket: ws::SOCKET, events: i16) -> bool {
        let Some(place) = self.rooms.get_mut(self.count) else {
            return false;
        };
        *place = ws::WSAPOLLFD {
            fd: socket,
            events,
            revents: 0,
        };
        self.count += 1;
        true
    }

    /// The bell's ring as well.
    pub(crate) fn bell(&mut self) {
        self.bell = true;
    }

    /// Whether the bell's ring was taken for this wait.
    pub(crate) fn heard(&self) -> bool {
        self.rung
    }

    /// Whether the wait's last look found room on `socket`; `None` for one it did not ask of.
    pub(crate) fn found(&self, socket: ws::SOCKET) -> Option<bool> {
        self.asked()
            .find(|at| at.fd == socket)
            .map(|at| room_told(socket, at.revents))
    }

    /// What the wait's last look found of its first socket.
    pub(super) fn told(&self) -> i16 {
        self.asked().next().map_or(0, |at| at.revents)
    }

    fn asked(&self) -> impl Iterator<Item = &ws::WSAPOLLFD> {
        self.rooms.iter().take(self.count)
    }

    /// The wait goes round, its look having found nothing. Where the event was signalled as it was given
    /// (`told`), the look since is of full sockets the system takes to have room: each is looked at for the
    /// rest of the wait and given the event no more.
    fn goes_round(&mut self, told: bool) {
        self.again = true;
        if !told {
            return;
        }
        let mut doubted = self.doubted;
        for (place, at) in self.asked().enumerate() {
            if !room_told(at.fd, at.revents) {
                doubted |= 1 << place;
            }
        }
        self.doubted = doubted;
    }

    /// Look at the sockets, with no wait: whether the wait is over.
    fn look(&mut self) -> bool {
        let Some(rooms) = self
            .rooms
            .get_mut(..self.count)
            .filter(|rooms| !rooms.is_empty())
        else {
            return false;
        };
        poll(rooms, 0);
        let mut over = false;
        self.ended = 0;
        for (place, at) in rooms.iter().enumerate() {
            let room = room_told(at.fd, at.revents);
            if at.revents & ws::POLLHUP != 0 && !room {
                self.ended |= 1 << place;
            }
            over |= room || (self.ends && at.revents != 0);
        }
        over
    }

    /// Whether the event is to tell of any of the sockets.
    fn gives(&self) -> bool {
        self.doubted.count_ones() as usize != self.count
    }

    /// Give `event`, `port`'s, to each of the sockets on that port that is not doubted, with the lock of
    /// the port's names held: how many it tells all of. One whose peer ended its half is given it for its
    /// room alone, since the system would signal that end at once each time, and is not counted: whether
    /// the connection was reset since is looked at.
    fn give(&self, event: &Event, port: &Port, names: &Names) -> usize {
        self.asked()
            .enumerate()
            .filter(|(place, at)| {
                let here = self.doubted & (1 << place) == 0
                    && port.found(at.fd).is_some_and(|slot| {
                        slot.life.load(Ordering::Acquire) == TAKEN && slot.on(port)
                    });
                let ended = self.ended & (1 << place) != 0;
                let mut what = ws::FD_WRITE;
                if !ended {
                    what |= ws::FD_CLOSE;
                }
                // A socket has one event and one set of what it tells: another wait's input is kept.
                if names.each().any(|sleeper| sleeper.input == at.fd) {
                    what |= ws::FD_READ;
                }
                here && event.give(at.fd, what as i32) && !ended
            })
            .count()
    }

    /// The ports the sockets are on now, `home` first, which the bell is of.
    fn ports<'a>(&self, home: &'a Port) -> [Option<&'a Port>; MOST_PORTS] {
        let mut ports = [None; MOST_PORTS];
        #[cfg(feature = "owner-ports")]
        for at in self.asked() {
            let Some(away) = super::find(at.fd).and_then(super::Slot::away_port) else {
                continue;
            };
            let new = !ports
                .iter()
                .flatten()
                .any(|port: &&Port| ptr::eq(*port, away));
            // Never full: one a socket at most, and one place more for the session's.
            if let Some(place) = ports.iter_mut().skip(1).find(|port| new && port.is_none()) {
                *place = Some(away);
            }
        }
        if let Some(first) = ports.first_mut() {
            *first = Some(home);
        }
        ports
    }
}

/// The instant `within_us` from now on the host's monotonic clock.
pub(crate) fn deadline(within_us: u64) -> u64 {
    wz_host_sync::monotonic_ns().saturating_add(within_us.saturating_mul(1_000))
}

/// Whether that instant came.
fn past(deadline_ns: u64) -> bool {
    wz_host_sync::monotonic_ns() >= deadline_ns
}

/// What a sleep ends on, and how many: `alarm`, and the event of each port it was given to a socket of
/// for one of `named`. An event given to none here may be set for another, or left so.
fn slept_on(alarm: &Alarm, named: &[Option<Named<'_>>]) -> ([HANDLE; MOST_PORTS + 2], u32) {
    let mut on: [HANDLE; MOST_PORTS + 2] = [ptr::null_mut(); MOST_PORTS + 2];
    let events = named
        .iter()
        .flatten()
        .filter(|named| named.given != 0)
        .filter_map(|named| named.port.rooms.event.as_ref())
        .map(|event| event.event.0);
    let mut count = 0u32;
    for (place, handle) in on.iter_mut().zip(alarm.handles().into_iter().chain(events)) {
        *place = handle;
        count += 1;
    }
    (on, count)
}

/// Sleep until `alarm`, set to `deadline_ns`, is due or rung, or the event of a port one of `named` is on
/// is set.
fn sleep(alarm: &Alarm, named: &[Option<Named<'_>>], deadline_ns: u64, set: bool) {
    let (on, count) = slept_on(alarm, named);
    let left_ms = if set {
        INFINITE
    } else {
        let left_ns = deadline_ns.saturating_sub(wz_host_sync::monotonic_ns());
        u32::try_from(left_ns.div_ceil(1_000_000)).unwrap_or(INFINITE - 1)
    };
    // SAFETY: `count` live handles at the front of `on`: the alarm is lent and the ports stand for as
    // long as this runs.
    unsafe { WaitForMultipleObjects(count, on.as_ptr(), 0, left_ms) };
}

impl Port {
    /// Name `sleeper` here, then give the port's event to the sockets of `asked` that are on this port:
    /// with the lock held a move of one of them takes ([`Self::ring_rooms`]), so none is given the event
    /// of a port it left. The event is cleared first, and looked at after where the wait went round before:
    /// it is signalled by then of a socket the system takes to have room. For a wait in the port's
    /// dequeue it is tied to the port before it is given, once while a tie stands.
    fn name<'a>(&'a self, sleeper: &'a Sleeper<'a>, asked: &Asked) -> Named<'a> {
        let mut names = self.rooms.names.lock();
        names.put(sleeper);
        let mut given = 0;
        let mut at_once = false;
        if let Some(event) = self.rooms.event.as_ref().filter(|_| asked.gives()) {
            let told = if sleeper.alarm.is_some() {
                names.clear(event, sleeper);
                true
            } else {
                if !names.tied {
                    names.clear(event, sleeper);
                    names.tied = event
                        .packet
                        .tie(&self.port, event.event.0, ROOMS_KEY, 1)
                        .is_some();
                }
                names.tied
            };
            if told {
                given = asked.give(event, self, &names);
                at_once = asked.again && event.is_set();
            }
        }
        names.hear(sleeper);
        drop(names);
        Named {
            port: self,
            sleeper,
            given,
            told: at_once,
        }
    }

    /// Take the bell's ring for `asked` where it waits for it, with no wait.
    fn heard(&self, asked: &mut Asked) {
        if asked.bell {
            asked.rung |= core::mem::take(&mut self.rooms.names.lock().rung);
        }
    }

    /// Wait until `deadline_ns` for what `asked` names, all of it: the wait of a send, which takes
    /// nothing off the port, so what arrives there is its reader's. This is the session's port, and
    /// `asked` may name sockets of its session on an owner's.
    // Out of line: every such wait is this one body.
    #[inline(never)]
    pub(crate) fn sleep_for(&self, asked: &mut Asked, deadline_ns: u64) {
        if past(deadline_ns) {
            self.heard(asked);
            asked.look();
            return;
        }
        let alarm = Alarm::of_this_thread();
        loop {
            let mut set = alarm.arm(deadline_ns);
            let sleepers: [Sleeper<'_>; MOST_PORTS] =
                core::array::from_fn(|_| Sleeper::new(Some(&alarm), asked));
            let mut named = [const { None }; MOST_PORTS];
            for ((place, sleeper), port) in named.iter_mut().zip(&sleepers).zip(asked.ports(self)) {
                *place = port.map(|port| port.name(sleeper, asked));
            }
            let told = named.iter().flatten().any(|named| named.told);
            if !told && !sleepers.iter().any(|sleeper| sleeper.rung.get()) {
                let given: usize = named.iter().flatten().map(|named| named.given).sum();
                let mut until = deadline_ns;
                if given < asked.count {
                    // One moved since its port was read, one whose peer ended its half, one the event
                    // is in doubt of, or one the system tells nothing of.
                    until = until.min(deadline(LOOK_US));
                    set = alarm.arm(until);
                }
                sleep(&alarm, &named, until, set);
            }
            drop(named);
            asked.rung |= sleepers.iter().any(|sleeper| sleeper.rung.get());
            if asked.look() || asked.rung {
                return;
            }
            asked.goes_round(told);
            if past(deadline_ns) {
                return;
            }
        }
    }

    /// Wait until `deadline_ns` for `found` to answer yes of what the port knows, or for what `asked`
    /// names: the wait of the port's reader, in its dequeue ([`Port::wait_until`]).
    // Out of line: every such wait is this one body.
    #[inline(never)]
    pub(crate) fn wait_beside(
        &self,
        asked: &mut Asked,
        deadline_ns: u64,
        found: &dyn Fn(&Ready) -> bool,
    ) {
        if (asked.count == 0 && !asked.bell) || past(deadline_ns) {
            self.wait_until(deadline_ns, found);
            self.heard(asked);
            asked.look();
            return;
        }
        loop {
            // Read before it is named: a packet taken off the port from here on ends the wait.
            let seen = self.with_state(|state| state.rooms);
            let sleeper = Sleeper::new(None, asked);
            let named = self.name(&sleeper, asked);
            if !named.told && !sleeper.rung.get() {
                let until = if named.given < asked.count {
                    deadline_ns.min(deadline(LOOK_US))
                } else {
                    deadline_ns
                };
                self.wait_until(until, &|state| state.rooms != seen || found(state));
            }
            // What the event tells of came as a packet; the rest is looked at.
            let told = named.told;
            let look =
                told || named.given < asked.count || self.with_state(|state| state.rooms != seen);
            drop(named);
            asked.rung |= sleeper.rung.get();
            if (look && asked.look()) || asked.rung || self.with_state(|state| found(state)) {
                return;
            }
            asked.goes_round(told);
            if past(deadline_ns) {
                return;
            }
        }
    }

    /// Have every wait named here look again: a socket left the port, whose room the port's event
    /// tells of no more.
    pub(super) fn ring_rooms(&self) {
        self.ring(&mut self.rooms.names.lock(), |_| true);
    }

    /// Ring the bell: one wait that names it takes the ring, whenever it comes.
    pub(super) fn ring_bell(&self) {
        let mut names = self.rooms.names.lock();
        names.rung = true;
        self.ring(&mut names, |sleeper| sleeper.bell);
    }

    fn ring(&self, names: &mut Names, told: impl Fn(&Sleeper<'_>) -> bool) {
        let mut packet = false;
        for sleeper in names.each().filter(|sleeper| told(sleeper)) {
            match sleeper.alarm {
                Some(alarm) => alarm.ring(),
                None => packet = true,
            }
        }
        if packet && !names.posted {
            names.posted = self.port.post(ROOMS_KEY);
        }
    }

    /// A packet of [`ROOMS_KEY`] was taken off the port, the event's or, where not `signalled`, one
    /// posted: with the port's lock held, whose waits look again.
    pub(super) fn rooms_taken(&self, state: &mut Ready, signalled: bool) {
        let mut names = self.rooms.names.lock();
        if signalled {
            names.tied = false;
        } else {
            names.posted = false;
        }
        drop(names);
        state.rooms = state.rooms.wrapping_add(1);
    }

    /// What a wait names the port's bell by.
    pub(crate) fn bell_id(&self) -> usize {
        ptr::from_ref(&self.rooms) as usize
    }
}

#[cfg(test)]
mod tests {
    use super::super::super::completion::dequeues;
    use super::super::super::poll_writable;
    use super::super::close;
    use super::super::tests::{bound_datagram_socket, held_datagram_socket, port_keeping};
    use super::super::{home_of, Posted, Shared};
    use super::*;
    use std::io::{Read as _, Write as _};
    use std::net::{TcpListener, TcpStream};
    use std::os::windows::io::AsRawSocket as _;
    use windows_sys::Win32::Foundation::WAIT_TIMEOUT;
    use wz_host_test_support::stall::until;

    /// A bound for a wait whose test says what ends it.
    const HOUR_US: u64 = 3_600_000_000;

    /// Whether `alarm` is due, which this look takes.
    fn due(alarm: &Alarm) -> bool {
        let on = alarm.handles();
        // SAFETY: the alarm's two handles, live while it is lent, and a wait of no time.
        unsafe { WaitForMultipleObjects(2, on.as_ptr(), 0, 0) != WAIT_TIMEOUT }
    }

    /// A wait for room on `socket`, or for the bell.
    fn asking(socket: Option<ws::SOCKET>, bell: bool) -> Asked {
        let mut asked = Asked::nothing();
        if let Some(socket) = socket {
            assert!(asked.room(socket), "a place for one");
        }
        if bell {
            asked.bell();
        }
        asked
    }

    /// A send that names itself beside another clears the signal the other sleeps on, and the other
    /// looks again: its alarm is due. The socket has room, so the system signals the event anew once
    /// it is given. CONTROL: the first send's naming signals the event and rings nobody. Turned red
    /// by a clear that rings no other, or by an event given to its socket once and not at each wait.
    #[test]
    fn a_send_that_clears_the_event_has_the_others_look_again() {
        let (port, posted, socket) = held_datagram_socket();
        let event = port.rooms.event.as_ref().expect("a test build has it");
        let (one, other) = (Alarm::of_this_thread(), Alarm::of_this_thread());
        let far = deadline(HOUR_US);
        assert!(one.arm(far) && other.arm(far), "the timers are set");
        let asked = asking(Some(socket), false);
        let first = Sleeper::new(Some(&one), &asked);
        let named = port.name(&first, &asked);
        assert_eq!(named.given, 1, "CONTROL: the socket is given the event");
        assert!(event.is_set(), "CONTROL: it has room");
        assert!(!due(&one), "CONTROL: nobody rang");
        let second = Sleeper::new(Some(&other), &asked);
        let beside = port.name(&second, &asked);
        assert!(due(&one), "the signal it slept on was cleared");
        assert!(!due(&other), "the one that cleared looks after");
        assert!(event.is_set(), "given anew, signalled anew");
        drop(named);
        drop(beside);
        assert!(port.rooms.names.lock().first.is_null(), "both gone");
        assert!(posted.end());
        close(socket);
    }

    /// Room ends a send's wait beside the port, which takes nothing off it, and the reader's wait in
    /// the port's dequeue, told through the port. Turned red by a send's wait that dequeues, or by a
    /// reader whose event is not tied to its port.
    #[test]
    fn room_ends_a_sends_wait_beside_the_port_and_the_readers_in_its_dequeue() {
        let (port, posted, socket) = held_datagram_socket();
        let before = dequeues();
        let mut asked = asking(Some(socket), false);
        port.sleep_for(&mut asked, deadline(HOUR_US));
        assert_eq!(asked.found(socket), Some(true), "told of room");
        assert_eq!(dequeues(), before, "nothing taken off the port");
        let mut asked = asking(Some(socket), false);
        port.wait_beside(&mut asked, deadline(HOUR_US), &|_| false);
        assert_eq!(
            asked.found(socket),
            Some(true),
            "the reader is told as well"
        );
        assert!(dequeues() > before, "through the port");
        assert!(posted.end());
        close(socket);
    }

    /// A stream whose far end reads nothing, and the far end.
    fn stream() -> (TcpStream, TcpStream, ws::SOCKET) {
        let listener = TcpListener::bind("127.0.0.1:0").expect("a listener");
        let near = TcpStream::connect(listener.local_addr().expect("its address"));
        let near = near.expect("a connection");
        near.set_nonblocking(true).expect("no write waits");
        let (far, _) = listener.accept().expect("the far end");
        let socket = near.as_raw_socket() as ws::SOCKET;
        (near, far, socket)
    }

    /// A stream filled by writes none of which was refused is told to have room each time it is given the
    /// event. A wait for its room, a send's or the reader's, whether the far end goes on or ended its
    /// half, goes round for that once: it gives the event to the stream no more, looks at it each
    /// millisecond, and ends once the far end read. CONTROL: a stream that refused a write is given the
    /// event each time. Turned red, as a hang, by a wait that takes the event for the truth, which never
    /// doubts it.
    #[test]
    fn a_full_stream_that_refused_no_write_is_looked_at_and_given_the_event_no_more() {
        /// A wait for what it is handed on this port until this instant.
        type Wait = fn(&Port, &mut Asked, u64);
        let waits: [Wait; 2] = [
            |port, asked, until| port.sleep_for(asked, until),
            |port, asked, until| port.wait_beside(asked, until, &|_| false),
        ];
        for (ended, wait) in [false, true]
            .into_iter()
            .flat_map(|ended| waits.map(|wait| (ended, wait)))
        {
            let (mut near, mut far, socket) = stream();
            let posted = Posted::stream(socket);
            let port = port_keeping(4);
            assert!(port.hold(socket), "the port holds the stream");
            if ended {
                far.shutdown(std::net::Shutdown::Write)
                    .expect("its half ended");
            }
            let mut sent = 0;
            let mut asked = asking(Some(socket), false);
            // The stacks move bytes on for a while after the stream was full.
            until("a wait in doubt of the event", || {
                while poll_writable(socket, 0) {
                    sent += near.write(&[0; 1000]).expect("it looked open");
                }
                wait(&port, &mut asked, deadline(1_000));
                asked.doubted != 0
            });
            let alarm = Alarm::of_this_thread();
            let sleeper = Sleeper::new(Some(&alarm), &asked);
            let named = port.name(&sleeper, &asked);
            assert_eq!((named.given, named.told), (0, false), "given it no more");
            let named = [Some(named)];
            assert_eq!(
                slept_on(&alarm, &named).1,
                2,
                "the alarm alone ends its sleep, the event left set or not"
            );
            drop(named);
            drop(alarm);
            far.read_exact(&mut std::vec![0; sent]).expect("the bytes");
            wait(&port, &mut asked, deadline(HOUR_US));
            assert_eq!(asked.found(socket), Some(true), "read, so there is room");

            until("CONTROL: a full stream the event tells nothing of", || {
                while near.write(&[0; 65_536]).is_ok() {}
                let mut asked = asking(Some(socket), false);
                wait(&port, &mut asked, deadline(1_000));
                asked.found(socket) == Some(false) && asked.doubted == 0
            });
            assert!(posted.end(), "nothing stands");
        }
    }

    /// The bell's ring is kept for a wait that comes after it, taken by one wait and by no second,
    /// whichever way the wait sleeps. Turned red by a ring only the waits under way hear, or by one
    /// two waits take.
    #[test]
    fn the_bells_ring_is_taken_by_one_wait_of_either_kind() {
        let port = port_keeping(1);
        let sends = |within_us| {
            let mut asked = asking(None, true);
            port.sleep_for(&mut asked, deadline(within_us));
            asked.heard()
        };
        let reads = |within_us| {
            let mut asked = asking(None, true);
            port.wait_beside(&mut asked, deadline(within_us), &|_| false);
            asked.heard()
        };
        assert!(!sends(0) && !reads(0), "CONTROL: not rung");
        port.ring_bell();
        assert!(sends(HOUR_US), "a send hears it");
        assert!(!sends(0) && !reads(0), "and took it");
        port.ring_bell();
        assert!(reads(HOUR_US), "the reader hears it");
        assert!(!sends(0) && !reads(0), "and took it");
    }

    /// The rings that have every wait look again make each named send's alarm due and queue the
    /// reader one packet, however many they are. Turned red by a ring that leaves a kind of wait out,
    /// or queues a packet a ring.
    #[test]
    fn a_ring_for_all_reaches_the_sends_and_queues_the_reader_one_packet() {
        let port = port_keeping(1);
        let alarm = Alarm::of_this_thread();
        assert!(alarm.arm(deadline(HOUR_US)), "the timer is set");
        let asked = asking(None, false);
        let send = Sleeper::new(Some(&alarm), &asked);
        let reader = Sleeper::new(None, &asked);
        let named = [port.name(&send, &asked), port.name(&reader, &asked)];
        let seen = port.with_state(|state| state.rooms);
        port.ring_rooms();
        port.ring_rooms();
        assert!(due(&alarm), "the send looks again");
        port.wait_for(HOUR_US, |state| state.rooms != seen);
        // What a second packet would add.
        port.wait_for(0, |_| false);
        assert_eq!(
            port.with_state(|state| state.rooms),
            seen.wrapping_add(1),
            "one packet"
        );
        drop(named);
    }

    /// A wait for a socket's room gives back the count of the session's port it took: at the end of its
    /// time and at the room; and none is waited for where no port holds the socket. CONTROL: the waits
    /// and the socket hold the port before. Turned red by a way out that keeps the count.
    #[test]
    fn a_wait_for_room_gives_its_count_of_the_port_back() {
        let (port, posted, socket) = held_datagram_socket();
        let holders = || Shared::holders(&port.0);
        assert_eq!(holders(), 2, "CONTROL: the waits, the socket");
        let (outside, _) = bound_datagram_socket();
        assert_eq!(
            Posted::wait_stack(outside, ws::POLLWRNORM, false, HOUR_US),
            None,
            "no port holds it"
        );
        close(outside);
        assert_eq!(
            Posted::wait_stack(socket, ws::POLLRDNORM, true, 1),
            Some(0),
            "nothing came"
        );
        assert_eq!(holders(), 2, "given back at the time");
        let told = Posted::wait_stack(socket, ws::POLLWRNORM, false, HOUR_US);
        assert_eq!(told, Some(ws::POLLWRNORM), "room");
        assert_eq!(holders(), 2, "given back at the room");
        assert!(posted.end(), "nothing stands");
        close(socket);
        assert_eq!(holders(), 1, "the waits alone");
    }

    /// A wait for a socket's room holds the port it sleeps beside past the socket's end, which has every
    /// wait look again, and past its session's close. Turned red by a wait that reads the port through
    /// the slot and takes no count of it, by an end that gives back more than the socket's own, or by
    /// one that leaves the waits asleep.
    #[test]
    fn a_wait_for_room_holds_the_port_past_the_sockets_end_and_is_rung_by_it() {
        let (port, posted, socket) = held_datagram_socket();
        let held = home_of(socket).expect("a port holds it");
        assert_eq!(
            Shared::holders(&port.0),
            3,
            "the waits, the socket and the wait for room"
        );
        let alarm = Alarm::of_this_thread();
        assert!(alarm.arm(deadline(HOUR_US)), "the timer is set");
        let asked = asking(Some(socket), false);
        let sleeper = Sleeper::new(Some(&alarm), &asked);
        let named = held.name(&sleeper, &asked);
        assert!(posted.end(), "nothing stands");
        assert!(due(&alarm), "the end rang it");
        assert_eq!(Shared::holders(&port.0), 2, "the socket's given back");
        assert!(home_of(socket).is_none(), "found by its value no more");
        close(socket);
        drop(port);
        assert_eq!(Shared::holders(&held.0), 1, "the wait for room alone");
        drop(named);
    }

    /// A socket moved to an owner's port rings the sends that sleep on its room on the port it leaves,
    /// and a send of its session's is then told by the owner's port. Turned red by a move that leaves
    /// them asleep on an event the socket signals no more, or by a send that waits on its session's
    /// port alone.
    #[cfg(feature = "owner-ports")]
    #[test]
    fn a_move_rings_the_sends_of_the_port_left_and_they_wait_on_the_new_one() {
        use super::super::tests::session_with_a_set;
        use wz_runtime_coop::session_drive::{ReadySet, WaitOn};
        let (port, posted, socket, _bound, set) = session_with_a_set();
        let alarm = Alarm::of_this_thread();
        assert!(alarm.arm(deadline(HOUR_US)), "the timer is set");
        let mut asked = asking(Some(socket), false);
        let sleeper = Sleeper::new(Some(&alarm), &asked);
        let named = port.name(&sleeper, &asked);
        assert!(!due(&alarm), "CONTROL: nobody rang");
        assert!(
            set.hold(WaitOn::Socket(socket), 5, false),
            "the set holds it"
        );
        assert!(due(&alarm), "the move rang it");
        drop(named);
        let ports = asked.ports(&port);
        assert_eq!(
            ports.iter().flatten().count(),
            2,
            "the session's and the owner's"
        );
        let named = port.name(&sleeper, &asked);
        assert_eq!(named.given, 0, "its session's port tells of it no more");
        drop(named);
        port.sleep_for(&mut asked, deadline(HOUR_US));
        assert_eq!(asked.found(socket), Some(true), "told by the owner's port");
        set.let_go(WaitOn::Socket(socket));
        assert!(posted.end());
        close(socket);
    }
}
