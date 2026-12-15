// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The link tier's TCP stream (`tcp` feature): one connection of lwIP's raw TCP API as a byte
//! stream a cooperative loop can write to and read from without blocking.
//!
//! [`LwipTcpSocket`] is the stream counterpart of [`LwipUdpSocket`](crate::LwipUdpSocket) and
//! keeps its conventions: the socket's state is address-stable storage lwIP's callbacks write into
//! (a heap box, or with `static-link-storage` a cell of a `static` pool the image declares),
//! written in place field by field because it holds the receive buffer, and every callback runs on
//! the one thread that drives lwIP, so the state is never borrowed while it is written.
//!
//! ## The receive buffer is the window
//!
//! A byte is acknowledged to the peer, and the receive window reopened, when the application
//! READS it ([`LwipTcpSocket::try_read`]) and not when lwIP delivers it. The buffer is therefore
//! the flow control: the peer can have in flight to this socket no more than the window lwIP
//! advertises, so a buffer at least that large always has room for what arrives, and nothing is
//! refused or held in a pbuf. `LwipTcpSocket::connect` refuses a buffer smaller than the port's
//! window ([`TcpError::RxBelowWindow`]) rather than letting a segment find it full later.
//!
//! ## What is written is whole or the connection ends
//!
//! [`send_parts`](LwipTcpSocket::send_parts) queues all of its parts or none: the send buffer is
//! checked first, and a short one is [`TcpError::WouldBlock`] with nothing written. A part that
//! lwIP then fails to queue (its segment pool ran out between two parts) would leave half a frame
//! in a stream, which cannot be taken back; the connection is aborted and the call says
//! [`TcpError::Write`]. [`send_some`](LwipTcpSocket::send_some) is the stream's own write: one
//! part, as much of it as the connection takes now, so the writer keeps the rest and writes it
//! later, and what it queued is whole in the stream.

use core::cell::{Cell, UnsafeCell};
use core::ffi::c_void;
use core::marker::PhantomPinned;
use core::pin::Pin;
use core::ptr;

#[cfg(not(feature = "static-link-storage"))]
use alloc::boxed::Box;

use lwip_sys::{
    err_enum_t_ERR_MEM, err_enum_t_ERR_OK, err_enum_t_ERR_VAL, err_t, ip_addr_t, pbuf,
    pbuf_copy_partial, pbuf_free, tcp_abort, tcp_accept, tcp_arg, tcp_bind, tcp_close, tcp_connect,
    tcp_err, tcp_listen_with_backlog, tcp_new, tcp_output, tcp_pcb, tcp_recv, tcp_recved, tcp_sent,
    tcp_write, wz_lwip_now_ms, wz_lwip_tcp_keepalive, wz_lwip_tcp_remote_ip,
    wz_lwip_tcp_remote_port, wz_lwip_tcp_set_keepalive, wz_lwip_tcp_sndbuf,
    wz_lwip_tcp_tmr_interval, wz_lwip_tcp_window, wz_lwip_tcp_write_room,
};

use crate::LwipLink;

/// `TCP_WRITE_FLAG_COPY`: lwIP copies the bytes, so the caller's slice need not outlive the call.
const WRITE_COPY: u8 = 1;

/// Why a TCP call failed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TcpError {
    /// `tcp_new` returned NULL: `MEMP_NUM_TCP_PCB` is exhausted.
    PcbExhausted,
    /// `static-link-storage`: every cell of the pool the socket is made in is taken, counted by
    /// the pool; nothing is allocated instead.
    SlotsExhausted,
    /// The heap had no room for a connection's state; nothing was made.
    HeapRefused,
    /// `tcp_connect` refused the request with this lwIP error.
    ConnectFailed(i8),
    /// The receive buffer is smaller than the receive window the port advertises, so a segment
    /// could arrive that it cannot hold.
    RxBelowWindow {
        /// The buffer's size in bytes.
        rx: u32,
        /// The port's receive window in bytes.
        window: u32,
    },
    /// The send buffer has less room than the write needs; nothing was written. Poll lwIP and
    /// try again.
    WouldBlock,
    /// The connection is not open: it is still connecting, or has ended.
    NotOpen,
    /// The connection failed with this lwIP error (reset, aborted, timed out).
    Failed(i8),
    /// A write that was started could not be finished and the connection was aborted, so no half
    /// of a frame is left in the stream. The lwIP error that stopped it.
    Write(i8),
    /// The listener is already listening: it listens once.
    AlreadyListening,
    /// Binding or listening on the port failed with this lwIP error (the port is taken).
    ListenFailed(i8),
}

/// Where a connection is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TcpState {
    /// The SYN is out; the handshake has not completed.
    Connecting,
    /// Established: bytes can be written and read.
    Open,
    /// The peer sent its FIN. What it sent before is still to be read; nothing more will come.
    PeerClosed,
    /// The connection ended with this lwIP error and its control block is gone.
    Failed(i8),
}

/// A connection's state, written by lwIP's callbacks and read by the socket.
struct TcpInner<const RX: usize> {
    /// Null once lwIP has freed the control block (an error) or the socket closed it.
    pcb: *mut tcp_pcb,
    state: TcpState,
    /// The oldest unread byte of `rx`, and how many are held.
    head: usize,
    held: usize,
    /// How many acknowledgements lwIP has reported (`tcp_sent`), wrapping: what frees the memory
    /// a refused write waited for.
    acked: u32,
    /// The last write lwIP refused for memory, as `acked` and lwIP's clock stood then: no write is
    /// tried again until an acknowledgement or a tick of lwIP's TCP timer has come since.
    refused: Option<(u32, u32)>,
    /// How many writes lwIP refused for memory.
    refusals: u32,
    /// Tests: how many writes to refuse for memory before lwIP is asked, as lwIP refuses them
    /// once a pool runs out, which a host port that takes its pools from the heap never does.
    #[cfg(test)]
    refuse: u32,
    rx: [u8; RX],
    _pin: PhantomPinned,
}

// SAFETY: the profile's rule, as for the datagram socket's state (`Inner` in `lib.rs`): a
// connection's state is touched by the one cooperative thread that drives lwIP and by lwIP's
// callbacks, which run on that thread inside a poll, never at once. The control-block pointer is
// what rules out the automatic marker. `Send` is what a `TcpSocketPool` needs of its cells to be
// `Sync`, and so a `static`, which is how an image declares one.
unsafe impl<const RX: usize> Send for TcpInner<RX> {}

impl<const RX: usize> TcpInner<RX> {
    /// Write a connection's state, before its control block exists, at `at`, field by field: the
    /// receive buffer is in it, and a value of that size is not one to build on a stack.
    ///
    /// # Safety
    ///
    /// `at` must be aligned and valid for a write of `Self`; what it held is not dropped.
    #[inline(never)]
    unsafe fn init_in_place(at: *mut Self) {
        use core::ptr::{addr_of_mut, write};
        // SAFETY: the caller's; each field is written once through a pointer to it.
        unsafe {
            write(addr_of_mut!((*at).pcb), ptr::null_mut());
            write(addr_of_mut!((*at).state), TcpState::Connecting);
            write(addr_of_mut!((*at).head), 0);
            write(addr_of_mut!((*at).held), 0);
            write(addr_of_mut!((*at).acked), 0);
            write(addr_of_mut!((*at).refused), None);
            write(addr_of_mut!((*at).refusals), 0);
            #[cfg(test)]
            write(addr_of_mut!((*at).refuse), 0);
            write(addr_of_mut!((*at)._pin), PhantomPinned);
            // The receive buffer is left as the allocation had it: only `held` bytes of it are
            // ever read, and each of those was written first.
        }
    }

