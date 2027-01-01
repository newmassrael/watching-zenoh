// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The walk of a face's read: what the face's receive reads of its link handed to the session
//! through the session's sink ([`EventSink`]), under the face's own read slot and with no session lock,
//! each record handed before the next is read.
//!
//! The walk is the one body of a face's read step whatever drives the read: the run of units the
//! link holds, read on from its stack to the run's bound, with the session's bookkeeping after its first unit where the
//! face's time came, so the lease is judged after what the peer sent last, or where that unit
//! completed the link's handshake, and the bookkeeping where the run took none, which tells the
//! session of a link that is gone. The receive itself
//! ([`FaceRx`]) is the face's: the walk names none of its types, so the hand is the only way the
//! read reaches the session.

#[cfg(feature = "session-unicast")]
use crate::drive::LentDatagram;
use crate::driver_loop::EventSink;
use core::hint::cold_path;

/// What a walk of what a face's link holds is handed. A datagram its owner read and hands the
/// walk is walked apart ([`FaceRead::walk_handed`]), by a receive that can walk one
/// ([`HandedRx`]).
#[derive(Clone, Copy)]
pub enum ReadInput {
    /// Go on in what the face's link holds: each unit the link already took from its stack.
    Resume,
    /// The face's own time came (its lease, its keep-alive, what was asked of its session from
    /// outside): the first unit of what the link holds, then the session's bookkeeping, then the
    /// rest of what the link holds, as `Resume` reads it, so the lease is judged after what the
    /// peer sent last.
    Due,
}

/// What a step of a walk beside its receive walks ([`WalkBeside::step`]): an input of
/// the face's, or, for a face whose input is held back (a router that does not read the face until
/// what it fed is sent), its own time served alone, no unit of what the link holds taken.
#[derive(Clone, Copy)]
pub enum ThroughInput {
    /// `ReadInput` walked as [`FaceRead::walk`] walks it.
    Walk(ReadInput),
    /// The session's bookkeeping alone, the face's time having come.
    Serve,
}

/// How a walk of a face's read ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Walked {
    /// What the input held is walked, and the link holds none to read at once: the next read waits
    /// for its peer. So is one that was asked for input and took none, whatever the link says it
    /// holds, as zenoh-pico's read waits on its socket after a read that brought nothing
    /// (`vendor/zenoh-pico/src/transport/unicast/read.c` @
    /// `return _z_socket_wait_readable(&iter, Z_CONFIG_SOCKET_TIMEOUT);`).
    Done,
    /// What the walk may take is walked, and the link holds more ([`FaceRx::over`]), which the next
    /// read takes with no wait.
    Held,
    /// The face's link session ended: the next look at the face's life tells it.
    Ended,
}

/// The most units one walk's run takes of a link that keeps holding input
/// ([`FaceRx::RUN`]). A run reads on from a stream's stack while a read filled the link's
/// buffer, as a socket is read until it holds nothing before its reader waits on it again, so the
/// batches of a peer that keeps sending are taken with no wait and no pass between two of them; the
/// bound keeps that peer from holding the read, and with it the session's bookkeeping and its other
/// faces, for as long as it sends. What a run leaves is held input, which the next pass takes
/// with no wait.
const RUN_UNITS: usize = 32;

/// What a take of a face's receive ended at ([`FaceRx::take`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TakeEnd {
    /// No unit: the link holds none to read at once, or one the sink does not read on to.
    Nothing,
    /// A unit, its records handed.
    Unit,
    /// A unit that left the link's session out of its establishment, its records handed (the peer's
    /// Close, and one of a handshake not over): the last of its run.
    Last,
    /// A unit walked to a record its sink left in a place of its own ([`EventSink::ask_place`]),
    /// which is handed ([`EventSink::hand_asked`]) with no frame of the walk under the program
    /// (`WalkBeside::stopped`). The next take reads on from there.
    Record,
}

/// The receive of one face as its walk drives it: the face's link, its link session and the
/// Router its fragments are staged in, each step handed the sink the walk reads into.
pub trait FaceRx {
    /// The most units one walk takes of a link that keeps holding input: a receive whose own
    /// reads are bounded otherwise (a group's step) has none, and answers by its own bound
    /// ([`Self::take`]).
    const RUN: usize = RUN_UNITS;

    /// What the face sends of its own where its time came, before anything of its input is
    /// taken and handed out (`ReadInput::Due`): a group's beacon and keep-alive, which leave
    /// through a send path the walk's records may take in turn, so they are made and the path let
    /// go of first. Nothing for a link, whose own sends are its bookkeeping's ([`Self::serve`]).
    fn begin<F: EventSink>(&mut self, now_ms: u64, sink: &mut F) {
        let _ = (now_ms, sink);
    }

    /// The next unit the link holds walked at `now_ms`, or on in the one the last take left a record
    /// in ([`TakeEnd::Record`]). The unit the last take walked stays the receive's until here or
    /// [`Self::over`], so letting go of it and finding the next are one ask of the link. `on` where
    /// the walk took one before: a unit found behind it is taken only where `sink` reads on to it
    /// ([`EventSink::reads_on`]), or for the ends at its front where `sink` takes those alone
    /// ([`EventSink::takes_ends`]), the last unit of the walk.
    fn take<F: EventSink>(&mut self, now_ms: u64, on: bool, sink: &mut F) -> TakeEnd;

    /// Takes with no wait between them begin (`begun`) or ended, on a link whose session stands: what
    /// a receive says whose sink keeps something from a unit to the next
    /// ([`EventSink::takes_units`]). Nothing for one whose link is waited on between two units.
    fn runs<F: EventSink>(&mut self, begun: bool, sink: &mut F) {
        let _ = (begun, sink);
    }

    /// Let go of the unit the last take walked, and whether the link holds input the next walk reads
    /// with no wait: what it already took from its stack, or the rest of a unit its stack holds
    /// behind a read that filled its buffer. What the link said as the last take let go of a unit
    /// stands for its answer, so a walk asks it nothing twice; input that came in behind that take is
    /// the next walk's, which the link's own word of it makes due.
    fn over(&mut self) -> bool;

    /// The session's bookkeeping at `now_ms`, with no input taken: whether the session ended.
    fn serve<F: EventSink>(&mut self, now_ms: u64, sink: &mut F) -> bool;

    /// Whether the link's handshake completed: a unit of a link in its handshake is the last of
    /// its walk, the face's life bringing the link up at its next look.
    fn established(&self) -> bool;

    /// Whether the link's session stands in its establishment now, its handshake over and the
    /// session not closed: a unit that takes it out (the peer's Close) has the session served
    /// after it. Provided as [`Self::established`], for a receive whose session is told closed by
    /// its end alone.
    fn stands(&self) -> bool {
        self.established()
    }

    /// The walk's end, whatever it took: what the receive settles once a walk, after its last
    /// unit and with the walk's hand (a group's step's due, `group_step::StepReads`). Nothing for
    /// a link, whose bookkeeping is its service's ([`Self::serve`]).
    fn end<F: EventSink>(&mut self, sink: &mut F) {
        let _ = sink;
    }
}

/// The receive of a face whose link's input its owner reads and hands the walk a datagram at a
/// time ([`FaceRead::walk_handed`]), rather than the link holding it for a take. The owner keeps
/// no datagram for a later walk, so each is read to its end whatever the session's sink answers
/// between two records: only a host whose read never stops part-way, its sends waiting for room
/// where they are made, reads a face so. A receive whose read stops where its link has no room
/// for what the session owes reads only what its link holds ([`FaceRx::take`]), which the
/// link keeps where a read stopped.
#[cfg(feature = "session-unicast")]
pub trait HandedRx: FaceRx {
    /// `datagram`, a unit of the link's input its owner read, walked at `now_ms` to its end.
    fn walk_datagram<F: EventSink>(
        &mut self,
        datagram: LentDatagram<'_>,
        now_ms: u64,
        sink: &mut F,
    );
}

/// The read half's walk of one face: the face's receive `R`, which the read owns where the face's
/// row holds it, what the hand each walk hands records to is made of (`B`), owned beside the
/// receive, and the takes of the link's input its walks made, counted modulo `usize` so the
/// difference of two readings is the takes made between them.
///
/// Laid out as declared (`repr(C)`; `peer_row`, "Lines"): the count beside what lies ahead of the
/// read in its row, and the receive, whose end each step reads, beside the start of the records.
#[repr(C)]
pub struct FaceRead<R, B = ()> {
    taken: usize,
    rx: R,
    beside: B,
}

impl<R> FaceRead<R> {
    /// The read of the face whose receive is `rx`, nothing beside it, no unit taken yet.
    pub fn over(rx: R) -> Self {
        Self::new(rx, ())
    }
}

impl<R, B> FaceRead<R, B> {
    /// The read of the face whose receive is `rx` and whose hands are made of `beside`, no unit
    /// taken yet.
    pub const fn new(rx: R, beside: B) -> Self {
        Self {
            rx,
            beside,
            taken: 0,
        }
    }

    /// [`Self::new`] written at `at` part by part, `rx` writing the receive and `beside` what the
    /// hands are made of where each lies: a value of them would lie in the frame of its making, and
    /// what neither writes of its room would come with it.
    ///
    /// # Safety
    /// `at` is valid for writes of a `Self` and aligned for it, and what it held is overwritten
    /// without being dropped. Each maker writes a whole valid value at the pointer it is given.
    pub unsafe fn write_at(at: *mut Self, rx: impl FnOnce(*mut R), beside: impl FnOnce(*mut B)) {
        write_fields!(
            at,
            FaceRead { taken: 0 } in_place {
                rx => rx,
                beside => beside,
            }
        );
    }

    /// The face's receive.
    pub fn rx(&self) -> &R {
        &self.rx
    }

    /// The face's receive, to change between walks.
    pub fn rx_mut(&mut self) -> &mut R {
        &mut self.rx
    }

    /// What the hands of the face's walks are made of.
    pub fn beside(&self) -> &B {
        &self.beside
    }

    /// What the hands of the face's walks are made of, to change between walks.
    pub fn beside_mut(&mut self) -> &mut B {
        &mut self.beside
    }

    /// The face's receive and what its hands are made of, apart.
    pub fn parts_mut(&mut self) -> (&mut R, &mut B) {
        (&mut self.rx, &mut self.beside)
    }

    /// The takes the walks of this read made that brought something of the link's input
    /// ([`FaceRx::take`]), modulo `usize`.
    pub fn taken(&self) -> usize {
        self.taken
    }
}

