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
