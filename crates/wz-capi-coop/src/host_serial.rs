// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The `serial/` links a session opens over the host's ttys, beside the links of its sockets.
//!
//! The line is `wz_runtime_posix::serial`'s, a tty set as zenoh-pico's POSIX tty sets one (on
//! Windows `wz_runtime_posix::windows::serial`'s, a COM port set the same way), and the
//! link and its handshake `wz_runtime_coop::serial_link`'s, over the framing of zenoh's serial link
//! (`io/zenoh-links/zenoh-link-serial/src/unicast.rs` @ `port.connect(Some(Duration::from_micros(tout))).await?;`).
//! What this module adds is how an ABI composes them over the host's links, one way for every ABI:
//! a serial link holds a line, which is no socket of the host's links, so the links it wraps are
//! placed in [`SerialPlace`], the place of their own sockets with the line beside them, before
//! [`with_serial`] wraps them.

/// The line a `serial/` link of [`WithSerial`] holds, in the place of the links it wraps.
#[cfg(not(windows))]
pub type SerialStream = wz_runtime_posix::serial::PosixSerialStream<crate::LinkCount>;
/// The line a `serial/` link of [`WithSerial`] holds, in the place of the links it wraps.
#[cfg(windows)]
pub type SerialStream = wz_runtime_posix::windows::serial::WindowsSerialStream<crate::LinkCount>;

/// The place of a serial line alone, which a composer names beside the places of its sockets.
pub use wz_runtime_coop::erased_socket::OneLine;

/// The place `P` of a stack's sockets with the line of a serial link beside them: what the links
/// [`with_serial`] wraps are placed in (`ComposedLinks::PlacedIn`).
pub type SerialPlace<P> = crate::OneOf<P, OneLine<SerialStream>>;

/// The links `S` with links over the host's serial lines beside them, which `serial/` locators
/// are dialled and listened on with.
#[cfg(not(windows))]
pub type WithSerial<S> = wz_runtime_posix::serial::PosixSerialLinks<S, crate::LinkCount>;
/// The links `S` with links over the host's serial lines beside them, which `serial/` locators
/// are dialled and listened on with.
#[cfg(windows)]
pub type WithSerial<S> = wz_runtime_posix::windows::serial::WindowsSerialLinks<S, crate::LinkCount>;

/// `links`, and links over the host's serial lines beside them. `links` are placed in a
/// [`SerialPlace`] of their own place, or the serial links' `SessionLinks` does not hold for the
/// result.
pub fn with_serial<S>(links: S) -> WithSerial<S> {
    #[cfg(not(windows))]
    let opener = wz_runtime_posix::serial::PosixSerialOpen;
    #[cfg(windows)]
    let opener = wz_runtime_posix::windows::serial::WindowsSerialOpen;
    wz_runtime_coop::serial_link::SerialLinks::<(), _>::new((), opener)
        .counted_by::<crate::LinkCount, S>(links)
}