    /// Append `len` bytes of the chain `p` to the buffer.
    ///
    /// # Safety
    ///
    /// `p` is a valid chain of at least `len` bytes, and `len <= RX - held`.
    unsafe fn push_chain(&mut self, p: *mut pbuf, len: usize) {
        let tail = (self.head + self.held) % RX;
        let first = len.min(RX - tail);
        // SAFETY: the caller's; both copies land inside `rx`.
        unsafe {
            pbuf_copy_partial(p, self.rx.as_mut_ptr().add(tail).cast(), first as u16, 0);
            if first < len {
                pbuf_copy_partial(
                    p,
                    self.rx.as_mut_ptr().cast(),
                    (len - first) as u16,
                    first as u16,
                );
            }
        }
        self.held += len;
    }

    /// Take up to `out.len()` held bytes, oldest first.
    fn pop_into(&mut self, out: &mut [u8]) -> usize {
        let n = out.len().min(self.held);
        let first = n.min(RX - self.head);
        out[..first].copy_from_slice(&self.rx[self.head..self.head + first]);
        out[first..n].copy_from_slice(&self.rx[..n - first]);
        self.head = (self.head + n) % RX;
        self.held -= n;
        n
    }
}

/// Where a connection's state lives: a heap box by default, and with `static-link-storage` a cell
/// of the static pool the socket was made in. Either way it is pinned, because lwIP holds its
/// address as every callback's argument.
#[cfg(not(feature = "static-link-storage"))]
type InnerBox<const RX: usize> = Box<TcpInner<RX>>;
#[cfg(feature = "static-link-storage")]
type InnerBox<const RX: usize> = crate::static_slots::Slot<TcpInner<RX>>;

/// `static-link-storage`: the static storage for `S` connections of one buffer size, declared by
/// the image that owns the capacity decision:
///
/// ```text
/// static STREAMS: TcpSocketPool<4096, 2> = TcpSocketPool::new();
/// let socket = LwipTcpSocket::connect_in(&link, [192, 168, 0, 1], 7447, &STREAMS)?;
/// ```
///
/// A socket that drops gives its cell back; a connect that finds every cell taken is
/// [`TcpError::SlotsExhausted`], counted in [`refusals`](Self::refusals).
#[cfg(feature = "static-link-storage")]
pub struct TcpSocketPool<const RX: usize, const S: usize>(
    crate::static_slots::SlotPool<TcpInner<RX>, S>,
);

#[cfg(feature = "static-link-storage")]
impl<const RX: usize, const S: usize> TcpSocketPool<RX, S> {
    /// An empty pool, for a `static`.
    pub const fn new() -> Self {
        Self(crate::static_slots::SlotPool::new())
    }

    /// How many connections the pool holds at once.
    pub const fn capacity(&self) -> usize {
        S
    }

    /// How many are made now.
    pub fn in_use(&self) -> usize {
        self.0.in_use()
    }

    /// How many connects found every cell taken, since boot.
    pub fn refusals(&self) -> u32 {
        self.0.refusals()
    }
}

#[cfg(feature = "static-link-storage")]
impl<const RX: usize, const S: usize> Default for TcpSocketPool<RX, S> {
    fn default() -> Self {
        Self::new()
    }
}

/// One TCP connection over lwIP's raw API, with a receive buffer of `RX` bytes.
pub struct LwipTcpSocket<const RX: usize> {
    inner: Pin<InnerBox<RX>>,
}

unsafe extern "C" fn connected_thunk<const RX: usize>(
    arg: *mut c_void,
    _pcb: *mut tcp_pcb,
    _err: err_t,
) -> err_t {
    // SAFETY: `arg` is the `*mut TcpInner<RX>` handed to `tcp_arg`; the state is pinned and the
    // NO_SYS single-thread model means nothing else borrows it while a callback runs.
    let inner = unsafe { &mut *arg.cast::<TcpInner<RX>>() };
    inner.state = TcpState::Open;
    err_enum_t_ERR_OK as err_t
}

unsafe extern "C" fn recv_thunk<const RX: usize>(
    arg: *mut c_void,
    _pcb: *mut tcp_pcb,
    p: *mut pbuf,
    _err: err_t,
) -> err_t {
    // SAFETY: as `connected_thunk`.
    let inner = unsafe { &mut *arg.cast::<TcpInner<RX>>() };
    if p.is_null() {
        // The peer's FIN. The control block stays: the socket closes it.
        if inner.state == TcpState::Open {
            inner.state = TcpState::PeerClosed;
        }
        return err_enum_t_ERR_OK as err_t;
    }
    // SAFETY: lwIP gives a valid chain.
    let len = usize::from(unsafe { (*p).tot_len });
    if len > RX - inner.held {
        // Cannot happen with a buffer at least the window (`connect` checks); if it does, lwIP
        // keeps the chain and offers it again, and nothing is lost.
        return err_enum_t_ERR_MEM as err_t;
    }
    // SAFETY: the chain has `len` bytes and they fit.
    unsafe {
        inner.push_chain(p, len);
        pbuf_free(p);
    }
    err_enum_t_ERR_OK as err_t
}

unsafe extern "C" fn sent_thunk<const RX: usize>(
    arg: *mut c_void,
    _pcb: *mut tcp_pcb,
    _len: u16,
) -> err_t {
    // SAFETY: as `connected_thunk`.
    let inner = unsafe { &mut *arg.cast::<TcpInner<RX>>() };
    inner.acked = inner.acked.wrapping_add(1);
    err_enum_t_ERR_OK as err_t
}

unsafe extern "C" fn err_thunk<const RX: usize>(arg: *mut c_void, err: err_t) {
    // SAFETY: as `connected_thunk`; lwIP has already freed the control block.
    let inner = unsafe { &mut *arg.cast::<TcpInner<RX>>() };
    inner.pcb = ptr::null_mut();
    inner.state = TcpState::Failed(err);
}

impl<const RX: usize> LwipTcpSocket<RX> {
    /// Start a connection to `addr:port`. The handshake completes as lwIP is polled: watch
    /// [`state`](Self::state) for [`TcpState::Open`].
    ///
    /// # Errors
    ///
    /// [`TcpError::RxBelowWindow`] when `RX` is less than the port's receive window,
    /// [`TcpError::HeapRefused`], [`TcpError::PcbExhausted`], and [`TcpError::ConnectFailed`].
    #[cfg(not(feature = "static-link-storage"))]
    pub fn connect(link: &LwipLink, addr: [u8; 4], port: u16) -> Result<Self, TcpError> {
        Self::check_window()?;
        let inner = Self::try_boxed_inner().ok_or(TcpError::HeapRefused)?;
        Self::attach(link, inner, addr, port)
    }

    /// A connection's state on the heap, pinned, written in place; `None` when the heap has no
    /// room.
    #[cfg(not(feature = "static-link-storage"))]
    fn try_boxed_inner() -> Option<Pin<InnerBox<RX>>> {
        let layout = core::alloc::Layout::new::<TcpInner<RX>>();
        // SAFETY: the layout is not zero-sized; `init_in_place` writes every field but the
        // receive buffer (read only after it is written), and an allocation from the global
        // allocator with this layout is what `Box::from_raw` takes back.
        unsafe {
            let at = alloc::alloc::alloc(layout).cast::<TcpInner<RX>>();
            if at.is_null() {
                return None;
            }
            TcpInner::init_in_place(at);
            Some(Box::into_pin(Box::from_raw(at)))
        }
    }

