// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The session's link over a pair of named FIFOs on this host (`unixpipe/`), as zenoh's unixpipe
//! link makes one, and the stack that opens it beside the links of another.
//!
//! A platform supplies a [`FifoOpen`]: it creates, opens, locks and removes the FIFOs, and draws
//! the suffix that names a link's pair. The rest is here, written once. A listener on the base
//! path `P` reads invitations on `P_uplink`; a dial reserves a pair `P_downlink<s>` and
//! `P_uplink<s>` under a random `u32` `s`, writes the invitation (`DE AD BE EF` and `s` in the
//! host's byte order), and the two confirm `s` on the pair, the listener first
//! (`io/zenoh-links/zenoh-link-unixpipe/src/unix/unicast.rs` @ `static PIPE_INVITATION: &[u8] = &[0xDE, 0xAD, 0xBE, 0xEF];`).
//! Each end then reads the FIFO it holds the lock of and writes the other, and the batches cross
//! it as over any stream, behind their length (`is_streamed`), through the stream link
//! ([`StreamFlow`]) over a [`PipeStream`].
//!
//! Both handshakes step without waiting: a dial is asked again until it is made
//! ([`SessionLinks::begin_initiator`]), and a listener takes one invitation at a time, as
//! upstream's does, and gives up on one its dialer does not confirm within
//! [`HANDSHAKE_TIMEOUT_US`], which upstream's listener has no bound for.
//!
//! [`FifoOpen`]: crate::unixpipe_link::FifoOpen
//! [`HANDSHAKE_TIMEOUT_US`]: crate::unixpipe_link::HANDSHAKE_TIMEOUT_US
//! [`PipeStream`]: crate::unixpipe_link::PipeStream
//! [`SessionLinks::begin_initiator`]: crate::session_drive::SessionLinks::begin_initiator

use alloc::format;
use alloc::string::String;
use core::cell::RefCell;
use core::ffi::c_int;
use core::fmt::Debug;
use core::marker::PhantomData;

use wz_session_core::group_locator::GroupLocator;
use wz_session_core::link::LostCause;

use crate::erased_socket::HoldsSocket;
use crate::ip_link::{PlacesStream, WrappedShape};
use crate::link_cells::{CellRc, CountKind, OneTask};
use crate::session_drive::{
    BodyPlace, KeepDial, LinkListener, LinkWait, ListenerBeside, Locator, PendingDial,
    SessionLinks, UnixpipeLocator, WaitOn,
};
use crate::stream_link::{StreamEnds, StreamFlow, StreamSocket, Taken, OPEN_WAIT_US};
use wz_session_core::transport_refusal::LinkOpenError;

/// The mode a link's FIFOs are created with when neither its locator nor the links'
/// configuration ([`UnixpipeLinks::with_file_mask`]) names one: owner only.
///
/// Upstream's default is `0o777` (`io/zenoh-links/zenoh-link-unixpipe/src/unix/mod.rs` @
/// `pub const FILE_ACCESS_MASK_DEFAULT: u32 = 0o777;`), which lets any account of the host
/// write frames into another's session; wz's tokio engine declines it for that reason and makes
/// the permissive mode one a locator writes (`file_mask=511`), and this engine reads a locator
/// as that one does (`docs/upstream-parity.md`).
pub const UNIXPIPE_DEFAULT_FILE_MASK: u32 = 0o600;

/// The longest a listener waits for the dialer of an invitation to confirm it, in microseconds:
/// wz's tokio listener's bound, the default of zenoh's `transport/unicast/accept_timeout`.
pub const HANDSHAKE_TIMEOUT_US: u64 = 10_000_000;

/// How many suffixes a dial draws before it gives up finding a free pair
/// (`io/zenoh-links/zenoh-link-unixpipe/src/unix/unicast.rs` @ `const LINUX_PIPE_DEDICATE_TRIES: usize = 100;`).
const DEDICATE_TRIES: usize = 100;

/// What every invitation and confirmation opens with.
const PIPE_INVITATION: [u8; 4] = [0xDE, 0xAD, 0xBE, 0xEF];

/// An invitation: the magic and a suffix.
const INVITATION_LEN: usize = 8;

/// One open FIFO end: a platform's descriptor. Only the one thread that drives the link touches
/// it. A read end the platform created and locked removes its node when it is let go, as
/// upstream's does (`io/zenoh-links/zenoh-link-unixpipe/src/unix/unicast.rs` @ `let _ = unlink(self.path.as_str());`).
pub trait Fifo: Sized {
    /// Why a call failed, as the platform reports it. `Copy`, because a link keeps the last
    /// failure for the deploy to report.
    type Error: Copy + Debug;

    /// What a link ended by `error` lost its link for ([`StreamSocket::lost_cause_of`]).
    fn lost_cause_of(error: &Self::Error) -> LostCause;

    /// Write `bytes` as far as the FIFO takes them now, without waiting: how many it took, `0`
    /// when it has no room.
    fn write(&self, bytes: &[u8]) -> Result<usize, Self::Error>;

    /// Read what is queued into `buf` without blocking: `Ok(Some(n))` for `n` bytes,
    /// `Ok(Some(0))` when no writer holds the FIFO open (the end of the stream, once the peer's
    /// writer has), `Ok(None)` when nothing is queued.
    fn try_read(&self, buf: &mut [u8]) -> Result<Option<usize>, Self::Error>;

    /// Block until bytes are queued or `timeout_ms` has passed, and return at once when some
    /// already are.
    fn wait_readable(&self, timeout_ms: c_int);

    /// Wait up to `timeout_us` microseconds for the FIFO to take more bytes: whether it will,
    /// and how long the wait took, as [`StreamSocket::wait_writable`] answers.
    fn wait_writable(&self, timeout_us: u64) -> (bool, u64) {
        let _ = timeout_us;
        (true, 0)
    }

    /// What a thread other than the link's waits on for this FIFO's input; `None` when the
    /// platform gives none.
    fn input_wait(&self) -> Option<WaitOn> {
        None
    }

    /// What a thread other than the link's waits on for room on this FIFO: by default the handle
    /// [`Self::input_wait`] names, since a handle names the FIFO and the wait made on it
    /// ([`crate::session_drive::LinkWaits::wait_room`]) asks for room; `None` when the platform
    /// gives none.
    fn room_wait(&self) -> Option<WaitOn> {
        self.input_wait()
    }
}

/// How a stack opens the FIFOs its `unixpipe/` links run over: a value the stack holds.
pub trait FifoOpen {
    /// The FIFO end this platform opens.
    type Fifo: Fifo;

    /// The FIFO at `path`, created with `mode` when there is none (one that is there is kept,
    /// with its mode), open for reading without waiting for a writer and locked for this end
    /// alone, as upstream opens every FIFO it reads
    /// (`io/zenoh-links/zenoh-link-unixpipe/src/unix/unicast.rs` @ `AdvisoryFileLock::try_lock(&read, FileLockMode::Exclusive)?;`).
    /// [`LinkOpenError::AddressInUse`] when another end holds the lock, which the node then
    /// keeps; [`LinkOpenError::Refused`] when it cannot be made or opened.
    fn reader(&self, path: &str, mode: u32) -> Result<Self::Fifo, LinkOpenError>;

    /// The request FIFO of a listener at `path`, created with `mode` when there is none, open for
    /// reading and locked as [`Self::reader`] opens one, and read as one that never ends: dials
    /// come and go on it, and one that let it go is no end of the listener.
    /// [`LinkOpenError::AddressInUse`] when another listener holds it.
    fn listen(&self, path: &str, mode: u32) -> Result<Self::Fifo, LinkOpenError>;

