// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The walk of a face's read: what the face's receive reads of its link handed to the session
//! through one hand ([`RecordHand`]), under the face's own read slot and with no session lock,
//! each record handed before the next is read.
//!
//! The walk is the one body of a face's read step whatever drives the read: the run of units the
//! link already took from its stack, with the session's bookkeeping after its first unit where the
//! face's time came, so the lease is judged after what the peer sent last, and the bookkeeping
//! where the run took none, which tells the session of a link that is gone. The receive itself
//! ([`FaceRx`]) is the face's: the walk names none of its types, so the hand is the only way the
//! read reaches the session.

use crate::drive::LentDatagram;
use crate::driver_loop::{EventSink, InPlaceFragment, InPlaceRecord, IterationEvent};

/// What a walk of a face's read is handed.
#[derive(Clone, Copy)]
pub enum ReadInput<'b> {
    /// A datagram the face's link lent, walked by the face's receive where it lies.
    Batch(LentDatagram<'b>),
    /// Go on in what the face's link holds: the datagram a walk stopped in after the calls owed
    /// were made, then each unit the link already took from its stack behind it.
    Resume,
    /// The face's own time came (its lease, its keep-alive, what was asked of its session from
    /// outside): the first unit of what the link holds, then the session's bookkeeping, then the
    /// rest of what the link holds, as `Resume` reads it, so the lease is judged after what the
    /// peer sent last.
    Due,
}

/// How a walk of a face's read ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Walked {
    /// What the input held is walked.
    Done,
    /// A record handed pinned rows whose calls are owed ([`RecordHand::owes`]): they are made
    /// with no lock held, then the walk goes on with [`ReadInput::Resume`].
    Owed,
    /// The face's link session ended: the next look at the face's life tells it.
    Ended,
}

/// Where the records a walk reads reach the session: the one way the read half of a face reaches
/// the session half. Each method is called with no session lock held; a hand takes the lock for
/// a record and lets it go before it calls what the record reached.
pub trait RecordHand {
    /// One record of a frame, lent where the frame lies, handed before the next is read.
    fn record(&mut self, record: InPlaceRecord<'_, '_>);

    /// What the walk read that is no record lent of a frame: a frame copied whole, a verdict of
    /// the link's timers, the link's loss, the session's own wake.
    fn event(&mut self, event: IterationEvent<'_, '_>);

    /// One inbound fragment, staged where its unit lies. Defaults to the event that carries it; a
    /// hand none of whose planes reads a fragment answers nothing, the chain it completes reaching
    /// the hand as records all the same.
    fn fragment(&mut self, fragment: InPlaceFragment<'_>) {
        self.event(IterationEvent::InPlaceFragment(fragment));
    }

    /// The records of the frame just walked are handed: a hand that put off what follows each
    /// record of a run does it now. Defaults to nothing.
    fn end_records(&mut self) {}

    /// Whether the walk hands another record of the frame now. Defaults to `true`.
    fn takes_another(&mut self) -> bool {
        true
    }

    /// Whether the walk reads another unit of the link's input: a hand whose session closed
    /// reads none past the unit it was handed. Defaults to `true`.
    fn reads_on(&self) -> bool {
        true
    }

    /// Whether a record handed pinned rows whose calls are owed before the next record is read:
    /// the walk stops after it ([`Walked::Owed`]). Defaults to `false`.
    fn owes(&self) -> bool {
        false
    }

    /// Whether this hand judges the records it is handed ([`Self::admit`]), as a host's sink
    /// does ([`EventSink::judges`]): a hand that states an ingress answers `true`. Defaults to
    /// `false`, so a hand with no policy has no record's facts read.
    #[cfg(feature = "alloc")]
    fn judges(&self) -> bool {
        false
    }

    /// Whether the record whose facts are `facts` is handed at all, asked once for each record
    /// before it is handed and only of a hand that judges ([`EventSink::admit`]). Defaults to
    /// handing it as it was read.
    #[cfg(feature = "alloc")]
    fn admit(&mut self, _facts: &crate::judged::JudgedFacts<'_>) -> crate::driver_loop::Admission {
        crate::driver_loop::Admission::Deliver
    }
}