    /// The connection lwIP made for an arrived `SYN`, in the state it is in when it is handed over
    /// (`Open`): the control block is registered with the pinned state as every callback's
    /// argument. Called from the accept callback, before lwIP goes on to the segment's data, so
    /// nothing the peer sent with its handshake is missed.
    fn adopt(mut inner: Pin<InnerBox<RX>>, pcb: *mut tcp_pcb) -> Self {
        // SAFETY: the state is pinned; only plain fields are written, and the callbacks that may
        // write it are registered after its address is taken.
        let state = unsafe { Pin::get_unchecked_mut(inner.as_mut()) };
        state.pcb = pcb;
        state.state = TcpState::Open;
        let arg = (state as *mut TcpInner<RX>).cast::<c_void>();
        // SAFETY: `pcb` is the live block of an accepted connection and `arg` outlives the
        // registration (the drop clears it first).
        unsafe {
            tcp_arg(pcb, arg);
            tcp_recv(pcb, Some(recv_thunk::<RX>));
            tcp_sent(pcb, Some(sent_thunk::<RX>));
            tcp_err(pcb, Some(err_thunk::<RX>));
        }
        Self { inner }
    }

    /// Have lwIP probe the connection while it idles (`SOF_KEEPALIVE`, a BSD socket's
    /// `SO_KEEPALIVE`), or not; nothing once the control block is gone. A connection is made
    /// without it, so the caller states it: the session tier sets the value its `tcp-keepalive`
    /// states.
    pub fn set_keep_alive(&self, on: bool) {
        let pcb = self.inner.pcb;
        if pcb.is_null() {
            return;
        }
        // SAFETY: `pcb` is the live control block of this connection.
        unsafe { wz_lwip_tcp_set_keepalive(pcb, core::ffi::c_int::from(on)) }
    }

    /// Whether lwIP probes the connection while it idles; `false` once the control block is gone.
    pub fn keeps_alive(&self) -> bool {
        let pcb = self.inner.pcb;
        // SAFETY: `pcb` is the live control block of this connection.
        !pcb.is_null() && unsafe { wz_lwip_tcp_keepalive(pcb) } != 0
    }

    /// The other end of the connection: its address and port. Zeros once the control block is
    /// gone.
    pub fn peer(&self) -> ([u8; 4], u16) {
        let pcb = self.inner.pcb;
        if pcb.is_null() {
            return ([0; 4], 0);
        }
        // SAFETY: `pcb` is the live control block of this connection.
        unsafe {
            (
                wz_lwip_tcp_remote_ip(pcb).to_le_bytes(),
                wz_lwip_tcp_remote_port(pcb),
            )
        }
    }

    /// `static-link-storage`: `connect` over a cell of `pool`.
    ///
    /// # Errors
    ///
    /// As `connect`, and [`TcpError::SlotsExhausted`] when every cell is taken.
    #[cfg(feature = "static-link-storage")]
    pub fn connect_in<const S: usize>(
        link: &LwipLink,
        addr: [u8; 4],
        port: u16,
        pool: &'static TcpSocketPool<RX, S>,
    ) -> Result<Self, TcpError> {
        Self::check_window()?;
        // SAFETY: `init_in_place` writes every field the state is read through.
        let slot = unsafe { pool.0.claim_in_place(|at| TcpInner::init_in_place(at)) }
            .ok_or(TcpError::SlotsExhausted)?;
        // SAFETY: a slot's value stays in its cell of a `static` until the slot drops.
        Self::attach(link, unsafe { Pin::new_unchecked(slot) }, addr, port)
    }

    fn check_window() -> Result<(), TcpError> {
        // SAFETY: reads a constant the shim owns.
        let window = unsafe { wz_lwip_tcp_window() };
        if (RX as u64) < u64::from(window) {
            return Err(TcpError::RxBelowWindow {
                rx: u32::try_from(RX).unwrap_or(u32::MAX),
                window,
            });
        }
        Ok(())
    }

    /// Create the control block, hand lwIP the pinned state as every callback's argument, and
    /// start the connect. The order that keeps a callback from outliving its argument is written
    /// once, here.
    fn attach(
        _link: &LwipLink,
        mut inner: Pin<InnerBox<RX>>,
        addr: [u8; 4],
        port: u16,
    ) -> Result<Self, TcpError> {
        // SAFETY: `tcp_new` is a no-argument allocator of a control block.
        let pcb = unsafe { tcp_new() };
        if pcb.is_null() {
            return Err(TcpError::PcbExhausted);
        }
        // SAFETY: the state is pinned; only plain fields are written, and the callbacks that may
        // write it are registered after its address is taken.
        let state = unsafe { Pin::get_unchecked_mut(inner.as_mut()) };
        state.pcb = pcb;
        let arg = (state as *mut TcpInner<RX>).cast::<c_void>();
        let ip = ip_addr_t {
            addr: u32::from_le_bytes(addr),
        };
        // SAFETY: `pcb` is valid, `arg` outlives the registration (the drop clears it first),
        // and `ip` lives across the call.
        let connect = unsafe {
            tcp_arg(pcb, arg);
            tcp_recv(pcb, Some(recv_thunk::<RX>));
            tcp_sent(pcb, Some(sent_thunk::<RX>));
            tcp_err(pcb, Some(err_thunk::<RX>));
            tcp_connect(pcb, &ip, port, Some(connected_thunk::<RX>))
        };
        if connect as core::ffi::c_int != err_enum_t_ERR_OK as core::ffi::c_int {
            // SAFETY: nothing is in flight; the block was just made. Callbacks cleared first.
            unsafe {
                tcp_arg(pcb, ptr::null_mut());
                tcp_recv(pcb, None);
                tcp_sent(pcb, None);
                tcp_err(pcb, None);
                tcp_abort(pcb);
            }
            return Err(TcpError::ConnectFailed(connect));
        }
        Ok(Self { inner })
    }

    fn state_mut(&mut self) -> &mut TcpInner<RX> {
        // SAFETY: only plain fields are written through it, none of which moves the state.
        unsafe { Pin::get_unchecked_mut(self.inner.as_mut()) }
    }

    /// Where the connection is.
    pub fn state(&self) -> TcpState {
        self.inner.state
    }

    /// How many received bytes are waiting to be read.
    pub fn readable(&self) -> usize {
        self.inner.held
    }

    /// How many bytes [`Self::send_some`] would queue now: none once the control block is gone,
    /// while the send buffer, the connection's queue or lwIP's pool of segments is full, and
    /// while a write lwIP refused for memory stands ([`Self::refusal_stands`]).
    pub fn write_room(&self) -> usize {
        let pcb = self.inner.pcb;
        if pcb.is_null() || self.refusal_stands() {
            return 0;
        }
        // SAFETY: `pcb` is the live control block of this connection.
        unsafe { wz_lwip_tcp_write_room(pcb) as usize }
    }

    /// Whether the last write lwIP refused for memory still stands: neither an acknowledgement of
    /// this connection's (which frees its segments) nor a tick of lwIP's TCP timer (in which
    /// another's may have) has come since, so a write tried now would be refused again. A writer
    /// that asks as fast as it can is thus let through once a tick at most, and never spins on
    /// lwIP's refusals.
    pub fn refusal_stands(&self) -> bool {
        let Some((acked, at_ms)) = self.inner.refused else {
            return false;
        };
        // SAFETY: reads the port's clock and a constant; no state.
        let (now_ms, tick_ms) = unsafe { (wz_lwip_now_ms(), wz_lwip_tcp_tmr_interval()) };
        acked == self.inner.acked && now_ms.wrapping_sub(at_ms) < tick_ms
    }

    /// How many writes lwIP has refused for memory over the connection's life.
    pub fn refusals(&self) -> u32 {
        self.inner.refusals
    }

    /// Tests: refuse the next `count` writes for memory before lwIP is asked, as lwIP refuses
    /// them while its pools are out, which a host port that takes them from the heap never is.
    #[cfg(test)]
    fn refuse_for_memory(&mut self, count: u32) {
        self.state_mut().refuse = count;
    }

