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
//! connection to a port nobody listens on, but where a test states another answer
//! ([`Streams::answer_dials`]). The bytes a send carries are the
//! other end's to read at its next step, so nothing moves but in the world's turns. The library is
//! never called with the table's lock held, since a call may call the program back.
//!
//! A locator of datagrams (`udp/`) joins two sessions as well, each send one datagram, handed the
//! other end whole beside the address it came from. A group's locator joins every session that
//! names it: a send is one datagram, handed each other member whole beside the sender's address.
#![allow(dead_code)]

use std::cell::Cell;
use std::collections::VecDeque;
use std::ffi::{c_char, c_void, CStr, CString};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};

use wz_capi_pico::app_transport::{
    zext_config_set_transport, zext_datagram_meta_t, zext_link_kind_t, zext_link_result_t,
    zext_link_t, zext_loaned_transport_t, zext_owned_transport_t, zext_transport_accepted,
    zext_transport_closed, zext_transport_drop, zext_transport_event, zext_transport_loan,
    zext_transport_move, zext_transport_new_in, zext_transport_received,
    zext_transport_storage_size, zext_transport_t, ZEXT_LINK_CLOSED, ZEXT_LINK_DATAGRAM,
    ZEXT_LINK_DATAGRAM_LISTEN, ZEXT_LINK_EVENT_CONNECTED, ZEXT_LINK_EVENT_WRITABLE,
    ZEXT_LINK_GROUP, ZEXT_LINK_OK, ZEXT_LINK_STREAM_DIAL, ZEXT_LINK_STREAM_LISTEN,
    ZEXT_LINK_WOULD_BLOCK,
};
use wz_capi_pico::result::ZEXT_ERR_LINK_FULL;
use wz_capi_pico::{
    z_config_loan_mut, z_owned_config_t, zp_config_insert, Z_CONFIG_CONNECT_KEY,
    Z_CONFIG_LISTEN_KEY, Z_OK,
};
use wz_host_test_support::program_storage::ProgramStorage;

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

/// How a locator of datagrams begins.
const DATAGRAMS: &[u8] = b"udp/";

/// The address of `locator`: what stands before its config part.
fn address(locator: &CStr) -> &[u8] {
    let bytes = locator.to_bytes();
    let end = bytes.iter().position(|byte| *byte == b'#');
    &bytes[..end.unwrap_or(bytes.len())]
}

std::thread_local! {
    /// Whether the thread is in a send of the streams, as they carry what a session sent.
    static CARRYING: Cell<bool> = const { Cell::new(false) };
}

/// Whether the calling thread is carrying what a session sent, the delivery to its peer
/// ([`delivering`]) among it: the program's work inside the session's call, which a test that counts
/// what the call costs leaves out.
pub(crate) fn carrying() -> bool {
    CARRYING.with(Cell::get)
}

/// A send of the streams under way on this thread, until it is dropped.
struct Carrying;

impl Carrying {
    fn enter() -> Self {
        CARRYING.with(|carrying| carrying.set(true));
        Self
    }
}

impl Drop for Carrying {
    fn drop(&mut self) {
        CARRYING.with(|carrying| carrying.set(false));
    }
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

/// How the network answers the dials one session makes of one locator
/// ([`Streams::answer_dials`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Answers {
    /// The listener takes the dial in the call, and a locator no session listens on refuses it.
    AtOnce,
    /// The dial stays under way until the answer is stated anew, as a host's connect whose answer
    /// is late.
    Late,
    /// No listener takes the dial: a port nobody listens on, though a session does.
    Refused,
    /// The connection is made and ended at the dialler's first write, with nothing sent back, and
    /// the listener is told of none: a relay in front of a node that does not listen yet.
    EndedUnanswered,
    /// The listener takes the dial, and both ends are ended once its first write was carried
    /// back: a node that answers a dial and closes the link before the dialler's `OpenSyn`.
    EndedAfterAnswer,
    /// The test takes the dial, as a peer that is no session: what the dialler sends is read in
    /// [`Streams::handed`] and answered with [`Streams::send_bare`].
    Bare,
}

/// A dial a session made, where it crossed the network ([`Streams::dials`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Dialled {
    /// Whether the connection was made; a dial refused, or still under way, was not.
    pub(crate) made: bool,
    /// The bytes it carried from the dialler.
    pub(crate) out: usize,
    /// The bytes it carried back to the dialler.
    pub(crate) back: usize,
}

