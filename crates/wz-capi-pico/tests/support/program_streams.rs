// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The streams of the simulated world (`program_world.rs`): the program's transport
//! (`zext_transport_*`) of each session the world opens, carrying the bytes of one session's link
//! to the other end's in the call that sends them, as a program with a stack of its own runs its
//! links. No socket is opened.
//!
//! A session listens on a locator of the streams ([`Streams::LOCATOR`], or one [`Streams::at`]
//! names) and others dial it; a dial is accepted at once, the listener told of the stream in the
//! dialler's open, and a dial of a locator no session listens on is refused, as a host refuses a
//! connection to a port nobody listens on. The bytes a send carries are the
//! other end's to read at its next step, so nothing moves but in the world's turns. The library is
//! never called with the table's lock held, since a call may call the program back.
#![allow(dead_code)]

use std::cell::Cell;
use std::ffi::{c_char, c_void, CStr, CString};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};

use wz_capi_pico::app_transport::{
    zext_config_set_transport, zext_link_kind_t, zext_link_result_t, zext_link_t,
    zext_loaned_transport_t, zext_owned_transport_t, zext_transport_accepted, zext_transport_drop,
    zext_transport_event, zext_transport_loan, zext_transport_move, zext_transport_new,
    zext_transport_received, zext_transport_storage_t, zext_transport_t, ZEXT_LINK_CLOSED,
    ZEXT_LINK_EVENT_CLOSED, ZEXT_LINK_EVENT_WRITABLE, ZEXT_LINK_OK, ZEXT_LINK_STREAM_DIAL,
    ZEXT_LINK_STREAM_LISTEN, ZEXT_LINK_WOULD_BLOCK,
};
use wz_capi_pico::result::ZEXT_ERR_LINK_FULL;
use wz_capi_pico::{
    z_config_loan_mut, z_owned_config_t, zp_config_insert, Z_CONFIG_CONNECT_KEY,
    Z_CONFIG_LISTEN_KEY, Z_OK,
};

use crate::world::{Node, World};

std::thread_local! {
    /// Whether the thread is in a call of the streams into the session at the other end of a
    /// stream, handing it what its peer sent.
    static DELIVERING: Cell<bool> = const { Cell::new(false) };
}

/// Whether the calling thread is handing a session what its peer sent, inside the peer's send:
/// the receiving session's work, which a test that counts what one session costs leaves out.
pub(crate) fn delivering() -> bool {
    DELIVERING.with(Cell::get)
}

/// One end of a stream: the transport it is a link of, by its index, and the link.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct End {
    transport: usize,
    link: zext_link_t,
}

/// What a transport's program was handed on one of its links, in the order it was handed
/// ([`Streams::record_next`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Handed {
    /// The bytes a send of the link carried to the other end.
    Bytes(Vec<u8>),
    /// The link's close.
    Closed,
}

#[derive(Default)]
struct Carried {
    /// The program's own reference to each transport, by index, at a place of its own.
    owned: Vec<usize>,
    /// Each listener, by the locator it listens on.
    listeners: Vec<(CString, End)>,
    /// The two ends of each stream.
    streams: Vec<[End; 2]>,
    /// The listener's end of each stream the test dialled itself ([`Streams::dial_bare`]).
    bare: Vec<End>,
    /// Streams accepted, which names each one's remote end.
    accepted: u8,
    /// The transports [`Streams::cut`] cut off, whose dials no listener takes.
    cut_off: Vec<usize>,
    /// Whether the transport the next open is carried by records what its program is handed.
    record_next: bool,
    /// The transport that records what its program is handed, by index.
    recorded: Option<usize>,
    /// What the recorded transport's program was handed, by link, in order.
    handed: Vec<(zext_link_t, Handed)>,
    /// What runs before each send of the recorded transport ([`Streams::before_each_send`]).
    before_send: Option<BeforeSend>,
}

/// What a test runs inside a send of a transport, handed the send's bytes.
type BeforeSend = Box<dyn FnMut(&[u8]) + Send>;

impl Carried {
    /// Note that the program of `end`'s transport was handed `what` on its link, where that
    /// transport records.
    fn note(&mut self, end: End, what: Handed) {
        if self.recorded == Some(end.transport) {
            self.handed.push((end.link, what));
        }
    }

