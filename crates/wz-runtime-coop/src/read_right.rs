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
    use super::ReadRight;
    use core::cell::UnsafeCell;

    /// A shared socket whose every read writes the one structure its system completes a receive in.
    struct Line(UnsafeCell<[u8; 2]>);

    impl Line {
        /// Read `arrived` through the structure.
        fn read_by(&self, _right: ReadRight<'_>, arrived: [u8; 2]) -> [u8; 2] {
            // SAFETY: the line's one right is lent to this call, so no other read reaches the
            // structure until it returns.
            let receive = unsafe { &mut *self.0.get() };
            *receive = arrived;
            *receive
        }
    }

    /// A socket's one right is of no bytes, is lent for a read and lent again after it, by whoever it
    /// was moved to, and each read writes the structure through the shared socket alone. Turned red
    /// by a right that takes a place, and, read by the interpreter, by a read whose place outlives
    /// its right's loan.
    #[test]
    fn one_right_is_lent_for_each_read_by_whoever_holds_it() {
        assert_eq!(core::mem::size_of::<ReadRight<'_>>(), 0);
        let line = Line(UnsafeCell::new([0; 2]));
        // SAFETY: the line is this test's own: no other right of it is made, and this one reads no
        // other line.
        let mut right = unsafe { ReadRight::of_one_socket() };
        assert_eq!(line.read_by(right.lend(), [1, 2]), [1, 2]);
        assert_eq!(line.read_by(right.lend(), [3, 4]), [3, 4]);
        let mut moved = right;
        assert_eq!(line.read_by(moved.lend(), [5, 6]), [5, 6]);
        assert_eq!(line.read_by(moved, [7, 8]), [7, 8], "or given for the last");
        assert_eq!(line.0.into_inner(), [7, 8]);
    }
}