    /// The MSS lwIP sends to the peer with (its `tcp_mss`): the one the handshake agreed, less
    /// the timestamp option where the connection carries one. `None` once the control block is
    /// gone (the connection failed or was shut down).
    pub fn mss(&self) -> Option<u16> {
        let pcb = self.inner.pcb;
        if pcb.is_null() {
            return None;
        }
        // SAFETY: `pcb` is the live control block of this connection.
        Some(unsafe { lwip_sys::wz_lwip_tcp_mss(pcb) })
    }

    /// The local port of the connection: the one the stack picked at the connect. Zero once the
    /// control block is gone (the connection failed or was shut down).
    pub fn local_port(&self) -> u16 {
        let pcb = self.inner.pcb;
        if pcb.is_null() {
            return 0;
        }
        // SAFETY: `pcb` is the live control block of this connection.
        unsafe { lwip_sys::wz_lwip_tcp_local_port(pcb) }
    }

    /// Queue as much of `bytes` as the connection takes now ([`Self::write_room`]), in order:
    /// how many, `0` when it takes none. A writer that keeps the rest and writes it later leaves
    /// the stream whole, as a stream that takes part of a write does.
    ///
    /// # Errors
    ///
    /// As [`Self::send_parts`], never [`TcpError::WouldBlock`]: a connection that takes nothing
    /// is `Ok(0)`, lwIP's refusal for want of memory (`ERR_MEM`, which queues nothing of the
    /// write) among it. No write is tried while such a refusal stands
    /// ([`Self::refusal_stands`]).
    pub fn send_some(&mut self, bytes: &[u8]) -> Result<usize, TcpError> {
        let room = self.write_room();
        let state = self.state_mut();
        match state.state {
            TcpState::Open | TcpState::PeerClosed => {}
            TcpState::Failed(err) => return Err(TcpError::Failed(err)),
            TcpState::Connecting => return Err(TcpError::NotOpen),
        }
        let pcb = state.pcb;
        if pcb.is_null() {
            return Err(TcpError::NotOpen);
        }
        let len = bytes.len().min(room).min(usize::from(u16::MAX));
        let (Some(part), Ok(len16)) = (bytes.get(..len), u16::try_from(len)) else {
            return Ok(0);
        };
        if len16 == 0 {
            return Ok(0);
        }
        #[cfg(test)]
        let refused_here = if state.refuse > 0 {
            state.refuse -= 1;
            true
        } else {
            false
        };
        #[cfg(not(test))]
        let refused_here = false;
        let err = if refused_here {
            err_enum_t_ERR_MEM as err_t
        } else {
            // SAFETY: `pcb` is live; the bytes are copied (`WRITE_COPY`).
            unsafe { tcp_write(pcb, part.as_ptr().cast(), len16, WRITE_COPY) }
        };
        if err as core::ffi::c_int == err_enum_t_ERR_MEM as core::ffi::c_int {
            // SAFETY: reads the port's clock; no state.
            let now_ms = unsafe { wz_lwip_now_ms() };
            state.refused = Some((state.acked, now_ms));
            state.refusals = state.refusals.wrapping_add(1);
            return Ok(0);
        }
        state.refused = None;
        if err as core::ffi::c_int != err_enum_t_ERR_OK as core::ffi::c_int {
            self.abort();
            return Err(TcpError::Write(err));
        }
        // SAFETY: `pcb` is live. A push that fails leaves the bytes queued for lwIP's timers.
        unsafe { tcp_output(pcb) };
        Ok(len)
    }

    /// Queue every part, in order, for sending, or none of them.
    ///
    /// # Errors
    ///
    /// [`TcpError::NotOpen`] unless the connection is [`TcpState::Open`] or
    /// [`TcpState::PeerClosed`] (a half-closed stream can still be written),
    /// [`TcpError::WouldBlock`] when the send buffer cannot take them all, and
    /// [`TcpError::Write`] when lwIP failed part-way and the connection was aborted.
    pub fn send_parts(&mut self, parts: &[&[u8]]) -> Result<(), TcpError> {
        let state = self.state_mut();
        match state.state {
            TcpState::Open | TcpState::PeerClosed => {}
            TcpState::Failed(err) => return Err(TcpError::Failed(err)),
            TcpState::Connecting => return Err(TcpError::NotOpen),
        }
        let pcb = state.pcb;
        if pcb.is_null() {
            return Err(TcpError::NotOpen);
        }
        let total: usize = parts.iter().map(|part| part.len()).sum();
        // SAFETY: `pcb` is the live control block of an open connection.
        let room = unsafe { wz_lwip_tcp_sndbuf(pcb) } as usize;
        if total > room {
            return Err(TcpError::WouldBlock);
        }
        for part in parts.iter().filter(|part| !part.is_empty()) {
            let Ok(len) = u16::try_from(part.len()) else {
                // A part lwIP's length cannot name: nothing of this call is yet written if it
                // is the first, and a stream frame never is this large.
                return Err(TcpError::WouldBlock);
            };
            // SAFETY: `pcb` is live; the bytes are copied (`WRITE_COPY`).
            let err = unsafe { tcp_write(pcb, part.as_ptr().cast(), len, WRITE_COPY) };
            if err as core::ffi::c_int != err_enum_t_ERR_OK as core::ffi::c_int {
                self.abort();
                return Err(TcpError::Write(err));
            }
        }
        // SAFETY: `pcb` is live.
        let err = unsafe { tcp_output(pcb) };
        if err as core::ffi::c_int != err_enum_t_ERR_OK as core::ffi::c_int {
            // The data is queued and lwIP sends it from its timers; only the push failed.
            return Ok(());
        }
        Ok(())
    }

    /// Read what is queued into `buf` without blocking: `Ok(Some(n))` for `n` bytes,
    /// `Ok(Some(0))` once the peer has closed and everything it sent has been read, `Ok(None)`
    /// when nothing is queued yet.
    ///
    /// Reading is what reopens the receive window ([module](self)).
    ///
    /// # Errors
    ///
    /// [`TcpError::Failed`] when the connection ended with an error, after what arrived before
    /// it has been read; [`TcpError::NotOpen`] while it is still connecting.
    pub fn try_read(&mut self, buf: &mut [u8]) -> Result<Option<usize>, TcpError> {
        let state = self.state_mut();
        if state.held == 0 {
            return match state.state {
                TcpState::Connecting => Err(TcpError::NotOpen),
                TcpState::Open => Ok(None),
                TcpState::PeerClosed => Ok(Some(0)),
                TcpState::Failed(err) => Err(TcpError::Failed(err)),
            };
        }
        let n = state.pop_into(buf);
        let pcb = state.pcb;
        if n > 0 && !pcb.is_null() {
            // SAFETY: `pcb` is live; the window reopens by the bytes taken out of the buffer.
            unsafe { tcp_recved(pcb, n as u16) };
        }
        Ok(Some(n))
    }

    /// End the connection in both directions. A close lwIP cannot make now (no memory for the
    /// FIN) aborts it instead, which the peer reads as a reset. Safe to call twice.
    pub fn shutdown(&mut self) {
        let state = self.state_mut();
        let pcb = state.pcb;
        if pcb.is_null() {
            return;
        }
        state.pcb = ptr::null_mut();
        if !matches!(state.state, TcpState::Failed(_)) {
            state.state = TcpState::PeerClosed;
        }
        // SAFETY: `pcb` is live; the callbacks are cleared before the close so none runs into
        // this state afterwards.
        unsafe {
            tcp_arg(pcb, ptr::null_mut());
            tcp_recv(pcb, None);
            tcp_sent(pcb, None);
            tcp_err(pcb, None);
            if tcp_close(pcb) as core::ffi::c_int != err_enum_t_ERR_OK as core::ffi::c_int {
                tcp_abort(pcb);
            }
        }
    }