    /// The request FIFO of a listener at `path`, open for writing: [`LinkOpenError::Refused`]
    /// when no listener reads it, a node there is none of or one whose lock nobody holds
    /// (`io/zenoh-links/zenoh-link-unixpipe/src/unix/unicast.rs` @ `bail!("no listener...")`).
    fn request(&self, path: &str) -> Result<Self::Fifo, LinkOpenError>;

    /// The FIFO at `path` its peer reads, open for writing without waiting for a reader.
    fn writer(&self, path: &str) -> Result<Self::Fifo, LinkOpenError>;

    /// A suffix for a dial to name its pair by, drawn at random.
    fn suffix(&self) -> u32;

    /// The platform's monotonic clock, in microseconds: what a handshake is timed on.
    fn now_us(&self) -> u64;
}

/// A link's two FIFOs as one stream: it reads the one it holds the lock of and writes the other,
/// and names them its two ends, as upstream names a unixpipe link's (`src` the FIFO an end reads,
/// `dst` the one it writes).
pub struct PipeStream<F: Fifo> {
    read: F,
    write: F,
    read_node: String,
    write_node: String,
}

impl<F: Fifo> StreamSocket for PipeStream<F> {
    type Error = F::Error;
    type Carried = crate::erased_socket::Present;

    const WRITES_NOW: bool = true;

    // A FIFO has no connection to reset: what the link wrote stays in it for the peer whatever
    // the link left unread, and the peer's end is read only when the peer lets go of its own link.
    const CLOSE_WITH_UNREAD_RESETS: bool = false;

    fn lost_cause_of(error: &F::Error) -> LostCause {
        F::lost_cause_of(error)
    }

    fn ends(&self) -> StreamEnds<'_> {
        StreamEnds::Unixpipe {
            local: &self.read_node,
            peer: &self.write_node,
        }
    }

    fn write(&self, bytes: &[u8]) -> Result<usize, F::Error> {
        self.write.write(bytes)
    }

    fn wait_readable(&self, timeout_ms: c_int) {
        self.read.wait_readable(timeout_ms);
    }

    fn wait_writable(&self, timeout_us: u64) -> (bool, u64) {
        self.write.wait_writable(timeout_us)
    }

    fn try_read_by(
        &self,
        _right: crate::read_right::ReadRight<'_>,
        buf: &mut [u8],
    ) -> Result<Option<usize>, F::Error> {
        self.read.try_read(buf)
    }

    // Upstream's close of the link does nothing (`io/zenoh-links/zenoh-link-unixpipe/src/unix/unicast.rs` @
    // `tracing::trace!("Closing Unix Pipe link: {}", self);`): the FIFOs close when the link is let
    // go, and the peer reads the end of its stream then.
    fn shutdown(&self) {}

    fn input_wait(&self) -> Option<WaitOn> {
        self.read.input_wait()
    }

    fn room_wait(&self) -> Option<WaitOn> {
        self.write.room_wait()
    }
}

/// The request FIFO of a listener on `base`, the dedicated FIFO a dialer writes, and the one a
/// listener writes, of the pair `suffix` names
/// (`io/zenoh-links/zenoh-link-unixpipe/src/unix/unicast.rs` @ `fn get_dedicated_pipe_names(`).
fn request_path(base: &str) -> String {
    format!("{base}_uplink")
}

fn uplink_path(base: &str, suffix: u32) -> String {
    format!("{base}_uplink{suffix}")
}

fn downlink_path(base: &str, suffix: u32) -> String {
    format!("{base}_downlink{suffix}")
}

/// The invitation, or the confirmation, of the pair `suffix` names.
fn invitation(suffix: u32) -> [u8; INVITATION_LEN] {
    let mut bytes = [0u8; INVITATION_LEN];
    let (magic, rest) = bytes.split_at_mut(PIPE_INVITATION.len());
    magic.copy_from_slice(&PIPE_INVITATION);
    rest.copy_from_slice(&suffix.to_ne_bytes());
    bytes
}

/// Write the invitation of `suffix` whole into `fifo`: `Ok(true)` once written, `Ok(false)`
/// when the FIFO has no room yet. Eight bytes are fewer than any FIFO writes at once, so it takes
/// all of them or none. A failed write is [`LinkOpenError::Refused`].
fn send_invitation<F: Fifo>(fifo: &F, suffix: u32) -> Result<bool, LinkOpenError> {
    match fifo.write(&invitation(suffix)) {
        Ok(0) => Ok(false),
        Ok(INVITATION_LEN) => Ok(true),
        Ok(_) | Err(_) => Err(LinkOpenError::Refused),
    }
}

/// An invitation being read: its bytes so far.
#[derive(Default)]
struct Reading {
    held: [u8; INVITATION_LEN],
    filled: usize,
}

/// What a read of an invitation found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Read {
    /// Not all eight bytes yet.
    Partial,
    /// An invitation of this suffix.
    Suffix(u32),
    /// Eight bytes that open with no invitation's magic.
    NotAnInvitation,
}

impl Reading {
    /// Read what `fifo` holds of the invitation. A FIFO no writer holds yet reads as nothing
    /// queued, as upstream reads it (`io/zenoh-links/zenoh-link-unixpipe/src/unix/unicast.rs` @
    /// `Ok(0) => Err(ErrorKind::WouldBlock.into()),`): a handshake reads its peer's FIFO before
    /// the peer has opened it. A failed read is [`LinkOpenError::Refused`].
    fn read<F: Fifo>(&mut self, fifo: &F) -> Result<Read, LinkOpenError> {
        while self.filled < INVITATION_LEN {
            let room = self.held.get_mut(self.filled..).unwrap_or_default();
            match fifo.try_read(room) {
                Ok(Some(0) | None) => return Ok(Read::Partial),
                Ok(Some(n)) => self.filled = self.filled.saturating_add(n).min(INVITATION_LEN),
                Err(_) => return Err(LinkOpenError::Refused),
            }
        }
        self.filled = 0;
        let (magic, suffix) = self.held.split_at(PIPE_INVITATION.len());
        Ok(match <[u8; 4]>::try_from(suffix) {
            Ok(suffix) if magic == PIPE_INVITATION => Read::Suffix(u32::from_ne_bytes(suffix)),
            _ => Read::NotAnInvitation,
        })
    }
}

/// The link over a pair of FIFOs, as a stack of the heap profile holds it: placed by the stack the
/// unixpipe links wrap as its own stream link ([`PlacesStream`]), holding its FIFOs in the place
/// `P` that stack states for every socket of its links ([`crate::erased_socket`]).
pub type PipeDriver<P, N> = StreamFlow<P, <N as CountKind>::Flag>;

/// Where a dial stands.
enum DialStep<F> {
    /// The invitation is written once the request FIFO has room.
    Inviting,
    /// The invitation is written; the listener's confirmation is read off the downlink.
    Confirming(Reading),
    /// The listener confirmed; the dialer's confirmation is written on the uplink once it has
    /// room.
    Answering(F),
}

/// A `unixpipe/` dial under way ([`SessionLinks::begin_initiator`]): the pair reserved, and
/// each step of the handshake taken when it can be. Its link is placed by the stack `T` the
/// unixpipe links wrap.
pub struct UnixpipeDial<O: FifoOpen, T, N: CountKind = OneTask> {
    opener: O,
    shape: WrappedShape<N>,
    base: UnixpipeLocator,
    suffix: u32,
    request: Option<O::Fifo>,
    downlink: Option<O::Fifo>,
    step: Option<DialStep<O::Fifo>>,
    placing: PhantomData<fn() -> T>,
}

