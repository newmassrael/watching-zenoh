// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The read task's wait over a session's links and ports: what a read waits for before it steps
//! the session ([`IdleWait`], gathered by [`LinkSupervisor::idle_wait`] in the reader's
//! [`WaitRoom`]) and what it tells the links and ports the wait found ([`LinkSupervisor::seen`]).
//!
//! A module of its own so the size ledger reads it as the read task's work (the `tasks` job of
//! `deploy/size_ledger.json`), as zenoh-pico's read task waits over its peers' sockets
//! (`vendor/zenoh-pico/src/transport/unicast/read.c` @
//! `static z_result_t _z_unicast_wait_peer_event(`), while the rest of the supervisor, the
//! session's set of links, ports and dials, is the unicast transport's.

// The wait reads the supervisor's own state (its ports, the moves it counts), which is private to
// the faces module and its children.
use super::*;

/// Put `wait` in `waits` within the room reserved for it, or say there was none: the buffer is
/// never grown, so a read after the open allocates nothing.
fn put_wait(waits: &mut Vec<LinkWait>, wait: LinkWait) -> bool {
    let len = waits.len();
    let Some(row) = waits.spare_capacity_mut().first_mut() else {
        return false;
    };
    row.write(wait);
    // SAFETY: the row past the last one was written just above, and lies within the capacity.
    // A spare row exists, so `len` is below the capacity and one more does not overflow.
    unsafe { waits.set_len(len.saturating_add(1)) };
    true
}

/// The rows of a session's face table a read's wait passes over ([`LinkSupervisor::idle_wait`]):
/// each lent to a step of its face under way on another thread, which gives the row back once its
/// step is done. A wait on such a face's input, or a look at what its link holds, finds what that
/// step is reading, and ends at once for nothing the waiting thread may read. A session with one
/// reader lends none ([`NoRowsLent`]), and its wait reads no word.
pub trait RowsLent: Copy {
    /// Whether no row is lent.
    fn none(self) -> bool;

    /// Whether the row `at` is lent.
    fn holds(self, at: usize) -> bool;
}

/// No row lent: the wait of a session with one reader.
#[derive(Clone, Copy, Debug, Default)]
pub struct NoRowsLent;

impl RowsLent for NoRowsLent {
    #[inline(always)]
    fn none(self) -> bool {
        true
    }

    #[inline(always)]
    fn holds(self, _at: usize) -> bool {
        false
    }
}

/// The faces a read's wait is gathered over ([`LinkSupervisor::idle_wait`]): the session's table of
/// faces, each face whose row is lent to a step on another thread ([`RowsLent`]) passed over.
pub struct WaitedFaces<'a, P, R> {
    table: &'a P,
    lent: R,
}

impl<'a, P> WaitedFaces<'a, P, NoRowsLent> {
    /// Every face of `table`: the wait of a session with one reader.
    pub fn every(table: &'a P) -> Self {
        Self {
            table,
            lent: NoRowsLent,
        }
    }
}

impl<'a, P, R: RowsLent> WaitedFaces<'a, P, R> {
    /// The faces of `table` whose rows `lent` does not hold.
    pub fn beside(table: &'a P, lent: R) -> Self {
        Self { table, lent }
    }
}

/// The rows lent as bits of words, the row `at` the bit `at % 64` of the word `at / 64`: a row
/// past the words is not lent.
#[derive(Clone, Copy, Debug)]
pub struct LentRows<'a>(&'a [u64]);

impl<'a> LentRows<'a> {
    /// The rows whose bits `words` holds.
    pub const fn of(words: &'a [u64]) -> Self {
        Self(words)
    }
}

impl RowsLent for LentRows<'_> {
    #[inline]
    fn none(self) -> bool {
        self.0.iter().all(|word| *word == 0)
    }

    #[inline]
    fn holds(self, at: usize) -> bool {
        self.0
            .get(at / 64)
            .is_some_and(|word| (*word >> (at % 64)) & 1 != 0)
    }
}

