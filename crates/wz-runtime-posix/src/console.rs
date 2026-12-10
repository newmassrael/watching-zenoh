// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The process's standard output and standard error, written with the host's own call
//! (`write(2)` on a POSIX host, `WriteFile` on Windows) and no buffer of the C library's or of
//! `std`'s: what a library that prints a line needs, which a library built over `std` would
//! otherwise take `std`'s locked, line-buffered stdout for.

use core::fmt;

/// One of the process's standard streams.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stream {
    /// Standard output: the program's own output.
    Out,
    /// Standard error: a diagnostic.
    Err,
}

/// Where a [`Line`] puts its bytes when its buffer is full and when it ends.
pub trait Sink {
    /// Take `bytes`, as far as the sink takes them.
    fn put(&mut self, bytes: &[u8]);
}

impl Sink for Stream {
    fn put(&mut self, bytes: &[u8]) {
        write(*self, bytes);
    }
}

/// Write `bytes` to `stream`, as far as it takes them: a stream that refuses a write (closed, or
/// a Windows program without a console) ends it, and a write a signal interrupted is made again.
pub fn write(stream: Stream, bytes: &[u8]) {
    #[cfg(unix)]
    unix::write(stream, bytes);
    #[cfg(windows)]
    windows::write(stream, bytes);
}

/// A line formatted into a buffer of `N` bytes and handed to its sink a buffer at a time: a line
/// that fits is one write, so another writer's bytes do not land inside it, and a longer one is
/// written whole, in pieces, never cut.
pub struct Line<S: Sink, const N: usize> {
    sink: S,
    bytes: [u8; N],
    len: usize,
}

impl<S: Sink, const N: usize> Line<S, N> {
    const HOLDS_A_BYTE: () = assert!(N > 0, "a line's buffer holds a byte at least");

    /// An empty line to `sink`.
    pub const fn new(sink: S) -> Self {
        let () = Self::HOLDS_A_BYTE;
        Self {
            sink,
            bytes: [0; N],
            len: 0,
        }
    }

    /// End the line: its newline, and what the buffer still holds, handed to the sink.
    pub fn end(mut self) {
        self.push(b"\n");
        self.drain();
    }

    fn push(&mut self, mut bytes: &[u8]) {
        while !bytes.is_empty() {
            if self.len == N {
                self.drain();
            }
            let take = bytes.len().min(N - self.len);
            let (now, rest) = bytes.split_at(take);
            self.bytes[self.len..self.len + take].copy_from_slice(now);
            self.len += take;
            bytes = rest;
        }
    }

    fn drain(&mut self) {
        if self.len > 0 {
            self.sink.put(&self.bytes[..self.len]);
            self.len = 0;
        }
    }
}

impl<S: Sink, const N: usize> fmt::Write for Line<S, N> {
    fn write_str(&mut self, s: &str) -> fmt::Result {
        self.push(s.as_bytes());
        Ok(())
    }
}

#[cfg(unix)]
mod unix {
    use super::Stream;

    pub(super) fn write(stream: Stream, mut bytes: &[u8]) {
        let fd = match stream {
            Stream::Out => libc::STDOUT_FILENO,
            Stream::Err => libc::STDERR_FILENO,
        };
        while !bytes.is_empty() {
            // SAFETY: `bytes` is readable for its length; `fd` is one of the process's standard
            // streams.
            let wrote = unsafe { libc::write(fd, bytes.as_ptr().cast(), bytes.len()) };
            match usize::try_from(wrote) {
                Ok(wrote) if wrote > 0 => bytes = bytes.get(wrote..).unwrap_or_default(),
                Err(_) if crate::net::errno() == libc::EINTR => {}
                _ => return,
            }
        }
    }
}

#[cfg(windows)]
mod windows {
    use super::Stream;
    use windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE;
    use windows_sys::Win32::Storage::FileSystem::WriteFile;
    use windows_sys::Win32::System::Console::{GetStdHandle, STD_ERROR_HANDLE, STD_OUTPUT_HANDLE};

    pub(super) fn write(stream: Stream, mut bytes: &[u8]) {
        let which = match stream {
            Stream::Out => STD_OUTPUT_HANDLE,
            Stream::Err => STD_ERROR_HANDLE,
        };
        // SAFETY: asks for the process's own handle, which is checked before it is written.
        let handle = unsafe { GetStdHandle(which) };
        if handle.is_null() || handle == INVALID_HANDLE_VALUE {
            return;
        }
        while !bytes.is_empty() {
            let len = u32::try_from(bytes.len()).unwrap_or(u32::MAX);
            let mut written = 0u32;
            // SAFETY: `bytes` is readable for `len` bytes, `written` is a word of this frame, and
            // the write is not overlapped.
            let ok = unsafe {
                WriteFile(
                    handle,
                    bytes.as_ptr(),
                    len,
                    &mut written,
                    core::ptr::null_mut(),
                )
            };
            match usize::try_from(written) {
                Ok(written) if ok != 0 && written > 0 => {
                    bytes = bytes.get(written..).unwrap_or_default();
                }
                _ => return,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::fmt::Write as _;
    use std::vec::Vec;

    /// The writes a line made, each as the sink was handed it.
    #[derive(Default)]
    struct Writes(Vec<Vec<u8>>);

    impl Sink for &mut Writes {
        fn put(&mut self, bytes: &[u8]) {
            self.0.push(bytes.to_vec());
        }
    }

    /// A line that fits its buffer is one write, newline included, and nothing is written before
    /// it ends. Turned red by a write per piece of the format, or a line written before its end.
    #[test]
    fn a_line_that_fits_is_one_write_at_its_end() {
        let mut writes = Writes::default();
        let mut line = Line::<_, 16>::new(&mut writes);
        let level = "WARN";
        write!(line, "{level:>5} link").unwrap();
        line.end();
        assert_eq!(writes.0, [b" WARN link\n".to_vec()]);
    }

    /// A line longer than its buffer is written whole, in pieces of the buffer, and its last
    /// piece carries the newline. Turned red by a line cut at its buffer, or a piece that
    /// overruns it.
    #[test]
    fn a_longer_line_is_written_whole_in_pieces() {
        let mut writes = Writes::default();
        let mut line = Line::<_, 4>::new(&mut writes);
        line.write_str("0123456789").unwrap();
        line.end();
        assert_eq!(
            writes.0,
            [b"0123".to_vec(), b"4567".to_vec(), b"89\n".to_vec()]
        );
        let whole: Vec<u8> = writes.0.concat();
        assert_eq!(whole, b"0123456789\n");
    }

    /// A line whose text ends at its buffer's edge hands the full buffer, then the newline alone,
    /// and never an empty write. Turned red by an empty write handed to the sink.
    #[test]
    fn a_line_that_fills_its_buffer_hands_no_empty_write() {
        let mut writes = Writes::default();
        let mut line = Line::<_, 4>::new(&mut writes);
        line.write_str("abcd").unwrap();
        line.end();
        assert_eq!(writes.0, [b"abcd".to_vec(), b"\n".to_vec()]);
    }
}