/// A dial, by the dialler's end and the locator it named.
struct Dial {
    end: End,
    at: CString,
    read: Dialled,
}

#[derive(Default)]
struct Carried {
    /// The program's own reference to each transport, by index, at a place of its own.
    owned: Vec<usize>,
    /// Each listener, by the locator it listens on.
    listeners: Vec<(CString, End)>,
    /// The two ends of each stream.
    streams: Vec<[End; 2]>,
    /// Each member of each group, by the group's address, with the address it sends from.
    members: Vec<(Vec<u8>, End, CString)>,
    /// Whether the program refuses each group a session asks it for ([`Streams::refuse_groups`]).
    groups_refused: bool,
    /// The session's end of each stream whose other end the test holds: one it dialled itself
    /// ([`Streams::dial_bare`]), or a dial it took ([`Answers::Bare`]).
    bare: Vec<End>,
    /// Streams accepted, which names each one's remote end.
    accepted: u8,
    /// The transports [`Streams::cut`] cut off, whose dials no listener takes.
    cut_off: Vec<usize>,
    /// Every dial made, in order.
    dials: Vec<Dial>,
    /// How the dials a transport makes of a locator are answered, where the test stated it.
    answers: Vec<(usize, CString, Answers)>,
    /// The dials under way ([`Answers::Late`]), by the dialler's end.
    late: Vec<(End, CString)>,
    /// The dialler's end of each connection ended at its first write
    /// ([`Answers::EndedUnanswered`]).
    unanswered: Vec<End>,
    /// The listener's end of each stream ended after its first write
    /// ([`Answers::EndedAfterAnswer`]).
    ended_after_answer: Vec<End>,
    /// The address each end of a datagram pair sends from, which the other end is handed beside
    /// each datagram.
    sources: Vec<(End, CString)>,
    /// Whether the transport the next open is carried by records what its program is handed.
    record_next: bool,
    /// The transports that record what their programs are handed, by index.
    recorded: Vec<usize>,
    /// What the recorded transports' programs were handed, by link, in order.
    handed: Vec<(End, Handed)>,
    /// What runs before each send of a recorded transport ([`Streams::before_each_send`]).
    before_send: Option<BeforeSend>,
    /// How many sends the sessions made.
    sends: usize,
    /// How many of them the other end had no room for.
    refused_for_room: usize,
    /// How many sends more the links and groups of a transport take ([`Streams::give_room`]), by its index;
    /// one not here takes every send.
    room: Vec<(usize, usize)>,
    /// The links nothing is taken on ([`Streams::stop_reading`]), each by the index of the transport
    /// that sends on it and of the one that does not read it.
    stopped: Vec<(usize, usize)>,
    /// What is on its way to each end, in the order it was sent, where the test holds the network
    /// ([`Streams::hold`]); `None` where each send arrives in its call.
    under_way: Option<Vec<(End, Arrival)>>,
    /// The most bytes the program's stack at an end keeps for its session
    /// ([`Streams::keep_refused`]); 0 where a refusal is the sender's to hear at once.
    stack_bytes: usize,
    /// The stack at each end that kept something.
    stacks: Vec<(End, Stack)>,
    /// How many datagrams of a group a member had no room for ([`Streams::lost_in_groups`]).
    lost_in_groups: usize,
}

/// What the program's stack at an end holds for its session, as a host's socket holds what a
/// program has not read ([`Streams::keep_refused`]).
#[derive(Default)]
struct Stack {
    kept: VecDeque<Arrival>,
    /// A thread hands the session the oldest of it now.
    handing: bool,
    /// The session was read down since that thread took the oldest up.
    again: bool,
}

/// What reaches an end of a stream.
#[derive(Clone)]
enum Arrival {
    /// Bytes, and the address they come from on a datagram pair.
    Bytes(Vec<u8>, Option<CString>),
    /// The other end closed.
    Closed,
}

/// What a test runs inside a send of a transport, handed the send's bytes.
type BeforeSend = Box<dyn FnMut(&[u8]) + Send>;

impl Carried {
    /// The stack at `end` that kept something.
    fn stack_of(&mut self, end: End) -> Option<&mut Stack> {
        self.stacks
            .iter_mut()
            .find_map(|(of, stack)| (*of == end).then_some(stack))
    }

    /// The bytes the stack at `end` keeps.
    fn kept_at(&mut self, end: End) -> usize {
        let kept = self.stack_of(end).map(|stack| stack.kept.iter());
        let sizes = kept.into_iter().flatten().map(|what| match what {
            Arrival::Bytes(bytes, _) => bytes.len(),
            Arrival::Closed => 0,
        });
        sizes.sum()
    }