    fn peer_of(&self, end: End) -> Option<End> {
        self.streams.iter().find_map(|[one, other]| {
            if *one == end {
                Some(*other)
            } else if *other == end {
                Some(*one)
            } else {
                None
            }
        })
    }
}

/// The streams between the sessions of a world.
pub(crate) struct Streams {
    carried: Mutex<Carried>,
}

/// What a transport's calls are made with: the streams, which the test holds, and the transport's
/// index. A call that comes once the test let the streams go is refused.
struct Side {
    streams: Weak<Streams>,
    transport: usize,
}

impl Streams {
    /// The locator the listening session listens on and every other session dials: synthetic.
    #[cfg(feature = "link-tcp")]
    pub(crate) const LOCATOR: &'static CStr = c"tcp/192.0.2.1:7447";

    /// A locator of the streams at `port`, for a world whose sessions listen on more than one.
    #[cfg(feature = "link-tcp")]
    pub(crate) fn at(port: u16) -> CString {
        CString::new(format!("tcp/192.0.2.1:{port}")).expect("a locator")
    }

    pub(crate) fn new() -> Arc<Self> {
        Arc::new(Self {
            carried: Mutex::new(Carried::default()),
        })
    }

    /// The table, as it stands after a panic elsewhere.
    fn carried(&self) -> MutexGuard<'_, Carried> {
        self.carried.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Give `config` a transport of its own over the streams.
    ///
    /// # Safety
    /// `config` is an owned config.
    pub(crate) unsafe fn carry(self: &Arc<Self>, config: &mut z_owned_config_t) {
        let index = {
            let mut carried = self.carried();
            let index = carried.owned.len();
            if core::mem::take(&mut carried.record_next) {
                carried.recorded = Some(index);
            }
            index
        };
        let side = Box::new(Side {
            streams: Arc::downgrade(self),
            transport: index,
        });
        let calls = zext_transport_t {
            struct_size: core::mem::size_of::<zext_transport_t>(),
            context: Box::into_raw(side).cast(),
            open: Some(opened),
            send: Some(sent),
            close: Some(closed),
            drained: Some(drained),
            drop: Some(dropped),
            datagram_facts: 0,
            reserved: 0,
        };
        // SAFETY: a zeroed owned transport is the gravestone, which the door overwrites; the
        // calls are copied; `config` is the caller's.
        unsafe {
            let owned: *mut zext_owned_transport_t = Box::into_raw(Box::new(core::mem::zeroed()));
            assert_eq!(
                zext_transport_new(
                    owned,
                    Box::leak(Box::new(zext_transport_storage_t::new())),
                    &calls
                ),
                Z_OK
            );
            self.carried().owned.push(owned as usize);
            assert_eq!(
                zext_config_set_transport(z_config_loan_mut(config), zext_transport_loan(owned)),
                Z_OK
            );
        }
    }

    /// Have the transport that carries the next session opened over these streams record what its
    /// program is handed on each of its links, the bytes of each send and each close, in order
    /// ([`Self::handed`]).
    pub(crate) fn record_next(&self) {
        self.carried().record_next = true;
    }

    /// Run `act` inside each send of the recorded transport ([`Self::record_next`]), before its
    /// bytes are carried: what another thread of the program does while the session sends.
    pub(crate) fn before_each_send(&self, act: impl FnMut(&[u8]) + Send + 'static) {
        self.carried().before_send = Some(Box::new(act));
    }

    /// What the program of the recorded transport ([`Self::record_next`]) was handed so far, by
    /// link, in order.
    pub(crate) fn handed(&self) -> Vec<(zext_link_t, Handed)> {
        self.carried().handed.clone()
    }

    /// Open a session of `world` from `config` that listens on [`Self::LOCATOR`] over these
    /// streams: the end every other session of the world dials.
    ///
    /// # Safety
    /// `config` is an owned config, which the open consumes.
    #[cfg(feature = "link-tcp")]
    pub(crate) unsafe fn open_listening(
        self: &Arc<Self>,
        world: &World,
        config: &mut z_owned_config_t,
    ) -> Node {
        // SAFETY: as the caller promises.
        unsafe { self.open_on(world, config, Z_CONFIG_LISTEN_KEY) }.expect("the listener opens")
    }