impl<O: FifoOpen, T: PlacesStream<N>, N: CountKind> UnixpipeDial<O, T, N>
where
    O::Fifo: 'static,
    <N as CountKind>::Flag: HoldsSocket<PipeStream<O::Fifo>>,
{
    /// The dial of the listener `at` names: its request FIFO opened, a pair reserved under a
    /// suffix no other dial holds, and the invitation written when the FIFO takes it
    /// (`io/zenoh-links/zenoh-link-unixpipe/src/unix/unicast.rs` @ `async fn connect_to(endpoint: EndPoint)`).
    /// No listener is [`LinkOpenError::Refused`]; no free pair in [`DEDICATE_TRIES`] draws is
    /// [`LinkOpenError::Exhausted`].
    fn begin(
        opener: O,
        shape: WrappedShape<N>,
        at: UnixpipeLocator,
        kind_mask: u32,
    ) -> Result<Self, LinkOpenError> {
        let base = at.path.as_str();
        let mode = at.file_mask.unwrap_or(kind_mask);
        let request = opener.request(&request_path(base))?;
        let (suffix, downlink) = dedicate(&opener, base, mode)?;
        Ok(Self {
            opener,
            shape,
            base: at,
            suffix,
            request: Some(request),
            downlink: Some(downlink),
            step: Some(DialStep::Inviting),
            placing: PhantomData,
        })
    }

    /// One step of the handshake: the link once both confirmed, a refusal once a FIFO failed or
    /// the listener confirmed another pair, `None` while it waits for the peer or for room. The
    /// link is written in `place`.
    fn step_once(
        &mut self,
        place: &mut dyn BodyPlace<T::Body>,
    ) -> Option<Result<(), LinkOpenError>> {
        loop {
            let (next, advanced) = match self.step.take()? {
                DialStep::Inviting => match send_invitation(self.request.as_ref()?, self.suffix) {
                    Ok(true) => (DialStep::Confirming(Reading::default()), true),
                    Ok(false) => (DialStep::Inviting, false),
                    Err(refused) => return Some(Err(refused)),
                },
                DialStep::Confirming(mut reading) => match reading.read(self.downlink.as_ref()?) {
                    Ok(Read::Suffix(suffix)) if suffix == self.suffix => {
                        let uplink = uplink_path(self.base.path.as_str(), self.suffix);
                        match self.opener.writer(&uplink) {
                            Ok(uplink) => (DialStep::Answering(uplink), true),
                            Err(refused) => return Some(Err(refused)),
                        }
                    }
                    Ok(Read::Partial) => (DialStep::Confirming(reading), false),
                    Ok(Read::Suffix(_) | Read::NotAnInvitation) => {
                        return Some(Err(LinkOpenError::Refused))
                    }
                    Err(refused) => return Some(Err(refused)),
                },
                DialStep::Answering(uplink) => match send_invitation(&uplink, self.suffix) {
                    Ok(true) => {
                        self.request = None;
                        let base = self.base.path.as_str();
                        let pipe = PipeStream {
                            read: self.downlink.take()?,
                            write: uplink,
                            read_node: downlink_path(base, self.suffix),
                            write_node: uplink_path(base, self.suffix),
                        };
                        return Some(self.shape.link::<_, T>(pipe, place));
                    }
                    Ok(false) => (DialStep::Answering(uplink), false),
                    Err(refused) => return Some(Err(refused)),
                },
            };
            self.step = Some(next);
            if !advanced {
                return None;
            }
        }
    }

    /// The dial, waited out: asked again each time the downlink has something to read, until the
    /// listener confirms or [`OPEN_WAIT_US`] has passed on the opener's clock, which refuses it as
    /// an open worth trying later. The link is written in `place`.
    fn wait(mut self, place: &mut dyn BodyPlace<T::Body>) -> Result<(), LinkOpenError> {
        let deadline = self.opener.now_us().saturating_add(OPEN_WAIT_US);
        loop {
            if let Some(made) = self.step_once(place) {
                return made;
            }
            let now = self.opener.now_us();
            if now >= deadline {
                return Err(LinkOpenError::Refused);
            }
            // A step that waits for room, not for the listener, is asked again within a few
            // milliseconds: the downlink's input does not tell it.
            let wait_ms = deadline.saturating_sub(now).div_ceil(1_000).min(10);
            let downlink = self.downlink.as_ref().ok_or(LinkOpenError::Refused)?;
            downlink.wait_readable(c_int::try_from(wait_ms).unwrap_or(c_int::MAX));
        }
    }
}

impl<O: FifoOpen, T: PlacesStream<N>, N: CountKind> PendingDial<T::Body, N>
    for UnixpipeDial<O, T, N>
where
    O::Fifo: 'static,
    <N as CountKind>::Flag: HoldsSocket<PipeStream<O::Fifo>>,
{
    fn poll_in(&mut self, place: &mut dyn BodyPlace<T::Body>) -> Option<Result<(), LinkOpenError>> {
        self.step_once(place)
    }

    fn link_cells(&self) -> N::Cells {
        self.shape.cells
    }
}

/// A pair for a dial on `base`: a suffix drawn until both its FIFOs are free, the downlink kept
/// open and locked as the dial's read end and the uplink created, found free and let go (its
/// listener makes it again), as upstream's dial does
/// (`io/zenoh-links/zenoh-link-unixpipe/src/unix/unicast.rs` @ `async fn dedicate_pipe(`).
fn dedicate<O: FifoOpen>(
    opener: &O,
    base: &str,
    mode: u32,
) -> Result<(u32, O::Fifo), LinkOpenError> {
    for _ in 0..DEDICATE_TRIES {
        let suffix = opener.suffix();
        let Ok(downlink) = opener.reader(&downlink_path(base, suffix), mode) else {
            continue;
        };
        if opener.reader(&uplink_path(base, suffix), mode).is_ok() {
            return Ok((suffix, downlink));
        }
    }
    Err(LinkOpenError::Exhausted)
}

/// An invitation a listener took, being answered: its pair open, the confirmation written, the
/// dialer's read back off the uplink until [`HANDSHAKE_TIMEOUT_US`] has passed.
struct Answering<F> {
    suffix: u32,
    uplink: F,
    downlink: F,
    reading: Reading,
    since_us: u64,
}

/// The accepting end of a `unixpipe/` path: it holds the request FIFO `<path>_uplink`, locked, so
/// one listener holds a path, and takes the invitations written there one at a time, each into a
/// link of its own (`io/zenoh-links/zenoh-link-unixpipe/src/unix/unicast.rs` @
/// `async fn handle_incoming_connections(`). Its links are placed by the stack `T` the unixpipe
/// links wrap.
pub struct UnixpipeListener<O: FifoOpen, T, N: CountKind> {
    opener: O,
    at: UnixpipeLocator,
    mode: u32,
    shape: WrappedShape<N>,
    request: O::Fifo,
    invitation: RefCell<Reading>,
    answering: RefCell<Option<Answering<O::Fifo>>>,
    placing: PhantomData<fn() -> T>,
}