/// What a read waits for before it steps the session, with nothing of the session held.
pub enum IdleWait {
    /// Nothing: a link holds input already, or the wait is bounded at nothing and no link or port
    /// gives one to look at.
    None,
    /// The next input of any of these links, or the next connection on any of these ports, or
    /// room on a link that asks for it as well, or a wake of their stack's waited on beside them,
    /// for at most `us` microseconds.
    Input {
        /// The links, ports and wakes waited on, kept whole across the wait, which moves those it
        /// found ready to the front.
        on: Vec<LinkWait>,
        /// The longest the wait takes, in microseconds of the session's clock, converted only by
        /// the stack that waits ([`LinkWaits::wait`]); `0` is a look that waits for nothing.
        us: u64,
        /// How many of `on`, from its first, the wait found ready ([`IdleWait::found`]): every
        /// entry until the wait is made, as a look that waited for nothing reads every one.
        found: usize,
    },
    /// Nothing to wait on: the next dial, or the next look at a port that gives no wait, for at
    /// most this many microseconds.
    Sleep(u64),
}

impl IdleWait {
    /// A wait on `on` for at most `us` microseconds, not made yet: every entry counts as found
    /// until it is.
    pub fn on(on: Vec<LinkWait>, us: u64) -> Self {
        let found = on.len();
        IdleWait::Input { on, us, found }
    }

    /// The entries the wait found ready (its `found`): every entry of a wait not
    /// made yet, none of one on no entry.
    pub fn found(&self) -> &[LinkWait] {
        match self {
            IdleWait::Input { on, found, .. } => on.get(..*found).unwrap_or(on),
            _ => &[],
        }
    }

    /// Wait on the links and ports with `waits`, the waits of their stack
    /// ([`SessionLinks::waits`]), sleeping with `sleep` (microseconds) where there is nothing to
    /// wait on. The wait keeps the buffer it was made in whole, for the reader to tell what it
    /// found ([`LinkSupervisor::seen`]) and put back ([`WaitRoom::put_back`]) or wait on again: in a build with ports or
    /// groups, naming the entries the stack found ready ([`LinkWaits::wait_ready`],
    /// [`Self::found`]), which only such a build reads; in one without, every entry. Out of line:
    /// a session's open and each of its reads wait.
    #[inline(never)]
    pub fn wait(&mut self, waits: &impl LinkWaits, sleep: impl FnOnce(u64)) {
        match self {
            IdleWait::None => {}
            IdleWait::Input { on, us, found } => {
                #[cfg(any(feature = "listen", feature = "group"))]
                {
                    *found = waits.wait_ready(on, *us).min(on.len());
                }
                #[cfg(not(any(feature = "listen", feature = "group")))]
                {
                    waits.wait(on, *us);
                    *found = on.len();
                }
            }
            IdleWait::Sleep(us) => sleep(*us),
        }
    }
}

/// The one buffer a read's waits are gathered in, reserved apart from the supervisor and held by
/// the session's one reader, which hands it to each wait it gathers ([`LinkSupervisor::idle_wait`])
/// and takes it back once it has told what the wait found ([`Self::put_back`]). A session's open
/// reserves it before its first link opens, so a heap that refuses it refuses the open.
pub struct WaitRoom {
    /// The buffer, empty; `None` while a wait gathered in it is out. The faces module's tests
    /// read it to say a read's wait gave it back.
    pub(super) waits: Option<Vec<LinkWait>>,
}

impl WaitRoom {
    /// A room for `waits` waits a read makes at once, reserved now; `None` when the heap refuses
    /// it.
    pub fn reserved(waits: usize) -> Option<Self> {
        let layout = core::alloc::Layout::array::<LinkWait>(waits).ok()?;
        // A block of the heap's one entry (`wz_heap`): reserving in a list links that list's own
        // growth, which a buffer of a known count never runs.
        let room = if layout.size() == 0 {
            Vec::new()
        } else {
            let at = wz_heap::take_block(layout, false)?;
            // SAFETY: the block is the global allocator's, of the layout of `waits` rows, and the
            // list, which gives it back by that layout, holds none of them yet.
            unsafe { Vec::from_raw_parts(at.cast().as_ptr(), 0, waits) }
        };
        Some(Self { waits: Some(room) })
    }