    /// Open a session of `world` from `config` that dials [`Self::LOCATOR`] over these
    /// streams. The listener takes the dial in the call, so the open needs no listener to come up
    /// first and is never retried.
    ///
    /// # Safety
    /// `config` is an owned config, which the open consumes.
    #[cfg(feature = "link-tcp")]
    pub(crate) unsafe fn open_dialling(
        self: &Arc<Self>,
        world: &World,
        config: &mut z_owned_config_t,
    ) -> Node {
        // SAFETY: as the caller promises.
        unsafe { self.open_on(world, config, Z_CONFIG_CONNECT_KEY) }.expect("the dialler opens")
    }

    /// Open a session of `world` from `config` with [`Self::LOCATOR`] under `key`, carried
    /// by a transport of these streams.
    ///
    /// # Safety
    /// `config` is an owned config, which the open consumes.
    #[cfg(feature = "link-tcp")]
    unsafe fn open_on(
        self: &Arc<Self>,
        world: &World,
        config: &mut z_owned_config_t,
        key: u8,
    ) -> Result<Node, wz_capi_pico::ZResult> {
        // SAFETY: as the caller promises.
        unsafe { self.open_with(world, config, &[(key, Self::LOCATOR)]) }
    }

    /// Open a session of `world` from `config` with each locator under its key
    /// (`Z_CONFIG_LISTEN_KEY` or `Z_CONFIG_CONNECT_KEY`), carried by a transport of these
    /// streams: what `z_open` answered when it refused.
    ///
    /// # Safety
    /// `config` is an owned config, which the open consumes.
    pub(crate) unsafe fn open_with(
        self: &Arc<Self>,
        world: &World,
        config: &mut z_owned_config_t,
        endpoints: &[(u8, &CStr)],
    ) -> Result<Node, wz_capi_pico::ZResult> {
        // SAFETY: as the caller promises; each locator is a C string of the caller's.
        unsafe {
            for (key, locator) in endpoints {
                assert_eq!(
                    zp_config_insert(z_config_loan_mut(config), *key, locator.as_ptr()),
                    Z_OK
                );
            }
            self.carry(config);
            world.open(config)
        }
    }

    /// The loan of transport `index`.
    fn loan(&self, index: usize) -> *const zext_loaned_transport_t {
        let owned = self.carried().owned[index] as *const zext_owned_transport_t;
        // SAFETY: a transport the streams made and hold until they are let go of.
        unsafe { zext_transport_loan(owned) }
    }

    /// The listener on `locator` takes a stream for `dial`, which is up at once.
    #[cfg(feature = "link-tcp")]
    fn dial(&self, dial: End, locator: &CStr) -> zext_link_result_t {
        let listener = {
            let carried = self.carried();
            if carried.cut_off.contains(&dial.transport) {
                return ZEXT_LINK_CLOSED;
            }
            let Some(listener) = carried
                .listeners
                .iter()
                .find_map(|(at, end)| (at.as_c_str() == locator).then_some(*end))
            else {
                return ZEXT_LINK_CLOSED;
            };
            listener
        };
        let Some(accepted) = self.accepted_by(listener) else {
            return ZEXT_LINK_CLOSED;
        };
        self.carried().streams.push([dial, accepted]);
        ZEXT_LINK_OK
    }

    /// The listener `listener` is told of a stream dialled to it: its end of the stream, `None`
    /// where it refuses.
    #[cfg(feature = "link-tcp")]
    fn accepted_by(&self, listener: End) -> Option<End> {
        let accepted = {
            let mut carried = self.carried();
            carried.accepted += 1;
            carried.accepted
        };
        let remote = CString::new(format!("tcp/192.0.2.{}:7447", 10 + u16::from(accepted)))
            .expect("a locator");
        let mut link: zext_link_t = 0;
        // SAFETY: a loan of the listening transport, a C string and a local out-parameter.
        let taken = unsafe {
            zext_transport_accepted(
                self.loan(listener.transport),
                listener.link,
                remote.as_ptr(),
                &mut link,
            )
        };
        (taken == Z_OK).then_some(End {
            transport: listener.transport,
            link,
        })
    }