impl<O: FifoOpen, T: PlacesStream<N>, N: CountKind> UnixpipeListener<O, T, N>
where
    O::Fifo: 'static,
    <N as CountKind>::Flag: HoldsSocket<PipeStream<O::Fifo>>,
{
    /// Open the pair of an invitation of `suffix` and write its confirmation: the uplink made
    /// again and locked as this end's read end, the dialer's downlink opened to write. `None` when
    /// a FIFO cannot be had, and the invitation is dropped.
    fn answer(&self, suffix: u32) -> Option<Answering<O::Fifo>> {
        let base = self.at.path.as_str();
        let uplink = self
            .opener
            .reader(&uplink_path(base, suffix), self.mode)
            .ok()?;
        let downlink = self.opener.writer(&downlink_path(base, suffix)).ok()?;
        match send_invitation(&downlink, suffix) {
            Ok(true) => Some(Answering {
                suffix,
                uplink,
                downlink,
                reading: Reading::default(),
                since_us: self.opener.now_us(),
            }),
            // A downlink with no room for eight bytes is no dialer's that waits for them.
            Ok(false) | Err(_) => None,
        }
    }

    /// One step of the invitation being answered: the link written in `place` once the dialer
    /// confirmed it, nothing while it has not; one it confirmed with another suffix, or did not
    /// confirm in time, or whose FIFO failed, is dropped, its FIFOs with it. A link the session's
    /// tables have no buffers or place left for is [`Taken::NoRoom`], and its FIFOs are let go.
    fn step_answer(&self, place: &mut dyn BodyPlace<T::Body>) -> Taken {
        let mut slot = self.answering.borrow_mut();
        let Some(answering) = slot.as_mut() else {
            return Taken::Nothing;
        };
        match answering.reading.read(&answering.uplink) {
            Ok(Read::Suffix(suffix)) if suffix == answering.suffix => {
                let Some(Answering {
                    suffix,
                    uplink,
                    downlink,
                    ..
                }) = slot.take()
                else {
                    return Taken::Nothing;
                };
                let base = self.at.path.as_str();
                let pipe = PipeStream {
                    read: uplink,
                    write: downlink,
                    read_node: uplink_path(base, suffix),
                    write_node: downlink_path(base, suffix),
                };
                Taken::written(self.shape.link::<_, T>(pipe, place))
            }
            Ok(Read::Partial)
                if self.opener.now_us().saturating_sub(answering.since_us)
                    < HANDSHAKE_TIMEOUT_US =>
            {
                Taken::Nothing
            }
            _ => {
                slot.take();
                Taken::Nothing
            }
        }
    }
}

impl<O: FifoOpen, T: PlacesStream<N>, N: CountKind> LinkListener<T::Body, N>
    for UnixpipeListener<O, T, N>
where
    O::Fifo: 'static,
    <N as CountKind>::Flag: HoldsSocket<PipeStream<O::Fifo>>,
{
    fn local(&self) -> Locator {
        Locator::Unixpipe(self.at)
    }

    fn accept_in(&self, place: &mut dyn BodyPlace<T::Body>) -> Taken {
        loop {
            if self.answering.borrow().is_some() {
                return self.step_answer(place);
            }
            // Eight bytes that are no invitation were one writer's alone, so the next eight are a
            // new question; a request FIFO that fails answers the same way every time, and ends the
            // listener.
            let Ok(read) = self.invitation.borrow_mut().read(&self.request) else {
                return Taken::Gone;
            };
            match read {
                Read::Partial => return Taken::Nothing,
                Read::NotAnInvitation => continue,
                Read::Suffix(suffix) => *self.answering.borrow_mut() = self.answer(suffix),
            }
        }
    }

    fn input_wait(&self) -> Option<WaitOn> {
        match self.answering.borrow().as_ref() {
            Some(answering) => answering.uplink.input_wait(),
            None => self.request.input_wait(),
        }
    }

    // With no invitation being answered, the port's work is the next invitation on the request
    // FIFO, which the wait above finds; an answer under way is stepped by each accept, at every
    // step, so its deadline is read on time.
    fn asked_when_ready(&self) -> bool {
        self.answering
            .try_borrow()
            .is_ok_and(|answering| answering.is_none())
    }

    // An accept begins answering the invitation it read.
    fn accept_may_start_work(&self) -> bool {
        true
    }

    fn link_cells(&self) -> N::Cells {
        self.shape.cells
    }
}

/// A dial of [`UnixpipeLinks`]: the stack's, or a unixpipe one.
// Held by value in its face's row of the dials, as `ip_stack::LinkDial` is: not boxed.
#[allow(clippy::large_enum_variant)]
pub enum UnixpipeLinksDial<D, O: FifoOpen, T, N: CountKind = OneTask> {
    /// A dial of the stack the unixpipe links stand beside.
    Links(D),
    /// A `unixpipe/` dial.
    Unixpipe(UnixpipeDial<O, T, N>),
}

impl<D, O, T, N> PendingDial<T::Body, N> for UnixpipeLinksDial<D, O, T, N>
where
    D: PendingDial<T::Body, N>,
    O: FifoOpen,
    O::Fifo: 'static,
    <N as CountKind>::Flag: HoldsSocket<PipeStream<O::Fifo>>,
    T: PlacesStream<N>,
    N: CountKind,
{
    fn poll_in(&mut self, place: &mut dyn BodyPlace<T::Body>) -> Option<Result<(), LinkOpenError>> {
        match self {
            Self::Links(dial) => dial.poll_in(place),
            Self::Unixpipe(dial) => dial.poll_in(place),
        }
    }

    fn link_cells(&self) -> N::Cells {
        match self {
            Self::Links(dial) => dial.link_cells(),
            Self::Unixpipe(dial) => dial.link_cells(),
        }
    }

    fn answer_wait(&self) -> Option<LinkWait> {
        match self {
            Self::Links(dial) => dial.answer_wait(),
            Self::Unixpipe(dial) => dial.answer_wait(),
        }
    }

    // The stack's own dials name none.
    const NAMES_ANSWER: bool = <D as PendingDial<T::Body, N>>::NAMES_ANSWER;
}

/// The links of the stack `S` and unixpipe links beside them, over the FIFOs `O` opens: a
/// `unixpipe/` locator is dialled and listened on here, any other is the stack's. Unixpipe links
/// take their buffers and cells from what the session lends the stack, and are placed by the stack
/// as its own stream links ([`PlacesStream`]). `N` is how the sessions they serve count the
/// handles on a link, as `S`'s sessions do.
pub struct UnixpipeLinks<S, O, N: CountKind = OneTask> {
    links: S,
    opener: O,
    shape: WrappedShape<N>,
    file_mask: u32,
}

impl<S, O: FifoOpen> UnixpipeLinks<S, O> {
    /// The links of `links`, and unixpipe links over the FIFOs `opener` opens.
    pub fn new(links: S, opener: O) -> Self {
        Self {
            links,
            opener,
            shape: WrappedShape::default(),
            file_mask: UNIXPIPE_DEFAULT_FILE_MASK,
        }
    }
}

impl<S, O: FifoOpen, N: CountKind> UnixpipeLinks<S, O, N> {
    /// The same links, for sessions that count the handles on a link as `M` does, over `links`,
    /// the stack's links counted so: asked before a session is opened over them, which is when it
    /// lends them its cells.
    pub fn counted_by<M: CountKind, T>(self, links: T) -> UnixpipeLinks<T, O, M> {
        UnixpipeLinks {
            links,
            opener: self.opener,
            shape: self.shape.counted_by(),
            file_mask: self.file_mask,
        }
    }

    /// Unixpipe links whose FIFOs are made with `mask` where a locator names no `file_mask`: the
    /// mode a configuration states for every link of the kind, which upstream renders into the
    /// configuration of each unixpipe endpoint
    /// (`io/zenoh-links/zenoh-link-unixpipe/src/unix/mod.rs` @ `properties.push((config::FILE_ACCESS_MASK, &file_access_mask_));`)
    /// and merges under the endpoint's own
    /// (`io/zenoh-link/src/lib.rs` @ `insert_config(LinkKind::Tcp, self.tcp_inspector.inspect_config(config));`).
    /// `None` keeps [`UNIXPIPE_DEFAULT_FILE_MASK`].
    #[must_use]
    pub fn with_file_mask(mut self, mask: Option<u32>) -> Self {
        if let Some(mask) = mask {
            self.file_mask = mask;
        }
        self
    }