    /// Take back the buffer `wait` was gathered in, emptied, so the next wait gathers into it what
    /// it waits on then and nothing this one waited on. A wait that took no buffer (none, a
    /// sleep) leaves the room as it is.
    #[inline]
    pub fn put_back(&mut self, wait: IdleWait) {
        if let IdleWait::Input { mut on, .. } = wait {
            on.clear();
            self.waits = Some(on);
        }
    }

    /// Whether the buffer is in the room, no wait gathered in it out.
    pub fn holds_buffer(&self) -> bool {
        self.waits.is_some()
    }
}

impl<
        L: SessionLinks<N>,
        F: FaceRecord<N, Pump = L::Pump, Dial = L::Dial>,
        N: CountKind,
        S: SeqsGrow,
    > LinkSupervisor<L, F, N, S>
{
    /// What a read waits for, for at most `most_us` microseconds of the session's clock, the
    /// unit every bound it is read off is in: the input of every link that
    /// holds none already and gives a wait, a connection on every port that gives one, and
    /// `others` after them; no wait at all when a link holds input. A link that owes its stack the
    /// rest of a frame is waited on for room as well. A link that waits in its own loop, or a port
    /// that gives no wait, bounds the wait at a look. A face's next look (a dial under way or
    /// waiting at its next look, a handshake at its deadline) bounds no wait of its own: the look
    /// that answered it armed it in the face's row, whose due the caller reads `most_us` off, so
    /// the wait reads no life. A dial whose stack gives word of its answer is waited on for that
    /// word ([`PendingDial::answer_wait`]), which a clock the program moves would otherwise leave
    /// unread for as long as the clock stands. A read with time left waits for it even where the
    /// links and ports give nothing to wait for (a peer whose last link went), as zenoh-pico's read
    /// task sleeps where its list of peers is empty: a read that made no wait would be made again
    /// at once by the read task. `beside`, a wake of the stack's (the program's word that the
    /// session's clock moved on, and the read task's stop), ends whatever wait the read makes, a
    /// sleep among them. Bounded at nothing, the wait is a look of no time
    /// at the same entries, made all the same: what it finds ready is told to the links and ports
    /// as any wait's is ([`Self::seen`]). The wait is gathered in `room`, the reader's buffer,
    /// which a wait on entries keeps until the reader puts it back ([`WaitRoom::put_back`]); one
    /// on none leaves it there. A face of `faces` whose row is lent is passed over: its input, what
    /// its link holds and its time are the step's that holds it.
    #[allow(clippy::too_many_arguments)]
    pub fn idle_wait<P: FacePlaces<F, N, Dial = L::Dial>, R: RowsLent>(
        &mut self,
        room: &mut WaitRoom,
        faces: WaitedFaces<'_, P, R>,
        most_us: u64,
        others: impl IntoIterator<Item = LinkWait>,
        beside: Option<LinkWait>,
    ) -> IdleWait {
        // The room is the one reader's, which puts each wait gathered in it back before it
        // gathers the next: a buffer out here is a wait a read never put back, and the read looks
        // again after a tick rather than gather into a buffer of the heap.
        let Some(mut waits) = room.waits.take() else {
            debug_assert!(false, "a wait gathered in the room was not put back");
            return if most_us > 0 {
                IdleWait::Sleep(most_us.min(LOOK_US))
            } else {
                IdleWait::None
            };
        };
        debug_assert!(waits.is_empty(), "the room's buffer came back emptied");
        let mut holds = false;
        // A wait past the room the open reserved is not made: the read looks again at once rather
        // than grow the buffer after the open.
        let mut look_again = false;
        let mut own_loop = false;
        // A stack's own timer is the one time the wait reads off a link or port: no row holds it.
        #[cfg(all(
            any(feature = "quic", all(feature = "dtls", feature = "udp-listen")),
            not(feature = "session-slot")
        ))]
        let mut stack_left_us: Option<u64> = None;
        let WaitedFaces { table, lent } = faces;
        for (at, place) in table.placed() {
            if lent.holds(at) {
                continue;
            }
            // A face waiting, dialling or standing by brings no input of its own: its row's due,
            // which bounds `most_us`, is what wakes the read for it.
            if let Some(wire) = place.face.link().wire() {
                match wire.look() {
                    WireLook::HoldsInput => holds = true,
                    // Its input waits in the stack until another link gives a receive buffer
                    // back, which that link's own input wakes the read for.
                    WireLook::WaitsForBuffer => {}
                    // A link that owes its stack a write, or its reader answers it had no room
                    // for, is waited on for its room as well as its input: its read goes on, so
                    // its peer's stream drains and the peer finds room for what it owes in turn.
                    look => match wire.input_wait() {
                        Some(on) => {
                            // A link whose stack has a timer of its own is stepped when it falls
                            // due, whatever its input. One due now is read as a link that holds
                            // input: a call over another user of the same socket (its listener, a
                            // keep-alive's write) may have taken its input off the port into the
                            // stack, where no wait on the port finds it, so a look of no time on
                            // the port would leave it unread. quinn, at the version upstream's
                            // lock pins (0.11.12), wakes a blocked reader so, on the stream's
                            // `Readable` event whichever task drove the connection
                            // (`src/connection.rs`, `wake_stream(id, &mut self.blocked_readers)`).
                            #[cfg(all(feature = "quic", not(feature = "session-slot")))]
                            if let Some(left_ms) = wire.step_due_ms() {
                                holds |= left_ms == 0;
                                let left_us = left_ms.saturating_mul(1_000);
                                stack_left_us =
                                    Some(stack_left_us.map_or(left_us, |held| held.min(left_us)));
                            }
                            // A link whose reader stopped reading it is woken by its room alone:
                            // the input it holds stays unread until the room lets the reader
                            // send what it owes, and a wait on that input would end at once.
                            let wait = match look {
                                WireLook::StoppedForRoom => LinkWait::room(on),
                                WireLook::OwesWrite | WireLook::WaitsForRoom => {
                                    LinkWait::input_or_room(on)
                                }
                                _ => LinkWait::input(on),
                            };
                            look_again |= !put_wait(&mut waits, wait);
                        }
                        None => own_loop = true,
                    },
                }
            } else if let Some(on) = place
                .dials
                .as_ref()
                .filter(|_| self.dials_name_answers())
                .and_then(|dial| dial.pending.answer_wait())
            {
                // A dial whose stack gives word of its answer is waited on for it, beside its
                // paced look: the word ends the wait, and the face's life is looked at once the
                // wait is told (`Self::dials_answered`).
                look_again |= !put_wait(&mut waits, LinkWait::room(on));
            }
            // A dial that wakes its owner itself is waited on for the input its handshake reads,
            // and bounds the wait at its timer: its face's life looks at it at neither on its own
            // (`LinkInput::DialAwaiting`), so the wait is told which dial woke it
            // (`Self::dials_answered`).
            #[cfg(all(
                feature = "dtls",
                feature = "udp-listen",
                not(feature = "session-slot")
            ))]
            if let Some(dial) = place.dials.as_ref().filter(|_| self.dials_name_answers()) {
                if let Some(left_ms) = dial.pending.step_due_ms() {
                    let left_us = left_ms.saturating_mul(1_000);
                    stack_left_us = Some(stack_left_us.map_or(left_us, |held| held.min(left_us)));
                }
                if let Some(on) = dial.pending.input_wait() {
                    look_again |= !put_wait(&mut waits, LinkWait::input(on));
                }
            }
        }
        if holds {
            waits.clear();
            room.waits = Some(waits);
            return IdleWait::None;
        }
        // Asked at each wait: a listener whose own work is under way (a WebSocket handshake) or
        // that takes no connection now gives no wait on its port until that changes. Held ports
        // give none either, nor a look again: what waits on them is taken once they are let go.
        // A port asked when ready that gives no wait sleeps where the session's wake is waited on
        // beside the links and the port was given it: its own work wakes the read.
        #[cfg(all(feature = "listen", any(feature = "quic", feature = "serial")))]
        let wakes_ports = self.port_waker.is_some() && beside.is_some();
        // The change of the ports ends with the walk, so their readings are written once, here.
        #[cfg(feature = "listen")]
        {
            let mut ports = self.ports.edit();
            let held = ports.held();
            for listening in ports.rows().iter_mut().filter_map(PortRow::held_mut) {
                // A port refused holds no listener and gives nothing to wait on: its time to be
                // listened on again is the session's due.
                let Some(listener) = listening.listener.as_ref() else {
                    continue;
                };
                // A held port that listens gives no wait either; one whose open is under way is
                // still waited on, as its open takes no connection.
                if held && matches!(listening.state, PortState::Listening) {
                    continue;
                }
                // A port whose stack has a timer of its own is asked when it falls due, whatever its
                // input.
                #[cfg(all(
                    any(
                        feature = "quic",
                        all(feature = "dtls", feature = "udp-listen", feature = "listen")
                    ),
                    not(feature = "session-slot")
                ))]
                if let Some(left_ms) = listener.step_due_ms() {
                    let left_us = left_ms.saturating_mul(1_000);
                    stack_left_us = Some(stack_left_us.map_or(left_us, |held| held.min(left_us)));
                }
                let on = listener.input_wait();
                // A port whose own work waits for room on what it names is waited on for that too.
                #[cfg(feature = "secure-stream")]
                let room = listener.waits_for_room();
                #[cfg(not(feature = "secure-stream"))]
                let room = false;
                let was = listening.on;
                // A port that names no wait is asked how it stands only where it may sleep.
                #[cfg(any(feature = "quic", feature = "serial"))]
                let woke = {
                    let was_asleep = listening.asleep();
                    let asked = (on.is_some() || wakes_ports) && listener.asked_when_ready();
                    listening.on = on.filter(|_| asked);
                    listening.sleep(on.is_none() && asked && wakes_ports);
                    was_asleep && !listening.asleep()
                };
                // A build with no port that sleeps asks a port only where it names a wait.
                #[cfg(not(any(feature = "quic", feature = "serial")))]
                let woke = {
                    listening.on = on.filter(|_| listener.asked_when_ready());
                    false
                };
                if (listening.on.is_none() && was.is_some()) || woke {
                    self.moves = self.moves.wrapping_add(1);
                }
                match on {
                    Some(on) => {
                        let wait = if room {
                            LinkWait::input_or_room(on)
                        } else {
                            LinkWait::input(on)
                        };
                        if !put_wait(&mut waits, wait) {
                            // No wait can find a port ready that the read has no room to wait on:
                            // it is asked at every look until a read has room for it.
                            if listening.on.take().is_some() {
                                self.moves = self.moves.wrapping_add(1);
                            }
                            look_again = true;
                        }
                    }
                    // A sleeping port's wake, waited on beside the links, ends the wait for it.
                    None if listening.asleep() => {}
                    None => look_again = true,
                }
            }
        }
        for other in others {
            look_again |= !put_wait(&mut waits, other);
        }
        #[cfg(all(
            any(feature = "quic", all(feature = "dtls", feature = "udp-listen")),
            not(feature = "session-slot")
        ))]
        let most_us = stack_left_us.map_or(most_us, |left| left.min(most_us));
        let us = if most_us > 0 {
            // A link that waits in its own loop, or a port that gives no wait or that the room
            // has no place for, is looked at again after a look.
            Some(if own_loop || look_again {
                most_us.min(LOOK_US)
            } else {
                most_us
            })
        } else {
            // Bounded at nothing, a look of no time: a step that reads only what a wait found
            // ready reads the links and ports it finds so. With nothing to look at, no wait.
            (!waits.is_empty()).then_some(0)
        };
        // A sleep a wake beside it ends is a wait on the wake.
        if let (Some(_), Some(wake)) = (us, beside) {
            // Refused, the wait still ends at its bound, which is no longer than the sleep.
            put_wait(&mut waits, wake);
        }
        match us {
            Some(us) if !waits.is_empty() => IdleWait::on(waits, us),
            // A wait that takes no buffer leaves it in the room.
            us => {
                waits.clear();
                room.waits = Some(waits);
                us.map_or(IdleWait::None, IdleWait::Sleep)
            }
        }
    }

    /// Tell what `wait` found ([`IdleWait::found`]), the buffer left with it: mark each port it
    /// found ready, and tell each link its owner waits on whether it found input in its stack
    /// (`FaceSession::input_seen`, with `listen` or `group`): what the reader tells under the
    /// session's lock after each wait it gathered, before it puts the buffer back
    /// ([`WaitRoom::put_back`]); telling it again tells the same. Out of line: the open's steps and
    /// each read tell their wait.
    #[inline(never)]
    pub fn seen<P: FacePlaces<F, N>>(&mut self, faces: &P, wait: &IdleWait) {
        // A read that made no wait on its links (none to wait on, a sleep) found nothing of them
        // and tells them nothing: what a link was last told stands.
        #[cfg(any(feature = "listen", feature = "group"))]
        if !matches!(wait, IdleWait::Input { .. }) {
            return;
        }
        #[cfg(any(feature = "listen", feature = "group"))]
        let found = wait.found();
        // A link the wait did not look at (one that held input, or waited for a buffer) is told it
        // found nothing all the same: what it holds is read whatever it is told, and the next wait
        // or move reads its stack.
        #[cfg(any(feature = "listen", feature = "group"))]
        for wire in faces
            .placed()
            .filter_map(|(_, place)| place.face.link().wire())
        {
            if let Some(port) = wire.input_wait() {
                wire.input_seen(found.iter().any(|ready| ready.on == port));
            }
        }
        #[cfg(not(any(feature = "listen", feature = "group")))]
        let _ = faces;
        #[cfg(feature = "listen")]
        for listening in self
            .ports
            .edit()
            .rows()
            .iter_mut()
            .filter_map(PortRow::held_mut)
        {
            if listening
                .on
                .is_some_and(|port| found.iter().any(|ready| ready.on == port))
            {
                listening.ready = true;
                self.moves = self.moves.wrapping_add(1);
            }
        }
        #[cfg(not(any(feature = "listen", feature = "group")))]
        let _ = wait;
    }

    /// Whether the session's dials may name their answers to a wait
    /// ([`PendingDial::NAMES_ANSWER`]): known when compiled, so a stack whose dials never do
    /// builds neither the entry nor the look for one.
    #[inline(always)]
    pub fn dials_name_answers(&self) -> bool {
        <L::Dial as PendingDial<L::Pump, N>>::NAMES_ANSWER
    }

    /// The places of `faces` whose dial under way named an answer `wait` found ready
    /// ([`PendingDial::answer_wait`]), or, for a dial that wakes its owner itself, the input of
    /// its handshake `wait` found ready or its timer fallen due: the faces whose life the reader
    /// looks at now, not at its dial's pace, which a clock the program moves need not reach while
    /// the dial's word waits.
    pub fn dials_answered<'a, P: FacePlaces<F, N, Dial = L::Dial>>(
        &self,
        faces: &'a P,
        wait: &'a IdleWait,
    ) -> impl Iterator<Item = usize> + 'a
    where
        F: 'a,
        L::Dial: 'a,
    {
        let found = wait.found();
        faces.placed().filter_map(move |(at, place)| {
            // A dial that wakes its owner itself, by its handshake's input or its timer fallen due.
            #[cfg(all(
                feature = "dtls",
                feature = "udp-listen",
                not(feature = "session-slot")
            ))]
            if place.dials.as_ref().is_some_and(|dial| {
                dial.pending.step_due_ms() == Some(0)
                    || dial
                        .pending
                        .input_wait()
                        .is_some_and(|on| found.iter().any(|ready| ready.on == on))
            }) {
                return Some(at);
            }
            let on = place
                .dials
                .as_ref()
                .and_then(|dial| dial.pending.answer_wait())?;
            found.iter().any(|ready| ready.on == on).then_some(at)
        })
    }

    /// The session's links moved: each link its owner waits on reads its stack at its next step,
    /// whatever a wait found there before. A run of steps that makes no wait (a group's burst,
    /// what a link took in one receive) passes over a stack that gave nothing until the move
    /// that ends it, so no link waits longer than a move for its input to be read.
    #[cfg(any(feature = "listen", feature = "group"))]
    pub fn links_moved<P: FacePlaces<F, N>>(&self, faces: &P) {
        for wire in faces
            .placed()
            .filter_map(|(_, place)| place.face.link().wire())
        {
            if wire.input_wait().is_some() {
                wire.input_seen(true);
            }
        }
    }
}