    /// Dial the session that listens on [`Self::LOCATOR`] as a peer that is no session and send it
    /// `bytes`: the listener's link of the stream. What the listener sends on it is taken and goes
    /// to nobody, so it is read in [`Self::handed`], as is the listener's close.
    #[cfg(feature = "link-tcp")]
    pub(crate) fn dial_bare(&self, bytes: &[u8]) -> zext_link_t {
        let listener = {
            let carried = self.carried();
            let at = carried
                .listeners
                .iter()
                .find(|(at, _)| at.as_c_str() == Self::LOCATOR);
            at.map(|(_, end)| *end).expect("a session listens")
        };
        let end = self.accepted_by(listener).expect("the listener takes it");
        self.carried().bare.push(end);
        // SAFETY: a loan of a transport of the streams, and bytes valid for the call.
        let taken = unsafe {
            zext_transport_received(
                self.loan(end.transport),
                end.link,
                bytes.as_ptr(),
                bytes.len(),
                core::ptr::null(),
            )
        };
        assert_eq!(taken, Z_OK, "the listener's link takes the bytes");
        end.link
    }

    /// Carry `bytes` from `from` to the other end of its stream: what the send answers.
    fn send(&self, from: End, bytes: &[u8]) -> zext_link_result_t {
        let before = {
            let mut carried = self.carried();
            let recorded = carried.recorded == Some(from.transport);
            recorded.then(|| carried.before_send.take()).flatten()
        };
        if let Some(mut act) = before {
            act(bytes);
            self.carried().before_send = Some(act);
        }
        {
            let mut carried = self.carried();
            if carried.bare.contains(&from) {
                carried.note(from, Handed::Bytes(bytes.to_vec()));
                return ZEXT_LINK_OK;
            }
        }
        let Some(to) = self.carried().peer_of(from) else {
            return ZEXT_LINK_CLOSED;
        };
        let loan = self.loan(to.transport);
        DELIVERING.with(|delivering| delivering.set(true));
        // SAFETY: a loan of a transport of the streams, and bytes valid for the call.
        let taken = unsafe {
            zext_transport_received(
                loan,
                to.link,
                bytes.as_ptr(),
                bytes.len(),
                core::ptr::null(),
            )
        };
        DELIVERING.with(|delivering| delivering.set(false));
        match taken {
            Z_OK => {
                self.carried().note(from, Handed::Bytes(bytes.to_vec()));
                ZEXT_LINK_OK
            }
            // Nothing was taken: the sender waits until the other end is read down (`drained`).
            ZEXT_ERR_LINK_FULL => ZEXT_LINK_WOULD_BLOCK,
            _ => ZEXT_LINK_CLOSED,
        }
    }

    /// The link `end` is closed: its stream ends, and the other end is told.
    fn close_end(&self, end: End) {
        let peer = {
            let mut carried = self.carried();
            carried.note(end, Handed::Closed);
            carried.listeners.retain(|(_, listener)| *listener != end);
            let peer = carried.peer_of(end);
            carried.streams.retain(|stream| !stream.contains(&end));
            peer
        };
        if let Some(peer) = peer {
            // SAFETY: a loan of a transport of the streams; a link it no longer holds is refused.
            let _ = unsafe {
                zext_transport_event(self.loan(peer.transport), peer.link, ZEXT_LINK_EVENT_CLOSED)
            };
        }
    }

    /// Every stream ends at once, nothing said on any, both ends told; and each dialling end is cut
    /// off for good, its dials taken by no listener: a pulled cable, as a relay that shuts both its
    /// sockets and accepts no more. A session that dials later, on a transport of its own, is
    /// taken as before.
    pub(crate) fn cut(&self) {
        {
            let mut carried = self.carried();
            let dialling: Vec<usize> = carried
                .streams
                .iter()
                .map(|[dial, _]| dial.transport)
                .collect();
            carried.cut_off.extend(dialling);
        }
        self.lose();
    }

    /// Every stream ends at once, nothing said on any, both ends told, as [`Self::cut`] does, and
    /// each listener takes the next dial: a link that was lost and is dialled again.
    pub(crate) fn lose(&self) {
        let streams = core::mem::take(&mut self.carried().streams);
        for end in streams.iter().flatten() {
            // SAFETY: a loan of a transport of the streams; a link it no longer holds is refused.
            let _ = unsafe {
                zext_transport_event(self.loan(end.transport), end.link, ZEXT_LINK_EVENT_CLOSED)
            };
        }
    }