    fn abort(&mut self) {
        let state = self.state_mut();
        let pcb = state.pcb;
        if pcb.is_null() {
            return;
        }
        state.pcb = ptr::null_mut();
        state.state = TcpState::Failed(-13);
        // SAFETY: `pcb` is live; callbacks cleared first, as in `shutdown`.
        unsafe {
            tcp_arg(pcb, ptr::null_mut());
            tcp_recv(pcb, None);
            tcp_sent(pcb, None);
            tcp_err(pcb, None);
            tcp_abort(pcb);
        }
    }
}

impl<const RX: usize> Drop for LwipTcpSocket<RX> {
    fn drop(&mut self) {
        self.shutdown();
    }
}

/// The accept side: a port the node listens on and the connections that arrive on it, each handed
/// out as an [`LwipTcpSocket`].
///
/// Declared by the image as a `static`, as the datagram listener of `wz-session-lwip` is:
///
/// ```text
/// static LISTENER: LwipTcpListener<4096, 2> = LwipTcpListener::new();
/// LISTENER.listen(7447)?;
/// // once per executor pass, after polling lwIP:
/// while let Some(connection) = LISTENER.accept() { /* hand it to a session */ }
/// ```
///
/// `Q` is how many connections may wait to be taken. A connection that arrives with no room for it
/// (the queue is full, the heap has no room for its state, or on `static-link-storage` every cell of
/// the pool is taken) is refused: lwIP
/// abandons it (its dialler reads a reset when it first sends), nothing is allocated instead, and
/// the refusal is counted ([`refused`](Self::refused)).
pub struct LwipTcpListener<const RX: usize, const Q: usize, const S: usize = 0> {
    /// Null until it listens.
    pcb: Cell<*mut tcp_pcb>,
    ready: UnsafeCell<heapless::Deque<LwipTcpSocket<RX>, Q>>,
    refused: Cell<u32>,
    /// Whether the port, and so each connection it accepts, is kept alive
    /// ([`set_keep_alive`](Self::set_keep_alive)).
    keep_alive: Cell<bool>,
    /// `static-link-storage`: the cells an accepted connection is made in.
    #[cfg(feature = "static-link-storage")]
    pool: Cell<Option<&'static TcpSocketPool<RX, S>>>,
}

// SAFETY: the profile's rule, as for every socket of this crate. The listener is touched by the one
// cooperative thread that drives lwIP, and by lwIP's accept callback, which runs on that thread
// inside a poll; the two never run at once. `Sync` is what a `static` needs of it.
unsafe impl<const RX: usize, const Q: usize, const S: usize> Sync for LwipTcpListener<RX, Q, S> {}

impl<const RX: usize, const Q: usize, const S: usize> Default for LwipTcpListener<RX, Q, S> {
    fn default() -> Self {
        Self::new()
    }
}

impl<const RX: usize, const Q: usize, const S: usize> LwipTcpListener<RX, Q, S> {
    /// A listener that listens on nothing yet, for a `static`.
    pub const fn new() -> Self {
        Self {
            pcb: Cell::new(ptr::null_mut()),
            ready: UnsafeCell::new(heapless::Deque::new()),
            refused: Cell::new(0),
            keep_alive: Cell::new(false),
            #[cfg(feature = "static-link-storage")]
            pool: Cell::new(None),
        }
    }

    /// Have lwIP keep the port and each connection it accepts alive (`SOF_KEEPALIVE`), or not:
    /// the port's control block hands the option to every connection it accepts, so a connection
    /// is kept alive from its handshake on. Taken now by a listener that listens and when it
    /// starts by one that does not yet; a listener is made without it.
    pub fn set_keep_alive(&self, on: bool) {
        self.keep_alive.set(on);
        let pcb = self.pcb.get();
        if !pcb.is_null() {
            // SAFETY: `pcb` is the live listening block.
            unsafe { wz_lwip_tcp_set_keepalive(pcb, core::ffi::c_int::from(on)) }
        }
    }

    /// Whether the port's control block keeps alive the connections it accepts; `false` until it
    /// listens.
    pub fn keeps_alive(&self) -> bool {
        let pcb = self.pcb.get();
        // SAFETY: `pcb` is the live listening block.
        !pcb.is_null() && unsafe { wz_lwip_tcp_keepalive(pcb) } != 0
    }

    /// Listen on `port` (0: the stack picks one, read back with
    /// [`local_port`](Self::local_port)), making each connection on the heap.
    ///
    /// # Errors
    ///
    /// [`TcpError::RxBelowWindow`], [`TcpError::AlreadyListening`], [`TcpError::PcbExhausted`] and
    /// [`TcpError::ListenFailed`].
    #[cfg(not(feature = "static-link-storage"))]
    pub fn listen(&'static self, port: u16) -> Result<(), TcpError> {
        self.start(port)
    }

    /// `static-link-storage`: `listen` with each connection made in a cell of
    /// `pool`.
    ///
    /// # Errors
    ///
    /// As `listen`.
    #[cfg(feature = "static-link-storage")]
    pub fn listen_in(
        &'static self,
        port: u16,
        pool: &'static TcpSocketPool<RX, S>,
    ) -> Result<(), TcpError> {
        // A refused call changes nothing: a listener already listening keeps the pool it has.
        if !self.pcb.get().is_null() {
            return Err(TcpError::AlreadyListening);
        }
        self.pool.set(Some(pool));
        self.start(port)
    }

    fn start(&'static self, port: u16) -> Result<(), TcpError> {
        LwipTcpSocket::<RX>::check_window()?;
        if !self.pcb.get().is_null() {
            return Err(TcpError::AlreadyListening);
        }
        // SAFETY: `tcp_new` is a no-argument allocator of a control block.
        let pcb = unsafe { tcp_new() };
        if pcb.is_null() {
            return Err(TcpError::PcbExhausted);
        }
        // SAFETY: `pcb` is valid. `tcp_listen_with_backlog` copies its options to the listening
        // block, which hands them on to each connection.
        unsafe { wz_lwip_tcp_set_keepalive(pcb, core::ffi::c_int::from(self.keep_alive.get())) };
        // SAFETY: `pcb` is valid; a null address is "any".
        let bound = unsafe { tcp_bind(pcb, ptr::null(), port) };
        if bound as core::ffi::c_int != err_enum_t_ERR_OK as core::ffi::c_int {
            // SAFETY: the block was just made and bound to nothing.
            unsafe { tcp_close(pcb) };
            return Err(TcpError::ListenFailed(bound));
        }
        let backlog = u8::try_from(Q).unwrap_or(u8::MAX);
        // SAFETY: on success `tcp_listen_with_backlog` frees `pcb` and returns the listening
        // block; on failure (null) `pcb` is still ours.
        let listening = unsafe { tcp_listen_with_backlog(pcb, backlog) };
        if listening.is_null() {
            // SAFETY: as above.
            unsafe { tcp_close(pcb) };
            return Err(TcpError::ListenFailed(err_enum_t_ERR_MEM as i8));
        }
        let arg = (self as *const Self).cast_mut().cast::<c_void>();
        // SAFETY: `self` is a `static`, so `arg` outlives every callback.
        unsafe {
            tcp_arg(listening, arg);
            tcp_accept(listening, Some(accept_thunk::<RX, Q, S>));
        }
        self.pcb.set(listening);
        Ok(())
    }