    /// Whether the stack at `end` keeps something its session is handed first.
    fn stands_behind(&mut self, end: End) -> bool {
        self.stack_of(end)
            .is_some_and(|stack| !stack.kept.is_empty())
    }

    /// The stack at `end` keeps `what` behind what it holds.
    fn keep(&mut self, end: End, what: Arrival) {
        if self.stack_of(end).is_none() {
            self.stacks.push((end, Stack::default()));
        }
        self.stack_of(end).expect("made above").kept.push_back(what);
    }

    /// Note that the program of `end`'s transport was handed `what` on its link, where that
    /// transport records.
    fn note(&mut self, end: End, what: Handed) {
        if self.recorded.contains(&end.transport) {
            self.handed.push((end, what));
        }
    }

    /// What `from` sends on a group goes to: every other member, each handed the address it sends
    /// from. `None` for an end that is of no group.
    fn members_beside(&self, from: End) -> Option<(Vec<End>, CString)> {
        let mut members = self.members.iter();
        let (group, _, source) = members.find(|(_, end, _)| *end == from)?;
        let others = self.members.iter();
        let others = others.filter(|(at, end, _)| at == group && *end != from);
        Some((others.map(|(_, end, _)| *end).collect(), source.clone()))
    }

    /// The end what `from` sends goes to, and the address it comes from there, `None` on a stream.
    fn toward(&self, from: End) -> Option<(End, Option<CString>)> {
        let to = self.peer_of(from)?;
        let mut sources = self.sources.iter();
        let source = sources.find_map(|(of, source)| (*of == from).then(|| source.clone()));
        Some((to, source))
    }