    /// The link `end`, which refused bytes for being full, was read down: its sender may write.
    fn drain(&self, end: End) {
        let peer = self.carried().peer_of(end);
        if let Some(sender) = peer {
            // SAFETY: a loan of a transport of the streams; a link it no longer holds is refused.
            let _ = unsafe {
                zext_transport_event(
                    self.loan(sender.transport),
                    sender.link,
                    ZEXT_LINK_EVENT_WRITABLE,
                )
            };
        }
    }
}

impl Drop for Streams {
    /// The program's reference to each transport goes; a session still open holds its own.
    fn drop(&mut self) {
        let owned = core::mem::take(&mut self.carried().owned);
        for owned in owned {
            let owned = owned as *mut zext_owned_transport_t;
            // SAFETY: a transport the streams made, let go of once.
            unsafe {
                zext_transport_drop(zext_transport_move(owned));
                drop(Box::from_raw(owned));
            }
        }
    }
}

/// The streams and the end a transport's call is made for, `None` once the test let them go.
///
/// # Safety
/// `context` is a `Side` the streams made, standing until the transport's `drop`.
unsafe fn side_of(context: *mut c_void, link: zext_link_t) -> Option<(Arc<Streams>, End)> {
    // SAFETY: as the caller promises.
    let side = unsafe { &*context.cast::<Side>() };
    let streams = side.streams.upgrade()?;
    Some((
        streams,
        End {
            transport: side.transport,
            link,
        },
    ))
}

#[cfg(feature = "link-tcp")]
unsafe extern "C" fn opened(
    context: *mut c_void,
    link: zext_link_t,
    kind: zext_link_kind_t,
    locator: *const c_char,
) -> zext_link_result_t {
    // SAFETY: the transport's context.
    let Some((streams, end)) = (unsafe { side_of(context, link) }) else {
        return ZEXT_LINK_CLOSED;
    };
    // SAFETY: a C string valid for the call.
    let locator = unsafe { CStr::from_ptr(locator) };
    match kind {
        ZEXT_LINK_STREAM_LISTEN => {
            let mut carried = streams.carried();
            if carried
                .listeners
                .iter()
                .any(|(at, _)| at.as_c_str() == locator)
            {
                // The locator is another session's: a second bind of a port is refused.
                return ZEXT_LINK_CLOSED;
            }
            carried.listeners.push((locator.to_owned(), end));
            ZEXT_LINK_OK
        }
        ZEXT_LINK_STREAM_DIAL => streams.dial(end, locator),
        _ => ZEXT_LINK_CLOSED,
    }
}

unsafe extern "C" fn sent(
    context: *mut c_void,
    link: zext_link_t,
    data: *const u8,
    len: usize,
    written: *mut usize,
) -> zext_link_result_t {
    // SAFETY: the transport's context.
    let Some((streams, from)) = (unsafe { side_of(context, link) }) else {
        return ZEXT_LINK_CLOSED;
    };
    let bytes = if len == 0 {
        &[][..]
    } else {
        // SAFETY: `len` bytes at `data`, valid for the call.
        unsafe { core::slice::from_raw_parts(data, len) }
    };
    let answer = streams.send(from, bytes);
    if answer == ZEXT_LINK_OK {
        // SAFETY: the session's out-parameter for the call.
        unsafe { *written = len };
    }
    answer
}

unsafe extern "C" fn closed(context: *mut c_void, link: zext_link_t) {
    // SAFETY: the transport's context.
    if let Some((streams, end)) = unsafe { side_of(context, link) } {
        streams.close_end(end);
    }
}

unsafe extern "C" fn drained(context: *mut c_void, link: zext_link_t) {
    // SAFETY: the transport's context.
    if let Some((streams, end)) = unsafe { side_of(context, link) } {
        streams.drain(end);
    }
}

unsafe extern "C" fn dropped(context: *mut c_void) {
    // SAFETY: the context the streams made with `Box::into_raw`, let go of once, by the
    // transport's last reference.
    drop(unsafe { Box::from_raw(context.cast::<Side>()) });
}