/// A hand lent as a reference, or as an object a host hands its read, is the hand it lends.
impl<H: RecordHand + ?Sized> RecordHand for &mut H {
    fn record(&mut self, record: InPlaceRecord<'_, '_>) {
        (**self).record(record);
    }

    fn event(&mut self, event: IterationEvent<'_, '_>) {
        (**self).event(event);
    }

    fn fragment(&mut self, fragment: InPlaceFragment<'_>) {
        (**self).fragment(fragment);
    }

    fn end_records(&mut self) {
        (**self).end_records();
    }

    fn takes_another(&mut self) -> bool {
        (**self).takes_another()
    }

    fn reads_on(&self) -> bool {
        (**self).reads_on()
    }

    fn owes(&self) -> bool {
        (**self).owes()
    }

    #[cfg(feature = "alloc")]
    fn judges(&self) -> bool {
        (**self).judges()
    }

    #[cfg(feature = "alloc")]
    fn admit(&mut self, facts: &crate::judged::JudgedFacts<'_>) -> crate::driver_loop::Admission {
        (**self).admit(facts)
    }
}

/// The receive of one face as its walk drives it: the face's link, its link session and the
/// Router its fragments are staged in, each step handed the sink the walk reads into.
pub trait FaceRx {
    /// `datagram`, a unit of the link's input its owner read, walked at `now_ms`.
    fn walk_datagram<F: EventSink>(
        &mut self,
        datagram: LentDatagram<'_>,
        now_ms: u64,
        sink: &mut F,
    );

    /// One unit of what the link holds walked at `now_ms`: whether one was taken.
    fn take_held<F: EventSink>(&mut self, now_ms: u64, sink: &mut F) -> bool;

    /// The session's bookkeeping at `now_ms`, with no input taken: whether the session ended.
    fn serve<F: EventSink>(&mut self, now_ms: u64, sink: &mut F) -> bool;

    /// A reading of the session's clock now, in the milliseconds its timers count, and whether
    /// the session's own time came by it (a timer of its due, or a request from outside its
    /// loop): what a run of the link's input reads between two units ([`FaceRead::walk`]).
    fn time_now(&mut self) -> (u64, bool);

    /// Whether the link holds input it already took from its stack.
    fn holds_input(&self) -> bool;

    /// Whether what the link holds includes a whole unit the next take hands over with no read
    /// of its stack: what a run goes on through past its first unit. A stream link whose last
    /// read filled its buffer holds input whose rest is still in the stack, which only a read
    /// brings. Provided as [`Self::holds_input`], for a link whose input is held a unit at a time.
    fn holds_whole_unit(&self) -> bool {
        self.holds_input()
    }

    /// Whether the link's handshake completed: a unit of a link in its handshake is the last of
    /// its walk, the face's life bringing the link up at its next look.
    fn established(&self) -> bool;
}

/// The read half's walk of one face: the face's receive `R`, which the read owns where the face's
/// row holds it, what the hand each walk hands records to is made of (`B`), owned beside the
/// receive, and the units of the link's input its walks took, counted modulo `usize` so the
/// difference of two readings is the units taken between them.
pub struct FaceRead<R, B = ()> {
    rx: R,
    beside: B,
    taken: usize,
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

    /// The units of the link's input the walks of this read took, modulo `usize`.
    pub fn taken(&self) -> usize {
        self.taken
    }
}

impl<R: FaceRx, B> FaceRead<R, B> {
    /// Walk `input` at `now_ms`, each record handed to `hand` before the next is read.
    ///
    /// A run of what the link holds goes on, on a link whose session was established before the
    /// walk, through every whole unit the link already took from its stack: the wait and the look
    /// at the life are paid once for what one receive brought, as zenoh-pico's read of a peer's
    /// socket processes what the read left behind its first batch before it waits again
    /// (`vendor/zenoh-pico/src/transport/unicast/read.c` @
    /// `static z_result_t _zp_unicast_process_peer_event(`). Past its first unit the run reads
    /// nothing more of the stack ([`FaceRx::holds_whole_unit`]), as that read takes one receive
    /// of each peer in turn: a peer that keeps its stream full would otherwise hold the run, and
    /// the read of every other face of the session, for as long as it sends. A run that took
    /// nothing serves the session, which tells it of a link that is gone.
    pub fn walk<H: RecordHand>(
        &mut self,
        input: ReadInput<'_>,
        now_ms: u64,
        hand: &mut H,
    ) -> Walked {
        walk_rx(&mut self.rx, &mut self.taken, input, now_ms, hand)
    }