    /// The port the listener is bound to; zero until it listens.
    pub fn local_port(&self) -> u16 {
        let pcb = self.pcb.get();
        if pcb.is_null() {
            return 0;
        }
        // SAFETY: `pcb` is the live listening block; its local port sits where a connection's does.
        unsafe { lwip_sys::wz_lwip_tcp_local_port(pcb) }
    }

    /// The connection waiting to be taken, oldest first, or `None`. Poll lwIP first: a connection
    /// arrives as its handshake is processed.
    pub fn accept(&self) -> Option<LwipTcpSocket<RX>> {
        // SAFETY: single-threaded by the profile's rule (see `Sync`); no reference to the queue
        // outlives this call.
        unsafe { (*self.ready.get()).pop_front() }
    }

    /// How many connections wait to be taken.
    pub fn waiting(&self) -> usize {
        // SAFETY: as `accept`.
        unsafe { (*self.ready.get()).len() }
    }

    /// How many connections were refused for want of room, since it listened.
    pub fn refused(&self) -> u32 {
        self.refused.get()
    }

    /// A connection's state for an arrival: a heap box, or a cell of the pool; `None` when the
    /// heap or the pool has no room.
    fn make_inner(&self) -> Option<Pin<InnerBox<RX>>> {
        #[cfg(not(feature = "static-link-storage"))]
        {
            LwipTcpSocket::<RX>::try_boxed_inner()
        }
        #[cfg(feature = "static-link-storage")]
        {
            let pool = self.pool.get()?;
            // SAFETY: `init_in_place` writes every field the state is read through.
            let slot = unsafe { pool.0.claim_in_place(|at| TcpInner::init_in_place(at)) }?;
            // SAFETY: a slot's value stays in its cell of a `static` until the slot drops.
            Some(unsafe { Pin::new_unchecked(slot) })
        }
    }
}

