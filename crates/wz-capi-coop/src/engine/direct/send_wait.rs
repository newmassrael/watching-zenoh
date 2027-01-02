// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A program's wait until what its session was handed so far was taken by the links' sockets
//! (`Session::send_wait`), a barrier over what each link and group still holds of it.
//!
//! A send that returned left its message in one of three places: in the link's socket, in what the link
//! keeps for its socket's room, or in what the session holds for the link (a declaration, an answer, a
//! put, the batch a program keeps open). The wait goes over the links and the groups one after another
//! and passes each once a look at it, made with its send place held so that no send is half way,
//! finds nothing in the last two. What another thread is writing there holds the place, so it is waited
//! for like the rest. Of what a stream keeps the look takes the mark of the writes counted by then
//! (`SiteFacts::write_mark`) and waits until a writer drained that many, which it tells as it leaves
//! nothing owed: a program that goes on sending on a full link may be told late, and never early.
//!
//! The wait writes nothing of its own past the open batch: a session's read task writes what is held as
//! room comes, and a session the program steps is stepped by the wait's caller between two looks.
//!
//! Between two looks it sleeps until something may have come of what it waits for, never for a look's
//! time where anything tells: in the step, which waits for what a read waits for, or, where another
//! thread reads the session, until a pass of that read ends (`LinkRooms::pass_ended`), so that thread
//! alone waits for a link's room. What a batch window left is offered its room by the look and by no
//! reader, so that room is waited for here. A program that drives the session is told of nothing while it
//! waits, as its links move in its own steps: it is stepped look by look.

use super::*;
#[cfg(wz_behind_waiters)]
use crate::engine::PassesWatched;
use wz_runtime_coop::session_drive::{RestClock, LOOK_US};

/// How much of what a link's stack was handed before a look is to be drained.
#[cfg(wz_runtime_link_owes)]
type Handed = WriteMark;
/// A link of this build hands its stack each frame whole, so none is left to be drained.
#[cfg(not(wz_runtime_link_owes))]
type Handed = core::convert::Infallible;

/// The step a wait for what was sent asks its caller to have made ([`Session::step_to_send`]).
pub struct StepToSend<'a> {
    /// The most it waits, in microseconds.
    most_us: u64,
    /// Whether what it waits for still stands, asked in the reader's seat.
    still: &'a dyn Fn() -> bool,
}

/// What a look at a link or a group finds of what it was handed.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Holds {
    Nothing,
    /// Something that is written by whoever reads the session, or by the send that holds the place now.
    Unsent,
    /// What a batch window left and a look alone offers the link, whose stack is owed nothing else.
    #[cfg(wz_windows_wait)]
    Window,
    /// The place was held, and its holder let go of it before it was asked to tell.
    #[cfg(wz_place_waits)]
    LookAgain,
}

/// The wait between its looks.
struct Between {
    clock: RestClock,
    given_us: u64,
    /// Whether the session was stepped, with no wait, since the last rest.
    stepped: bool,
    /// Whether the last rest ended as the room of a window came: one that is of no use to it is there at
    /// the next ask too.
    #[cfg(wz_windows_wait)]
    room_came: bool,
}

/// Whether the link of `actions` has no room yet for what a batch window left on it, which is offered
/// it by the look that asks.
#[cfg(wz_windows_wait)]
pub(in crate::engine) fn holds_window<C: ClockSource + 'static, D: ?Sized + DynSink>(
    actions: &LinkActions<C, D>,
) -> bool {
    actions
        .batch_flush_after(0, u64::MAX)
        .is_ok_and(wz_session_core::session_actions::WindowSent::keeps)
}