    /// Count `len` bytes the end `from` sent, on the dial its stream is of.
    fn count(&mut self, from: End, len: usize) {
        let peer = self.peer_of(from);
        for dial in self.dials.iter_mut().rev() {
            if dial.end == from {
                dial.read.out += len;
                return;
            }
            if Some(dial.end) == peer {
                dial.read.back += len;
                return;
            }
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
    /// Where the transport lies, the streams' again once its `drop` runs.
    storage: ProgramStorage,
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
                carried.recorded.push(index);
            }
            index
        };
        let storage = ProgramStorage::of(zext_transport_storage_size);
        let (place, len) = (storage.at(), storage.bytes());
        let side = Box::new(Side {
            streams: Arc::downgrade(self),
            transport: index,
            storage,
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
            reserved: [0; core::mem::size_of::<usize>() - 4],
        };
        // SAFETY: a zeroed owned transport is the gravestone, which the door overwrites; the
        // calls are copied; `config` is the caller's.
        unsafe {
            let owned: *mut zext_owned_transport_t = Box::into_raw(Box::new(core::mem::zeroed()));
            assert_eq!(zext_transport_new_in(owned, place, len, &calls), Z_OK);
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

    /// Have the program refuse each group a session asks it for from now on, which it joins
    /// otherwise.
    pub(crate) fn refuse_groups(&self) {
        self.carried().groups_refused = true;
    }

    /// Run `act` inside each send of a recorded transport ([`Self::record_next`]), before its
    /// bytes are carried: what another thread of the program does while the session sends.
    pub(crate) fn before_each_send(&self, act: impl FnMut(&[u8]) + Send + 'static) {
        self.carried().before_send = Some(Box::new(act));
    }

    /// What the programs of the recorded transports ([`Self::record_next`]) were handed so far, by
    /// link, in order.
    pub(crate) fn handed(&self) -> Vec<(zext_link_t, Handed)> {
        let carried = self.carried();
        let handed = carried.handed.iter();
        handed.map(|(end, what)| (end.link, what.clone())).collect()
    }

    /// The bytes of each send the session `from` ([`Self::next_session`]) made, a recorded one's,
    /// in order.
    pub(crate) fn sent_by(&self, from: usize) -> Vec<Vec<u8>> {
        let carried = self.carried();
        let of_session = carried
            .handed
            .iter()
            .filter(|(end, _)| end.transport == from);
        of_session
            .filter_map(|(_, what)| match what {
                Handed::Bytes(bytes) => Some(bytes.clone()),
                Handed::Closed => None,
            })
            .collect()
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
    pub(crate) fn loan(&self, index: usize) -> *const zext_loaned_transport_t {
        let owned = self.carried().owned[index] as *const zext_owned_transport_t;
        // SAFETY: a transport the streams made and hold until they are let go of.
        unsafe { zext_transport_loan(owned) }
    }

    /// How many sends the sessions made over these streams so far.
    pub(crate) fn sends(&self) -> usize {
        self.carried().sends
    }

    /// How many sends found no room at the other end so far, each to be made again once it is read
    /// down.
    pub(crate) fn refused_for_room(&self) -> usize {
        self.carried().refused_for_room
    }

    /// The index of the next session opened over these streams, by which its dials are named.
    pub(crate) fn next_session(&self) -> usize {
        self.carried().owned.len()
    }

    /// The dials the session `from` made of `locator`, in order.
    pub(crate) fn dials(&self, from: usize, locator: &CStr) -> Vec<Dialled> {
        self.carried()
            .dials
            .iter()
            .filter(|dial| dial.end.transport == from && address(&dial.at) == address(locator))
            .map(|dial| dial.read)
            .collect()
    }

    /// How many listeners the program holds for the session `from`.
    pub(crate) fn listeners_of(&self, from: usize) -> usize {
        let carried = self.carried();
        let listeners = carried.listeners.iter();
        listeners.filter(|(_, end)| end.transport == from).count()
    }

    /// Have the dials the session `from` makes of `locator` answered as `answers` says from here
    /// on, those under way ([`Answers::Late`]) among them, each told how it went.
    #[cfg(feature = "link-tcp")]
    pub(crate) fn answer_dials(&self, from: usize, locator: &CStr, answers: Answers) {
        let late = {
            let mut carried = self.carried();
            carried
                .answers
                .retain(|(of, at, _)| *of != from || at.as_c_str() != locator);
            carried.answers.push((from, locator.to_owned(), answers));
            if answers == Answers::Late {
                return;
            }
            let (answered, late) = core::mem::take(&mut carried.late)
                .into_iter()
                .partition(|(end, at)| end.transport == from && at.as_c_str() == locator);
            carried.late = late;
            answered
        };
        let late: Vec<(End, CString)> = late;
        for (end, at) in late {
            match self.answer(end, &at, answers) {
                ZEXT_LINK_OK => self.tell(end, ZEXT_LINK_EVENT_CONNECTED),
                _ => self.tell_closed(end),
            }
        }
    }

    /// Tell the session at `end` of `event` on its link.
    fn tell(&self, end: End, event: wz_capi_pico::app_transport::zext_link_event_t) {
        // SAFETY: a loan of a transport of the streams; a link it no longer holds is refused.
        let _ = unsafe { zext_transport_event(self.loan(end.transport), end.link, event) };
    }

    /// Tell the session at `end` that its peer closed its link.
    fn tell_closed(&self, end: End) {
        // SAFETY: a loan of a transport of the streams; a link it no longer holds is refused.
        let _ =
            unsafe { zext_transport_closed(self.loan(end.transport), end.link, core::ptr::null()) };
    }

    /// The session at `dial` dials `locator`, answered as the test stated.
    #[cfg(feature = "link-tcp")]
    fn dial(&self, dial: End, locator: &CStr) -> zext_link_result_t {
        let answers = {
            let mut carried = self.carried();
            carried.dials.push(Dial {
                end: dial,
                at: locator.to_owned(),
                read: Dialled::default(),
            });
            let stated = carried
                .answers
                .iter()
                .find(|(of, at, _)| *of == dial.transport && at.as_c_str() == locator);
            let answers = stated.map_or(Answers::AtOnce, |(.., answers)| *answers);
            if answers == Answers::Late {
                carried.late.push((dial, locator.to_owned()));
                return ZEXT_LINK_WOULD_BLOCK;
            }
            answers
        };
        self.answer(dial, locator, answers)
    }

    /// Answer `dial`, a dial of `locator` recorded already, as `answers` says.
    #[cfg(feature = "link-tcp")]
    fn answer(&self, dial: End, locator: &CStr, answers: Answers) -> zext_link_result_t {
        let answered = match answers {
            Answers::Refused | Answers::Late => ZEXT_LINK_CLOSED,
            Answers::EndedUnanswered => {
                self.carried().unanswered.push(dial);
                ZEXT_LINK_OK
            }
            Answers::Bare => {
                self.carried().bare.push(dial);
                ZEXT_LINK_OK
            }
            Answers::AtOnce | Answers::EndedAfterAnswer => self.take(dial, locator),
        };
        if answered == ZEXT_LINK_OK {
            let mut carried = self.carried();
            if answers == Answers::EndedAfterAnswer {
                let listeners = carried.peer_of(dial);
                carried.ended_after_answer.extend(listeners);
            }
            if let Some(made) = carried.dials.iter_mut().rfind(|made| made.end == dial) {
                made.read.made = true;
            }
        }
        answered
    }

    /// The listener on `locator` takes a stream for `dial`, which is up at once.
    #[cfg(feature = "link-tcp")]
    fn take(&self, dial: End, locator: &CStr) -> zext_link_result_t {
        let listener = {
            let carried = self.carried();
            if carried.cut_off.contains(&dial.transport) {
                return ZEXT_LINK_CLOSED;
            }
            let Some(listener) = carried
                .listeners
                .iter()
                .find_map(|(at, end)| (address(at) == address(locator)).then_some(*end))
            else {
                return ZEXT_LINK_CLOSED;
            };
            listener
        };
        let datagrams = address(locator).starts_with(DATAGRAMS);
        let Some((accepted, remote)) = self.accepted_by(listener, datagrams) else {
            return ZEXT_LINK_CLOSED;
        };
        let mut carried = self.carried();
        carried.streams.push([dial, accepted]);
        if datagrams {
            let own = CString::new(address(locator)).expect("a locator");
            carried.sources.extend([(dial, remote), (accepted, own)]);
        }
        ZEXT_LINK_OK
    }

    /// The listener `listener` is told of a stream dialled to it, or of a datagram pair where
    /// `datagrams`: its end of it and the address it was dialled from, `None` where it refuses.
    #[cfg(feature = "link-tcp")]
    fn accepted_by(&self, listener: End, datagrams: bool) -> Option<(End, CString)> {
        let accepted = {
            let mut carried = self.carried();
            carried.accepted += 1;
            carried.accepted
        };
        let scheme = if datagrams { "udp" } else { "tcp" };
        let remote = CString::new(format!(
            "{scheme}/192.0.2.{}:7447",
            10 + u16::from(accepted)
        ))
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
        let end = End {
            transport: listener.transport,
            link,
        };
        (taken == Z_OK).then_some((end, remote))
    }

    /// Dial the session that listens on [`Self::LOCATOR`] as a peer that is no session and send it
    /// `bytes`, or say nothing where there are none: the listener's link of the stream. What the listener sends on it is taken and goes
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
        let (end, _) = self
            .accepted_by(listener, false)
            .expect("the listener takes it");
        self.carried().bare.push(end);
        if !bytes.is_empty() {
            self.send_bare(end.link, bytes);
        }
        end.link
    }

    /// The end of the bare stream that is the session's link `link`.
    #[cfg(feature = "link-tcp")]
    fn bare_end(&self, link: zext_link_t) -> End {
        let carried = self.carried();
        let mut bare = carried.bare.iter();
        *bare
            .find(|end| end.link == link)
            .expect("a stream the test holds an end of")
    }

    /// Hand the session `bytes` on its link `link`, a stream the test holds the other end of
    /// ([`Self::dial_bare`], [`Answers::Bare`]).
    #[cfg(feature = "link-tcp")]
    pub(crate) fn send_bare(&self, link: zext_link_t, bytes: &[u8]) {
        let end = self.bare_end(link);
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
        assert_eq!(taken, Z_OK, "the session's link takes the bytes");
    }

    /// End the session's link `link` from the end the test holds, nothing said on it.
    #[cfg(feature = "link-tcp")]
    pub(crate) fn end_bare(&self, link: zext_link_t) {
        let end = self.bare_end(link);
        self.carried().bare.retain(|bare| *bare != end);
        self.tell_closed(end);
    }

    /// Carry `bytes` from `from` to the other end of its stream: what the send answers.
    fn send(&self, from: End, bytes: &[u8]) -> zext_link_result_t {
        let _carrying = Carrying::enter();
        let before = {
            let mut carried = self.carried();
            carried.sends += 1;
            let recorded = carried.recorded.contains(&from.transport);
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
            if let Some(at) = carried.unanswered.iter().position(|end| *end == from) {
                carried.unanswered.swap_remove(at);
                carried.count(from, bytes.len());
                drop(carried);
                self.tell_closed(from);
                return ZEXT_LINK_OK;
            }
        }
        match self.send_to_group(from, bytes) {
            Some(true) => return ZEXT_LINK_OK,
            Some(false) => return ZEXT_LINK_WOULD_BLOCK,
            None => {}
        }
        let toward = self.carried().toward(from);
        if let Some(under_way) = &mut self.carried().under_way {
            return match toward {
                Some((to, source)) => {
                    under_way.push((to, Arrival::Bytes(bytes.to_vec(), source)));
                    ZEXT_LINK_OK
                }
                // The other end closed and this one has not heard of it: the bytes go to nobody.
                None if under_way
                    .iter()
                    .any(|(to, what)| *to == from && matches!(what, Arrival::Closed)) =>
                {
                    ZEXT_LINK_OK
                }
                None => ZEXT_LINK_CLOSED,
            };
        }
        let Some((to, source)) = toward else {
            return ZEXT_LINK_CLOSED;
        };
        {
            let mut carried = self.carried();
            if carried.stopped.contains(&(from.transport, to.transport)) {
                carried.refused_for_room += 1;
                return ZEXT_LINK_WOULD_BLOCK;
            }
        }
        if !self.takes_one(from.transport) {
            return ZEXT_LINK_WOULD_BLOCK;
        }
        match self.bring(to, bytes, source.as_deref()) {
            Z_OK => {
                let ended = {
                    let mut carried = self.carried();
                    carried.note(from, Handed::Bytes(bytes.to_vec()));
                    carried.count(from, bytes.len());
                    let last = carried
                        .ended_after_answer
                        .iter()
                        .position(|end| *end == from);
                    if let Some(at) = last {
                        carried.ended_after_answer.swap_remove(at);
                        carried.streams.retain(|stream| !stream.contains(&from));
                    }
                    last.is_some()
                };
                if ended {
                    self.tell_closed(to);
                    self.tell_closed(from);
                }
                ZEXT_LINK_OK
            }
            // Nothing was taken: the sender waits until the other end is read down (`drained`).
            ZEXT_ERR_LINK_FULL => {
                self.carried().refused_for_room += 1;
                ZEXT_LINK_WOULD_BLOCK
            }
            _ => ZEXT_LINK_CLOSED,
        }
    }

    /// Take one send of the room the test gave the transport at index `of` ([`Self::give_room`]):
    /// whether there was any, as there is where the test gave none a bound.
    fn takes_one(&self, of: usize) -> bool {
        let mut carried = self.carried();
        let Some((_, room)) = carried.room.iter_mut().find(|(at, _)| *at == of) else {
            return true;
        };
        let taken = *room > 0;
        *room = room.saturating_sub(1);
        carried.refused_for_room += usize::from(!taken);
        taken
    }

    /// Carry `bytes` from `from` to every other member of its group, one datagram each: whether
    /// the group took them, `None` for an end of no group. A member with no room for it, in its session or in what its stack keeps
    /// ([`Self::keep_refused`]), does not hear it, as a datagram is lost.
    fn send_to_group(&self, from: End, bytes: &[u8]) -> Option<bool> {
        let (others, source) = self.carried().members_beside(from)?;
        if !self.takes_one(from.transport) {
            return Some(false);
        }
        self.carried().note(from, Handed::Bytes(bytes.to_vec()));
        for to in others {
            if let Some(under_way) = &mut self.carried().under_way {
                under_way.push((to, Arrival::Bytes(bytes.to_vec(), Some(source.clone()))));
                continue;
            }
            if self.bring(to, bytes, Some(&source)) == ZEXT_ERR_LINK_FULL {
                self.carried().lost_in_groups += 1;
            }
        }
        Some(true)
    }

    /// Hand the session of `to` `bytes` on that link, from `source` on a datagram pair: what
    /// `zext_transport_received` answers.
    fn hand(&self, to: End, bytes: &[u8], source: Option<&CStr>) -> wz_capi_pico::ZResult {
        let loan = self.loan(to.transport);
        let meta = source.map(|source| zext_datagram_meta_t {
            struct_size: core::mem::size_of::<zext_datagram_meta_t>(),
            source: source.as_ptr(),
            destination: core::ptr::null(),
            iface: core::ptr::null(),
        });
        DELIVERING.with(|delivering| delivering.set(true));
        // SAFETY: a loan of a transport of the streams, and bytes and an address valid for the call.
        let taken = unsafe {
            zext_transport_received(
                loan,
                to.link,
                bytes.as_ptr(),
                bytes.len(),
                meta.as_ref().map_or(core::ptr::null(), core::ptr::from_ref),
            )
        };
        DELIVERING.with(|delivering| delivering.set(false));
        taken
    }

    /// Bring `bytes` to the end `to`: into its session, or, where that has no room, into the stack
    /// there as far as the stack keeps ([`Self::keep_refused`]). What `zext_transport_received`
    /// answered, `Z_OK` for what the stack keeps.
    fn bring(&self, to: End, bytes: &[u8], source: Option<&CStr>) -> wz_capi_pico::ZResult {
        let behind = self.carried().stands_behind(to);
        if !behind {
            let taken = self.hand(to, bytes, source);
            if taken != ZEXT_ERR_LINK_FULL {
                return taken;
            }
        }
        {
            let mut carried = self.carried();
            if carried.kept_at(to) + bytes.len() > carried.stack_bytes {
                return ZEXT_ERR_LINK_FULL;
            }
            carried.keep(
                to,
                Arrival::Bytes(bytes.to_vec(), source.map(CStr::to_owned)),
            );
        }
        // The session may have been read down before the stack kept them, and says so once.
        self.feed(to);
        Z_OK
    }

    /// Hand the session of `to` what the stack there keeps, oldest first, for as long as it has
    /// room. One thread hands at a time, so the bytes keep their order.
    fn feed(&self, to: End) {
        loop {
            let next = {
                let mut carried = self.carried();
                let Some(stack) = carried.stack_of(to) else {
                    return;
                };
                if stack.handing {
                    stack.again = true;
                    return;
                }
                let Some(next) = stack.kept.front().cloned() else {
                    return;
                };
                stack.handing = true;
                stack.again = false;
                next
            };
            let full = match next {
                Arrival::Bytes(bytes, source) => {
                    self.hand(to, &bytes, source.as_deref()) == ZEXT_ERR_LINK_FULL
                }
                Arrival::Closed => {
                    self.tell_closed(to);
                    false
                }
            };
            let mut carried = self.carried();
            let Some(stack) = carried.stack_of(to) else {
                return;
            };
            stack.handing = false;
            if !full {
                stack.kept.pop_front();
            } else if !stack.again {
                return;
            }
        }
    }

    /// Have the program's stack at each end keep up to `most` bytes its session had no room for,
    /// and hand them in once the session is read down (`drained`), as a host's socket keeps what
    /// its program has not read. Past `most` the sender hears that nothing was taken, as each
    /// refusal is heard without this.
    pub(crate) fn keep_refused(&self, most: usize) {
        self.carried().stack_bytes = most;
    }

    /// How many datagrams of a group did not reach a member for want of room, in its session and in
    /// what its stack keeps ([`Self::keep_refused`]), one for each member.
    pub(crate) fn lost_in_groups(&self) -> usize {
        self.carried().lost_in_groups
    }

    /// The bytes the stacks keep that no session took yet ([`Self::keep_refused`]).
    pub(crate) fn kept_refused(&self) -> usize {
        let mut carried = self.carried();
        let ends: Vec<End> = carried.stacks.iter().map(|(end, _)| *end).collect();
        ends.into_iter().map(|end| carried.kept_at(end)).sum()
    }

    /// The links and groups of the transport at index `of` take `sends` sends more, all from here on for `None`,
    /// and the session is told that they may be written to: a peer that reads as it is told to.
    pub(crate) fn give_room(&self, of: usize, sends: Option<usize>) {
        let writers: Vec<End> = {
            let mut carried = self.carried();
            carried.room.retain(|(at, _)| *at != of);
            carried.room.extend(sends.map(|sends| (of, sends)));
            let ends = carried.streams.iter().flatten();
            let ends = ends.chain(carried.members.iter().map(|(_, end, _)| end));
            ends.filter(|end| end.transport == of).copied().collect()
        };
        if sends != Some(0) {
            for end in writers {
                self.tell(end, ZEXT_LINK_EVENT_WRITABLE);
            }
        }
    }

    /// The session at index `to` stops reading its link from the one at index `from`, which finds no
    /// room there and has it on its other links; or, not `stopped`, reads it again, which `from` is
    /// told.
    pub(crate) fn stop_reading(&self, from: usize, to: usize, stopped: bool) {
        let writers: Vec<End> = {
            let mut carried = self.carried();
            carried.stopped.retain(|link| *link != (from, to));
            if stopped {
                carried.stopped.push((from, to));
                return;
            }
            let ends = carried.streams.iter().flatten().copied();
            let writers = ends.filter(|end| {
                let peer = carried.peer_of(*end).map(|peer| peer.transport);
                end.transport == from && peer == Some(to)
            });
            writers.collect()
        };
        for end in writers {
            self.tell(end, ZEXT_LINK_EVENT_WRITABLE);
        }
    }

    /// Hold what the sessions send and close from here on until it is told to arrive
    /// ([`Self::arrive`]), as a network a message takes time to cross does: each session goes on
    /// while what the other said is still under way.
    pub(crate) fn hold(&self) {
        self.carried().under_way.get_or_insert_default();
    }

    /// What is under way arrives, in the order it was sent; what the sessions answer it with goes
    /// under way in its turn.
    pub(crate) fn arrive(&self) {
        let under_way = self.carried().under_way.as_mut().map(core::mem::take);
        for (to, what) in under_way.into_iter().flatten() {
            // A link its session closed meanwhile takes nothing more.
            match what {
                Arrival::Bytes(bytes, source) => {
                    let taken = self.hand(to, &bytes, source.as_deref());
                    assert_ne!(taken, ZEXT_ERR_LINK_FULL, "room for what is under way");
                }
                Arrival::Closed => self.tell_closed(to),
            }
        }
    }

    /// What is under way arrives, and each send from here on arrives in its call again.
    pub(crate) fn let_go(&self) {
        self.arrive();
        self.carried().under_way = None;
    }

    /// The link `end` is closed: its stream ends, and the other end is told.
    fn close_end(&self, end: End) {
        let peer = {
            let mut carried = self.carried();
            carried.note(end, Handed::Closed);
            carried.listeners.retain(|(_, listener)| *listener != end);
            carried.members.retain(|(_, member, _)| *member != end);
            carried.late.retain(|(late, _)| *late != end);
            carried.unanswered.retain(|unanswered| *unanswered != end);
            carried.stacks.retain(|(of, _)| *of != end);
            let peer = carried.peer_of(end);
            carried.streams.retain(|stream| !stream.contains(&end));
            carried
                .sources
                .retain(|(of, _)| *of != end && Some(*of) != peer);
            peer
        };
        if let Some(peer) = peer {
            if let Some(under_way) = &mut self.carried().under_way {
                under_way.push((peer, Arrival::Closed));
                return;
            }
            // The other end hears of the close behind what its stack keeps.
            let behind = {
                let mut carried = self.carried();
                let behind = carried.stands_behind(peer);
                if behind {
                    carried.keep(peer, Arrival::Closed);
                }
                behind
            };
            if behind {
                self.feed(peer);
                return;
            }
            // SAFETY: a loan of a transport of the streams; a link it no longer holds is refused.
            let _ = unsafe {
                zext_transport_closed(self.loan(peer.transport), peer.link, core::ptr::null())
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
        let streams = {
            let mut carried = self.carried();
            carried.stacks.clear();
            core::mem::take(&mut carried.streams)
        };
        for end in streams.iter().flatten() {
            // SAFETY: a loan of a transport of the streams; a link it no longer holds is refused.
            let _ = unsafe {
                zext_transport_closed(self.loan(end.transport), end.link, core::ptr::null())
            };
        }
    }

    /// The link `end`, which refused bytes for being full, was read down: its sender may write.
    fn drain(&self, end: End) {
        self.feed(end);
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
        ZEXT_LINK_STREAM_LISTEN | ZEXT_LINK_DATAGRAM_LISTEN => {
            let mut carried = streams.carried();
            if carried
                .listeners
                .iter()
                .any(|(at, _)| address(at) == address(locator))
            {
                // The locator is another session's: a second bind of a port is refused.
                return ZEXT_LINK_CLOSED;
            }
            carried.listeners.push((locator.to_owned(), end));
            ZEXT_LINK_OK
        }
        ZEXT_LINK_GROUP => {
            let mut carried = streams.carried();
            if carried.groups_refused {
                return ZEXT_LINK_CLOSED;
            }
            carried.accepted += 1;
            let from = format!("udp/192.0.2.{}:7447", 10 + u16::from(carried.accepted));
            let from = CString::new(from).expect("a locator");
            carried.members.push((address(locator).to_vec(), end, from));
            ZEXT_LINK_OK
        }
        ZEXT_LINK_STREAM_DIAL | ZEXT_LINK_DATAGRAM => streams.dial(end, locator),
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
    // SAFETY: the context the streams made with `Box::into_raw`, let go of once, by the transport's
    // last reference, whose `drop` gives the storage in it back.
    drop(unsafe { Box::from_raw(context.cast::<Side>()) });
}