    /// [`Self::walk`] with the hand `hand` makes of what is owned beside the receive: `None`,
    /// with nothing walked, where it makes none.
    pub fn walk_beside<'s, H: RecordHand>(
        &'s mut self,
        input: ReadInput<'_>,
        now_ms: u64,
        hand: impl FnOnce(&'s mut B) -> Option<H>,
    ) -> Option<Walked> {
        let Self { rx, beside, taken } = self;
        let mut hand = hand(beside)?;
        Some(walk_rx(rx, taken, input, now_ms, &mut hand))
    }
}

/// The body of [`FaceRead::walk`]: `input` walked at `now_ms` by `rx`, each record handed to
/// `hand`, each unit taken counted in `taken`.
fn walk_rx<R: FaceRx, H: RecordHand>(
    rx: &mut R,
    taken: &mut usize,
    input: ReadInput<'_>,
    now_ms: u64,
    hand: &mut H,
) -> Walked {
    // Read before the walk: a link the walk establishes is brought up by the next look at its
    // life, before which nothing behind its handshake is read.
    let settled = rx.established();
    let mut sink = HandSink::new(hand);
    let due = match input {
        ReadInput::Batch(datagram) => {
            rx.walk_datagram(datagram, now_ms, &mut sink);
            *taken = taken.wrapping_add(1);
            return if sink.hand.owes() {
                Walked::Owed
            } else {
                Walked::Done
            };
        }
        ReadInput::Due => true,
        ReadInput::Resume => false,
    };
    // Where the face's time came, its bookkeeping is served after the first unit of what the
    // link holds and before the rest, as a turn of the transport serves it
    // (`UnicastTransport::begin_input`, `InputTurn::end`): the lease is judged after what the
    // peer sent last. A read that comes after the lease's deadline, its thread held up behind
    // the session's lock or on a busy host, then finds the peer's keep-alive in the link before
    // the lease is judged, and does not take a peer heard within its lease for lost; a link that
    // keeps sending holds the bookkeeping off for one unit at most. A walk that takes nothing
    // serves it all the same, which tells the session of a link that is gone.
    //
    // A run that goes on past its first unit reads the session's clock between two units and
    // serves the session when its time came (its lease, the keep-alive it owes, a request from
    // outside its loop), at that reading, as a turn of the transport hands its timers the time
    // after every datagram: a peer that keeps the link holding input for as long as it sends
    // would otherwise hold off this end's keep-alive and its judge of the peer's lease for the
    // whole run, and the run's units would be stamped at the clock it began at.
    let mut now_ms = now_ms;
    let mut took = false;
    let mut served = false;
    while rx.take_held(now_ms, &mut sink) {
        took = true;
        *taken = taken.wrapping_add(1);
        // A record that owes calls is the last the walk hands: they are made before anything
        // else, and bookkeeping still due is served by the face's next walk.
        if sink.hand.owes() {
            return Walked::Owed;
        }
        if due && !served {
            served = true;
            if rx.serve(now_ms, &mut sink) {
                return Walked::Ended;
            }
        }
        if sink.hand.owes() || !settled || !rx.holds_whole_unit() || !sink.hand.reads_on() {
            break;
        }
        let (at, due_now) = rx.time_now();
        now_ms = at;
        if due_now && rx.serve(now_ms, &mut sink) {
            return Walked::Ended;
        }
    }
    if sink.hand.owes() {
        return Walked::Owed;
    }
    if !took && rx.serve(now_ms, &mut sink) {
        return Walked::Ended;
    }
    Walked::Done
}

/// A receive the read borrows is walked as the receive itself: a walk over a receive owned
/// elsewhere.
impl<R: FaceRx + ?Sized> FaceRx for &mut R {
    fn walk_datagram<F: EventSink>(
        &mut self,
        datagram: LentDatagram<'_>,
        now_ms: u64,
        sink: &mut F,
    ) {
        (**self).walk_datagram(datagram, now_ms, sink);
    }

    fn take_held<F: EventSink>(&mut self, now_ms: u64, sink: &mut F) -> bool {
        (**self).take_held(now_ms, sink)
    }