impl<L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks>
    Session<L, C, Abi>
{
    /// Wait until every link and group wrote what the session was handed before this call, for
    /// `given_ms` of the session's clock at most: how many of them hold some of it still, and `None`
    /// for a session closed before the call. A link or a group that ends meanwhile holds nothing any
    /// more, nor does any once the session closes: what they had not written is counted lost.
    ///
    /// `step` has the session stepped as its program steps it, on the thread that may, by
    /// [`Self::step_to_send`], and answers what came of it: a step refused is none, the session's read task
    /// or another thread's step serving it.
    ///
    /// With `given_ms` 0, and from inside a call of the session's into the program, whose thread is
    /// the one that would write or hear the rest, each is looked at once and nothing is waited for.
    pub fn send_wait(
        &self,
        given_ms: u32,
        step: &dyn Fn(&StepToSend<'_>) -> Result<(), StepRefused>,
    ) -> Option<usize> {
        // The frames below hold the place the call is made from, which no look may take.
        if self.is_in_program_call() {
            return Some(1);
        }
        if self.shut().is_some() {
            return None;
        }
        self.send_open_batch();
        let given_us = if self.delivers_here() {
            0
        } else {
            u64::from(given_ms).saturating_mul(1_000)
        };
        let mut wait = Between {
            clock: RestClock::begun_at(self.read_out_clock_us(), super::super::host_us),
            given_us,
            stepped: false,
            #[cfg(wz_windows_wait)]
            room_came: false,
        };
        #[cfg(wz_behind_waiters)]
        let watched = self.rooms.watch_passes();
        let mut rows = self.direct.slots().flatten();
        let mut row = rows.next();
        let mut handed = None;
        while let Some(face) = row {
            // Ahead of the look: a pass that ends after it rings.
            #[cfg(wz_behind_waiters)]
            let seen = watched.rings();
            #[cfg(test)]
            self.takes.sent_looks.fetch_add(1, Ordering::Relaxed);
            let holds = self.look_at_sent(face, &mut handed);
            if holds == Holds::Nothing {
                handed = None;
                row = rows.next();
                continue;
            }
            let now_us = wait.clock.at(self.read_out_clock_us());
            let left_us = wait.given_us.saturating_sub(now_us);
            if self.shut().is_some() {
                return Some(0);
            }
            if left_us == 0 {
                let holds = |face| self.look_at_sent(face, &mut None) != Holds::Nothing;
                return Some(rows.filter(|&face| holds(face)).count().saturating_add(1));
            }
            #[cfg(wz_place_waits)]
            if holds == Holds::LookAgain {
                continue;
            }
            self.until_more_may_be_written(
                face,
                (holds, handed),
                step,
                #[cfg(wz_behind_waiters)]
                (&watched, seen),
                left_us,
                &mut wait,
            );
        }
        Some(0)
    }

    /// Pass the time until more of what `face` was found to hold (`holds`) may be written, `left_us` at
    /// most, by `step` where the session takes it: once, the caller looks again. `watched` is its watch of
    /// the readers' passes and the rings it read ahead of the look.
    #[inline(never)]
    fn until_more_may_be_written(
        &self,
        face: &DirectFace<L, C, Abi>,
        (holds, handed): (Holds, Option<Handed>),
        step: &dyn Fn(&StepToSend<'_>) -> Result<(), StepRefused>,
        #[cfg(wz_behind_waiters)] (watched, seen): (&PassesWatched<'_, L::Waits>, u32),
        left_us: u64,
        wait: &mut Between,
    ) {
        #[cfg(wz_windows_wait)]
        let window = holds == Holds::Window;
        #[cfg(not(wz_windows_wait))]
        let window = {
            let _ = (face, holds);
            false
        };
        // No step waits for the room of a window.
        let waits = !window && self.steps_wait();
        let alone = core::mem::take(&mut wait.stepped);
        if !alone {
            // By the mark of the look before it, which the caller's next look goes by too.
            let still = || {
                let mut mark = handed;
                self.look_at_sent(face, &mut mark) == Holds::Unsent
            };
            let asks = StepToSend {
                most_us: if waits { left_us } else { 0 },
                still: &still,
            };
            if step(&asks).is_ok() {
                if waits {
                    wait.clock.rested(left_us, true);
                }
                wait.stepped = !waits;
                return;
            }
        }
        #[cfg(wz_windows_wait)]
        if window && !core::mem::take(&mut wait.room_came) {
            // Nobody else serves what comes due in a session this thread steps.
            let left_us = if alone {
                let due_us = u64::from(self.due_ms_now()).saturating_mul(1_000);
                left_us.min(due_us.max(LOOK_US))
            } else {
                left_us
            };
            wait.room_came = self.rest_for_window(
                face,
                #[cfg(wz_behind_waiters)]
                seen,
                left_us,
                &mut wait.clock,
            );
            return;
        }
        // Another thread reads the session, and what it writes is told by the end of its pass. The room
        // of a window that was of no use to it is told by nobody.
        #[cfg(wz_behind_waiters)]
        if !alone && !window {
            let came = watched.rest(seen, left_us);
            wait.clock.rested(left_us, came);
            return;
        }
        let look_us = LOOK_US.min(left_us);
        super::super::sleep_idle(look_us);
        wait.clock.rested(look_us, false);
    }

    /// How often `reads` rang a wait for what was sent that stood beside it (`LinkRooms::watch_passes`).
    #[cfg(all(test, feature = "std", wz_behind_waiters))]
    pub(crate) fn rings_beside(&self, reads: impl FnOnce()) -> u32 {
        let watched = self.rooms.watch_passes();
        let before = watched.rings();
        reads();
        watched.rings().wrapping_sub(before)
    }

    /// Make the step a wait for what was sent asks for (`Self::send_wait`): a pass in the reader's seat where
    /// that is free, which waits only while what it waits for still stands as looked at there. Another
    /// thread's pass may have written it since the wait's own look, and tells nobody it did once this one
    /// sits. Nor is the seat waited for: the wait sleeps behind a reader in it.
    pub fn step_to_send(&self, step: &StepToSend<'_>) -> Result<(), StepRefused> {
        if step.most_us == 0 {
            return self.step_once(0);
        }
        self.step_beside_no_task(|| self.read_while(step.most_us, step.still))
    }

    /// Whether a step of the program's that is told to wait does: not in a session its program drives, or
    /// whose config has its reads wait for nothing.
    fn steps_wait(&self) -> bool {
        #[cfg(feature = "app-transport")]
        if self.program_drives() {
            return false;
        }
        #[cfg(any(feature = "listen", feature = "group"))]
        {
            self.program_wait_us(u64::MAX) != 0
        }
        #[cfg(not(any(feature = "listen", feature = "group")))]
        {
            self.idle_wait_us() != 0
        }
    }

    /// Rest until the socket of `face` has room, `left_us` at most, or a look's time where nothing tells
    /// of it: whether something came.
    #[cfg(wz_windows_wait)]
    fn rest_for_window(
        &self,
        face: &DirectFace<L, C, Abi>,
        #[cfg(wz_behind_waiters)] seen: u32,
        left_us: u64,
        clock: &mut RestClock,
    ) -> bool {
        #[cfg(any(feature = "group", wz_window_waits))]
        {
            // The room, and the bell of the session's waits.
            let mut rooms = super::super::WaitsOf::<2>::new_static();
            #[cfg(wz_waits_beside)]
            let mut held = super::super::HeldLinks::none(self);
            let named = self.rooms.waits_apart()
                && self.live().is_some_and(|_core| {
                    self.names_room_of(
                        face.at(),
                        &mut rooms,
                        #[cfg(wz_waits_beside)]
                        &mut held,
                    )
                });
            if named {
                #[cfg(wz_behind_waiters)]
                let came = self.rooms.rest_in_stack(seen, &mut rooms, left_us);
                #[cfg(not(wz_behind_waiters))]
                let came = {
                    use wz_runtime_coop::session_drive::LinkWaits;
                    super::super::InStack(self.rooms.waits()).wait_ready(&mut rooms, left_us) != 0
                };
                clock.rested(left_us, came);
                return came;
            }
        }
        #[cfg(not(any(feature = "group", wz_window_waits)))]
        let _ = face;
        #[cfg(all(wz_behind_waiters, not(any(feature = "group", wz_window_waits))))]
        let _ = seen;
        let look_us = LOOK_US.min(left_us);
        super::super::sleep_idle(look_us);
        clock.rested(look_us, false);
        false
    }

    /// How many receivers the session knows now: the far end of each link that is up, and the members
    /// of each group; `None` for a closed session, and inside a call of its links into the program.
    pub fn receivers_known(&self) -> Option<usize> {
        let core = self.live()?;
        let links = Self::faces_up_in(&core.0);
        #[cfg(feature = "group")]
        let links = groups_of(&core.0.faces)
            .joins()
            .fold(links, |known, group| {
                known.saturating_add(group.members().count())
            });
        Some(links)
    }

    /// The messages every link and group of the session lost since it opened, as
    /// [`Self::session_counts`] counts them, read of a closed session too; `None` inside a call of the
    /// session's links into the program.
    pub fn messages_lost(&self) -> Option<u64> {
        if self.is_in_program_call() {
            return None;
        }
        Some(self.totals_of(&self.lock_called().0).lost_messages)
    }

    /// Write what the program's open batch holds, the batch left open, where it opened one.
    fn send_open_batch(&self) {
        if self.batching.load(Ordering::SeqCst) == 0 {
            return;
        }
        let step = wz_capi_port::BatchStep::Flush;
        // What a link failed of it is counted lost, and what one keeps of it is waited for by the looks
        // below, within the time given and not what its messages would wait.
        let _ = self.window_pass(
            Some(step),
            &BatchSteps::within(u64::MAX),
            #[cfg(wz_windows_wait)]
            None,
            #[cfg(wz_close_hands_on)]
            None,
        );
    }

    /// What the link or the group of `face` holds still of what it was handed before the first look at it,
    /// which `handed` keeps the mark of between two looks. A face at rest, or whose link is not up yet,
    /// holds nothing.
    fn look_at_sent(&self, face: &DirectFace<L, C, Abi>, handed: &mut Option<Handed>) -> Holds {
        #[cfg(wz_runtime_link_owes)]
        if let Some(mark) = *handed {
            return match face.site.facts().drained_to(mark) {
                true => Holds::Nothing,
                false => Holds::Unsent,
            };
        }
        #[cfg(not(wz_runtime_link_owes))]
        let _ = handed;
        let Some(_turn) = self.look_before_place() else {
            // The send that holds what the faces share wakes the session's reader as it lets go; one that
            // waits for its room with that held wakes none, and no wait of its build is for more than a look.
            return Holds::Unsent;
        };
        let mut held = match wz_runtime_coop::faces::hold_written(face, false) {
            Lend::Lent(held) => held,
            // So does the one that holds the place, which is asked to.
            #[cfg(wz_place_waits)]
            Lend::Held if !self.waits_holder(face) => return Holds::LookAgain,
            Lend::Held => return Holds::Unsent,
            Lend::Empty => return Holds::Nothing,
        };
        let up = match held.tx().map(|tx| &tx.part) {
            None => return Holds::Nothing,
            Some(RowTx::Link(session)) => {
                #[cfg(feature = "fragment-pacing")]
                if session.actions.link_keeps_paced() {
                    return Holds::Unsent;
                }
                #[cfg(wz_windows_wait)]
                if holds_window(&session.actions) {
                    // What the stack is owed is ahead of the window, and the session's reader writes it.
                    #[cfg(wz_runtime_link_owes)]
                    if face.site.facts().owes_write() {
                        return Holds::Unsent;
                    }
                    return Holds::Window;
                }
                session.actions.is_established()
            }
            #[cfg(feature = "group")]
            Some(RowTx::Group(group)) => {
                if !group.is_live() {
                    return Holds::Nothing;
                }
                if group.holds_unsent() {
                    return Holds::Unsent;
                }
                #[cfg(wz_windows_wait)]
                if group.holds_window() {
                    return Holds::Window;
                }
                true
            }
        };
        // Read with the place held: a send that takes a mark off the word does so under it, before it
        // sends what the mark names.
        let debts = face.words.owes.word();
        let unsent = debts.holds_unsent(up);
        #[cfg(wz_runtime_link_owes)]
        let unsent = unsent || {
            let owes = (up || debts.link_over()) && face.site.facts().owes_write();
            if owes {
                *handed = Some(face.site.facts().write_mark());
            }
            owes
        };
        if unsent {
            Holds::Unsent
        } else {
            Holds::Nothing
        }
    }
}
