// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A file opened and read by the POSIX calls.

use super::{MaybeUninit, ReadRefused};

/// An open file, closed when dropped.
pub(super) struct File(libc::c_int);

impl File {
    /// The file at `path`, whose bytes name it as they are.
    pub(super) fn open(path: &str) -> Result<Self, ReadRefused> {
        let name = super::name_of(path, path.bytes())?;
        loop {
            // SAFETY: `name` is NUL-terminated and lives across the call.
            let file =
                unsafe { libc::open(name.as_ptr().cast(), libc::O_RDONLY | libc::O_CLOEXEC) };
            if file >= 0 {
                return Ok(Self(file));
            }
            refuse_unless_interrupted()?;
        }
    }

    /// The file `fopen` opens for `path`, which a POSIX host names by the same bytes.
    pub(super) fn open_as_fopen(path: &str) -> Result<Self, ReadRefused> {
        Self::open(path)
    }

    /// Read into the start of `into`, at most `most` bytes: how many were written there, none at
    /// the file's end.
    pub(super) fn read(
        &mut self,
        into: &mut [MaybeUninit<u8>],
        most: usize,
    ) -> Result<usize, ReadRefused> {
        let room = into.len().min(most);
        loop {
            // SAFETY: the first `room` bytes of `into` are writable, and the file is open.
            let got = unsafe { libc::read(self.0, into.as_mut_ptr().cast(), room) };
            if let Ok(got) = usize::try_from(got) {
                return Ok(got);
            }
            refuse_unless_interrupted()?;
        }
    }
}

impl Drop for File {
    fn drop(&mut self) {
        // SAFETY: the descriptor is this value's own, closed once.
        unsafe { libc::close(self.0) };
    }
}

/// The refusal of the call that just failed, with its `errno`, or none where a signal cut it short
/// (`EINTR`), so that it is made again. On a host whose `errno` this does not know the place of the
/// failure stands, with no number.
fn refuse_unless_interrupted() -> Result<(), ReadRefused> {
    #[cfg(target_os = "linux")]
    // SAFETY: the address of the calling thread's `errno`, valid for the thread's life.
    let error = unsafe { *libc::__errno_location() };
    #[cfg(target_os = "android")]
    // SAFETY: as on Linux.
    let error = unsafe { *libc::__errno() };
    #[cfg(target_os = "nto")]
    // SAFETY: as on Linux: what Neutrino's `errno` macro reads.
    let error = unsafe { *libc::__get_errno_ptr() };
    #[cfg(any(target_vendor = "apple", target_os = "freebsd"))]
    // SAFETY: as on Linux: what Darwin's and FreeBSD's `errno` macro reads.
    let error = unsafe { *libc::__error() };
    #[cfg(not(any(
        target_os = "linux",
        target_os = "android",
        target_os = "nto",
        target_vendor = "apple",
        target_os = "freebsd"
    )))]
    let error = 0;
    match error {
        libc::EINTR => Ok(()),
        error => Err(ReadRefused::Unreadable(error)),
    }
}
