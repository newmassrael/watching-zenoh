// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The right to read a socket (`docs/design/windows-receive-owner.md`, section 2).

use core::marker::PhantomData;

/// The right to read one socket. Every read of a socket that is shared takes it
/// ([`crate::stream_link::StreamSocket::try_read_by`],
/// [`crate::udp_link::DatagramSocket::try_recv_by`]), since a system that completes a receive after
/// its call returned writes one structure of the socket's, which two reads beside each other would
/// both hand it. A holder of the socket alone needs none: its `&mut` of the socket is the right,
/// which the socket's own `try_read` and `try_recv` take.
///
/// It is of no bytes, and neither `Clone` nor `Copy`: a socket's one right is kept by who reads it
/// and lent for a read ([`Self::lend`]), its holder without it for as long.
///
/// ```compile_fail,E0382
/// fn twice(right: wz_runtime_coop::read_right::ReadRight<'_>) {
///     let (_one, _other) = (right, right);
/// }
/// ```
///
/// ```compile_fail,E0499
/// fn beside(right: &mut wz_runtime_coop::read_right::ReadRight<'_>) {
///     let (_one, _other) = (right.lend(), right.lend());
/// }
/// ```
#[derive(Debug)]
pub struct ReadRight<'a>(PhantomData<&'a mut ()>);

impl ReadRight<'_> {
    /// The right to read a socket, for the one who makes the socket's shared form.
    ///
    /// # Safety
    ///
    /// While this right lives, the socket it is used with is read by no other right, and it is
    /// used with no other socket.
    pub const unsafe fn of_one_socket() -> Self {
        Self(PhantomData)
    }

    /// The right for one read, until which returned this one is not used.
    pub fn lend(&mut self) -> ReadRight<'_> {
        ReadRight(PhantomData)
    }
}

#[cfg(test)]
mod tests {
    extern crate std;

    use super::ReadRight;
    use core::cell::UnsafeCell;
    use core::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Mutex;

    /// A socket whose every read writes the one structure its system completes a receive in,
    /// shared with who sends on it.
    struct Line {
        receive: UnsafeCell<[usize; 2]>,
        sent: AtomicUsize,
    }

    // SAFETY: `receive` is reached by `read_by` alone, whose caller holds the line's one right.
    unsafe impl Sync for Line {}

    impl Line {
        /// Read once: how many reads the structure has taken, this one among them.
        fn read_by(&self, _right: ReadRight<'_>) -> usize {
            // SAFETY: the line's one right is lent to this call, so no other read reaches the
            // structure until it returns.
            let receive = unsafe { &mut *self.receive.get() };
            receive[0] += 1;
            std::thread::yield_now();
            receive[1] += 1;
            assert_eq!(receive[0], receive[1], "no read came between");
            receive[1]
        }
    }

    /// A socket's one right, kept by two readers' turns and lent for each read, gives every read the
    /// structure alone, beside a sender that takes no right; it moves between threads and is of no
    /// bytes. Turned red by a right that takes a place, and, read by the interpreter, by two reads of
    /// one right that overlap: two writers of one structure.
    #[test]
    fn one_right_lent_for_each_read_gives_it_the_receives_structure_alone() {
        const READS: usize = 8;
        assert_eq!(core::mem::size_of::<ReadRight<'_>>(), 0);
        let line = Line {
            receive: UnsafeCell::new([0; 2]),
            sent: AtomicUsize::new(0),
        };
        // SAFETY: the line is this test's own: no other right of it is made, and this one reads no
        // other line.
        let right = Mutex::new(unsafe { ReadRight::of_one_socket() });
        std::thread::scope(|threads| {
            for _ in 0..2 {
                threads.spawn(|| {
                    let mut last = 0;
                    for _ in 0..READS {
                        let mut held = right.lock().expect("no reader panicked");
                        let first = line.read_by(held.lend());
                        assert!(first > last, "the reads are one after another");
                        last = line.read_by(held.lend());
                        assert_eq!(last, first + 1, "both by the one turn's right");
                    }
                });
            }
            threads.spawn(|| {
                for _ in 0..READS {
                    line.sent.fetch_add(1, Ordering::Relaxed);
                }
            });
        });
        assert_eq!(line.receive.into_inner(), [4 * READS; 2]);
        assert_eq!(line.sent.into_inner(), READS);
    }
}