    fn serve<F: EventSink>(&mut self, now_ms: u64, sink: &mut F) -> bool {
        (**self).serve(now_ms, sink)
    }

    fn time_now(&mut self) -> (u64, bool) {
        (**self).time_now()
    }

    fn holds_input(&self) -> bool {
        (**self).holds_input()
    }

    fn holds_whole_unit(&self) -> bool {
        (**self).holds_whole_unit()
    }

    fn established(&self) -> bool {
        (**self).established()
    }
}

/// A walk's hand as the face's receive takes it ([`EventSink`]): a receive that hands what it
/// reads to a sink it holds as an object (a group's) hands it to a hand through this.
pub struct HandSink<'h, H: ?Sized> {
    hand: &'h mut H,
}

impl<'h, H: RecordHand + ?Sized> HandSink<'h, H> {
    /// The sink of `hand`.
    pub fn new(hand: &'h mut H) -> Self {
        Self { hand }
    }
}

impl<H: RecordHand + ?Sized> EventSink for HandSink<'_, H> {
    fn event(&mut self, event: IterationEvent<'_, '_>) {
        self.hand.event(event);
    }

    fn record(&mut self, record: InPlaceRecord<'_, '_>) {
        self.hand.record(record);
    }

    fn fragment(&mut self, fragment: InPlaceFragment<'_>) {
        self.hand.fragment(fragment);
    }

    // A record that owes calls ends the frame's walk before the next: the walk goes on from there
    // once they are made.
    fn takes_another(&mut self) -> bool {
        !self.hand.owes() && self.hand.takes_another()
    }

    fn end_records(&mut self) {
        self.hand.end_records();
    }

    #[cfg(feature = "alloc")]
    fn judges(&self) -> bool {
        self.hand.judges()
    }

    #[cfg(feature = "alloc")]
    fn admit(&mut self, facts: &crate::judged::JudgedFacts<'_>) -> crate::driver_loop::Admission {
        self.hand.admit(facts)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A face's receive that hands one event a unit: `held` units in its link, a session that
    /// ends at a serve where `ends`, established or not.
    struct Rx {
        held: usize,
        established: bool,
        ends: bool,
        served: usize,
        batches: usize,
    }

    impl Rx {
        fn holding(held: usize, established: bool) -> Self {
            Self {
                held,
                established,
                ends: false,
                served: 0,
                batches: 0,
            }
        }
    }

    impl FaceRx for Rx {
        fn walk_datagram<F: EventSink>(
            &mut self,
            _datagram: LentDatagram<'_>,
            _now_ms: u64,
            sink: &mut F,
        ) {
            self.batches += 1;
            sink.event(IterationEvent::AppWake);
        }

        fn take_held<F: EventSink>(&mut self, _now_ms: u64, sink: &mut F) -> bool {
            if self.held == 0 {
                return false;
            }
            self.held -= 1;
            sink.event(IterationEvent::AppWake);
            true
        }

        fn serve<F: EventSink>(&mut self, _now_ms: u64, _sink: &mut F) -> bool {
            self.served += 1;
            self.ends
        }

        fn time_now(&mut self) -> (u64, bool) {
            (0, false)
        }

        fn holds_input(&self) -> bool {
            self.held > 0
        }

        fn established(&self) -> bool {
            self.established
        }
    }

    /// A hand that counts what it is handed, owes calls once it was handed `owes_at` of them, and
    /// reads no further unit once `closed`.
    #[derive(Default)]
    struct Hand {
        handed: usize,
        owes_at: Option<usize>,
        closed: bool,
    }

    impl RecordHand for Hand {
        fn record(&mut self, _record: InPlaceRecord<'_, '_>) {
            self.handed += 1;
        }

        fn event(&mut self, _event: IterationEvent<'_, '_>) {
            self.handed += 1;
        }

        fn reads_on(&self) -> bool {
            !self.closed
        }

        fn owes(&self) -> bool {
            self.owes_at.is_some_and(|at| self.handed >= at)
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

    /// Turned red by a run that reads past the unit of a link still in its handshake.
    #[test]
    fn a_link_in_its_handshake_is_read_a_unit_a_walk() {
        let mut rx = Rx::holding(3, false);
        let mut hand = Hand::default();
        let mut read = FaceRead::over(&mut rx);
        assert_eq!(read.walk(ReadInput::Resume, 0, &mut hand), Walked::Done);
        assert_eq!(read.taken(), 1);
        assert_eq!(
            rx.held, 2,
            "what follows the handshake waits for the life's look"
        );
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
        fn walk_datagram<F: EventSink>(
            &mut self,
            _datagram: LentDatagram<'_>,
            _now_ms: u64,
            sink: &mut F,
        ) {
            self.heard = true;
            sink.event(IterationEvent::AppWake);
        }

        fn take_held<F: EventSink>(&mut self, _now_ms: u64, sink: &mut F) -> bool {
            if self.held == 0 {
                return false;
            }
            self.held -= 1;
            self.heard = true;
            sink.event(IterationEvent::AppWake);
            true
        }

        fn serve<F: EventSink>(&mut self, _now_ms: u64, _sink: &mut F) -> bool {
            self.served += 1;
            !core::mem::replace(&mut self.heard, false)
        }

        fn time_now(&mut self) -> (u64, bool) {
            (0, false)
        }

        fn holds_input(&self) -> bool {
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

    /// A face's receive whose peer keeps its link holding input: `held` units, its clock one
    /// millisecond a unit taken, its session's time due once `due_at` milliseconds have passed;
    /// each serve noted with the clock it was given, and the clock each unit was taken at.
    struct Flooded {
        held: usize,
        clock: u64,
        due_at: u64,
        served_at: Option<u64>,
        serves: usize,
        last_taken_at: u64,
    }

    impl FaceRx for Flooded {
        fn walk_datagram<F: EventSink>(
            &mut self,
            _datagram: LentDatagram<'_>,
            _now_ms: u64,
            _sink: &mut F,
        ) {
        }

        fn take_held<F: EventSink>(&mut self, now_ms: u64, sink: &mut F) -> bool {
            if self.held == 0 {
                return false;
            }
            self.held -= 1;
            self.clock += 1;
            self.last_taken_at = now_ms;
            sink.event(IterationEvent::AppWake);
            true
        }

        fn serve<F: EventSink>(&mut self, now_ms: u64, _sink: &mut F) -> bool {
            self.serves += 1;
            self.served_at = Some(now_ms);
            self.due_at = u64::MAX;
            false
        }

        fn holds_input(&self) -> bool {
            self.held > 0
        }

        fn established(&self) -> bool {
            true
        }

        fn time_now(&mut self) -> (u64, bool) {
            (self.clock, self.clock >= self.due_at)
        }
    }

    /// A run over a link its peer keeps holding input serves the session when its time comes in
    /// the run, at a fresh reading of its clock, and takes the units after it at that reading:
    /// a peer that sends faster than this end reads cannot hold off this end's keep-alive or its
    /// judge of the peer's lease. The CONTROL is a run whose session's time does not come, which
    /// serves nothing. Turned red by a run that serves the session only at its start or where it
    /// took nothing (a listener read by such a run sends no keep-alive while a client floods it,
    /// and the client takes it for lost), or that takes every unit at the clock it began at.
    #[test]
    fn a_run_the_peer_keeps_going_serves_the_sessions_time_when_it_comes() {
        let flooded = |due_at| Flooded {
            held: 10,
            clock: 0,
            due_at,
            served_at: None,
            serves: 0,
            last_taken_at: 0,
        };
        let mut hand = Hand::default();
        let mut quiet = flooded(u64::MAX);
        assert_eq!(
            FaceRead::over(&mut quiet).walk(ReadInput::Resume, 0, &mut hand),
            Walked::Done
        );
        assert_eq!(
            (quiet.held, quiet.serves),
            (0, 0),
            "CONTROL: a run whose time does not come serves nothing"
        );
        let mut rx = flooded(4);
        assert_eq!(
            FaceRead::over(&mut rx).walk(ReadInput::Resume, 0, &mut hand),
            Walked::Done
        );
        assert_eq!(rx.held, 0, "the whole run taken");
        assert_eq!(
            (rx.serves, rx.served_at),
            (1, Some(4)),
            "served once, at the reading its time came by"
        );
        assert!(
            rx.last_taken_at >= 4,
            "the units after the serve are taken at a later reading"
        );
    }

    /// A face's receive over a stream its peer keeps full: each read of the stack brings
    /// `per_read` whole units and the part of one more, so the buffer it fills holds input whose
    /// rest is still in the stack until the stack's `left` units are read.
    struct Streamed {
        per_read: usize,
        left: usize,
        whole: usize,
        reads: usize,
    }

    impl FaceRx for Streamed {
        fn walk_datagram<F: EventSink>(
            &mut self,
            _datagram: LentDatagram<'_>,
            _now_ms: u64,
            _sink: &mut F,
        ) {
        }

        fn take_held<F: EventSink>(&mut self, _now_ms: u64, sink: &mut F) -> bool {
            if self.whole == 0 {
                if self.left == 0 {
                    return false;
                }
                let brought = self.per_read.min(self.left);
                self.left -= brought;
                self.whole = brought;
                self.reads += 1;
            }
            self.whole -= 1;
            sink.event(IterationEvent::AppWake);
            true
        }

        fn serve<F: EventSink>(&mut self, _now_ms: u64, _sink: &mut F) -> bool {
            false
        }

        fn time_now(&mut self) -> (u64, bool) {
            (0, false)
        }

        fn holds_input(&self) -> bool {
            self.whole > 0 || self.left > 0
        }

        fn holds_whole_unit(&self) -> bool {
            self.whole > 0
        }

        fn established(&self) -> bool {
            true
        }
    }

    /// A run over a stream its peer keeps full takes what one read of the stack brought and
    /// leaves the rest held for the next walk, so the read of a session with many faces turns to
    /// the next face, as zenoh-pico's read takes one receive of each peer in turn. The CONTROL is
    /// the next walk, which reads the stack again and takes what that read brought. Turned red by
    /// a run that goes on while its link holds input still to be read from the stack
    /// (`holds_input` in the place of `holds_whole_unit` in `walk_rx`, or a `&mut` receive that
    /// does not pass `holds_whole_unit` on): it takes every unit the peer sends, and a listener's
    /// other faces wait for as long as that peer sends, their queries past their timeouts.
    #[test]
    fn a_run_takes_what_one_read_of_the_stack_brought() {
        let mut rx = Streamed {
            per_read: 3,
            left: 1_000,
            whole: 0,
            reads: 0,
        };
        let mut hand = Hand::default();
        let mut read = FaceRead::over(&mut rx);
        assert_eq!(read.walk(ReadInput::Resume, 0, &mut hand), Walked::Done);
        assert_eq!(read.taken(), 3, "the units one read brought");
        assert_eq!(read.walk(ReadInput::Resume, 0, &mut hand), Walked::Done);
        assert_eq!(read.taken(), 6, "CONTROL: the next walk reads on");
        assert_eq!((rx.reads, rx.left), (2, 994));
        assert!(rx.holds_input(), "the rest is held for the next walk");
        assert_eq!(hand.handed, 6, "each unit handed once");
    }

    /// A record that owes calls stops the walk after it, and the resume hands the rest. Turned
    /// red by a walk that reads the next unit before the calls owed are made, or that serves the
    /// session in their place.
    #[test]
    fn a_record_that_owes_stops_the_walk_after_it() {
        let mut rx = Rx::holding(3, true);
        let mut hand = Hand {
            owes_at: Some(1),
            ..Hand::default()
        };
        let mut read = FaceRead::over(&mut rx);
        assert_eq!(read.walk(ReadInput::Resume, 0, &mut hand), Walked::Owed);
        assert_eq!(read.taken(), 1);
        hand.owes_at = None;
        assert_eq!(read.walk(ReadInput::Resume, 0, &mut hand), Walked::Done);
        assert_eq!(read.taken(), 3, "the resume reads on from the unit after");
        assert_eq!(rx.served, 0);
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
        assert_eq!(read.walk(ReadInput::Resume, 0, &mut hand), Walked::Done);
        assert_eq!(read.taken(), 1);
    }

    /// Turned red by a batch walked other than by the face's receive, or read past.
    #[test]
    fn a_batch_is_walked_by_the_faces_receive() {
        let mut rx = Rx::holding(2, true);
        let mut hand = Hand::default();
        let mut read = FaceRead::over(&mut rx);
        let walked = read.walk(ReadInput::Batch(LentDatagram::bytes(&[0, 1])), 0, &mut hand);
        assert_eq!(walked, Walked::Done);
        assert_eq!(read.taken(), 1);
        assert_eq!((rx.batches, rx.held, rx.served), (1, 2, 0));
    }

    /// A hand that counts what it is handed in a count it borrows.
    struct Tally<'a>(&'a mut usize);

    impl RecordHand for Tally<'_> {
        fn record(&mut self, _record: InPlaceRecord<'_, '_>) {
            *self.0 += 1;
        }

        fn event(&mut self, _event: IterationEvent<'_, '_>) {
            *self.0 += 1;
        }
    }

    /// A read that owns its receive and makes each walk's hand of what it owns beside it walks
    /// as a borrowed one does, counts across its walks, and walks nothing where no hand is made.
    /// Turned red by a walk made with no hand, or a count that starts again at each walk.
    #[test]
    fn an_owned_read_makes_its_hand_of_what_lies_beside_it() {
        let mut read = FaceRead::new(Rx::holding(2, true), Some(0_usize));
        assert_eq!(
            read.walk_beside(ReadInput::Resume, 0, |count| count.as_mut().map(Tally)),
            Some(Walked::Done)
        );
        assert_eq!(read.taken(), 2);
        assert_eq!(*read.beside(), Some(2), "each unit handed");
        read.rx_mut().held = 1;
        *read.beside_mut() = None;
        assert_eq!(
            read.walk_beside(ReadInput::Resume, 0, |count| count.as_mut().map(Tally)),
            None,
            "no hand, no walk"
        );
        assert_eq!((read.taken(), read.rx().held), (2, 1));
        let (rx, count) = read.parts_mut();
        rx.held = 0;
        *count = Some(0);
        assert_eq!(
            read.walk_beside(ReadInput::Resume, 0, |count| count.as_mut().map(Tally)),
            Some(Walked::Done)
        );
        assert_eq!(read.rx().served, 1, "a walk that took nothing served");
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
        fn walk_datagram<F: EventSink>(
            &mut self,
            _datagram: LentDatagram<'_>,
            _now_ms: u64,
            sink: &mut F,
        ) {
            use sce_forge_runtime::codec::SceCursor;
            let wire = crate::declare_build::build_declare_subscriber(9, 0, Some("home/sub"))
                .expect("build")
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

        fn take_held<F: EventSink>(&mut self, _now_ms: u64, _sink: &mut F) -> bool {
            false
        }

        fn serve<F: EventSink>(&mut self, _now_ms: u64, _sink: &mut F) -> bool {
            false
        }

        fn time_now(&mut self) -> (u64, bool) {
            (0, false)
        }

        fn holds_input(&self) -> bool {
            false
        }

        fn established(&self) -> bool {
            true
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
    impl RecordHand for Judges {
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
    }

    /// A hand's judgement is asked through the walk, the hand lent as an object as a host lends
    /// its read: a hand that refuses every record is handed none of a batch, one that admits it is
    /// handed it after it was asked, and one that judges nothing is handed it unasked (CONTROL).
    /// Turned red by a walk's sink that does not hand the hand's `judges` or `admit` on
    /// (`HandSink`), which hands the refused record too, or a lent hand that answers its own
    /// defaults rather than the hand's (`RecordHand for &mut H`).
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
            let lent: &mut dyn RecordHand = &mut hand;
            let mut rx = Declares;
            let mut read = FaceRead::over(&mut rx);
            let walked = read.walk(
                ReadInput::Batch(LentDatagram::bytes(&[0])),
                0,
                &mut &mut *lent,
            );
            assert_eq!(walked, Walked::Done);
            assert_eq!(
                (hand.asked, hand.handed),
                (asked, handed),
                "judges: {judges}, refuses: {refuses}"
            );
        }
    }

    /// Turned red by a sink that hands the receive another record of a frame after one that owes.
    #[test]
    fn a_hand_that_owes_takes_no_other_record_of_the_frame() {
        let mut hand = Hand::default();
        assert!(
            HandSink::new(&mut hand).takes_another(),
            "CONTROL: nothing owed"
        );
        hand.owes_at = Some(0);
        assert!(!HandSink::new(&mut hand).takes_another());
    }
}