    /// Unixpipe links whose owner waits for their input, as the stack's links that are told so.
    #[must_use]
    pub fn waited_by_owner(mut self) -> Self {
        self.shape.owner_waits = true;
        self
    }

    /// Unixpipe links that lend the session `slots` buffers of `bytes` each to encode its frames
    /// into.
    #[must_use]
    pub fn with_tx_buffers(mut self, slots: usize, bytes: usize) -> Self {
        self.shape.tx_slots = slots;
        self.shape.tx_capacity = bytes;
        self
    }
}

/// The source of the stack these links wrap, whose platform they run on.
impl<S: crate::session_runtime::LinksEntropy, O, N: CountKind> crate::session_runtime::LinksEntropy
    for UnixpipeLinks<S, O, N>
{
    type Source = S::Source;
}

impl<S, O, N: CountKind> SessionLinks<N> for UnixpipeLinks<S, O, N>
where
    S: PlacesStream<N> + 'static,
    O: FifoOpen + Clone + 'static,
    O::Fifo: 'static,
    <N as CountKind>::Flag: HoldsSocket<PipeStream<O::Fifo>>,
{
    // A unixpipe link is one of the wrapped stack's own stream links, placed by it: its set closed
    // reads it with no table, an open one behind the link's tables.
    type Body = S::Body;

    type Pump = S::Pump;

    type Dial = UnixpipeLinksDial<S::Dial, O, S, N>;

    // The groups of the stack these links wrap, which joins every group they are asked for.
    type Group = S::Group;

    type Listener = ListenerBeside<S::Listener, UnixpipeListener<O, S, N>>;

    const IPV6: bool = S::IPV6;

    // The links of the stack beneath, and its groups, are this stack's.
    #[cfg(feature = "fragment-pacing")]
    const DATAGRAMS_HOLD: bool = S::DATAGRAMS_HOLD;

    #[cfg(feature = "fragment-pacing")]
    const GROUPS_HOLD: bool = S::GROUPS_HOLD;

    // A name is resolved by the network the stack's IP links are opened on.
    const RESOLVES: bool = S::RESOLVES;

    fn resolve(
        &self,
        name: &crate::locator_text::NamedHost<'_>,
        found: &mut [core::net::SocketAddr],
    ) -> usize {
        self.links.resolve(name, found)
    }

    fn resolves(&self) -> bool {
        self.links.resolves()
    }

    type Waits = S::Waits;

    fn waits(&self) -> S::Waits {
        self.links.waits()
    }

    fn open_acceptor_in(
        &self,
        port: u16,
        place: &mut dyn BodyPlace<S::Body>,
    ) -> Result<(), LinkOpenError> {
        self.links.open_acceptor_in(port, place)
    }

    // A unixpipe link is made by its handshake, which waits for the listener: a caller that opens
    // and does not ask again is held until the listener confirms, as a waiting open is.
    fn open_initiator_in(
        &self,
        to: Locator,
        place: &mut dyn BodyPlace<S::Body>,
    ) -> Result<(), LinkOpenError> {
        match to.as_unixpipe() {
            Some(at) => {
                UnixpipeDial::<O, S, N>::begin(self.opener.clone(), self.shape, at, self.file_mask)?
                    .wait(place)
            }
            None => self.links.open_initiator_in(to, place),
        }
    }

    fn lend_buffers(&mut self, tables: N::Buffers) {
        self.shape.lent = tables;
        self.links.lend_buffers(tables);
    }

    // A stack that places its links on the heap has the unixpipe links placed there too.
    const LINK_CELL_BYTES: usize = match S::LINK_CELL_BYTES {
        0 => 0,
        links => {
            crate::link_cells::larger_cell(links, CellRc::<PipeDriver<S::Place, N>>::cell_bytes())
        }
    };

    // A link of these is written in its holder's place as the wrapped stack writes its own.
    const LINKS_TAKE_CELLS: bool = S::LINKS_TAKE_CELLS;

    fn lend_cells(&mut self, cells: N::Cells) {
        self.shape.cells = cells;
        self.links.lend_cells(cells);
    }

    fn link_cells(&self) -> N::Cells {
        self.shape.cells
    }

    // The stack's own stream links and those of the links it wraps are told alike.
    #[cfg(feature = "handshake-sieve")]
    fn read_handshakes_through(&mut self, through: bool) {
        self.shape.reads_through = through;
        self.links.read_handshakes_through(through);
    }

    // The stack's own links and the IP links it wraps are held alike.
    #[cfg(feature = "link-interfaces")]
    fn hold_interfaces_to(&mut self, bounds: wz_session_core::link::InterfaceBounds) {
        self.shape.interfaces = bounds;
        self.links.hold_interfaces_to(bounds);
    }

    // A dial the wrapped stack plans reads its endpoint as that stack was told.
    #[cfg(feature = "dial-address-reader")]
    fn read_dial_addresses(&mut self, reads: bool) {
        self.links.read_dial_addresses(reads);
    }

    #[cfg(feature = "dial-address-reader")]
    fn reads_dial_addresses(&self) -> bool {
        self.links.reads_dial_addresses()
    }

    #[cfg(feature = "udp-listen")]
    fn lend_ports(&mut self, ports: crate::udp_link::LentPorts<N::Flag>) -> Result<(), usize> {
        self.links.lend_ports(ports)
    }

    fn lend_groups(&mut self, groups: N::Groups) {
        self.links.lend_groups(groups);
    }

    #[cfg(feature = "quic")]
    fn wake_on_progress(&mut self, waker: &core::task::Waker) {
        self.links.wake_on_progress(waker);
    }

    fn begin_initiator_in(
        &self,
        to: Locator,
        keep: impl KeepDial<Self::Dial>,
        place: &mut dyn BodyPlace<S::Body>,
    ) -> Result<(), LinkOpenError> {
        self.begin_initiator_for(to, crate::stream_link::DialPeer::NONE, keep, place)
    }

    // The wrapped stack's dial is handed the endpoint it reaches, as a secure channel there checks
    // the server by it.
    fn begin_initiator_for(
        &self,
        to: Locator,
        peer: crate::stream_link::DialPeer<'_>,
        keep: impl KeepDial<Self::Dial>,
        place: &mut dyn BodyPlace<S::Body>,
    ) -> Result<(), LinkOpenError> {
        match to.as_unixpipe() {
            Some(at) => {
                UnixpipeDial::<O, S, N>::begin(self.opener.clone(), self.shape, at, self.file_mask)
                    .map(|dial| keep.keep(UnixpipeLinksDial::Unixpipe(dial)))
            }
            None => self.links.begin_initiator_for(
                to,
                peer,
                |dial| keep.keep(UnixpipeLinksDial::Links(dial)),
                place,
            ),
        }
    }

    // The stack beside is handed the text and the row, which state its socket's options and name its
    // material; a FIFO has neither.
    fn open_listener_for(
        &self,
        at: Locator,
        endpoint: &str,
        row: Option<usize>,
    ) -> Result<Self::Listener, LinkOpenError> {
        if at.as_unixpipe().is_some() {
            return self.open_listener(at);
        }
        self.links
            .open_listener_for(at, endpoint, row)
            .map(ListenerBeside::Stack)
    }

    fn open_listener(&self, at: Locator) -> Result<Self::Listener, LinkOpenError> {
        let Some(at) = at.as_unixpipe() else {
            return self.links.open_listener(at).map(ListenerBeside::Stack);
        };
        let mode = at.file_mask.unwrap_or(self.file_mask);
        let request = self.opener.listen(&request_path(at.path.as_str()), mode)?;
        Ok(ListenerBeside::Own(UnixpipeListener {
            opener: self.opener.clone(),
            at,
            mode,
            shape: self.shape,
            request,
            invitation: RefCell::new(Reading::default()),
            answering: RefCell::new(None),
            placing: PhantomData,
        }))
    }

    fn open_group(
        &self,
        endpoint: &str,
        group: &GroupLocator,
        options: crate::group_transport::GroupOptions,
        joined: &crate::group_transport::JoinedGroup<'_>,
    ) -> Result<crate::group_transport::GroupHalves<S::Group>, LinkOpenError> {
        self.links.open_group(endpoint, group, options, joined)
    }

    fn group_link_in(
        &self,
        sender: S::Group,
        holds: bool,
        place: &mut dyn BodyPlace<S::Body>,
    ) -> Result<(), LinkOpenError> {
        self.links.group_link_in(sender, holds, place)
    }

    fn choose_group_interface(
        &self,
        group: &mut wz_session_core::group_locator::UdpGroup,
        #[cfg(feature = "link-settings")] carrier: wz_session_core::link_settings::LinkCarrier,
    ) -> bool {
        self.links.choose_group_interface(
            group,
            #[cfg(feature = "link-settings")]
            carrier,
        )
    }

    fn groups_apart(&self) -> crate::group_transport::GroupsApart {
        self.links.groups_apart()
    }
}

