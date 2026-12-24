// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The frames of the test management protocol on a stream: each message preceded by its length, a
//! 32-bit unsigned integer, big-endian (`conformance/suite/tmp.toml`, `stream_length_prefix`).

use std::io::{self, ErrorKind, Read, Write};

/// The largest encoding of a message (`conformance/suite/tmp.toml`, `[limits] message`): a
/// length past it is no frame of the protocol, and the stream is not read on.
pub const MESSAGE_LIMIT: usize = 13731;

/// The bytes read of a stream that make no whole frame yet.
#[derive(Debug, Default)]
pub struct Frames {
    pending: Vec<u8>,
}

impl Frames {
    /// Nothing read yet.
    pub fn new() -> Self {
        Self::default()
    }

    /// The next whole frame, its length taken off; none when the stream has no more to read (a
    /// read that would block or timed out), the bytes read so far kept for the next call. A
    /// stream that ends, or a length past [`MESSAGE_LIMIT`], is an error.
    pub fn next(&mut self, stream: &mut impl Read) -> io::Result<Option<Vec<u8>>> {
        let mut chunk = [0u8; 4096];
        loop {
            if let Some(frame) = self.take()? {
                return Ok(Some(frame));
            }
            match stream.read(&mut chunk) {
                Ok(0) => return Err(ErrorKind::UnexpectedEof.into()),
                Ok(read) => self.pending.extend_from_slice(&chunk[..read]),
                Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {
                    return Ok(None)
                }
                Err(e) if e.kind() == ErrorKind::Interrupted => {}
                Err(e) => return Err(e),
            }
        }
    }

    fn take(&mut self) -> io::Result<Option<Vec<u8>>> {
        let Some(head) = self.pending.first_chunk::<4>() else {
            return Ok(None);
        };
        let length = usize::try_from(u32::from_be_bytes(*head)).unwrap_or(usize::MAX);
        if length > MESSAGE_LIMIT {
            return Err(io::Error::new(
                ErrorKind::InvalidData,
                format!("a frame of {length} bytes, past the {MESSAGE_LIMIT} of a message"),
            ));
        }
        if self.pending.len() < 4 + length {
            return Ok(None);
        }
        let frame = self.pending[4..4 + length].to_vec();
        self.pending.drain(..4 + length);
        Ok(Some(frame))
    }
}

/// Writes `message` as one frame.
pub fn write_frame(stream: &mut impl Write, message: &[u8]) -> io::Result<()> {
    let length = u32::try_from(message.len())
        .ok()
        .filter(|length| *length as usize <= MESSAGE_LIMIT)
        .ok_or_else(|| {
            io::Error::new(
                ErrorKind::InvalidInput,
                format!(
                    "a message of {} bytes, past the {MESSAGE_LIMIT} of one",
                    message.len()
                ),
            )
        })?;
    let mut frame = Vec::with_capacity(4 + message.len());
    frame.extend_from_slice(&length.to_be_bytes());
    frame.extend_from_slice(message);
    stream.write_all(&frame)?;
    stream.flush()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::VecDeque;

    /// A stream that hands out the chunks it was given, one a read, then would block.
    struct Chunks(VecDeque<io::Result<Vec<u8>>>);

    impl Read for Chunks {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            match self.0.pop_front() {
                Some(Ok(chunk)) => {
                    buf[..chunk.len()].copy_from_slice(&chunk);
                    Ok(chunk.len())
                }
                Some(Err(e)) => Err(e),
                None => Err(ErrorKind::WouldBlock.into()),
            }
        }
    }

    fn framed(message: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        write_frame(&mut out, message).expect("a frame");
        out
    }

    #[test]
    fn a_frame_split_across_reads_is_read_whole() {
        let bytes = [framed(b"abc"), framed(b"")].concat();
        let mut stream = Chunks(
            [&bytes[..2], &bytes[2..5], &bytes[5..]]
                .into_iter()
                .map(|chunk| Ok(chunk.to_vec()))
                .collect(),
        );
        let mut frames = Frames::new();
        assert_eq!(frames.next(&mut stream).unwrap(), Some(b"abc".to_vec()));
        assert_eq!(frames.next(&mut stream).unwrap(), Some(Vec::new()));
        assert_eq!(frames.next(&mut stream).unwrap(), None);
    }

    #[test]
    fn a_stream_with_no_more_for_now_keeps_what_it_read() {
        let bytes = framed(b"abc");
        let mut first = Chunks([Ok(bytes[..3].to_vec())].into());
        let mut frames = Frames::new();
        assert_eq!(frames.next(&mut first).unwrap(), None);
        let mut rest = Chunks([Err(ErrorKind::Interrupted.into()), Ok(bytes[3..].to_vec())].into());
        assert_eq!(frames.next(&mut rest).unwrap(), Some(b"abc".to_vec()));
    }

    #[test]
    fn a_stream_that_ends_or_states_a_length_past_a_message_is_refused() {
        let mut ended = Chunks([Ok(Vec::new())].into());
        assert_eq!(
            Frames::new().next(&mut ended).unwrap_err().kind(),
            ErrorKind::UnexpectedEof
        );
        let past = u32::try_from(MESSAGE_LIMIT + 1)
            .unwrap()
            .to_be_bytes()
            .to_vec();
        let mut long = Chunks([Ok(past)].into());
        assert_eq!(
            Frames::new().next(&mut long).unwrap_err().kind(),
            ErrorKind::InvalidData
        );
        let too_long = vec![0u8; MESSAGE_LIMIT + 1];
        assert_eq!(
            write_frame(&mut Vec::new(), &too_long).unwrap_err().kind(),
            ErrorKind::InvalidInput
        );
    }

    #[test]
    fn the_limit_is_the_protocols() {
        let tmp = std::fs::read_to_string(wz_codegen_build::data("conformance/suite/tmp.toml"))
            .expect("tmp.toml");
        let limits = &tmp[tmp.find("[limits]").expect("a [limits] table")..];
        let stated = limits
            .lines()
            .find_map(|line| line.strip_prefix("message = "))
            .expect("a message limit");
        assert_eq!(stated.trim().parse::<usize>(), Ok(MESSAGE_LIMIT));
    }
}
