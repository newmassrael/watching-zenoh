// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The one wait of a send that may not be dropped for its links' room. Every form of such a send
//! calls it: a put's faces each sent apart (`CoopEngine::legs_unheld`), a plan written after the
//! session's lock (`CoopEngine::write_plan`), the dial role's one face
//! (`CoopEngine::on_dial_unheld`), and faces sent under the session's lock, as their one send
//! place or in the one-lock form (`CoopEngine::fan_out_unheld`). Each tries once, and what
//! differs between them is only what it lets go of before it waits, which its pass holds and lets
//! go of itself.

use super::*;
use wz_capi_port::EngineCallbacks;

/// The bit every name `CoopEngine::chain_sender` gives is marked by, which no plan's leg's name
/// carries.
const NAMED_SENDER: u64 = 1 << 63;

impl<L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks>
    CoopEngine<L, C, Abi>
{
    /// Send by `pass` until its links had room or its wait is spent: each pass asks every link
    /// for room once, with no wait (`RoomAsk::Tries`), and puts the place of each face that had
    /// none in the set it is handed, numbered at `mark`; it is handed too the set the pass before
    /// it found (`None` on the first). A pass that found room on every face ends the send. One
    /// that did not waits with nothing of the session or of any face held, on the session's clock,
    /// as a wait under a face's place or the session's lock would hold up the read that steps
    /// the link, which takes them to answer its peer, and two peers so held would wait on each
    /// other. The wait is the one a message that may not be dropped makes (`blocking_wait_us`),
    /// counted from the first pass that found no room; once it is spent the last pass asks again
    /// with the wait spent (`RoomAsk::Spent`), whose want of room is the message's expiry, which
    /// the session's `tx-expiry-keeps-session` policy settles. What the last pass came to.
    ///
    /// A sender that waits for no room (`Self::waits_for_no_room`) has a pass that found no room
    /// end the send as `to_reader` answers it, the session kept whatever its expiry policy.
    /// Where other threads send droppable puts, the faces waited on are marked
    /// (`LinkRooms::waiting_on`), and each wait is a look of a tick at most
    /// (`Self::look_for_room`).
    pub(super) fn until_room<O>(
        &self,
        mark: u64,
        mut pass: impl FnMut(bool, Option<&DroppedOn>, &mut DroppedOn) -> O,
        to_reader: impl FnOnce(O) -> O,
    ) -> O {
        let mut spent = false;
        let mut again: Option<DroppedOn> = None;
        let mut deadline_us: Option<u64> = None;
        // The faces whose room the send waits for, marked from its first wait to its end.
        #[cfg(wz_behind_waiters)]
        let mut _marked = None;
        #[cfg(all(test, feature = "listen"))]
        let mut _counted = None;
        loop {
            let mut no_room = DroppedOn::none(mark);
            let out = pass(spent, again.as_ref(), &mut no_room);
            if spent || no_room.is_empty() {
                return out;
            }
            if self.waits_for_no_room() {
                return to_reader(out);
            }
            #[cfg(all(test, feature = "listen"))]
            if _counted.is_none() {
                _counted = Some(SlotWaiting::begin(&self.takes));
            }
            #[cfg(wz_behind_waiters)]
            {
                _marked = Some(self.rooms.waiting_on(&no_room));
            }
            let Some(core) = self.live() else {
                return out;
            };
            let now_us = core.0.now_us();
            let deadline = *deadline_us.get_or_insert_with(|| {
                now_us.saturating_add(blocking_wait_us(
                    core.0.engine.config.tx_queue.wait_before_close_us,
                    core.0.engine.config.lease_ms,
                ))
            });
            let owing = core
                .0
                .engine
                .transport
                .links
                .owing_waits(&core.0.session.faces);
            drop(core);
            let left_us = deadline.saturating_sub(now_us);
            if left_us > 0 {
                self.look_for_room(&no_room, &owing, left_us);
            }
            let Some(core) = self.live() else {
                return out;
            };
            core.0
                .engine
                .transport
                .links
                .write_owed_now(&core.0.session.faces);
            spent = core.0.now_us() >= deadline;
            drop(core);
            again = Some(no_room);
        }
    }

    /// The name a send that waits for room with nothing held (`Self::until_room`) gives each of
    /// its sends (`SessionLinkActions::set_chain_sender`): a link's send place keeps a blocking
    /// message's chain whose fragment past its first found no room for the sender of that name,
    /// which comes back to the place with the message once it waited, and goes on with it then,
    /// so the chain waits for room between its fragments within the message's one wait with
    /// nothing held. The top bit is set: a plan's leg names its sends by its slot and its ticket,
    /// below it (`Self::write_leg_on`). A sender that waits for no room, and so never comes back,
    /// names none.
    pub(super) fn chain_sender(&self) -> u64 {
        if self.waits_for_no_room() {
            return 0;
        }
        self.chain_senders
            .fetch_add(1, core::sync::atomic::Ordering::Relaxed)
            | NAMED_SENDER
    }

    /// Whether a send of the calling thread waits for no room on the session's links, and gives up
    /// what they have none for now: on the session's reader (`Self::reads_here`), as the room its
    /// links lack is made by the reads of peers that may be waiting for this reader's own; and on
    /// any thread of a session its program drives over its own transport
    /// (`Self::program_drives`), whose links are given room only by the program's steps on its
    /// drive thread, so a wait there would hold up the step it waits for, and one on another
    /// thread would wait on the program, which no call of such a session does (`zext/session.h`,
    /// THE DRIVE OF A SESSION): what such a link cannot take now is held up to its bound by the
    /// link itself and refused past it.
    pub(super) fn waits_for_no_room(&self) -> bool {
        self.program_drives() || self.reads_here()
    }

    /// Whether a send that may be dropped is dropped on a link with no room for it, as zenoh drops
    /// it: `false` in a session its program drives over its own transport, where a link with no room makes no send wait
    /// (`Self::waits_for_no_room`), so every send is refused as one that may not be dropped is,
    /// its caller told, as zenoh-pico's put answers a message it did not send
    /// (`vendor/zenoh-pico/src/net/primitives.c` @ `ret = _Z_ERR_TRANSPORT_TX_FAILED;`): what
    /// such a session answers as sent was taken by its link.
    pub(super) fn drops_for_room(&self) -> bool {
        !self.program_drives()
    }

    /// Whether the program drives the session over its own transport: opened with
    /// `OpenUntil::DialBegun`, its links stepped by the program's own calls on its drive thread.
    #[cfg(feature = "app-transport")]
    fn program_drives(&self) -> bool {
        self.program_drive
            .drives
            .load(core::sync::atomic::Ordering::Relaxed)
    }

    /// `false` in a build without the program's transport: a session its program drives runs over
    /// the host's links, whose room the host's stack makes whatever the program's steps, so a
    /// wait for it ends without them and its sends wait as those of a session the library drives.
    #[cfg(not(feature = "app-transport"))]
    fn program_drives(&self) -> bool {
        false
    }

    /// Whether the calling thread is the session's reader: it sits in the reader's seat, or it
    /// hands out what a read read, its callbacks' sends among them, which a read that leads its
    /// pass does after it stood up from the seat (`leader_seat`).
    fn reads_here(&self) -> bool {
        self.seat.sits_here() || self.deliveries.delivers_here()
    }

    /// Wait with nothing of the session or of any face held, within `left_us` (and
    /// `ROOM_LOOK_MS` where other threads' droppable sends would take the room), on the stack's
    /// own waits, whose time is the session's clock: for the first link that owes its stack
    /// (`owing`) to take bytes, the others looked at by the write that follows, or, where none
    /// owes, for the input of a face of `waited`, the faces the wait is for, as the slot it lacks
    /// is held by a frame another sender builds within its call. A link's readiness to be written
    /// is reported only once its stack takes a share of what it holds, below which the link would
    /// wait on its stack long after it could take bytes: past the look the waiter has every link
    /// write what it owes itself, as far as each stack takes it now, so a slot a stack took the
    /// bytes of is back. Where nothing names a wait, a tick passes, as nothing names the release.
    fn look_for_room(&self, waited: &DroppedOn, owing: &OwingWaits, left_us: u64) {
        let ms = left_us.div_ceil(1_000);
        #[cfg(wz_behind_waiters)]
        let ms = ms.min(ROOM_LOOK_MS);
        let ms = u32::try_from(ms).unwrap_or(u32::MAX);
        #[cfg(all(test, feature = "listen"))]
        self.takes.slot_wait(
            (0..crate::arena::MAX_FACE_SETS)
                .filter(|&at| waited.contains(at))
                .count(),
            ms,
        );
        if let Some(owing) = owing.first() {
            self.rooms
                .waits()
                .wait_room(owing.on, u64::from(ms).saturating_mul(1_000));
            return;
        }
        #[cfg(any(feature = "tx-held-wait", wz_behind_waiters))]
        if let Some(on) = self.rooms.wait_of_first(waited) {
            self.rooms
                .waits()
                .wait(&[wz_runtime_coop::session_drive::LinkWait::input(on)], ms);
            return;
        }
        #[cfg(not(any(feature = "tx-held-wait", wz_behind_waiters)))]
        let _ = waited;
        sleep_ms(1);
    }
}