impl<R: FaceRx, B> FaceRead<R, B> {
    /// Walk `input` at `now_ms`, each record handed to `hand` before the next is read.
    ///
    /// A run of what the link holds goes on, on a link whose session was established before the
    /// walk, for as long as the link holds input ([`FaceRx::take`]): every whole unit one
    /// receive brought, as zenoh-pico's read of a peer's socket processes what the read left
    /// behind its first batch before it waits again
    /// (`vendor/zenoh-pico/src/transport/unicast/read.c` @
    /// `static z_result_t _zp_unicast_process_peer_event(`), and the units a stream's stack still
    /// holds behind a read that filled the link's buffer, read with no wait between, so the wait
    /// and the look at the life are paid once for what the stack held. The run is bounded
    /// (`RUN_UNITS`): a peer that keeps its stream full would otherwise hold the run, and the read
    /// of every other face of the session, for as long as it sends. A run that took nothing serves
    /// the session, which tells it of a link that is gone.
    pub fn walk<H: EventSink>(&mut self, input: ReadInput, now_ms: u64, hand: &mut H) -> Walked {
        let (mut left, through) = (None, ThroughInput::Walk(input));
        loop {
            let (rx, taken) = (&mut self.rx, &mut self.taken);
            // Made in this frame: the walk's own would stand under every record it hands.
            if let Some(walked) = run_rx(rx, taken, &mut left, through, now_ms, hand) {
                rx.end(hand);
                return walked;
            }
            hand.hand_asked();
        }
    }

    /// The face's own time served alone at `now_ms`, nothing of what the link holds taken: its
    /// begin and its bookkeeping (`FaceRx::begin`, `FaceRx::serve`), as [`ThroughInput::Serve`]
    /// serves them. A read that waits for its input before it reads serves the face's time so.
    pub fn serve<H: EventSink>(&mut self, now_ms: u64, hand: &mut H) -> Walked {
        let (rx, taken) = (&mut self.rx, &mut self.taken);
        // Nothing is taken, so no record ends the walk.
        walk_rx(rx, taken, &mut None, ThroughInput::Serve, now_ms, hand).unwrap_or(Walked::Done)
    }
}

impl<R, B> FaceRead<R, B> {
    /// The end of the walk that stopped at the record at `at`, handed since, where its receive gives
    /// no unit behind it and nothing else is owed ([`StoppedAt::ends_with_its_input`]): its units
    /// counted, as the walk that went on would have found it. `more` is what the receive said it holds
    /// ([`FaceRx::over`]).
    #[inline(always)]
    pub fn ended_at(&mut self, at: StoppedAt, more: bool) -> Walked {
        self.taken = self.taken.wrapping_add(at.run as usize);
        if more {
            Walked::Held
        } else {
            Walked::Done
        }
    }

    /// A walk by the receive `rx` makes of the read's own, with the hand `hand` makes of what is
    /// owned beside the receive. A receive that judges its peer by what the face's row keeps of it is
    /// made here of the read's receive and that, lent for the walk alone.
    #[inline(always)]
    pub fn walk_beside<'s, X: FaceRx, H: EventSink>(
        &'s mut self,
        rx: impl FnOnce(&'s mut R) -> X,
        hand: impl FnOnce(&'s mut B) -> Option<H>,
    ) -> WalkBeside<'s, X, H> {
        WalkBeside {
            hand: hand(&mut self.beside),
            rx: rx(&mut self.rx),
            taken: &mut self.taken,
            left: None,
        }
    }
}

/// A walk whose hand is made beside its receive (`FaceRead::walk_beside`). A step ends at a record
/// the hand left in a place of its own ([`Self::stopped`]): whoever made the walk lets go of its frame
/// with the hand in it, has the record handed and walks on from there ([`Self::go_on`]), so what the
/// program does in it runs over none of the walk, the deepest of a read. A walk that ends at none
/// keeps nothing outside its own frame.
pub struct WalkBeside<'s, X, H> {
    rx: X,
    hand: Option<H>,
    taken: &'s mut usize,
    left: Option<StoppedAt>,
}

impl<X: FaceRx, H: EventSink> WalkBeside<'_, X, H> {
    /// Have the walk go on from `at`, where one before it over the same receive ended at a record handed
    /// since, its own receive given by `rx` what that one held. A walk begins at its beginning otherwise,
    /// and is told nothing: most do, and a place kept for where they do not would be written for each.
    #[inline(always)]
    pub fn go_on(&mut self, at: StoppedAt, rx: impl FnOnce(&mut X)) {
        self.left = Some(at);
        rx(&mut self.rx);
    }

    /// Where the step ended at a record its hand left, and the receive that holds the unit it lies in:
    /// what the next walk goes on by once the record is handed, taken out of the walk before it goes.
    /// `None` for a step that came to the walk's end.
    #[inline(always)]
    pub fn stopped(&self) -> Option<(StoppedAt, &X)> {
        let at = self.left?;
        Some((at, &self.rx))
    }

    /// `input` walked at `now_ms`, or on from the record the last step ended at: an input of the
    /// face's as [`FaceRead::walk`] walks it, or the face's own time served alone. What the walk came
    /// to; `None`, with nothing walked, where no hand was made, and where it ended at a record
    /// ([`Self::stopped`]).
    #[inline(always)]
    pub fn step(&mut self, input: ThroughInput, now_ms: u64) -> Option<Walked> {
        let hand = self.hand.as_mut()?;
        let (taken, left) = (&mut *self.taken, &mut self.left);
        walk_rx(&mut self.rx, taken, left, input, now_ms, hand)
    }

    /// [`Self::step`] run by `through`, which is handed the hand made and the walk, to run with a hand
    /// of its own wrapped around that one: what an engine calls for a face whose records a router
    /// reads (the router's read of the face takes the session's hand and hands the walk its own).
    /// `None` where `through` runs no walk as well; where it runs several, what the last came to.
    #[inline(always)]
    pub fn step_through(
        &mut self,
        input: ThroughInput,
        now_ms: u64,
        through: impl FnOnce(&mut H, &mut dyn FnMut(&mut dyn EventSink)),
    ) -> Option<Walked> {
        let Self {
            rx,
            hand,
            taken,
            left,
        } = self;
        let hand = hand.as_mut()?;
        let mut walked = None;
        through(hand, &mut |around| {
            let around = &mut Around(around);
            walked = walk_rx(rx, taken, left, input, now_ms, around);
        });
        walked
    }
}

/// Where a walk ended at a record its hand left (`run_rx`), for the one that goes on from there
/// ([`WalkBeside::go_on`]).
#[derive(Clone, Copy)]
pub struct StoppedAt {
    /// The units the walk took. Four bytes: whoever has the record handed keeps this in its frame.
    run: u32,
    /// The session stood before the walk.
    stood: bool,
    /// The face's time came, and is not served yet.
    due: bool,
    /// The next take reads on in the last of them ([`Self::within_its_unit`]).
    within: bool,
}

impl StoppedAt {
    /// This, where the unit the record lies in holds more behind it: the take that reads on takes no
    /// unit, so a frame of many records left is one unit of the walk's run however often it stopped.
    #[inline(always)]
    pub fn within_its_unit(self) -> Self {
        Self {
            within: true,
            ..self
        }
    }

    /// Whether a walk that goes on from here with nothing left to take, its session standing yet, has
    /// its units to count alone ([`FaceRead::ended_at`]): it serves nothing and asks no more.
    #[inline(always)]
    pub fn ends_with_its_input(&self) -> bool {
        self.stood && !self.due
    }
}

#[cfg(feature = "session-unicast")]
impl<R: HandedRx, B> FaceRead<R, B> {
    /// Walk `datagram`, which the face's owner read and hands the walk, at `now_ms`, each record
    /// handed to `hand` before the next is read, to the datagram's end: one unit taken, nothing
    /// served, the owner's loop serving the session at its own deadlines.
    pub fn walk_handed<H: EventSink>(
        &mut self,
        datagram: LentDatagram<'_>,
        now_ms: u64,
        hand: &mut H,
    ) -> Walked {
        self.rx.walk_datagram(datagram, now_ms, hand);
        self.taken = self.taken.wrapping_add(1);
        Walked::Done
    }
}

/// The hand a walk run through another's is handed (`WalkBeside::step_through`), as the walk
/// reads it, and the one a link's timers tell (`transport_timers::TransportTimers::fire_due`): every
/// call is that hand's own, so what it answers is what the walk reads.
pub(crate) struct Around<'a, S: EventSink + ?Sized>(pub(crate) &'a mut S);

impl<S: EventSink + ?Sized> EventSink for Around<'_, S> {
    fn event(&mut self, event: crate::driver_loop::IterationEvent<'_, '_>) {
        self.0.event(event);
    }

    fn hold(&mut self) {
        self.0.hold();
    }

    fn sends(&mut self, waits: bool, step: crate::thin_call::Step<'_>) -> bool {
        self.0.sends(waits, step)
    }

    #[cfg(feature = "session-unicast-accept")]
    fn opens(&mut self, step: crate::thin_call::Step<'_>) {
        self.0.opens(step);
    }

    fn room_for_member(&self) -> bool {
        self.0.room_for_member()
    }

    fn keeps_requests(&self) -> bool {
        self.0.keeps_requests()
    }

    #[cfg(feature = "alloc")]
    fn judges(&self) -> bool {
        self.0.judges()
    }

    #[cfg(feature = "alloc")]
    fn admit(&mut self, facts: &crate::judged::JudgedFacts<'_>) -> crate::driver_loop::Admission {
        self.0.admit(facts)
    }

    fn record(&mut self, record: crate::driver_loop::InPlaceRecord<'_, '_>) {
        self.0.record(record);
    }

    fn takes_late_key(&mut self, id: crate::wire_id::ExprId) -> bool {
        self.0.takes_late_key(id)
    }

    fn takes_asks(&self) -> bool {
        self.0.takes_asks()
    }

    fn ask_place(&mut self) -> Option<&mut crate::driver_loop::AskPlace> {
        self.0.ask_place()
    }

    fn hand_asked(&mut self) {
        self.0.hand_asked();
    }

    fn fragment(&mut self, fragment: crate::driver_loop::InPlaceFragment<'_>) {
        self.0.fragment(fragment);
    }

    fn takes_another(&mut self) -> bool {
        self.0.takes_another()
    }

    fn passes_interests(&self) -> bool {
        self.0.passes_interests()
    }

    fn goes_on(&mut self, now_ms: Option<u64>) {
        self.0.goes_on(now_ms);
    }

    fn leaves_request(&mut self, wire: usize) -> bool {
        self.0.leaves_request(wire)
    }

    fn leaves_answer(&mut self, head: &[u8], wire: usize) -> bool {
        self.0.leaves_answer(head, wire)
    }

    fn stands_behind(&self) -> bool {
        self.0.stands_behind()
    }

    fn keep_in_line(
        &mut self,
        record: crate::driver_loop::LineRecord<'_>,
        may_stop: bool,
    ) -> crate::network_message::InLine {
        self.0.keep_in_line(record, may_stop)
    }

    fn leaves_in_line(&mut self, head: &[u8], wire: usize) -> bool {
        self.0.leaves_in_line(head, wire)
    }

    fn end_records(&mut self) {
        self.0.end_records();
    }

    fn reads_on(&self) -> bool {
        self.0.reads_on()
    }

    fn takes_ends(&mut self) -> bool {
        self.0.takes_ends()
    }

    fn ends_alone(&self) -> bool {
        self.0.ends_alone()
    }

    #[cfg(feature = "reply-loss-marks")]
    fn hears_parts(&mut self) -> bool {
        self.0.hears_parts()
    }

    fn takes_units(&mut self, begun: bool) {
        self.0.takes_units(begun);
    }

    fn waits(&mut self) {
        self.0.waits();
    }

    fn owes_turn(&mut self, now_us: u64) -> bool {
        self.0.owes_turn(now_us)
    }

    #[cfg(any(
        all(
            feature = "codec-frame",
            feature = "session-multicast",
            feature = "codec-join",
            feature = "codec-close",
            feature = "storage-profile",
            any(
                all(feature = "session-slot", not(feature = "alloc")),
                feature = "alloc"
            )
        ),
        all(
            feature = "codec-frame",
            feature = "session-unicast",
            feature = "storage-profile"
        )
    ))]
    fn walk_lent(
        &mut self,
        walk: &mut crate::driver_loop::LentWalk<'_>,
    ) -> Result<(usize, bool), crate::parse_error::InboundParseError> {
        self.0.walk_lent(walk)
    }
}