unsafe extern "C" fn accept_thunk<const RX: usize, const Q: usize, const S: usize>(
    arg: *mut c_void,
    new: *mut tcp_pcb,
    err: err_t,
) -> err_t {
    // SAFETY: `arg` is the `&'static LwipTcpListener` handed to `tcp_arg`.
    let listener = unsafe { &*arg.cast::<LwipTcpListener<RX, Q, S>>() };
    if new.is_null() || err as core::ffi::c_int != err_enum_t_ERR_OK as core::ffi::c_int {
        return err_enum_t_ERR_VAL as err_t;
    }
    // SAFETY: single-threaded by the profile's rule; the borrow ends in this call.
    let ready = unsafe { &mut *listener.ready.get() };
    if ready.is_full() {
        listener
            .refused
            .set(listener.refused.get().saturating_add(1));
        // lwIP abandons the connection (the peer reads a reset); nothing was made for it.
        return err_enum_t_ERR_MEM as err_t;
    }
    let Some(inner) = listener.make_inner() else {
        listener
            .refused
            .set(listener.refused.get().saturating_add(1));
        return err_enum_t_ERR_MEM as err_t;
    };
    let socket = LwipTcpSocket::adopt(inner, new);
    // Cannot fail: the queue was checked not full.
    let _ = ready.push_back(socket);
    err_enum_t_ERR_OK as err_t
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lwip_test_link;
    use crate::test_bind::{tcp_connect, tcp_listen};
    use lwip_sys::{tcp_accept, tcp_bind, tcp_listen_with_backlog};

    /// 4096 is above the window of the host port (`TCP_WND` is four segments of 536).
    const RX: usize = 4096;

    /// A pool is what an image declares as a `static`: its cells are `Send`, so the pool is
    /// `Sync`, and a connection made in it gives its cell back when it drops.
    #[cfg(feature = "static-link-storage")]
    #[test]
    fn a_socket_pool_is_a_static_an_image_declares() {
        static POOL: TcpSocketPool<RX, 1> = TcpSocketPool::new();
        let (_gate, link) = lwip_test_link();
        echo_server(47_290);
        let socket = LwipTcpSocket::<RX>::connect_in(&link, [127, 0, 0, 1], 47_290, &POOL)
            .expect("a cell is free");
        assert_eq!(POOL.in_use(), 1);
        drop(socket);
        assert_eq!(POOL.in_use(), 0);
    }

    /// An echo server on `port`: whatever arrives is written back, and `bye` ends the
    /// connection from the server's side. Raw API, as a peer on the same stack.
    fn echo_server(port: u16) {
        unsafe extern "C" fn accept(_: *mut c_void, new: *mut tcp_pcb, _: err_t) -> err_t {
            // SAFETY: a freshly accepted control block.
            unsafe { tcp_recv(new, Some(echo)) };
            0
        }
        unsafe extern "C" fn echo(
            _: *mut c_void,
            pcb: *mut tcp_pcb,
            p: *mut pbuf,
            _: err_t,
        ) -> err_t {
            // SAFETY: lwIP's callback contract: `pcb` live, `p` a chain or null.
            unsafe {
                if p.is_null() {
                    tcp_close(pcb);
                    return 0;
                }
                let len = (*p).tot_len;
                // A chain is at most the window, 2144 bytes on the host port.
                let mut bytes = [0u8; 4096];
                pbuf_copy_partial(p, bytes.as_mut_ptr().cast(), len, 0);
                tcp_recved(pcb, len);
                pbuf_free(p);
                if &bytes[..usize::from(len)] == b"bye" {
                    tcp_close(pcb);
                    return 0;
                }
                tcp_write(pcb, bytes.as_ptr().cast(), len, WRITE_COPY);
                tcp_output(pcb);
            }
            0
        }
        // SAFETY: a listener for the life of the process, on the one thread that drives lwIP.
        unsafe {
            let pcb = tcp_new();
            assert_eq!(tcp_bind(pcb, ptr::null(), port), 0);
            let listener = tcp_listen_with_backlog(pcb, 2);
            assert!(!listener.is_null());
            tcp_accept(listener, Some(accept));
        }
    }

    fn pump(link: &LwipLink) {
        link.poll_loopback();
        link.check_timeouts();
    }

    #[track_caller]
    fn until(link: &LwipLink, mut done: impl FnMut() -> bool) {
        for _ in 0..4_000 {
            pump(link);
            if done() {
                return;
            }
        }
        panic!("lwIP was polled 4000 times and the condition did not come");
    }

    // One echo server per port, made once: a listener cannot be removed, and the tests run in
    // one process under the lwIP gate.
    fn server(port: u16) {
        use std::sync::Mutex;
        static MADE: Mutex<std::vec::Vec<u16>> = Mutex::new(std::vec::Vec::new());
        let mut made = MADE.lock().unwrap_or_else(|p| p.into_inner());
        if !made.contains(&port) {
            echo_server(port);
            made.push(port);
        }
    }

    #[test]
    fn a_connection_carries_a_frame_in_two_parts_and_reads_it_back() {
        let (_gate, link) = lwip_test_link();
        server(47_201);
        let mut socket = tcp_connect::<RX>(&link, [127, 0, 0, 1], 47_201).unwrap();
        assert_eq!(socket.state(), TcpState::Connecting);
        assert_eq!(socket.try_read(&mut [0; 8]), Err(TcpError::NotOpen));
        until(&link, || socket.state() == TcpState::Open);
        assert_eq!(socket.try_read(&mut [0; 8]), Ok(None), "nothing yet");

        socket.send_parts(&[b"he", b"llo"]).unwrap();
        until(&link, || socket.readable() == 5);
        let mut got = [0u8; 8];
        assert_eq!(socket.try_read(&mut got), Ok(Some(5)));
        assert_eq!(&got[..5], b"hello");
    }

    /// An open connection reads the MSS its handshake agreed: both ends are this stack, whose host
    /// port keeps lwIP's default of 536 bytes and sends no timestamps. Once it is shut down there
    /// is no control block to read one of. Turned red by an MSS read off the port's option and not
    /// the connection, or one read off a control block that is gone.
    #[test]
    fn an_open_connection_reads_the_mss_its_handshake_agreed() {
        let (_gate, link) = lwip_test_link();
        server(47_205);
        let mut socket = tcp_connect::<RX>(&link, [127, 0, 0, 1], 47_205).unwrap();
        until(&link, || socket.state() == TcpState::Open);
        assert_eq!(socket.mss(), Some(536));
        socket.shutdown();
        assert_eq!(socket.mss(), None, "no control block after the shutdown");
    }

    /// More bytes pass through than the buffer holds, so the ring wraps; and a read smaller than
    /// what is queued leaves the rest for the next.
    #[test]
    fn the_receive_buffer_wraps_and_a_short_read_leaves_the_rest() {
        let (_gate, link) = lwip_test_link();
        server(47_202);
        let mut socket = tcp_connect::<RX>(&link, [127, 0, 0, 1], 47_202).unwrap();
        until(&link, || socket.state() == TcpState::Open);

        // In lockstep: a chunk goes out and is read back before the next, so the echo server's
        // send buffer is never what limits the test, and every wait is bounded (`until`).
        let mut sent = 0usize;
        let mut read = std::vec::Vec::new();
        let total = 3 * RX;
        let mut chunk = [0u8; 700];
        while sent < total {
            let n = (total - sent).min(700);
            for (i, byte) in chunk[..n].iter_mut().enumerate() {
                *byte = ((sent + i) % 251) as u8;
            }
            socket.send_parts(&[&chunk[..n]]).unwrap();
            sent += n;
            let want = sent;
            let mut out = [0u8; 333];
            until(&link, || {
                match socket.try_read(&mut out) {
                    Ok(Some(n)) => read.extend_from_slice(&out[..n]),
                    Ok(None) => {}
                    Err(other) => panic!("{other:?}"),
                }
                read.len() >= want
            });
        }
        let expected: std::vec::Vec<u8> = (0..total).map(|i| (i % 251) as u8).collect();
        assert_eq!(
            read, expected,
            "every byte came back in order across the wrap"
        );
    }

    #[test]
    fn a_peer_that_closes_is_read_as_the_end_after_what_it_sent() {
        let (_gate, link) = lwip_test_link();
        server(47_203);
        let mut socket = tcp_connect::<RX>(&link, [127, 0, 0, 1], 47_203).unwrap();
        until(&link, || socket.state() == TcpState::Open);
        socket.send_parts(&[b"bye"]).unwrap();
        until(&link, || socket.state() == TcpState::PeerClosed);
        assert_eq!(
            socket.try_read(&mut [0; 8]),
            Ok(Some(0)),
            "the end, nothing before it"
        );
    }

    #[test]
    fn a_connect_to_a_port_nobody_listens_on_fails_with_the_error() {
        let (_gate, link) = lwip_test_link();
        let mut socket = tcp_connect::<RX>(&link, [127, 0, 0, 1], 47_299).unwrap();
        until(&link, || matches!(socket.state(), TcpState::Failed(_)));
        assert!(matches!(
            socket.try_read(&mut [0; 8]),
            Err(TcpError::Failed(_))
        ));
        assert!(matches!(
            socket.send_parts(&[b"x"]),
            Err(TcpError::Failed(_))
        ));
    }

    #[test]
    fn a_buffer_below_the_window_is_refused_before_anything_is_made() {
        let (_gate, link) = lwip_test_link();
        let refused = tcp_connect::<512>(&link, [127, 0, 0, 1], 47_201);
        assert!(matches!(
            refused,
            Err(TcpError::RxBelowWindow { rx: 512, window }) if window > 512
        ));
    }

    #[test]
    fn a_write_larger_than_the_send_buffer_writes_nothing() {
        let (_gate, link) = lwip_test_link();
        server(47_204);
        let mut socket = tcp_connect::<RX>(&link, [127, 0, 0, 1], 47_204).unwrap();
        until(&link, || socket.state() == TcpState::Open);
        let big = [7u8; 60_000];
        assert_eq!(
            socket.send_parts(&[&big[..30_000], &big[..30_000]]),
            Err(TcpError::WouldBlock)
        );
        // Nothing was queued, so the echo has nothing to say.
        for _ in 0..200 {
            pump(&link);
        }
        assert_eq!(socket.readable(), 0);
    }

    // `S` is room for every connection a test holds, so that with `static-link-storage` a
    // refusal is the queue's (`Q`) and never the pool's; without it `S` is unused.
    static LISTENER: LwipTcpListener<RX, 2, 2> = LwipTcpListener::new();
    static NARROW: LwipTcpListener<RX, 1, 2> = LwipTcpListener::new();
    static QUIET: LwipTcpListener<RX, 2, 2> = LwipTcpListener::new();
    static KEPT: LwipTcpListener<RX, 2, 2> = LwipTcpListener::new();

    /// A listener told to keep connections alive before it listens hands the option to the
    /// connection it accepts, through lwIP's own inheritance, and a connection made without it
    /// takes and drops it when told. Neither keeps alive unless told: a listener and a connection
    /// are made without it. Turned red by a `start` that drops the option the listener was told,
    /// a setter that writes nothing (`wz_lwip_tcp_set_keepalive`) or a reading of another bit.
    #[test]
    fn a_listener_hands_keep_alive_to_the_connections_it_accepts() {
        let (_gate, link) = lwip_test_link();
        assert!(
            !KEPT.keeps_alive(),
            "a listener that does not listen keeps nothing"
        );
        KEPT.set_keep_alive(true);
        tcp_listen(&KEPT, 47_450).unwrap();
        assert!(KEPT.keeps_alive(), "the port took it as it started");
        let client = tcp_connect::<RX>(&link, [127, 0, 0, 1], 47_450).unwrap();
        assert!(!client.keeps_alive(), "a connection is made without it");
        until(&link, || KEPT.waiting() == 1);
        let accepted = KEPT.accept().expect("the connection that arrived");
        assert!(accepted.keeps_alive(), "inherited from the port");
        client.set_keep_alive(true);
        assert!(client.keeps_alive());
        client.set_keep_alive(false);
        assert!(!client.keeps_alive());
        KEPT.set_keep_alive(false);
        assert!(!KEPT.keeps_alive(), "a listening port takes it now");
    }

    /// A write of the stream takes what the connection has room for and no more: against a peer
    /// that reads nothing the room runs out, a write then queues nothing and says so, and nothing
    /// of the connection fails. Once the peer reads, the room is back and a write takes bytes,
    /// and the peer reads every byte the writes said they took, in order. Turned red by a write
    /// that takes more than `write_room` says (lwIP refuses it whole) or one that aborts on a full
    /// buffer.
    #[test]
    fn a_write_takes_what_the_connection_has_room_for() {
        let (_gate, link) = lwip_test_link();
        tcp_listen(&QUIET, 47_430).unwrap();
        let mut client = tcp_connect::<RX>(&link, [127, 0, 0, 1], 47_430).unwrap();
        until(&link, || QUIET.waiting() == 1);
        let mut accepted = QUIET.accept().expect("the connection that arrived");
        until(&link, || client.state() == TcpState::Open);

        let chunk: std::vec::Vec<u8> = (0..4_096u32).map(|at| at as u8).collect();
        let mut sent = std::vec::Vec::new();
        for _ in 0..4_000 {
            let room = client.write_room();
            let taken = client
                .send_some(&chunk)
                .expect("a full buffer is no failure");
            assert!(taken <= room, "a write takes no more than the room");
            sent.extend_from_slice(&chunk[..taken]);
            if taken == 0 && room == 0 {
                break;
            }
            pump(&link);
        }
        assert!(
            !sent.is_empty(),
            "the connection took bytes before it filled"
        );
        assert_eq!(client.write_room(), 0, "the peer read nothing: no room");
        assert_eq!(
            client.send_some(&chunk),
            Ok(0),
            "and a write queues nothing"
        );
        assert_eq!(client.state(), TcpState::Open);

        let mut read = std::vec::Vec::new();
        let mut buf = [0u8; 1_024];
        until(&link, || {
            while let Ok(Some(n)) = accepted.try_read(&mut buf) {
                if n == 0 {
                    break;
                }
                read.extend_from_slice(&buf[..n]);
            }
            read.len() == sent.len()
        });
        assert_eq!(read, sent, "every byte the writes took, in order");
        until(&link, || client.write_room() > 0);
        assert!(client.send_some(b"after").expect("a write") > 0);
    }

    static REFUSING: LwipTcpListener<RX, 2, 2> = LwipTcpListener::new();

    /// Pumps lwIP until `done`, for at most `ms` of the port's clock: an acknowledgement lwIP
    /// delays waits for its timer, which a count of polls does not.
    #[track_caller]
    fn within(link: &LwipLink, ms: u32, mut done: impl FnMut() -> bool) {
        let from = link.now_ms();
        while link.now_ms().wrapping_sub(from) < ms {
            pump(link);
            if done() {
                return;
            }
        }
        panic!("the condition did not come in {ms} ms");
    }

    fn drain(accepted: &mut LwipTcpSocket<RX>, read: &mut std::vec::Vec<u8>) {
        let mut buf = [0u8; 1_024];
        while let Ok(Some(n)) = accepted.try_read(&mut buf) {
            if n == 0 {
                break;
            }
            read.extend_from_slice(&buf[..n]);
        }
    }

    /// A write lwIP refuses for memory is not tried again before an acknowledgement or a tick of
    /// lwIP's TCP timer could have freed some: a writer that asks as fast as it can while every
    /// write is refused is let through once a tick at most, and the room says no in between.
    /// Once the memory is back the writes go on to the end, every byte in order. A write is
    /// taken before any is refused (the control). Turned red by a `write_room` that answers the
    /// buffer's room while a refusal stands: every ask then tries lwIP again.
    #[test]
    fn a_write_refused_for_memory_is_tried_again_a_tick_later_at_most() {
        let (_gate, link) = lwip_test_link();
        tcp_listen(&REFUSING, 47_440).unwrap();
        let mut client = tcp_connect::<RX>(&link, [127, 0, 0, 1], 47_440).unwrap();
        until(&link, || REFUSING.waiting() == 1);
        let mut accepted = REFUSING.accept().expect("the connection that arrived");
        until(&link, || client.state() == TcpState::Open);

        let total: std::vec::Vec<u8> = (0..32_768u32).map(|at| (at % 251) as u8).collect();
        let mut read = std::vec::Vec::new();

        let full = client.write_room();
        let mut at = client.send_some(&total[..512]).expect("a write");
        assert_eq!(at, 512, "control: memory is not out, the write is taken");
        assert_eq!(client.refusals(), 0);
        assert!(!client.refusal_stands());
        // Read and acknowledged, so no acknowledgement lets a write through below.
        within(&link, 5_000, || {
            drain(&mut accepted, &mut read);
            client.write_room() == full
        });

        client.refuse_for_memory(u32::MAX);
        assert_eq!(client.send_some(&total[at..]), Ok(0), "memory is out");
        assert_eq!(client.refusals(), 1);
        assert!(client.refusal_stands());
        assert_eq!(client.write_room(), 0, "no room while the refusal stands");
        // SAFETY: reads a constant.
        let tick = unsafe { wz_lwip_tcp_tmr_interval() };
        let from = link.now_ms();
        let mut asks = 0u32;
        while link.now_ms().wrapping_sub(from) < 3 * tick {
            pump(&link);
            asks += 1;
            assert_eq!(client.send_some(&total[at..]), Ok(0), "memory is still out");
        }
        let tried = client.refusals() - 1;
        assert!(
            (2..=4).contains(&tried),
            "three ticks let {tried} of {asks} asks through to lwIP"
        );
        assert!(asks > tried);
        assert_eq!(client.state(), TcpState::Open, "a refusal fails nothing");

        client.refuse_for_memory(0);
        within(&link, 5_000, || client.write_room() > 0);
        within(&link, 10_000, || {
            if at < total.len() {
                at += client.send_some(&total[at..]).expect("a write");
            }
            drain(&mut accepted, &mut read);
            read.len() == total.len()
        });
        assert_eq!(read, total, "every byte, in order");
        assert!(!client.refusal_stands());
    }

    /// A connection that arrives is handed out as a socket that reads and writes like a dialled
    /// one, with the dialler's address as its peer; and the listener's second `listen` is refused.
    #[test]
    fn a_listener_hands_out_the_connection_that_arrived() {
        let (_gate, link) = lwip_test_link();
        tcp_listen(&LISTENER, 47_410).unwrap();
        assert_eq!(LISTENER.local_port(), 47_410);
        assert_eq!(
            tcp_listen(&LISTENER, 47_411),
            Err(TcpError::AlreadyListening)
        );
        assert!(LISTENER.accept().is_none(), "nothing has arrived");

        let mut client = tcp_connect::<RX>(&link, [127, 0, 0, 1], 47_410).unwrap();
        until(&link, || LISTENER.waiting() == 1);
        let mut accepted = LISTENER.accept().expect("the connection that arrived");
        assert!(LISTENER.accept().is_none());
        assert_eq!(accepted.state(), TcpState::Open);
        until(&link, || client.state() == TcpState::Open);
        assert_eq!(accepted.peer(), ([127, 0, 0, 1], client.local_port()));

        client.send_parts(&[b"ping"]).unwrap();
        until(&link, || accepted.readable() == 4);
        let mut got = [0u8; 8];
        assert_eq!(accepted.try_read(&mut got), Ok(Some(4)));
        assert_eq!(&got[..4], b"ping");
        accepted.send_parts(&[b"po", b"ng"]).unwrap();
        until(&link, || client.readable() == 4);
        assert_eq!(client.try_read(&mut got), Ok(Some(4)));
        assert_eq!(&got[..4], b"pong");
        assert_eq!(LISTENER.refused(), 0);
    }

    /// A connection that arrives when the queue is full is refused and counted: its dialler reads
    /// the reset, and the one that was waiting is still there.
    #[test]
    fn a_full_queue_refuses_the_next_connection_and_counts_it() {
        let (_gate, link) = lwip_test_link();
        tcp_listen(&NARROW, 47_420).unwrap();
        let first = tcp_connect::<RX>(&link, [127, 0, 0, 1], 47_420).unwrap();
        until(&link, || NARROW.waiting() == 1);
        let mut second = tcp_connect::<RX>(&link, [127, 0, 0, 1], 47_420).unwrap();
        until(&link, || NARROW.refused() == 1);
        // How soon the dialler learns of the refusal is lwIP's: it abandons a connection the accept
        // callback refuses, and the dialler reads the reset at once or when it first sends. So it
        // sends once if it finds itself established, and the property is that it ends failed.
        let mut sent = false;
        until(&link, || {
            if second.state() == TcpState::Open && !sent {
                sent = true;
                let _ = second.send_parts(&[b"x"]);
            }
            matches!(second.state(), TcpState::Failed(_))
        });
        assert_eq!(NARROW.refused(), 1);
        assert_eq!(NARROW.waiting(), 1, "the first connection still waits");
        assert!(matches!(
            second.try_read(&mut [0; 4]),
            Err(TcpError::Failed(_))
        ));
        drop(first);
    }
}