/// The stream links a stack wrapping these makes are placed by the stack these wrap, as these
/// place their own.
impl<S, O, N> PlacesStream<N> for UnixpipeLinks<S, O, N>
where
    S: PlacesStream<N> + 'static,
    O: FifoOpen + Clone + 'static,
    O::Fifo: 'static,
    <N as CountKind>::Flag: HoldsSocket<PipeStream<O::Fifo>>,
    N: CountKind,
{
    type Place = S::Place;

    fn place(
        place: &mut dyn BodyPlace<S::Body>,
        cells: &N::Cells,
        fits: bool,
        make: impl FnOnce(
            &mut core::mem::MaybeUninit<StreamFlow<S::Place, N::Flag>>,
        ) -> &mut StreamFlow<S::Place, N::Flag>,
    ) -> Result<(), LinkOpenError> {
        S::place(place, cells, fits, make)
    }
}

#[cfg(test)]
mod tests {
    extern crate std;

    use super::*;
    use alloc::collections::{BTreeMap, BTreeSet, VecDeque};
    use alloc::rc::Rc;
    use alloc::vec::Vec;
    use core::cell::Cell;
    use core::net::{Ipv4Addr, SocketAddr};

    use wz_session_core::link::{LinkEndsText, LinkSendOutcome};
    use wz_session_core::reliability::Reliability;

    use crate::ip_stack::OwnedHeapLink;
    use crate::session_drive::{Dialled, NoWaits, OpenedLink, SessionDatagramLink, UnixpipePath};

    /// The bytes written into a FIFO and not read yet.
    type Queue = Rc<RefCell<VecDeque<u8>>>;

    /// The host's FIFOs, as the test keeps them: each node's bytes, the mode each read end asked
    /// its node made with, the nodes a read end holds the lock of, the suffixes the dials draw,
    /// and the clock.
    #[derive(Default)]
    struct Host {
        nodes: RefCell<BTreeMap<String, Queue>>,
        modes: RefCell<BTreeMap<String, u32>>,
        locked: RefCell<BTreeSet<String>>,
        suffixes: RefCell<VecDeque<u32>>,
        now_us: Cell<u64>,
        /// Whether every read of a read end fails, and how many did.
        unreadable: Cell<bool>,
        failed_reads: Cell<usize>,
    }

    #[derive(Clone, Default)]
    struct TestOpen(Rc<Host>);

    /// A FIFO end of the test; a read end holds its node's lock and removes the node when let go.
    struct TestFifo {
        queue: Queue,
        reads: Option<(String, Rc<Host>)>,
    }

    impl Drop for TestFifo {
        fn drop(&mut self) {
            if let Some((path, host)) = self.reads.take() {
                host.locked.borrow_mut().remove(&path);
                host.nodes.borrow_mut().remove(&path);
            }
        }
    }

    impl Fifo for TestFifo {
        type Error = ();

        fn lost_cause_of(_: &()) -> wz_session_core::link::LostCause {
            wz_session_core::link::LostCause::OsError(32)
        }

        fn write(&self, bytes: &[u8]) -> Result<usize, ()> {
            self.queue.borrow_mut().extend(bytes.iter().copied());
            Ok(bytes.len())
        }

        fn try_read(&self, buf: &mut [u8]) -> Result<Option<usize>, ()> {
            if let Some((_, host)) = &self.reads {
                if host.unreadable.get() {
                    host.failed_reads.set(host.failed_reads.get() + 1);
                    return Err(());
                }
            }
            let mut queue = self.queue.borrow_mut();
            if queue.is_empty() {
                return Ok(None);
            }
            let read = buf.len().min(queue.len());
            for (slot, byte) in buf.iter_mut().zip(queue.drain(..read)) {
                *slot = byte;
            }
            Ok(Some(read))
        }

        fn wait_readable(&self, _timeout_ms: c_int) {}
    }

    /// A FIFO end that names its input's handle and nothing more.
    struct NamedFifo;

    impl Fifo for NamedFifo {
        type Error = ();

        fn lost_cause_of(_: &()) -> wz_session_core::link::LostCause {
            wz_session_core::link::LostCause::OsError(0)
        }

        fn write(&self, bytes: &[u8]) -> Result<usize, ()> {
            Ok(bytes.len())
        }

        fn try_read(&self, _buf: &mut [u8]) -> Result<Option<usize>, ()> {
            Ok(None)
        }

        fn wait_readable(&self, _timeout_ms: c_int) {}

        fn input_wait(&self) -> Option<WaitOn> {
            Some(WaitOn::Socket(5))
        }
    }

    /// A link over two FIFOs is lost for the cause its FIFO names. Turned red by a
    /// `PipeStream::lost_cause_of` that answers one of its own.
    #[test]
    fn a_pipe_is_lost_for_the_cause_its_fifo_names() {
        assert_eq!(
            PipeStream::<TestFifo>::lost_cause_of(&()),
            LostCause::OsError(32)
        );
    }

    /// A FIFO end that names only its input's handle names its room by the same handle. Turned red
    /// by a provided `Fifo::room_wait` that names nothing.
    #[test]
    fn a_fifo_that_names_its_input_names_its_room_by_the_same_handle() {
        assert_eq!(NamedFifo.room_wait(), Some(WaitOn::Socket(5)));
    }

    impl FifoOpen for TestOpen {
        type Fifo = TestFifo;

        fn reader(&self, path: &str, mode: u32) -> Result<TestFifo, LinkOpenError> {
            if !self.0.locked.borrow_mut().insert(String::from(path)) {
                return Err(LinkOpenError::AddressInUse);
            }
            self.0.modes.borrow_mut().insert(String::from(path), mode);
            let queue = Rc::clone(
                self.0
                    .nodes
                    .borrow_mut()
                    .entry(String::from(path))
                    .or_default(),
            );
            Ok(TestFifo {
                queue,
                reads: Some((String::from(path), Rc::clone(&self.0))),
            })
        }

        fn listen(&self, path: &str, mode: u32) -> Result<TestFifo, LinkOpenError> {
            self.reader(path, mode)
        }