/// The body of [`FaceRead::walk`]: `input` walked at `now_ms` by `rx`, each record handed to
/// `hand`, each unit taken counted in `taken`, and the walk ended
/// ([`FaceRx::end`]). The serving walk of [`ThroughInput::Serve`] is this one with no unit taken:
/// `rx`'s bookkeeping, and whether its link holds input. `None` where it ended at a record `hand`
/// left, with where it did in `left`, which the call after the record is handed goes on from.
fn walk_rx<R: FaceRx, H: EventSink>(
    rx: &mut R,
    taken: &mut usize,
    left: &mut Option<StoppedAt>,
    input: ThroughInput,
    now_ms: u64,
    hand: &mut H,
) -> Option<Walked> {
    let walked = run_rx(rx, taken, left, input, now_ms, hand)?;
    rx.end(hand);
    Some(walked)
}

/// The units of [`walk_rx`]'s walk, up to its end: the one loop of a face's read, a unit a turn.
//
// Where the face's time came, its bookkeeping is served after the first unit of what the link holds
// and before the rest, as a turn of the transport serves it (`UnicastTransport::begin_input`,
// `InputTurn::end`): the lease is judged after what the peer sent last. A read that comes after the
// lease's deadline, its thread held up behind the session's lock or on a busy host, then finds the
// peer's keep-alive in the link before the lease is judged, and does not take a peer heard within
// its lease for lost; a link that keeps sending holds the bookkeeping off for one run at most,
// bounded by `RUN_UNITS`. A walk that takes nothing serves it all the same, which tells the session
// of a link that is gone.
//
// A run that goes on past its first unit takes what the link holds at the walk's one reading and
// serves nothing between two units, as zenoh-pico's read of a peer handles what one receive left
// with no clock between
// (`vendor/zenoh-pico/src/transport/unicast/read.c` @ `} while (message_to_process);`): the run is
// bounded (`RUN_UNITS`), and the session's time that came in it (its lease, the keep-alive it owes, a
// request from outside its loop) is the next walk's, which the link's due makes owed at once.
#[inline(always)]
fn run_rx<R: FaceRx, H: EventSink>(
    rx: &mut R,
    taken: &mut usize,
    left: &mut Option<StoppedAt>,
    input: ThroughInput,
    now_ms: u64,
    hand: &mut H,
) -> Option<Walked> {
    // A serving walk takes nothing, and answers what its link holds all the same.
    let serves = matches!(input, ThroughInput::Serve);
    let (stood, settled, mut due, mut run);
    let mut handed = left.is_some();
    // The next take reads on in a unit counted already.
    let mut within = false;
    if let Some(at) = *left {
        *left = None;
        // A record comes past a handshake that is over.
        (stood, settled, due, run) = (at.stood, true, at.due, at.run as usize);
        within = at.within;
    } else {
        // Read before the walk: a link the walk establishes is brought up by the next look at its
        // life, before which nothing behind its handshake is read.
        // A link whose session stands completed its handshake, and is asked nothing more.
        stood = rx.stands();
        settled = stood || {
            cold_path();
            rx.established()
        };
        due = !matches!(input, ThroughInput::Walk(ReadInput::Resume));
        run = 0_usize;
        if due {
            cold_path();
            rx.begin(now_ms, hand);
        }
    }
    let walked = loop {
        // Whether the link's session stands past the units taken, as it stood before the walk and as the
        // last take left it. A record the last step left was handed since, before anything else is
        // read or served, and what the program did in it may have ended the session: asked anew.
        let mut stands = stood;
        let mut ended = false;
        let past_record = core::mem::take(&mut handed);
        if past_record {
            stands = stood && rx.stands();
        } else if !serves {
            if stood {
                rx.runs(true, hand);
            }
            // Read once for the run: a unit whose face's time came, or of a link in its handshake,
            // is the last of its own.
            let most = if due || !stood { 1 } else { R::RUN };
            let took = loop {
                let took = rx.take(now_ms, run != 0, hand);
                if matches!(took, TakeEnd::Nothing) {
                    break took;
                }
                run = run.wrapping_add(usize::from(!core::mem::take(&mut within)));
                // The unit that takes the session out (the peer's Close) is the last of its run.
                if !matches!(took, TakeEnd::Unit) || run >= most {
                    break took;
                }
            };
            if stood {
                rx.runs(false, hand);
            }
            if matches!(took, TakeEnd::Record) {
                // A run that nothing bounds is counted to what the note holds of it.
                let run = u32::try_from(run).unwrap_or(u32::MAX);
                *left = Some(StoppedAt {
                    run,
                    stood,
                    due,
                    within: false,
                });
                return None;
            }
            ended = matches!(took, TakeEnd::Nothing);
            stands = stood && !matches!(took, TakeEnd::Last);
        }
        let goes_on = run < R::RUN && !ended;
        let undue = run != 0 && stands && !due;
        // A hand that reads no further may take the ends the link holds next all the same, up to the
        // first record that calls the program for more.
        if undue && past_record && goes_on && (hand.reads_on() || hand.takes_ends()) {
            continue;
        }
        let more = rx.over();
        if undue {
            break if more { Walked::Held } else { Walked::Done };
        }
        cold_path();
        // A unit that completed the link's handshake is served after it, at the walk's reading: the
        // handshake's deadline goes and the lease's and keep-alive's are read from the
        // establishment, which the session stamped by its own reading as it took the unit; a
        // deadline that reading has not reached yet stands in the link's due for the next walk. So
        // is a unit that took the session out of its establishment: the walk that took it finds the
        // session ended and ends the link, as zenoh-pico's read ends its transport on the Close it
        // processed, where a walk that left the end to the next one would leave the link's due at
        // once, for a wait that ends at once only to have the next pass end it. A walk that took
        // nothing turned nothing, and asks no more of the session.
        let turned = run != 0
            && if stood {
                !stands
            } else {
                !settled && rx.established()
            };
        if (due || run == 0 || turned) && rx.serve(now_ms, hand) {
            break Walked::Ended;
        }
        // A walk that took nothing leaves none to read at once ([`Walked::Done`]).
        if !more || (run == 0 && !serves) {
            break Walked::Done;
        }
        if serves || !settled || turned || !goes_on || !(hand.reads_on() || hand.takes_ends()) {
            break Walked::Held;
        }
        due = false;
    };
    *taken = taken.wrapping_add(run);
    Some(walked)
}

/// A receive the read borrows is walked as the receive itself: a walk over a receive owned
/// elsewhere.
impl<R: FaceRx + ?Sized> FaceRx for &mut R {
    const RUN: usize = R::RUN;

    fn begin<F: EventSink>(&mut self, now_ms: u64, sink: &mut F) {
        (**self).begin(now_ms, sink);
    }

    fn take<F: EventSink>(&mut self, now_ms: u64, on: bool, sink: &mut F) -> TakeEnd {
        (**self).take(now_ms, on, sink)
    }

    fn runs<F: EventSink>(&mut self, begun: bool, sink: &mut F) {
        (**self).runs(begun, sink);
    }

    fn over(&mut self) -> bool {
        (**self).over()
    }

    fn serve<F: EventSink>(&mut self, now_ms: u64, sink: &mut F) -> bool {
        (**self).serve(now_ms, sink)
    }

    fn established(&self) -> bool {
        (**self).established()
    }

    fn stands(&self) -> bool {
        (**self).stands()
    }

    fn end<F: EventSink>(&mut self, sink: &mut F) {
        (**self).end(sink);
    }
}

/// A receive the read borrows walks a datagram it is handed as the receive itself.
#[cfg(feature = "session-unicast")]
impl<R: HandedRx + ?Sized> HandedRx for &mut R {
    fn walk_datagram<F: EventSink>(
        &mut self,
        datagram: LentDatagram<'_>,
        now_ms: u64,
        sink: &mut F,
    ) {
        (**self).walk_datagram(datagram, now_ms, sink);
    }
}

#[cfg(all(test, feature = "session-unicast"))]
mod tests {
    use super::*;
    use crate::driver_loop::{InPlaceRecord, IterationEvent};
    use alloc::{vec, vec::Vec};

    /// A face's receive that hands one event a unit: `held` units in its link, a session that
    /// ends at a serve where `ends`, established or not, established by its next unit where
    /// `opens`, and taken out of its establishment by its next unit where `closes`.
    struct Rx {
        held: usize,
        established: bool,
        opens: bool,
        closes: bool,
        closed: bool,
        ends: bool,
        served: usize,
        batches: usize,
        /// How many times it was asked whether its handshake completed.
        asked: core::cell::Cell<usize>,
        /// How many times it was asked whether its session stands.
        stood: core::cell::Cell<usize>,
        /// How many times a walk ended it, and the units still held at the last end.
        ended: (usize, Option<usize>),
    }

    impl Rx {
        fn holding(held: usize, established: bool) -> Self {
            Self {
                held,
                established,
                opens: false,
                closes: false,
                closed: false,
                ends: false,
                served: 0,
                batches: 0,
                asked: core::cell::Cell::new(0),
                stood: core::cell::Cell::new(0),
                ended: (0, None),
            }
        }
    }

    /// Whether a take of a link that holds `held` units takes one: the first of its walk, or one its
    /// sink reads on to.
    fn takes(held: usize, on: bool, sink: &impl EventSink) -> bool {
        held != 0 && (!on || sink.reads_on())
    }

    impl FaceRx for Rx {
        fn take<F: EventSink>(&mut self, _now_ms: u64, on: bool, sink: &mut F) -> TakeEnd {
            if !takes(self.held, on, sink) {
                return TakeEnd::Nothing;
            }
            self.held -= 1;
            self.established |= self.opens;
            self.closed |= self.closes;
            sink.event(IterationEvent::AppWake);
            if self.closed {
                TakeEnd::Last
            } else {
                TakeEnd::Unit
            }
        }

        fn serve<F: EventSink>(&mut self, _now_ms: u64, _sink: &mut F) -> bool {
            self.served += 1;
            self.ends
        }

        fn over(&mut self) -> bool {
            self.held > 0
        }

        fn established(&self) -> bool {
            self.asked.set(self.asked.get() + 1);
            self.established
        }

