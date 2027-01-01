// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Whether a transport spoke since its keep-alive tick began: zenoh-pico's one
//! `_z_transport_common_t::_transmitted`, which every send of a transport its link took marks
//! (`src/transport/common/tx.c` @ `ztc->_transmitted = true;  // Tell session we transmitted data`)
//! and its keep-alive task reads and clears, a unicast link's and a multicast group's alike
//! (`src/transport/unicast/lease.c` @ `if (!ztu->_common._transmitted) {`,
//! `src/transport/multicast/lease.c` @ `if (ztm->_common._transmitted == false) {`). A link's
//! transmit state and a group's hold one each and end each tick by the one rule here.

use core::sync::atomic::Ordering;

use crate::runtime_cell::FlagCell;

/// Whether the transport spoke in the keep-alive tick that runs (the module's doc). A bit and not
/// a stamp, so a send writes one word and reads no clock.
pub struct Transmitted<F>(F);

impl<F: FlagCell> Default for Transmitted<F> {
    fn default() -> Self {
        Self(F::new(false))
    }
}

impl<F: FlagCell> Transmitted<F> {
    /// The transport's link took a frame: it spoke in this tick.
    #[inline]
    pub fn mark(&self) {
        self.0.store(true, Ordering::Relaxed);
    }

    /// Whether the transport spoke in this tick.
    pub fn spoke(&self) -> bool {
        self.0.load(Ordering::Relaxed)
    }

    /// Clear the mark: nothing the transport sent before is speech in the tick that begins now.
    pub fn clear(&self) {
        self.0.store(false, Ordering::Relaxed);
    }

    /// Whether the transport spoke in this tick, the mark cleared for the next in the same step
    /// (`FlagCell::reset`), so a send that marks meanwhile is speech in the next.
    pub fn take(&self) -> bool {
        self.0.reset()
    }

    /// End a keep-alive tick: `keep_alive` run where the transport sent nothing in it, the mark
    /// cleared after it too, so the keep-alive's own send is no speech in the next tick (zenoh-pico
    /// clears the flag after its keep-alive). Whether `keep_alive` ran.
    pub fn end_tick(&self, keep_alive: impl FnOnce()) -> bool {
        if self.take() {
            return false;
        }
        keep_alive();
        self.clear();
        true
    }
}

#[cfg(test)]
mod tests {
    use core::cell::Cell;

    use super::Transmitted;

    /// A tick the transport spoke in ends with no keep-alive and the mark cleared, and the next,
    /// silent, ends with one. CONTROL: the mark reads as set before the first tick ends. Turned
    /// red by a tick that sends whatever was sent (`take` answering `false`), or one whose mark
    /// outlives it (`take` reading the flag without resetting it).
    #[test]
    fn a_tick_that_spoke_sends_no_keep_alive_and_a_silent_one_sends_one() {
        let line = Transmitted::<Cell<bool>>::default();
        line.mark();
        assert!(line.spoke(), "CONTROL: the send marked the tick");
        let sent = Cell::new(0);
        assert!(!line.end_tick(|| sent.set(sent.get() + 1)));
        assert_eq!(sent.get(), 0, "the tick spoke");
        assert!(!line.spoke(), "the mark is the tick's alone");
        assert!(line.end_tick(|| sent.set(sent.get() + 1)));
        assert_eq!(sent.get(), 1, "a silent tick sends a keep-alive");
    }

    /// The keep-alive's own send marks the line as any send does, and is no speech in the tick
    /// after it. Turned red by an end that leaves the keep-alive's mark (no clear after it), whose
    /// next tick then sends none.
    #[test]
    fn a_keep_alives_own_send_is_no_speech_in_the_next_tick() {
        let line = Transmitted::<Cell<bool>>::default();
        assert!(line.end_tick(|| line.mark()));
        assert!(!line.spoke(), "the keep-alive's mark is cleared");
        let mut sent = 0;
        assert!(line.end_tick(|| sent += 1));
        assert_eq!(sent, 1, "the next silent tick sends again");
    }
}