        fn request(&self, path: &str) -> Result<TestFifo, LinkOpenError> {
            if !self.0.locked.borrow().contains(path) {
                return Err(LinkOpenError::Refused);
            }
            self.writer(path)
        }

        fn writer(&self, path: &str) -> Result<TestFifo, LinkOpenError> {
            let queue = Rc::clone(
                self.0
                    .nodes
                    .borrow()
                    .get(path)
                    .ok_or(LinkOpenError::Refused)?,
            );
            Ok(TestFifo { queue, reads: None })
        }

        fn suffix(&self) -> u32 {
            self.0.suffixes.borrow_mut().pop_front().unwrap_or(7)
        }

        fn now_us(&self) -> u64 {
            self.0.now_us.get()
        }
    }

    impl TestOpen {
        /// The bytes queued on `path`, taken.
        fn take(&self, path: &str) -> Vec<u8> {
            self.0
                .nodes
                .borrow()
                .get(path)
                .map(|queue| queue.borrow_mut().drain(..).collect())
                .unwrap_or_default()
        }

        /// Queue `bytes` on `path`, as a peer's write.
        fn put(&self, path: &str, bytes: &[u8]) {
            if let Some(queue) = self.0.nodes.borrow().get(path) {
                queue.borrow_mut().extend(bytes.iter().copied());
            }
        }
    }

    /// A stack with no link of its own, which counts the dials it was asked for.
    #[derive(Default)]
    struct NoLinks {
        dials: Cell<usize>,
    }

    impl SessionLinks for NoLinks {
        type Body = crate::session_drive::HeapBody;
        type Pump = OwnedHeapLink;
        type Dial = Dialled<crate::session_drive::HeapBody>;
        type Group = crate::group_transport::NoGroup;
        type Listener = crate::session_drive::NoListener<crate::session_drive::HeapBody>;
        type Waits = NoWaits;

        fn groups_apart(&self) -> crate::group_transport::GroupsApart {
            crate::group_transport::GroupsApart::ByNothing
        }

        fn choose_group_interface(
            &self,
            group: &mut wz_session_core::group_locator::UdpGroup,
            #[cfg(feature = "link-settings")] _: wz_session_core::link_settings::LinkCarrier,
        ) -> bool {
            crate::session_drive::listen_row_tests::names_beside(group)
        }

        fn waits(&self) -> NoWaits {
            NoWaits
        }

        fn open_acceptor_in(
            &self,
            _port: u16,
            _: &mut dyn crate::session_drive::BodyPlace<crate::session_drive::HeapBody>,
        ) -> Result<(), LinkOpenError> {
            Err(LinkOpenError::Unsupported)
        }

        fn open_initiator_in(
            &self,
            _to: Locator,
            _: &mut dyn crate::session_drive::BodyPlace<crate::session_drive::HeapBody>,
        ) -> Result<(), LinkOpenError> {
            self.dials.set(self.dials.get() + 1);
            Err(LinkOpenError::Unsupported)
        }

        fn open_listener_for(
            &self,
            _at: Locator,
            endpoint: &str,
            row: Option<usize>,
        ) -> Result<Self::Listener, LinkOpenError> {
            Err(crate::session_drive::listen_row_tests::answer(
                endpoint, row,
            ))
        }
    }

    crate::ip_link::places_behind_tables!(
        NoLinks,
        crate::erased_socket::OneStream<PipeStream<TestFifo>>
    );

    fn pipe(path: &str) -> Locator {
        Locator::Unixpipe(UnixpipeLocator {
            path: UnixpipePath::new(path).expect("a path a row holds"),
            file_mask: None,
        })
    }

    fn links(open: &TestOpen) -> UnixpipeLinks<NoLinks, TestOpen> {
        UnixpipeLinks::new(NoLinks::default(), open.clone())
    }

    /// An interface a group's endpoint leaves open is named by the stack beside. Turned red by links
    /// that name none.
    #[test]
    fn the_stack_beside_names_a_groups_interface() {
        crate::session_drive::listen_row_tests::the_stack_beside_names_the_interface(&links(
            &TestOpen::default(),
        ));
    }

    /// A port of the stack beside is asked for by its endpoint's text and row. Turned red by a stack
    /// that drops either.
    #[test]
    fn the_stack_beside_is_handed_an_endpoint_and_its_row() {
        crate::session_drive::listen_row_tests::the_stack_beside_is_handed_the_row(&links(
            &TestOpen::default(),
        ));
    }

    /// The text a link reports as the end it writes to.
    fn dst(link: &OpenedLink<OwnedHeapLink>) -> Option<String> {
        link.sink()
            .link_endpoints()
            .map(|ends| String::from(ends.dst.as_str()))
    }

    /// A dial and a listener on one path make a link over the dial's pair: the dial invites on
    /// the request FIFO, the listener confirms on the downlink, the dial on the uplink, and each
    /// end then writes the FIFO the other reads. The listener is asked once a wait finds an
    /// invitation, and at every step while it answers one. Turned red by a handshake that writes
    /// either confirmation to the wrong FIFO, or ends named the wrong way round, or by a listener
    /// asked when ready while it answers or at every step while it does not
    /// (`UnixpipeListener::asked_when_ready`).
    #[test]
    fn a_dial_and_a_listener_make_a_link_over_the_dials_pair() {
        let open = TestOpen::default();
        let links = links(&open);
        let listener = links.open_listener(pipe("/tmp/p")).expect("a listener");
        assert_eq!(listener.local(), pipe("/tmp/p"));
        assert!(
            listener.asked_when_ready(),
            "asked once an invitation is found"
        );
        let mut dial = links.begin_initiator(pipe("/tmp/p")).expect("a dial");
        assert!(dial.poll().is_none(), "the listener has not confirmed");
        let accepted = listener.accepted().expect("a sound listener");
        assert!(accepted.is_none(), "the dial has not confirmed");
        assert!(
            !listener.asked_when_ready(),
            "an answer under way is stepped at every step"
        );
        let dialled = match dial.poll() {
            Some(Ok(link)) => link,
            _ => panic!("the listener's confirmation makes the dial's link"),
        };
        let accepted = listener
            .accepted()
            .expect("a sound listener")
            .expect("the dial's confirmation makes the listener's link");
        assert!(
            listener.asked_when_ready(),
            "idle again once the link is out"
        );
        assert_eq!(dst(&dialled).as_deref(), Some("unixpipe//tmp/p_uplink7"));
        assert_eq!(dst(&accepted).as_deref(), Some("unixpipe//tmp/p_downlink7"));
        assert_eq!(
            dialled.sink().send_blocking(b"abc", Reliability::Reliable),
            LinkSendOutcome::Sent
        );
        let mut got = Vec::new();
        assert!(accepted
            .pump()
            .recv_with(&mut |batch| got.extend_from_slice(batch)));
        assert_eq!(got, b"abc");
    }

    /// A link over a pair of FIFOs is let go of at its close with nothing of its peer read: a FIFO
    /// has no connection a stack resets over unread input, and the peer's end of it is read only
    /// once the peer lets go of its own link, which would hold the close for its whole wait.
    /// Turned red by a FIFO stream that says its close resets
    /// (`StreamSocket::CLOSE_WITH_UNREAD_RESETS` of `PipeStream`).
    #[test]
    fn a_fifo_stream_is_let_go_of_with_nothing_of_its_peer_read() {
        const { assert!(!<PipeStream<TestFifo> as StreamSocket>::CLOSE_WITH_UNREAD_RESETS) };
    }