        fn stands(&self) -> bool {
            self.stood.set(self.stood.get() + 1);
            self.established && !self.closed
        }

        fn end<F: EventSink>(&mut self, _sink: &mut F) {
            self.ended = (self.ended.0 + 1, Some(self.held));
        }
    }

    impl HandedRx for Rx {
        fn walk_datagram<F: EventSink>(
            &mut self,
            _datagram: LentDatagram<'_>,
            _now_ms: u64,
            sink: &mut F,
        ) {
            self.batches += 1;
            sink.event(IterationEvent::AppWake);
        }
    }

    /// A hand that counts what it is handed and reads no further unit once `closed`.
    #[derive(Default)]
    struct Hand {
        handed: usize,
        closed: bool,
    }

    impl EventSink for Hand {
        fn record(&mut self, _record: InPlaceRecord<'_, '_>) {
            self.handed += 1;
        }

        fn event(&mut self, _event: IterationEvent<'_, '_>) {
            self.handed += 1;
        }

        fn reads_on(&self) -> bool {
            !self.closed
        }

        fn takes_units(&mut self, _begun: bool) {}
    }

    /// `walk_rx` to the walk's end, each record left handed.
    fn walk_whole<R: FaceRx, H: EventSink>(
        rx: &mut R,
        taken: &mut usize,
        input: ReadInput,
        now_ms: u64,
        hand: &mut H,
    ) -> Walked {
        let mut left = None;
        loop {
            if let Some(walked) = walk_rx(
                rx,
                taken,
                &mut left,
                ThroughInput::Walk(input),
                now_ms,
                hand,
            ) {
                return walked;
            }
            hand.hand_asked();
        }
    }

    /// The unit that ends the session, the peer's Close, is the last of its walk: what the link holds
    /// behind it stays in the link, and the session is served at once, which ends it. Turned red by a
    /// run that goes on past a unit that left the session out of its establishment (`run_rx`).
    #[test]
    fn a_run_reads_nothing_behind_the_unit_that_ends_its_session() {
        let mut rx = Rx::holding(3, true);
        rx.closes = true;
        rx.ends = true;
        let mut hand = Hand::default();
        let mut read = FaceRead::over(&mut rx);
        assert_eq!(read.walk(ReadInput::Resume, 0, &mut hand), Walked::Ended);
        assert_eq!((read.taken(), hand.handed), (1, 1));
        assert_eq!((rx.held, rx.served), (2, 1));
    }

    /// Whether the session stands is asked before a run alone, however many units it takes: each take
    /// says whether its unit left it standing. Turned red by a run that asks past its units
    /// (`run_rx`).
    #[test]
    fn a_run_asks_whether_its_session_stands_before_its_units_alone() {
        for units in [0, 1, 3] {
            let mut rx = Rx::holding(units, true);
            let mut hand = Hand::default();
            let mut read = FaceRead::over(&mut rx);
            assert_eq!(read.walk(ReadInput::Resume, 0, &mut hand), Walked::Done);
            assert_eq!(read.taken(), units);
            assert_eq!(rx.stood.get(), 1, "over {units} units");
        }
    }

    /// Turned red by a run that stops after its first unit on an established link, or that
    /// serves the session after a run that took input.
    #[test]
    fn a_resume_takes_every_unit_an_established_link_holds() {
        let mut rx = Rx::holding(3, true);
        let mut hand = Hand::default();
        let mut read = FaceRead::over(&mut rx);
        assert_eq!(read.walk(ReadInput::Resume, 0, &mut hand), Walked::Done);
        assert_eq!(read.taken(), 3);
        assert_eq!(hand.handed, 3, "each unit handed");
        assert_eq!(rx.served, 0, "a run that took input serves nothing");
    }