    /// Two dials of one listener each get a pair of their own, the second drawn past the suffix the
    /// first holds, and what each sends arrives on the listener's link over its own pair. Turned
    /// red by a dial that gives up at a held suffix, or a listener that takes one invitation and
    /// not the next.
    #[test]
    fn two_dials_of_one_listener_each_get_a_pair_of_their_own() {
        let open = TestOpen::default();
        open.0.suffixes.borrow_mut().extend([7, 7, 9]);
        let links = links(&open);
        let listener = links.open_listener(pipe("/tmp/p")).expect("a listener");
        let mut dials = [(); 2].map(|()| links.begin_initiator(pipe("/tmp/p")).expect("a dial"));
        for dial in &mut dials {
            assert!(dial.poll().is_none(), "the listener has not confirmed");
        }
        let made = dials.map(|mut dial| {
            let accepted = listener.accepted().expect("a sound listener");
            assert!(accepted.is_none(), "the dial has not confirmed");
            let Some(Ok(dialled)) = dial.poll() else {
                panic!("the listener's confirmation makes the dial's link");
            };
            let accepted = listener
                .accepted()
                .expect("a sound listener")
                .expect("the dial's confirmation makes the listener's link");
            (dialled, accepted)
        });
        for ((dialled, accepted), (suffix, payload)) in
            made.iter().zip([(7, &b"first"[..]), (9, &b"second"[..])])
        {
            assert_eq!(
                dst(dialled),
                Some(alloc::format!("unixpipe//tmp/p_uplink{suffix}"))
            );
            assert_eq!(
                dst(accepted),
                Some(alloc::format!("unixpipe//tmp/p_downlink{suffix}"))
            );
            assert_eq!(
                dialled.sink().send_blocking(payload, Reliability::Reliable),
                LinkSendOutcome::Sent
            );
            let mut got = Vec::new();
            assert!(accepted
                .pump()
                .recv_with(&mut |batch| got.extend_from_slice(batch)));
            assert_eq!(got, payload, "over the pair of {suffix}");
        }
    }

    /// A request FIFO whose read fails ends its listener at that read: it answers the same way
    /// every time, so a listener that read it again would never come back to its caller. Turned
    /// red by a listener that reads a failure as nothing to read or as a bad invitation.
    #[test]
    fn a_request_fifo_that_cannot_be_read_ends_the_listener_at_the_first_read() {
        let open = TestOpen::default();
        let listener = links(&open)
            .open_listener(pipe("/tmp/p"))
            .expect("a listener");
        assert!(
            listener.accepted().is_ok(),
            "CONTROL: a readable FIFO with no invitation"
        );
        open.0.unreadable.set(true);
        assert!(listener.accepted().is_err(), "the listener is gone");
        assert_eq!(open.0.failed_reads.get(), 1);
    }

    /// A path no listener holds is refused, and so is a second listener on a held one; a listener
    /// makes its request FIFO alone, no other end of the path. Turned red by a dial that opens a
    /// request FIFO nobody reads, or a listener that shares a path or makes a downlink nobody reads.
    #[test]
    fn no_listener_refuses_a_dial_and_one_listener_holds_a_path() {
        let open = TestOpen::default();
        let links = links(&open);
        assert!(matches!(
            links.begin_initiator(pipe("/tmp/p")),
            Err(LinkOpenError::Refused)
        ));
        let _first = links.open_listener(pipe("/tmp/p")).expect("a listener");
        assert!(
            open.0.nodes.borrow().keys().eq(["/tmp/p_uplink"]),
            "the request FIFO and no other"
        );
        assert!(matches!(
            links.open_listener(pipe("/tmp/p")),
            Err(LinkOpenError::AddressInUse)
        ));
    }

    /// A listener that confirms a pair other than the dial's refuses the dial. Turned red by a dial
    /// that takes any confirmation.
    #[test]
    fn a_dial_confirmed_for_another_pair_is_refused() {
        let open = TestOpen::default();
        let _listening = open
            .reader("/tmp/p_uplink", 0o600)
            .expect("the request FIFO");
        let mut dial = links(&open)
            .begin_initiator(pipe("/tmp/p"))
            .expect("a dial");
        assert!(dial.poll().is_none());
        assert_eq!(open.take("/tmp/p_uplink"), invitation(7));
        open.put("/tmp/p_downlink7", &invitation(8));
        assert!(matches!(dial.poll(), Some(Err(LinkOpenError::Refused))));
    }

    /// Eight bytes on the request FIFO that are no invitation are passed over and the next
    /// invitation answered; one its dialer does not confirm within the bound is dropped and its
    /// uplink let go. Turned red by a listener that stops at a bad invitation, or waits for a
    /// confirmation without end.
    #[test]
    fn a_listener_passes_over_junk_and_drops_an_unconfirmed_invitation() {
        let open = TestOpen::default();
        let listener = links(&open)
            .open_listener(pipe("/tmp/p"))
            .expect("a listener");
        let _downlink = open
            .reader("/tmp/p_downlink9", 0o600)
            .expect("the dialer's read end");
        open.put("/tmp/p_uplink", b"junkjunk");
        open.put("/tmp/p_uplink", &invitation(9));
        assert!(listener.accepted().expect("a sound listener").is_none());
        assert_eq!(open.take("/tmp/p_downlink9"), invitation(9), "confirmed");
        assert!(open.0.locked.borrow().contains("/tmp/p_uplink9"));
        open.0.now_us.set(HANDSHAKE_TIMEOUT_US);
        assert!(listener.accepted().expect("a sound listener").is_none());
        assert!(
            !open.0.locked.borrow().contains("/tmp/p_uplink9"),
            "the unconfirmed pair is let go"
        );
    }

    /// Every FIFO of a link, the listener's request FIFO and both of a dial's pair, is made owner
    /// only when neither the locator nor the links' configuration states a mode (the CONTROL),
    /// with the configuration's mode where the locator states none, and with the locator's mode
    /// over it. Turned red by a default wider than the owner's (upstream's `0o777`), by a mode the
    /// listener or the dial does not hand down, or by the configuration's laid over the locator's.
    #[test]
    fn a_link_makes_its_fifos_owner_only_unless_its_locator_states_a_mode() {
        for (kind_mask, file_mask, mode) in [
            (None, None, 0o600),
            (None, Some(0o666), 0o666),
            (Some(0o640), None, 0o640),
            (Some(0o640), Some(0o666), 0o666),
        ] {
            let open = TestOpen::default();
            let links = links(&open).with_file_mask(kind_mask);
            let at = Locator::Unixpipe(UnixpipeLocator {
                path: UnixpipePath::new("/tmp/p").expect("a path a row holds"),
                file_mask,
            });
            let listener = links.open_listener(at).expect("a listener");
            let mut dial = links.begin_initiator(at).expect("a dial");
            assert!(dial.poll().is_none(), "the listener has not confirmed");
            assert!(listener.accepted().expect("a sound listener").is_none());
            for node in ["/tmp/p_uplink", "/tmp/p_downlink7", "/tmp/p_uplink7"] {
                assert_eq!(
                    open.0.modes.borrow().get(node),
                    Some(&mode),
                    "{node} of {kind_mask:?} and {file_mask:?}"
                );
            }
        }
    }

    /// A locator of another kind is the stack's to dial and listen on. Turned red by a combinator
    /// that takes every locator.
    #[test]
    fn a_locator_of_another_kind_is_the_stacks() {
        let open = TestOpen::default();
        let links = links(&open);
        let udp = Locator::udp(SocketAddr::from((Ipv4Addr::LOCALHOST, 7447)));
        assert!(links.begin_initiator(udp).is_err());
        assert_eq!(links.links.dials.get(), 1);
        assert!(links.open_listener(udp).is_err());
    }
}