    /// A record a take leaves is handed before the session is served or the link read again, the unit
    /// it lies in the receive's until then: the walk lets go of it past the hand alone, and where the
    /// hand reads no further. A caller that steps the walk itself has the record handed past the step.
    /// Turned red by a walk that serves, takes or lets go of the unit with a record left
    /// (`TakeEnd::Record`), that leaves the ends a hand takes past its read
    /// (`EventSink::takes_ends`), that hands one where none was left, by a step that hands its own, by
    /// one that goes on as a walk begun anew (`StoppedAt`), and by one that counts the unit it reads on in
    /// again (`StoppedAt::within_its_unit`).
    #[test]
    fn a_record_a_take_leaves_is_handed_before_anything_else() {
        type Told = core::cell::RefCell<Vec<&'static str>>;
        /// A receive whose next `records` takes each leave one.
        struct Leaving<'t> {
            told: &'t Told,
            records: usize,
            left: bool,
        }
        impl FaceRx for Leaving<'_> {
            fn take<F: EventSink>(&mut self, _: u64, _: bool, _: &mut F) -> TakeEnd {
                self.told.borrow_mut().push("take");
                self.left = self.records != 0;
                self.records = self.records.saturating_sub(1);
                if self.left {
                    TakeEnd::Record
                } else {
                    TakeEnd::Nothing
                }
            }
            fn serve<F: EventSink>(&mut self, _: u64, _: &mut F) -> bool {
                self.told.borrow_mut().push("serve");
                false
            }
            fn over(&mut self) -> bool {
                self.told.borrow_mut().push("over");
                core::mem::take(&mut self.left)
            }
            fn established(&self) -> bool {
                true
            }
            fn end<F: EventSink>(&mut self, _: &mut F) {
                self.told.borrow_mut().push("end");
            }
        }
        /// A hand that reads on, or takes the ends behind what it was handed where it does not.
        struct Handing<'t>(&'t Told, bool, bool);
        impl EventSink for Handing<'_> {
            fn record(&mut self, _record: InPlaceRecord<'_, '_>) {}
            fn event(&mut self, _event: IterationEvent<'_, '_>) {}
            fn hand_asked(&mut self) {
                self.0.borrow_mut().push("hand");
            }
            fn reads_on(&self) -> bool {
                self.1
            }
            fn takes_ends(&mut self) -> bool {
                self.2
            }
            fn takes_units(&mut self, _begun: bool) {}
        }

        let walked = |records, input, (reads_on, takes_ends)| {
            let told = Told::default();
            let rx = Leaving {
                told: &told,
                records,
                left: false,
            };
            let mut hand = Handing(&told, reads_on, takes_ends);
            let walked = FaceRead::over(rx).walk(input, 0, &mut hand);
            (walked, told.take())
        };
        assert_eq!(
            walked(2, ReadInput::Due, (true, false)),
            (
                Walked::Done,
                vec!["take", "hand", "over", "serve", "take", "hand", "take", "over", "end"]
            )
        );
        assert_eq!(
            walked(2, ReadInput::Resume, (false, false)),
            (Walked::Held, vec!["take", "hand", "over", "end"])
        );
        assert_eq!(
            walked(1, ReadInput::Resume, (false, true)),
            (Walked::Done, vec!["take", "hand", "take", "over", "end"]),
            "the receive is asked for the ends behind the record"
        );
        assert_eq!(
            walked(0, ReadInput::Due, (true, false)),
            (Walked::Done, vec!["take", "over", "serve", "end"]),
            "CONTROL: a take that left none"
        );
        // The same walk made anew past each record, which is handed with no walk and no hand of one.
        for within in [false, true] {
            let told = Told::default();
            let mut read = FaceRead::new(
                Leaving {
                    told: &told,
                    records: 2,
                    left: false,
                },
                (),
            );
            let mut at: Option<StoppedAt> = None;
            let walked = loop {
                let mut walk = read.walk_beside(|rx| rx, |()| Some(Handing(&told, true, false)));
                if let Some(at) = at {
                    walk.go_on(if within { at.within_its_unit() } else { at }, |_| ());
                }
                let walked = walk.step(ThroughInput::Walk(ReadInput::Due), 0);
                at = walk.stopped().map(|(at, _)| at);
                told.borrow_mut().push("out");
                if at.is_none() {
                    break walked;
                }
                assert_eq!(walked, None, "a walk that ended at a record is not over");
                Handing(&told, true, false).hand_asked();
            };
            assert_eq!(walked, Some(Walked::Done));
            assert_eq!(
                told.take(),
                [
                    "take", "out", "hand", "over", "serve", "take", "out", "hand", "take", "over",
                    "end", "out"
                ]
            );
            assert_eq!(
                read.taken(),
                if within { 1 } else { 2 },
                "each unit counted once"
            );
        }
    }

    /// A walk that ended at a record its receive holds nothing behind counts its units without being
    /// made again, where the session stood before it and none of the face's time came. Turned red by a
    /// count left out (`FaceRead::ended_at`), or by a walk with something yet to serve or to settle
    /// that says it has not (`StoppedAt::ends_with_its_input`).
    #[test]
    fn a_walk_over_with_its_record_counts_its_units() {
        let at = |stood, due| StoppedAt {
            run: 3,
            stood,
            due,
            within: false,
        };
        assert!(at(true, false).ends_with_its_input());
        assert!(
            !at(true, true).ends_with_its_input(),
            "its time is unserved"
        );
        assert!(
            !at(false, false).ends_with_its_input(),
            "its handshake is unsettled"
        );
        let mut rx = Rx::holding(0, true);
        let mut read = FaceRead::over(&mut rx);
        assert_eq!(read.ended_at(at(true, false), false), Walked::Done);
        assert_eq!(read.ended_at(at(true, false), true), Walked::Held);
        assert_eq!(read.taken(), 2 * 3);
    }

    /// Turned red by a run that reads past the unit of a link still in its handshake.
    #[test]
    fn a_link_in_its_handshake_is_read_a_unit_a_walk() {
        let mut rx = Rx::holding(3, false);
        let mut hand = Hand::default();
        let mut read = FaceRead::over(&mut rx);
        assert_eq!(read.walk(ReadInput::Resume, 0, &mut hand), Walked::Held);
        assert_eq!(read.taken(), 1);
        assert_eq!(
            rx.held, 2,
            "what follows the handshake waits for the life's look"
        );
    }

    /// A walk that took nothing of a link in its handshake serves it and asks of the handshake
    /// once. CONTROL: one that took a unit asks again, for the unit may have completed it. Turned
    /// red by a walk that asks after a take that took nothing.
    #[test]
    fn a_walk_that_took_nothing_asks_once_of_the_handshake() {
        for (held, asked, served) in [(0, 1, 1), (1, 2, 0)] {
            let mut rx = Rx::holding(held, false);
            let walked = FaceRead::over(&mut rx).walk(ReadInput::Resume, 0, &mut Hand::default());
            assert_eq!(walked, Walked::Done);
            assert_eq!((rx.asked.get(), rx.served), (asked, served), "{held} held");
        }
    }

    /// A unit that completes its link's handshake has the session served after it, in its walk:
    /// the establishment moved the link's deadlines to itself, and a walk that left them would
    /// have the face's wait find them reached and end at once. Served once, whether or not the
    /// face's time came, and what follows the handshake still waits for the life's look.
    /// CONTROL: a unit of a handshake that goes on serves nothing. Turned red by a walk that
    /// serves only where the face's time came or it took nothing, or that serves such a unit twice.
    #[test]
    fn a_unit_that_establishes_its_link_has_the_session_served_in_its_walk() {
        for input in [ReadInput::Resume, ReadInput::Due] {
            let mut rx = Rx::holding(3, false);
            rx.opens = true;
            let mut hand = Hand::default();
            let mut read = FaceRead::over(&mut rx);
            assert_eq!(read.walk(input, 0, &mut hand), Walked::Held);
            assert_eq!(
                read.taken(),
                1,
                "the handshake's unit is the last of its walk"
            );
            assert_eq!((rx.held, rx.served), (2, 1), "served once after it");
            rx.ends = true;
            rx.established = false;
            assert_eq!(
                FaceRead::over(&mut rx).walk(ReadInput::Resume, 0, &mut hand),
                Walked::Ended,
                "a serve that ended the session ends the walk"
            );
        }
        let mut rx = Rx::holding(3, false);
        let mut hand = Hand::default();
        assert_eq!(
            FaceRead::over(&mut rx).walk(ReadInput::Resume, 0, &mut hand),
            Walked::Held
        );
        assert_eq!(
            rx.served, 0,
            "CONTROL: a handshake that goes on is not served"
        );
    }

    /// A face's receive whose next unit establishes its link, its session stamping the
    /// establishment by a reading of its own clock a millisecond past the walk's: what a walk
    /// asks of it, as [`Scripted`] notes it.
    struct Opening {
        held: usize,
        established: bool,
        asked: [Option<Asked>; 4],
        len: usize,
    }

    impl Opening {
        fn new(held: usize, established: bool) -> Self {
            Self {
                held,
                established,
                asked: [None; 4],
                len: 0,
            }
        }

        fn note(&mut self, step: Asked) {
            if let Some(at) = self.asked.get_mut(self.len) {
                *at = Some(step);
            }
            self.len += 1;
        }

        fn steps(&self) -> &[Option<Asked>] {
            &self.asked[..self.len.min(self.asked.len())]
        }
    }

    impl FaceRx for Opening {
        fn take<F: EventSink>(&mut self, now_ms: u64, _on: bool, sink: &mut F) -> TakeEnd {
            self.note(Asked::Take(now_ms));
            if self.held == 0 {
                return TakeEnd::Nothing;
            }
            self.held -= 1;
            self.established = true;
            sink.event(IterationEvent::AppWake);
            TakeEnd::Unit
        }

        fn serve<F: EventSink>(&mut self, now_ms: u64, _sink: &mut F) -> bool {
            self.note(Asked::Serve(now_ms));
            false
        }

        fn over(&mut self) -> bool {
            self.held > 0
        }

        fn established(&self) -> bool {
            self.established
        }
    }

    /// The unit that establishes a link has the session served at the walk's own reading, the
    /// clock read no more in the walk: the deadlines its establishment moved, stamped by the
    /// session's own reading a millisecond on, stand in the link's due, which the next walk serves.
    /// CONTROL: a walk of an established link that takes nothing serves at the walk's reading too.
    /// Turned red by a walk that reads the clock for an establishing unit (`walk_rx`'s serve).
    #[test]
    fn a_unit_that_establishes_its_link_is_served_at_the_walks_reading() {
        for (due, input) in [(false, ReadInput::Resume), (true, ReadInput::Due)] {
            let mut rx = Opening::new(2, false);
            let mut hand = Hand::default();
            let mut taken = 0;
            assert_eq!(
                walk_whole(&mut rx, &mut taken, input, 7, &mut hand),
                Walked::Held
            );
            assert_eq!(
                rx.steps(),
                [Some(Asked::Take(7)), Some(Asked::Serve(7))],
                "due {due}"
            );
        }
        let mut rx = Opening::new(0, true);
        let mut hand = Hand::default();
        let mut taken = 0;
        assert_eq!(
            walk_whole(&mut rx, &mut taken, ReadInput::Resume, 7, &mut hand),
            Walked::Done
        );
        assert_eq!(
            rx.steps(),
            [Some(Asked::Take(7)), Some(Asked::Serve(7))],
            "CONTROL: no unit taken, served at the walk's reading"
        );
    }

    /// A unit that takes an established link's session out of its establishment (the peer's
    /// Close) has the session served after it, in its walk, and no unit after it read: the walk
    /// that took it ends the link, and the link's due is not left at once for a pass that ends it.
    /// CONTROL: a run on an established link that stays so serves nothing and reads every unit.
    /// Turned red by a walk that serves only after a unit that establishes (`run_rx`'s `turned`),
    /// or that reads a session closed by a unit as standing (`FaceRx::stands`).
    #[test]
    fn a_unit_that_ends_its_links_session_has_the_walk_end_the_link() {
        for input in [ReadInput::Resume, ReadInput::Due] {
            let mut rx = Rx::holding(3, true);
            rx.closes = true;
            rx.ends = true;
            let mut hand = Hand::default();
            let mut read = FaceRead::over(&mut rx);
            assert_eq!(read.walk(input, 0, &mut hand), Walked::Ended);
            assert_eq!(read.taken(), 1, "no unit read after the Close");
            assert_eq!((rx.held, rx.served), (2, 1), "served once, after it");
        }
        let mut rx = Rx::holding(3, true);
        rx.ends = true;
        let mut hand = Hand::default();
        let mut read = FaceRead::over(&mut rx);
        assert_eq!(read.walk(ReadInput::Resume, 0, &mut hand), Walked::Done);
        assert_eq!(read.taken(), 3, "CONTROL: every unit read");
        assert_eq!(rx.served, 0, "CONTROL: and nothing served");
    }

    /// Turned red by a walk that takes nothing and leaves the session unserved, so a link that is
    /// gone is never told, or that reads an ended session as done.
    #[test]
    fn a_walk_that_takes_nothing_serves_the_session() {
        let mut rx = Rx::holding(0, true);
        let mut hand = Hand::default();
        assert_eq!(
            FaceRead::over(&mut rx).walk(ReadInput::Resume, 0, &mut hand),
            Walked::Done
        );
        assert_eq!(rx.served, 1);
        rx.ends = true;
        assert_eq!(
            FaceRead::over(&mut rx).walk(ReadInput::Resume, 0, &mut hand),
            Walked::Ended
        );
    }

    /// Turned red by a due walk that serves the session's bookkeeping before the first unit the
    /// link holds, that reads past it once the bookkeeping ended the session, or that serves the
    /// bookkeeping again after its run.
    #[test]
    fn a_due_walk_serves_after_its_first_unit_and_ends_where_the_session_ended() {
        let mut rx = Rx::holding(3, true);
        rx.ends = true;
        let mut hand = Hand::default();
        let mut read = FaceRead::over(&mut rx);
        assert_eq!(read.walk(ReadInput::Due, 0, &mut hand), Walked::Ended);
        assert_eq!(read.taken(), 1, "one unit, none after the session ended");
        assert_eq!((rx.held, rx.served), (2, 1));
        rx.ends = false;
        let mut read = FaceRead::over(&mut rx);
        assert_eq!(read.walk(ReadInput::Due, 0, &mut hand), Walked::Done);
        assert_eq!(read.taken(), 2, "the rest of the run after the bookkeeping");
        assert_eq!(rx.served, 2, "one serve a due walk, none after its run");
    }

    /// One step a walk asks of a face's receive, as [`Scripted`] notes it: a take or a serve at
    /// the clock it was given.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum Asked {
        Take(u64),
        Serve(u64),
    }

    /// A face's receive that notes each step a walk asks of it, in order: `held` units, and a
    /// serve that ends the session at the `ends_at`-th serve.
    struct Scripted {
        held: usize,
        established: bool,
        ends_at: Option<usize>,
        serves: usize,
        asked: [Option<Asked>; 32],
        len: usize,
    }

    impl Scripted {
        fn new(held: usize, established: bool, ends_at: Option<usize>) -> Self {
            Self {
                held,
                established,
                ends_at,
                serves: 0,
                asked: [None; 32],
                len: 0,
            }
        }

        fn note(&mut self, step: Asked) {
            if let Some(at) = self.asked.get_mut(self.len) {
                *at = Some(step);
            }
            self.len += 1;
        }

        fn steps(&self) -> &[Option<Asked>] {
            &self.asked[..self.len.min(self.asked.len())]
        }
    }

    impl FaceRx for Scripted {
        fn take<F: EventSink>(&mut self, now_ms: u64, on: bool, sink: &mut F) -> TakeEnd {
            if on && !takes(self.held, on, sink) {
                return TakeEnd::Nothing;
            }
            self.note(Asked::Take(now_ms));
            if self.held == 0 {
                return TakeEnd::Nothing;
            }
            self.held -= 1;
            sink.event(IterationEvent::AppWake);
            TakeEnd::Unit
        }

        fn serve<F: EventSink>(&mut self, now_ms: u64, _sink: &mut F) -> bool {
            self.note(Asked::Serve(now_ms));
            self.serves += 1;
            self.ends_at == Some(self.serves)
        }

        fn over(&mut self) -> bool {
            self.held > 0
        }

        fn established(&self) -> bool {
            self.established
        }
    }

    /// The walk as it was written with a flag its first unit raised, the order of steps
    /// [`walk_rx`] keeps: the bookkeeping after the first unit where the face's time came, and
    /// once where the walk took nothing; nothing between two units of a run, and no clock read.
    fn flagged_walk<R: FaceRx, H: EventSink>(
        rx: &mut R,
        taken: &mut usize,
        due: bool,
        now_ms: u64,
        hand: &mut H,
    ) -> Walked {
        let settled = rx.established();
        let mut took = false;
        let mut served = false;
        let mut run = 0_usize;
        loop {
            if rx.take(now_ms, took, hand) == TakeEnd::Nothing {
                break;
            }
            took = true;
            *taken = taken.wrapping_add(1);
            run = run.wrapping_add(1);
            if due && !served {
                served = true;
                if rx.serve(now_ms, hand) {
                    return Walked::Ended;
                }
            }
            if !settled || run >= RUN_UNITS {
                break;
            }
        }
        if !took && rx.serve(now_ms, hand) {
            return Walked::Ended;
        }
        if took && rx.over() {
            return Walked::Held;
        }
        Walked::Done
    }

    /// A walk asks a face's receive for its units and the session's bookkeeping in the order the
    /// walk written with a first-unit flag asked them, all at the walk's one reading, for every
    /// input, link state, run length and end of the session, and with a hand that reads on or not.
    /// Turned red by a walk that serves the session after the next unit rather than before it,
    /// serves the first unit's bookkeeping again, serves between two units of a run, or takes a
    /// unit the flagged walk did not.
    #[test]
    fn a_walk_asks_its_steps_in_the_order_the_flagged_walk_asked_them() {
        let mut cases = 0;
        for due in [false, true] {
            for established in [false, true] {
                for held in [0, 1, 3] {
                    for ends_at in [None, Some(1), Some(2)] {
                        for closed in [false, true] {
                            let case = (due, established, held, ends_at, closed);
                            let input = if due {
                                ReadInput::Due
                            } else {
                                ReadInput::Resume
                            };
                            let mut want = Scripted::new(held, established, ends_at);
                            let mut got = Scripted::new(held, established, ends_at);
                            let (mut want_taken, mut got_taken) = (0, 0);
                            let mut hand = Hand { handed: 0, closed };
                            let want_walked =
                                flagged_walk(&mut want, &mut want_taken, due, 7, &mut hand);
                            let mut hand = Hand { handed: 0, closed };
                            let got_walked =
                                walk_whole(&mut got, &mut got_taken, input, 7, &mut hand);
                            assert_eq!(got_walked, want_walked, "{case:?}");
                            assert_eq!(got_taken, want_taken, "{case:?}");
                            assert_eq!(got.steps(), want.steps(), "{case:?}");
                            cases += 1;
                        }
                    }
                }
            }
        }
        assert_eq!(cases, 72);
    }

    /// Turned red by a serving walk that takes a unit the link holds, serves nothing, or reads
    /// an ended session as done.
    #[test]
    fn a_serving_walk_takes_no_unit_and_serves_the_session() {
        let mut read = FaceRead::new(Rx::holding(3, true), Some(0_usize));
        let serve = |read: &mut FaceRead<Rx, Option<usize>>| {
            read.walk_beside(|rx| rx, |count| count.as_mut().map(Tally))
                .step_through(ThroughInput::Serve, 0, |hand, step| step(hand))
        };
        assert_eq!(serve(&mut read), Some(Walked::Held));
        assert_eq!(read.taken(), 0, "no unit of what the link holds");
        assert_eq!((read.rx().held, read.rx().served), (3, 1));
        read.rx_mut().ends = true;
        assert_eq!(serve(&mut read), Some(Walked::Ended));
        assert_eq!(read.rx().held, 3, "the link still holds what it held");
    }

    /// The face's own time served by the walk the read makes with its own hand, as a walk through
    /// another's serves it: nothing of what the link holds taken, nothing handed, the session
    /// served, and an ended session read as ended. Turned red by a serving walk beside the receive
    /// that takes a unit (`taken` 1, `held` 2), hands one (the tally 1), or serves nothing.
    #[test]
    fn a_serving_walk_with_the_reads_own_hand_takes_no_unit() {
        let mut read = FaceRead::new(Rx::holding(3, true), Some(0_usize));
        let serve = |read: &mut FaceRead<Rx, Option<usize>>| {
            read.walk_beside(|rx| rx, |count| count.as_mut().map(Tally))
                .step(ThroughInput::Serve, 0)
        };
        assert_eq!(serve(&mut read), Some(Walked::Held));
        assert_eq!(read.taken(), 0, "no unit of what the link holds");
        assert_eq!((read.rx().held, read.rx().served), (3, 1));
        assert_eq!(*read.beside(), Some(0), "nothing handed");
        read.rx_mut().ends = true;
        assert_eq!(serve(&mut read), Some(Walked::Ended));
        assert_eq!((read.rx().held, read.rx().served), (3, 2));
        *read.beside_mut() = None;
        assert_eq!(serve(&mut read), None, "CONTROL: no hand, nothing served");
        assert_eq!(read.rx().served, 2);
    }

    /// A face's receive whose session holds its peer to a lease, as the session's timers judge it
    /// (`TransportTimers::fire_due`): a serve ends the session unless a unit of the peer's was
    /// taken since the last serve.
    struct Leased {
        held: usize,
        heard: bool,
        served: usize,
    }

    impl Leased {
        fn holding(held: usize) -> Self {
            Self {
                held,
                heard: false,
                served: 0,
            }
        }
    }

    impl FaceRx for Leased {
        fn take<F: EventSink>(&mut self, _now_ms: u64, on: bool, sink: &mut F) -> TakeEnd {
            if !takes(self.held, on, sink) {
                return TakeEnd::Nothing;
            }
            self.held -= 1;
            self.heard = true;
            sink.event(IterationEvent::AppWake);
            TakeEnd::Unit
        }

        fn serve<F: EventSink>(&mut self, _now_ms: u64, _sink: &mut F) -> bool {
            self.served += 1;
            !core::mem::replace(&mut self.heard, false)
        }

        fn over(&mut self) -> bool {
            self.held > 0
        }

        fn established(&self) -> bool {
            true
        }
    }

    /// A read that comes after its face's lease deadline (its thread held up behind the
    /// session's lock, or on a busy host) finds the peer's keep-alive in the link: the due walk
    /// takes it before the lease is judged, and a peer heard within its lease is not taken for
    /// lost. The CONTROL is the same walk over a link that holds nothing, whose peer is lost.
    /// Turned red by a due walk that serves the session's bookkeeping before it takes what the
    /// link holds: the session then ends with the keep-alive unread, the publisher's puts go
    /// nowhere until its link is dialled again, and each is answered as sent.
    #[test]
    fn a_due_walk_judges_the_lease_after_the_unit_the_link_holds() {
        let mut hand = Hand::default();
        let mut silent = Leased::holding(0);
        assert_eq!(
            FaceRead::over(&mut silent).walk(ReadInput::Due, 0, &mut hand),
            Walked::Ended,
            "CONTROL: a peer not heard within its lease is lost"
        );
        let mut rx = Leased::holding(1);
        let mut read = FaceRead::over(&mut rx);
        assert_eq!(
            read.walk(ReadInput::Due, 0, &mut hand),
            Walked::Done,
            "the keep-alive the link holds is taken before the lease is judged"
        );
        assert_eq!(read.taken(), 1);
        assert_eq!((rx.held, rx.served), (0, 1), "one serve, after the unit");
    }

    /// A face's receive whose peer keeps its link holding input: `held` units, each serve noted
    /// with the clock it was given, and the clock each unit was taken at.
    struct Flooded {
        held: usize,
        served_at: Option<u64>,
        serves: usize,
        last_taken_at: u64,
    }

    impl FaceRx for Flooded {
        fn take<F: EventSink>(&mut self, now_ms: u64, on: bool, sink: &mut F) -> TakeEnd {
            if !takes(self.held, on, sink) {
                return TakeEnd::Nothing;
            }
            self.held -= 1;
            self.last_taken_at = now_ms;
            sink.event(IterationEvent::AppWake);
            TakeEnd::Unit
        }

        fn serve<F: EventSink>(&mut self, now_ms: u64, _sink: &mut F) -> bool {
            self.serves += 1;
            self.served_at = Some(now_ms);
            false
        }

        fn over(&mut self) -> bool {
            self.held > 0
        }

        fn established(&self) -> bool {
            true
        }
    }

    /// A run over a link its peer keeps holding input takes every unit at the walk's one reading
    /// and serves nothing between two of them, whatever the session's clock reads meanwhile, as
    /// zenoh-pico's read of a peer handles what one receive left with no clock between
    /// (`vendor/zenoh-pico/src/transport/unicast/read.c` @ `} while (message_to_process);`): the
    /// run is bounded by what the link holds (`FaceRx::take`), and the
    /// session's time that came in it is the next walk's. CONTROL: that next walk, due, serves it
    /// once, at its own reading, after its first unit. Turned red by a run that reads the clock
    /// between two units or serves the session there.
    #[test]
    fn a_run_takes_what_its_link_holds_at_the_walks_reading() {
        let mut rx = Flooded {
            held: 10,
            served_at: None,
            serves: 0,
            last_taken_at: u64::MAX,
        };
        let mut hand = Hand::default();
        assert_eq!(
            FaceRead::over(&mut rx).walk(ReadInput::Resume, 0, &mut hand),
            Walked::Done
        );
        assert_eq!(rx.held, 0, "the whole run taken");
        assert_eq!(rx.last_taken_at, 0, "every unit at the walk's reading");
        assert_eq!(
            (rx.serves, rx.served_at),
            (0, None),
            "nothing served in the run, though the session's time came in it"
        );
        rx.held = 1;
        assert_eq!(
            FaceRead::over(&mut rx).walk(ReadInput::Due, 10, &mut hand),
            Walked::Done
        );
        assert_eq!(
            (rx.held, rx.serves, rx.served_at, rx.last_taken_at),
            (0, 1, Some(10), 10),
            "CONTROL: the next walk, due, serves once at its reading"
        );
    }

    /// A face's receive over a stream its peer keeps full: each read of the stack brings
    /// `per_read` whole units and the part of one more, so the buffer it fills holds input whose
    /// rest is still in the stack until the stack's `left` units are read.
    #[derive(Default)]
    struct Streamed {
        per_read: usize,
        left: usize,
        whole: usize,
        reads: usize,
        /// The units taken, and how many of them the last of the serves came after.
        took: usize,
        serves: usize,
        served_after: usize,
    }

    impl FaceRx for Streamed {
        fn take<F: EventSink>(&mut self, _now_ms: u64, on: bool, sink: &mut F) -> TakeEnd {
            if !takes(self.whole + self.left, on, sink) {
                return TakeEnd::Nothing;
            }
            if self.whole == 0 {
                let brought = self.per_read.min(self.left);
                self.left -= brought;
                self.whole = brought;
                self.reads += 1;
            }
            self.whole -= 1;
            self.took += 1;
            sink.event(IterationEvent::AppWake);
            TakeEnd::Unit
        }

        fn serve<F: EventSink>(&mut self, _now_ms: u64, _sink: &mut F) -> bool {
            self.serves += 1;
            self.served_after = self.took;
            false
        }

        fn over(&mut self) -> bool {
            self.whole > 0 || self.left > 0
        }

        fn established(&self) -> bool {
            true
        }
    }

    /// A run over a stream its peer keeps full reads on from the stack past what one read brought,
    /// with no wait between, up to `RUN_UNITS` units, and leaves the rest held for the next walk,
    /// so the read of a session with many faces still turns to the next face. The next walk reads
    /// on from there; a run whose stack runs dry ends at it, holding nothing. Turned red by a run
    /// that stops at what one read brought (3 units a walk, each next read behind a wait), by one
    /// with no bound (the 1,000 units in one walk, a listener's other faces waiting for as long as
    /// that peer sends), or by one that takes a unit past it (33).
    #[test]
    fn a_run_reads_its_stack_on_to_its_bound() {
        let mut rx = Streamed {
            per_read: 3,
            left: 1_000,
            ..Streamed::default()
        };
        let mut hand = Hand::default();
        let mut read = FaceRead::over(&mut rx);
        assert_eq!(read.walk(ReadInput::Resume, 0, &mut hand), Walked::Held);
        assert_eq!(
            read.taken(),
            RUN_UNITS,
            "read on past one read, to the bound"
        );
        assert_eq!(read.walk(ReadInput::Resume, 0, &mut hand), Walked::Held);
        assert_eq!(
            read.taken(),
            2 * RUN_UNITS,
            "the next walk reads on from there"
        );
        // Each read brings 3 units: 64 units take 22 reads, which brought 66.
        assert_eq!((rx.reads, rx.whole, rx.left), (22, 2, 934));
        assert!(rx.over(), "the rest is held for the next walk");
        assert_eq!(hand.handed, 2 * RUN_UNITS, "each unit handed once");

        let mut dry = Streamed {
            per_read: 3,
            left: 5,
            ..Streamed::default()
        };
        let mut read = FaceRead::over(&mut dry);
        assert_eq!(read.walk(ReadInput::Resume, 0, &mut hand), Walked::Done);
        assert_eq!(read.taken(), 5, "CONTROL: a stack run dry ends the run");
        assert_eq!(dry.reads, 2);
        assert!(!dry.over());
    }

    /// Where the face's time came, its bookkeeping is served after the first unit of the walk,
    /// though one read of the stack left more behind it, and the run goes on to its bound after it: a
    /// keep-alive due waits for one unit's callback and not for a buffer of them. Turned red by a
    /// due walk that takes its run before it serves (served after 32).
    #[test]
    fn a_due_walk_serves_after_one_unit_of_what_a_read_brought() {
        let mut rx = Streamed {
            per_read: 50,
            left: 1_000,
            ..Streamed::default()
        };
        let mut hand = Hand::default();
        let mut read = FaceRead::over(&mut rx);
        assert_eq!(read.walk(ReadInput::Due, 0, &mut hand), Walked::Held);
        assert_eq!(read.taken(), RUN_UNITS, "the run goes on to its bound");
        assert_eq!((rx.serves, rx.served_after), (1, 1));
        let mut read = FaceRead::over(&mut rx);
        assert_eq!(read.walk(ReadInput::Resume, 0, &mut hand), Walked::Held);
        assert_eq!(rx.serves, 1, "CONTROL: a walk not due serves none");
        assert_eq!(hand.handed, 2 * RUN_UNITS, "each unit handed once");
    }

    /// A walk ends its receive once, after its last unit, whatever it took and however it ended,
    /// and a walk that serves the face's time alone ends it too. Turned red by a walk that ends its
    /// receive before its last unit or at each unit (`walk_rx`), by one whose session ended at a
    /// serve that leaves it unended, or by a serve alone that does not end it (`run_rx`).
    #[test]
    fn a_walk_ends_its_receive_once_after_its_last_unit() {
        let mut rx = Rx::holding(3, true);
        let mut hand = Hand::default();
        assert_eq!(
            FaceRead::over(&mut rx).walk(ReadInput::Due, 0, &mut hand),
            Walked::Done
        );
        assert_eq!(hand.handed, 3, "CONTROL: each unit handed");
        assert_eq!(rx.ended, (1, Some(0)), "one end, after the last unit");

        let mut rx = Rx {
            ends: true,
            ..Rx::holding(2, true)
        };
        assert_eq!(
            FaceRead::over(&mut rx).walk(ReadInput::Due, 0, &mut Hand::default()),
            Walked::Ended
        );
        assert_eq!(
            rx.ended,
            (1, Some(1)),
            "one end where the session ended at a serve"
        );

        let mut rx = Rx::holding(2, true);
        assert_eq!(
            FaceRead::over(&mut rx).serve(0, &mut Hand::default()),
            Walked::Held
        );
        assert_eq!(
            rx.ended,
            (1, Some(2)),
            "a serve alone takes nothing and ends once"
        );
    }

    /// Turned red by a run that reads on past a unit whose hand closed its session.
    #[test]
    fn a_closed_hand_reads_no_further_unit() {
        let mut rx = Rx::holding(3, true);
        let mut hand = Hand {
            closed: true,
            ..Hand::default()
        };
        let mut read = FaceRead::over(&mut rx);
        assert_eq!(read.walk(ReadInput::Resume, 0, &mut hand), Walked::Held);
        assert_eq!(read.taken(), 1);
    }

    /// A receive that counts how often it is asked what its link holds: its link gives `units`,
    /// one a take, and says what it holds by them, or as `says` has it whatever it gives.
    struct Told {
        units: usize,
        says: Option<bool>,
        established: bool,
        takes: usize,
        asks: core::cell::Cell<usize>,
    }

    impl Told {
        fn giving(units: usize) -> Self {
            Self {
                units,
                says: None,
                established: true,
                takes: 0,
                asks: core::cell::Cell::new(0),
            }
        }
    }

    impl FaceRx for Told {
        fn take<F: EventSink>(&mut self, _now_ms: u64, on: bool, sink: &mut F) -> TakeEnd {
            if on && (!sink.reads_on() || (self.units == 0 && self.says.is_none())) {
                return TakeEnd::Nothing;
            }
            self.takes += 1;
            if self.units == 0 {
                return TakeEnd::Nothing;
            }
            self.units -= 1;
            sink.event(IterationEvent::AppWake);
            TakeEnd::Unit
        }

        fn serve<F: EventSink>(&mut self, _now_ms: u64, _sink: &mut F) -> bool {
            false
        }

        fn over(&mut self) -> bool {
            self.asks.set(self.asks.get() + 1);
            self.says.unwrap_or(self.units > 0)
        }

        fn established(&self) -> bool {
            self.established
        }
    }

    /// A walk asks its link what it holds once, past its last take, and its end is the answer: none
    /// left, or more held behind the run's bound, a hand that reads no further, or a unit of a
    /// handshake. A take that brought nothing after others is the run's last, whatever the link
    /// says. A walk whose first take brought nothing leaves none to read at once, though the link
    /// says it holds some; one that served the face's time alone tells what the link says. Turned
    /// red by a walk that asks after each take, by one that answers `Held` of a link whose
    /// first take brought nothing, so the next read turns at once for nothing again, or by one that
    /// takes on past a take that brought nothing.
    #[test]
    fn a_walk_asks_what_its_link_holds_once_and_ends_in_the_answer() {
        let handshake = Told {
            established: false,
            ..Told::giving(3)
        };
        let says_more = |units| Told {
            says: Some(true),
            ..Told::giving(units)
        };
        let cases = [
            ("drained", Told::giving(3), false, 3, Walked::Done),
            (
                "drained at the bound",
                Told::giving(RUN_UNITS),
                false,
                RUN_UNITS,
                Walked::Done,
            ),
            (
                "more past the bound",
                Told::giving(RUN_UNITS + 1),
                false,
                RUN_UNITS,
                Walked::Held,
            ),
            ("a hand that stops", Told::giving(3), true, 1, Walked::Held),
            ("a handshake's unit", handshake, false, 1, Walked::Held),
            ("nothing after a unit", says_more(1), false, 2, Walked::Held),
            ("nothing at first", says_more(0), false, 1, Walked::Done),
        ];
        for (name, mut rx, closed, takes, walked) in cases {
            let mut hand = Hand { handed: 0, closed };
            assert_eq!(
                FaceRead::over(&mut rx).walk(ReadInput::Resume, 0, &mut hand),
                walked,
                "{name}"
            );
            assert_eq!((rx.takes, rx.asks.get()), (takes, 1), "{name}");
        }
        for (units, walked) in [(0, Walked::Done), (1, Walked::Held)] {
            let mut rx = Told::giving(units);
            let told = FaceRead::over(&mut rx).serve(0, &mut Hand::default());
            assert_eq!((told, rx.takes, rx.asks.get()), (walked, 0, 1), "{units}");
        }
    }

    /// Turned red by a batch walked other than by the face's receive, or read past.
    #[test]
    fn a_batch_is_walked_by_the_faces_receive() {
        let mut rx = Rx::holding(2, true);
        let mut hand = Hand::default();
        let mut read = FaceRead::over(&mut rx);
        let walked = read.walk_handed(LentDatagram::bytes(&[0, 1]), 0, &mut hand);
        assert_eq!(walked, Walked::Done);
        assert_eq!(read.taken(), 1);
        assert_eq!((rx.batches, rx.held, rx.served), (1, 2, 0));
    }

    /// A hand that counts what it is handed in a count it borrows.
    struct Tally<'a>(&'a mut usize);

    impl EventSink for Tally<'_> {
        fn record(&mut self, _record: InPlaceRecord<'_, '_>) {
            *self.0 += 1;
        }

        fn event(&mut self, _event: IterationEvent<'_, '_>) {
            *self.0 += 1;
        }

        fn takes_units(&mut self, _begun: bool) {}
    }

    /// The hand a walk beside the receive made is let go of by the walk's return, with all it was
    /// handed, through another's hand as through none. Turned red by a walk that keeps its hand
    /// past its return or reads into another (the count told at its end not the units the link
    /// held).
    #[test]
    fn a_walk_beside_its_receive_lets_its_hand_go_as_it_returns() {
        /// A hand that tells what it was handed as it goes.
        struct Ends<'a> {
            count: usize,
            told: &'a core::cell::Cell<Option<usize>>,
        }

        impl EventSink for Ends<'_> {
            fn event(&mut self, _event: IterationEvent<'_, '_>) {
                self.count += 1;
            }

            fn takes_units(&mut self, _begun: bool) {}
        }

        impl Drop for Ends<'_> {
            fn drop(&mut self) {
                self.told.set(Some(self.count));
            }
        }

        let told = core::cell::Cell::new(None);
        let mut read = FaceRead::new(Rx::holding(2, true), ());
        let resume = ThroughInput::Walk(ReadInput::Resume);
        let hand = |_: &mut ()| {
            Some(Ends {
                count: 0,
                told: &told,
            })
        };
        assert_eq!(
            read.walk_beside(|rx| rx, hand).step(resume, 0),
            Some(Walked::Done)
        );
        assert_eq!(told.take(), Some(2));
        read.rx_mut().held = 1;
        assert_eq!(
            read.walk_beside(|rx| rx, hand)
                .step_through(resume, 0, |hand, step| step(hand)),
            Some(Walked::Done)
        );
        assert_eq!(told.take(), Some(1));
    }

    /// A read that owns its receive and makes each walk's hand of what it owns beside it walks
    /// as a borrowed one does, counts across its walks, and walks nothing where no hand is made.
    /// Turned red by a walk made with no hand, or a count that starts again at each walk.
    #[test]
    fn an_owned_read_makes_its_hand_of_what_lies_beside_it() {
        let mut read = FaceRead::new(Rx::holding(2, true), Some(0_usize));
        assert_eq!(
            read.walk_beside(|rx| rx, |count| count.as_mut().map(Tally))
                .step(ThroughInput::Walk(ReadInput::Resume), 0),
            Some(Walked::Done)
        );
        assert_eq!(read.taken(), 2);
        assert_eq!(*read.beside(), Some(2), "each unit handed");
        read.rx_mut().held = 1;
        *read.beside_mut() = None;
        assert_eq!(
            read.walk_beside(|rx| rx, |count| count.as_mut().map(Tally))
                .step(ThroughInput::Walk(ReadInput::Resume), 0),
            None,
            "no hand, no walk"
        );
        assert_eq!((read.taken(), read.rx().held), (2, 1));
        let (rx, count) = read.parts_mut();
        rx.held = 0;
        *count = Some(0);
        assert_eq!(
            read.walk_beside(|rx| rx, |count| count.as_mut().map(Tally))
                .step(ThroughInput::Walk(ReadInput::Resume), 0),
            Some(Walked::Done)
        );
        assert_eq!(read.rx().served, 1, "a walk that took nothing served");
    }

    /// A walk run through another hand, as a router's read of a face wraps the session's, reads
    /// the receive through the hand it is handed and nothing else: what that hand answers is what
    /// the walk reads, what it passes on reaches the session's hand, and a `through` that runs no
    /// walk walks nothing. Turned red by a walk that reads past the wrapping hand to the session's
    /// (three units taken, not one), or one made where `through` ran none.
    #[test]
    fn a_walk_through_another_hand_reads_what_that_hand_answers() {
        struct Wrap<'a> {
            host: &'a mut dyn EventSink,
            seen: usize,
        }

        impl EventSink for Wrap<'_> {
            fn event(&mut self, event: IterationEvent<'_, '_>) {
                self.seen += 1;
                self.host.event(event);
            }

            fn reads_on(&self) -> bool {
                false
            }

            fn takes_units(&mut self, begun: bool) {
                self.host.takes_units(begun);
            }
        }

        let mut read = FaceRead::new(Rx::holding(3, true), Some(0_usize));
        let mut seen = 0;
        let walked = read
            .walk_beside(|rx| rx, |count| count.as_mut().map(Tally))
            .step_through(ThroughInput::Walk(ReadInput::Resume), 0, |host, step| {
                let mut wrap = Wrap { host, seen: 0 };
                step(&mut wrap);
                seen = wrap.seen;
            });
        assert_eq!(walked, Some(Walked::Held), "the units not read stay held");
        assert_eq!(read.taken(), 1, "the wrapping hand reads no further unit");
        assert_eq!(seen, 1, "the unit went through the wrapping hand");
        assert_eq!(*read.beside(), Some(1), "and on to the session's hand");
        assert_eq!(
            read.walk_beside(|rx| rx, |count| count.as_mut().map(Tally))
                .step_through(ThroughInput::Walk(ReadInput::Resume), 0, |_, _| {}),
            None,
            "CONTROL: no walk run, none walked"
        );
        assert_eq!((read.taken(), read.rx().held), (1, 2));
    }

    /// The hand a wrapping read passes on takes the session's lock where the walk asks for it, and
    /// holds its sends round a step of the read that writes on the link. Turned red by an
    /// `Around` that does not pass either asking on.
    #[test]
    fn a_walk_through_another_hand_asks_that_hand_to_hold_its_lock() {
        struct Asked(usize, usize);

        impl EventSink for Asked {
            fn event(&mut self, _event: IterationEvent<'_, '_>) {}

            fn hold(&mut self) {
                self.0 += 1;
            }

            fn sends(&mut self, waits: bool, mut step: crate::thin_call::Step<'_>) -> bool {
                self.1 += 1;
                if waits {
                    step.call();
                }
                waits
            }

            fn takes_units(&mut self, _begun: bool) {}
        }

        let mut asked = Asked(0, 0);
        let mut stepped = 0;
        Around(&mut asked).hold();
        assert!(Around(&mut asked).sends(true, crate::thin_call::Step::new(&mut || stepped += 1)));
        assert!(
            !Around(&mut asked).sends(false, crate::thin_call::Step::new(&mut || stepped += 1)),
            "a step the hand did not run is told so"
        );
        assert_eq!((asked.0, asked.1), (1, 2));
        assert_eq!(stepped, 1, "the step that waits is run once");
    }

    /// The step that answers a peer's OpenSyn reaches the hand a wrapping read passes on as that
    /// step, run once by whoever holds the link's sends for it; a hand that says nothing of it runs
    /// it as any step it waits for. Turned red by an `Around` that does not pass `opens` on, or a
    /// default of it that runs the step past the hand's hold of its sends.
    #[cfg(feature = "session-unicast-accept")]
    #[test]
    fn the_step_that_answers_an_open_reaches_the_hand_as_that_step() {
        struct Opened<const SAYS: bool> {
            opens: usize,
            waited: Vec<bool>,
        }

        impl EventSink for Opened<true> {
            fn event(&mut self, _event: IterationEvent<'_, '_>) {}

            fn opens(&mut self, mut step: crate::thin_call::Step<'_>) {
                self.opens += 1;
                step.call();
            }

            fn takes_units(&mut self, _begun: bool) {}
        }

        impl EventSink for Opened<false> {
            fn event(&mut self, _event: IterationEvent<'_, '_>) {}

            fn sends(&mut self, waits: bool, mut step: crate::thin_call::Step<'_>) -> bool {
                self.waited.push(waits);
                step.call();
                true
            }

            fn takes_units(&mut self, _begun: bool) {}
        }

        let mut stepped = 0;
        let mut says = Opened::<true> {
            opens: 0,
            waited: Vec::new(),
        };
        Around(&mut says).opens(crate::thin_call::Step::new(&mut || stepped += 1));
        assert_eq!((says.opens, says.waited.len()), (1, 0));
        let mut says_none = Opened::<false> {
            opens: 0,
            waited: Vec::new(),
        };
        Around(&mut says_none).opens(crate::thin_call::Step::new(&mut || stepped += 1));
        assert_eq!((says_none.opens, says_none.waited), (0, vec![true]));
        assert_eq!(stepped, 2, "each step is run once");
    }

    /// A take of whole units through a wrapping read begins and ends as the hand the read passes
    /// on says, so a run of a peer's units is one take whether a router reads the face. Turned red
    /// by an `Around` that does not pass `takes_units` on.
    #[test]
    fn a_walk_through_another_hand_takes_units_as_that_hand_says() {
        struct Runs {
            takes: [Option<bool>; 2],
        }

        impl EventSink for Runs {
            fn event(&mut self, _event: IterationEvent<'_, '_>) {}

            fn takes_units(&mut self, begun: bool) {
                self.takes[usize::from(!begun)] = Some(begun);
            }
        }

        let mut runs = Runs { takes: [None; 2] };
        let mut around = Around(&mut runs);
        around.takes_units(true);
        around.takes_units(false);
        assert_eq!(runs.takes, [Some(true), Some(false)]);
    }

    /// Whether parts are heard is what the hand a wrapping read passes on says, and one that says
    /// nothing hears none. Turned red by an `Around` that does not pass `hears_parts` on.
    #[cfg(feature = "reply-loss-marks")]
    #[test]
    fn a_walk_through_another_hand_hears_parts_as_that_hand_says() {
        struct Hears;

        impl EventSink for Hears {
            fn event(&mut self, _event: IterationEvent<'_, '_>) {}

            fn hears_parts(&mut self) -> bool {
                true
            }

            fn takes_units(&mut self, _begun: bool) {}
        }

        assert!(Around(&mut Hears).hears_parts());
        assert!(!Around(&mut |_: IterationEvent<'_, '_>| {}).hears_parts());
    }

    /// A receive whose every datagram is one record lent, a declaration, handed through the walk's
    /// sink as the one receive walk hands a record it read (`report_lent_record`).
    #[cfg(all(
        feature = "alloc",
        feature = "codec-frame",
        feature = "codec-declare",
        feature = "rx-control"
    ))]
    struct Declares;

    #[cfg(all(
        feature = "alloc",
        feature = "codec-frame",
        feature = "codec-declare",
        feature = "rx-control"
    ))]
    impl FaceRx for Declares {
        fn take<F: EventSink>(&mut self, _now_ms: u64, _on: bool, _sink: &mut F) -> TakeEnd {
            TakeEnd::Nothing
        }

        fn serve<F: EventSink>(&mut self, _now_ms: u64, _sink: &mut F) -> bool {
            false
        }

        fn over(&mut self) -> bool {
            false
        }

        fn established(&self) -> bool {
            true
        }
    }

    #[cfg(all(
        feature = "alloc",
        feature = "codec-frame",
        feature = "codec-declare",
        feature = "rx-control"
    ))]
    impl HandedRx for Declares {
        fn walk_datagram<F: EventSink>(
            &mut self,
            _datagram: LentDatagram<'_>,
            _now_ms: u64,
            sink: &mut F,
        ) {
            use sce_forge_runtime::codec::SceCursor;
            let wire = fx::stamped(fx::declare(fx::decl_subscriber(9, 0, Some("home/sub"))))
                .try_as_borrowed()
                .expect("a borrowed view")
                .encode_to_vec();
            let declare = wz_codecs::declare::DeclareView::decode(&mut SceCursor::new(&wire))
                .expect("it decodes");
            crate::driver_loop::report_lent_record(
                crate::network_message::WalkedRecord::Lent(
                    crate::driver_loop::RecordView::Declare(&declare),
                ),
                crate::driver_loop::RecordPlace::of_frame(true, 0, crate::qos::Priority::DEFAULT),
                sink,
            );
        }
    }

    /// A hand that judges every record, refusing each where `refuses`, and counts what it is
    /// handed.
    #[cfg(all(
        feature = "alloc",
        feature = "codec-frame",
        feature = "codec-declare",
        feature = "rx-control"
    ))]
    struct Judges {
        judges: bool,
        refuses: bool,
        asked: usize,
        handed: usize,
    }

    #[cfg(all(
        feature = "alloc",
        feature = "codec-frame",
        feature = "codec-declare",
        feature = "rx-control"
    ))]
    impl EventSink for Judges {
        fn record(&mut self, _record: InPlaceRecord<'_, '_>) {
            self.handed += 1;
        }

        fn event(&mut self, _event: IterationEvent<'_, '_>) {}

        fn judges(&self) -> bool {
            self.judges
        }

        fn admit(
            &mut self,
            _facts: &crate::judged::JudgedFacts<'_>,
        ) -> crate::driver_loop::Admission {
            self.asked += 1;
            if self.refuses {
                crate::driver_loop::Admission::Drop
            } else {
                crate::driver_loop::Admission::Deliver
            }
        }

        fn takes_units(&mut self, _begun: bool) {}
    }

    /// A hand's judgement is asked through the walk, the hand itself the sink the face's receive
    /// hands what it reads to: a hand that refuses every record is handed none of a batch, one
    /// that admits it is handed it after it was asked, and one that judges nothing is handed it
    /// unasked (CONTROL). Turned red by a walk that hands the receive a sink other than the hand,
    /// which answers its own defaults rather than the hand's `judges` and `admit`.
    #[cfg(all(
        feature = "alloc",
        feature = "codec-frame",
        feature = "codec-declare",
        feature = "rx-control"
    ))]
    #[test]
    fn a_hosts_judgement_is_asked_through_the_walk() {
        for (judges, refuses, asked, handed) in [
            (false, false, 0, 1),
            (true, false, 1, 1),
            (true, true, 1, 0),
        ] {
            let mut hand = Judges {
                judges,
                refuses,
                asked: 0,
                handed: 0,
            };
            let mut rx = Declares;
            let mut read = FaceRead::over(&mut rx);
            let walked = read.walk_handed(LentDatagram::bytes(&[0]), 0, &mut hand);
            assert_eq!(walked, Walked::Done);
            assert_eq!(
                (hand.asked, hand.handed),
                (asked, handed),
                "judges: {judges}, refuses: {refuses}"
            );
        }
    }
}
