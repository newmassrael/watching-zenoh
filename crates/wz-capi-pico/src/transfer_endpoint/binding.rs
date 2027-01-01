// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! An endpoint whose samples a session carries, so that a program sends and receives with it and
//! calls nothing else of the protocol: the body of each C ABI's bind and drive doors, which the
//! pico ABI compiles for `zext_transfer_endpoint_bind` and `zext_transfer_endpoint_drive` and the
//! zenoh-c ABI for `wz_capi_c_transfer_endpoint_bind` and `wz_capi_c_transfer_endpoint_drive`.
//! Each door module hands it, as `port`, the doors of its own ABI the binding is made of.
//!
//! The endpoint stays as it is, an engine without I/O; the binding is the adapter over it, made
//! of doors the library already has: a subscriber on each channel's key, whose samples are
//! received from the node at the far end of the link they came over, a watch of its transports,
//! one of which closed ends every transfer with its node (`Endpoint::node_gone`), and a put whose
//! destination is one node. A sample the session itself made is no one's to answer: the
//! subscribers take those of other nodes alone, so a node never hears its own puts. One that came
//! over a multicast group has no node at the far end of its link, whose transfer it would be of,
//! and is passed over, which the log says once.
//!
//! The binding keeps the endpoint's time on one clock, the program's time base or the host's
//! monotonic clock from the bind: the doors that hand the endpoint samples, puts or the time to
//! act on are refused on it, and the doors left to the program (a give-back, a cancel) act at the
//! binding's time, whatever time they are handed. The callbacks receive, and put an answer only
//! where the endpoint has no room to keep one more until the drive; every other put is made by the
//! drive, on the program's thread. Each is made with no lock of the endpoint held, so a put the
//! session answers at once (a closed transport reported, a sample of its own) finds it free.
//!
//! A program that states a wake in the binding's options is told by it, once until the next drive,
//! that what a callback handed the endpoint left something for it: a sample to put, an event, or a
//! time to drive at before the one the last drive told. It then need not drive on a short tick.

use alloc::boxed::Box;
use alloc::vec::Vec;
use core::ffi::{c_char, c_void};
use core::sync::atomic::{AtomicU64, Ordering};

use wz_app_frame::transfer_endpoint::{Outcome, ANSWER_SAMPLE_BYTES};
use wz_app_frame::transfer_message::{Class, To};
use wz_heap::kept::Shared as Counted;
use wz_heap::{heap_box, heap_rows, push_heap_bytes, zeroed_bytes};
use wz_host_sync::ThreadsMutex;
use wz_session_core::try_sentence;

use super::codes::{ZResult, INVALID, NO_MEMORY, NULL, OK, UNSUPPORTED};
use super::port::{
    admits, catch, declare_subscriber, facts, link_peer, payload, put, undeclare_subscriber, warn,
    watch_closed, z_closure_sample, z_loaned_sample_t, z_loaned_session_t,
    z_owned_closure_sample_t, z_owned_subscriber_t, z_view_keyexpr_from_substr, z_view_keyexpr_t,
    Clock, ClosedWatch, PutLinks, TimeBaseLoan, Told, HEARS_OTHERS_ALONE, POLICY_OFF, TELLS,
};
use super::{
    behind, clear_refusal, guarded, locked, node_of, read_in, tell_refusal, utf8_arg,
    write_refusal, z_owned_string_t, zid_of, Binding, State,
};
use crate::option_defaults::{defaults, Defaults};

/// Of what a binding says once, whether this is the first, which the log is to be told of.
pub(super) trait Once {
    /// Whether this is the one the log is to be told of.
    fn is_first(&mut self) -> bool;
}

impl Once for bool {
    fn is_first(&mut self) -> bool {
        !core::mem::replace(self, true)
    }
}

/// A library that tells its log to nobody keeps nothing and has no first.
impl Once for () {
    fn is_first(&mut self) -> bool {
        false
    }
}

/// A function of a wake of a binding, and of its drop, as the C headers type them.
pub type WakeFn = unsafe extern "C" fn(context: *mut c_void);

/// How an endpoint is bound to its session, sized by the program: 40 bytes where a pointer has 64
/// bits and 20 where it has 32, with no padding. The base is the 16 bytes (8) through `time_base`;
/// a program that states no more names no wake.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct zext_transfer_binding_options_t {
    /// The bytes of the struct the program was compiled with.
    pub struct_size: usize,
    /// The clock of the endpoint's times, held while it is bound; null for the host's monotonic
    /// clock from the bind.
    pub time_base: TimeBaseLoan,
    /// Tells the program that the endpoint waits for its drive or has an event for it; null for
    /// none, whose program drives by the drive's times and its own tick.
    pub wake: Option<WakeFn>,
    /// Run once with `wake_context` after the last wake has returned; null for none.
    pub wake_drop: Option<WakeFn>,
    /// Handed to `wake` and `wake_drop`.
    pub wake_context: *mut c_void,
}

const _: () = {
    use core::mem::{offset_of, size_of};
    const WORD: usize = size_of::<usize>();
    assert!(offset_of!(zext_transfer_binding_options_t, time_base) == WORD);
    assert!(offset_of!(zext_transfer_binding_options_t, wake) == 2 * WORD);
    assert!(offset_of!(zext_transfer_binding_options_t, wake_drop) == 3 * WORD);
    assert!(offset_of!(zext_transfer_binding_options_t, wake_context) == 4 * WORD);
    assert!(size_of::<zext_transfer_binding_options_t>() == 5 * WORD);
};

impl Default for zext_transfer_binding_options_t {
    fn default() -> Self {
        Self {
            struct_size: core::mem::size_of::<Self>(),
            time_base: core::ptr::null(),
            wake: None,
            wake_drop: None,
            wake_context: core::ptr::null_mut(),
        }
    }
}

/// The wake of a binding, held by what the callbacks and the drive share, so its drop runs once
/// the last of them has let go, and at once where a bind keeps none.
struct Wake {
    call: Option<WakeFn>,
    drop: Option<WakeFn>,
    context: *mut c_void,
}

impl Wake {
    /// The wake `options` state. One that states no function to call has no wake to wait for,
    /// so its drop runs here and the binding holds nothing of it.
    fn of(options: &zext_transfer_binding_options_t) -> Self {
        let mut wake = Self {
            call: options.wake,
            drop: options.wake_drop,
            context: options.wake_context,
        };
        if wake.call.is_none() {
            drop(Self {
                call: None,
                drop: wake.drop.take(),
                context: wake.context,
            });
        }
        wake
    }

    fn call(&self) {
        if let Some(call) = self.call {
            // SAFETY: the function and context the program handed the bind, live until the drop.
            unsafe { call(self.context) };
        }
    }
}

impl Drop for Wake {
    fn drop(&mut self) {
        if let Some(drop) = self.drop {
            // SAFETY: as for the call, and no call follows: no holder of the wake is left.
            unsafe { drop(self.context) };
        }
    }
}

// SAFETY: `#[repr(C)]`, `struct_size` first, and all-zero bytes are a valid struct.
crate::sized_in::sized_in!(unsafe zext_transfer_binding_options_t);

/// The defaults [`super::zext_transfer_binding_options_default`] writes.
pub(super) const BINDING_DEFAULTS: Defaults = defaults!(sized zext_transfer_binding_options_t);

/// The times a bound endpoint keeps, in milliseconds from its clock's origin.
struct Times {
    clock: Clock,
    /// The latest reading: a read the core refuses leaves the time there, so nothing falls due
    /// on a time that was not read, and the endpoint's time never goes back.
    last_ms: AtomicU64,
}

impl Times {
    fn of(clock: Clock) -> Self {
        Self {
            clock,
            last_ms: AtomicU64::new(0),
        }
    }

    fn now_ms(&self) -> u64 {
        match self.clock.now_ms64() {
            Some(now) => self.last_ms.fetch_max(now, Ordering::SeqCst).max(now),
            None => self.last_ms.load(Ordering::SeqCst),
        }
    }
}

/// How many links the report of a put names apart: as many as a session has slots for.
pub(super) const LINKS_NAMED: usize = 64;

/// What one drive puts with.
struct Out {
    /// The area a sample is copied into before it is put.
    bytes: Vec<u8>,
    /// The links the last put went on.
    links: PutLinks,
}

/// The endpoint a binding's callbacks hand to, and what its wake was told of it.
struct Link {
    /// The endpoint's state, null once the binding is undone: a callback that comes after finds
    /// nothing to hand on.
    state: *const ThreadsMutex<State>,
    /// The wake was made since the last drive began, and is not made again before the next.
    woken: bool,
    /// The time the last drive told its program to drive by; no time before the first.
    told_ms: u64,
}

/// What the callbacks and the drive of a binding share.
struct Shared {
    /// Locked before the state, never after it.
    link: ThreadsMutex<Link>,
    wake: Wake,
    /// What the drive puts with, and the lock that makes one drive at a time.
    out: ThreadsMutex<Out>,
    times: Times,
    /// The session's loan, as a C program copies the struct its header declares.
    session: z_loaned_session_t,
    /// The view a put names each channel's key by, by the channel's place in the protocol's list.
    keys: Vec<z_view_keyexpr_t>,
    /// The text the views are of, never written again: each key and the NUL that ends it.
    text: Vec<u8>,
}

// SAFETY: the endpoint pointer is read under its lock and the state behind it under its own; the
// session's loan and the key views are read-only words the session's doors take from any thread;
// the wake's words are read alone, and the program states its context fit for any thread.
unsafe impl Send for Shared {}
// SAFETY: as for `Send`.
unsafe impl Sync for Shared {}

impl Shared {
    /// Hand `what` the endpoint's state, unless the binding is undone.
    fn with_state(&self, what: impl FnOnce(&mut State, u64)) {
        let link = locked(&self.link);
        if link.state.is_null() {
            return;
        }
        // SAFETY: not null while the binding stands, and the binding is undone, under this lock,
        // before the state is let go.
        let state = unsafe { &*link.state };
        what(&mut locked(state), self.times.now_ms());
    }

    /// [`Self::with_state`] for what a callback hands the endpoint, `what` answering whether it
    /// took something: the wake is made, with no lock held, where that left something for the
    /// program and none was made since the last drive began.
    fn take_in(&self, what: impl FnOnce(&mut State, u64) -> bool) {
        let wake = {
            let mut link = locked(&self.link);
            if link.state.is_null() {
                return;
            }
            // SAFETY: as in `with_state`.
            let state = unsafe { &*link.state };
            let mut state = locked(state);
            let took = what(&mut state, self.times.now_ms());
            let wake = took
                && self.wake.call.is_some()
                && !link.woken
                && state.endpoint.awaits_program(link.told_ms);
            link.woken |= wake;
            wake
        };
        if wake {
            self.wake.call();
        }
    }

    /// Put `bytes` on the key of `channel`, to `node` where it names one, and say what came of
    /// it: unreachable for a put no link took to its node, later for one dropped for congestion,
    /// which is put again, and sent for any other the session took, or lost as the network loses
    /// one, which the protocol's answers and times recover. `links` says what came of it on each
    /// link. `alone` where the endpoint chose the node itself (`Put::alone`).
    fn put(
        &self,
        channel: usize,
        bytes: &[u8],
        node: Option<super::z_id_t>,
        alone: bool,
        links: Option<&mut PutLinks>,
    ) -> Outcome {
        let Some(key) = self.keys.get(channel) else {
            return Outcome::Unreachable;
        };
        // SAFETY: the session's loan and a key view of this binding's, both live for the call.
        unsafe { put(&self.session, key, bytes, node, alone, links) }
    }

    /// The key of the channel at `at`, as the program named it.
    fn key(&self, at: usize) -> &str {
        let mut keys = self.text.split(|byte| *byte == 0);
        let key = keys.nth(at).unwrap_or_default();
        core::str::from_utf8(key).unwrap_or_default()
    }

    /// Say, the first time, that a sample of the channel at `at` came over a group and is not
    /// received. A build whose subscribers may be handed the session's own samples cannot tell one
    /// from a group's, and says nothing.
    #[cold]
    #[inline(never)]
    fn passed_over(&self, at: usize) {
        let mut first = false;
        self.with_state(|state, _| {
            let bound = state.bound.as_mut();
            first = bound.is_some_and(|bound| {
                let told = &mut bound.passed_over;
                told.is_first()
            });
        });
        if !first {
            return;
        }
        // A heap with no room for the sentence has none for the log's record either.
        if let Ok(text) = try_sentence![
            "transfer: a sample of ",
            self.key(at),
            " came over a multicast group, and an endpoint bound to a session receives none of a \
             group: its senders are to reach it over a unicast link"
        ] {
            warn(&text);
        }
    }

    /// Put one answer from the callback that left no room for the next: more transfers no place
    /// names were heard of since the last drive than the endpoint keeps answers for. One its link
    /// has no room for either is lost, as the network loses one, and counted.
    // Out of line: its frame is no other callback's.
    #[inline(never)]
    fn answer_now(&self) {
        let mut out = [0u8; ANSWER_SAMPLE_BYTES];
        let mut answer = None;
        self.with_state(|state, _| {
            answer = state.endpoint.answer_now(&mut out).map(|put| {
                let node = put.node.filter(|_| put.to == To::Node);
                (put.channel, put.bytes.len(), node)
            });
        });
        if let Some((channel, len, node)) = answer {
            let bytes = out.get(..len).unwrap_or_default();
            if self.put(channel, bytes, node.map(zid_of), false, None) == Outcome::Later {
                self.with_state(|state, _| state.endpoint.answer_lost());
            }
        }
    }
}

/// The context of one channel's subscriber.
struct Channel {
    shared: Counted<Shared>,
    at: usize,
}

/// What a bound endpoint holds of its session: the declarations, undone before the endpoint goes.
pub(super) struct Bound {
    shared: Counted<Shared>,
    subscribers: Vec<z_owned_subscriber_t>,
    /// The watch of the session's transports, which stops as it is let go of.
    closed: Option<ClosedWatch>,
    /// Of the samples that came over a group, the log is told the first.
    passed_over: Told,
}

// SAFETY: the owned declarations are handles the session's doors undo from any thread.
unsafe impl Send for Bound {}

impl Bound {
    /// The binding's clock's now, which the endpoint's times are kept by.
    fn now_ms(&self) -> u64 {
        self.shared.times.now_ms()
    }

    /// Undo the binding: no callback hands the endpoint anything once this returns, and the
    /// session holds no declaration of it. Called with no lock of the endpoint held, as a callback
    /// running meanwhile takes that lock.
    fn undo(&mut self) {
        locked(&self.shared.link).state = core::ptr::null();
        // SAFETY: the declarations this binding made, each undone once: a moved gravestone is
        // answered success and nothing more.
        unsafe {
            for subscriber in &mut self.subscribers {
                undeclare_subscriber(subscriber);
            }
        }
        self.subscribers.clear();
        self.closed = None;
    }
}

impl Drop for Bound {
    fn drop(&mut self) {
        self.undo();
    }
}

impl Binding for Option<Bound> {
    const UNBOUND: Self = None;

    fn is_bound(&self) -> bool {
        self.is_some()
    }

    fn now_ms(&self, given: u64) -> u64 {
        self.as_ref().map_or(given, Bound::now_ms)
    }
}

/// Undo the binding of the endpoint behind `state`, if it is bound: called before the endpoint
/// is let go.
pub(super) fn unbind(state: &ThreadsMutex<State>) {
    let bound = locked(state).bound.take();
    drop(bound);
}

/// A sample of a channel's key: received from the node at the far end of its link.
unsafe extern "C" fn on_sample(sample: *const z_loaned_sample_t, context: *mut c_void) {
    let channel = &*context.cast_const().cast::<Channel>();
    let _ = catch(|| {
        let Some(peer) = link_peer(sample) else {
            if TELLS && HEARS_OTHERS_ALONE {
                channel.shared.passed_over(channel.at);
            }
            return;
        };
        let Some(payload) = payload(sample) else {
            return;
        };
        let mut full = false;
        channel.shared.take_in(|state, now_ms| {
            // A sample that is no message of the channel is not the endpoint's to answer.
            let from = Some(node_of(&peer));
            let taken = state.endpoint.receive(channel.at, payload, from, now_ms);
            full = state.endpoint.answers_full();
            taken.is_ok()
        });
        if full {
            channel.shared.answer_now();
        }
    });
}

/// A channel's subscriber's drop: release its context.
unsafe extern "C" fn on_channel_drop(context: *mut c_void) {
    drop(Box::from_raw(context.cast::<Channel>()));
}

/// The key `text` names for a put, or why it names none.
///
/// # Safety
/// `text` is a NUL-terminated C string, which outlives the key.
unsafe fn putting_key<'a>(text: *const c_char) -> Result<&'a str, &'static str> {
    match utf8_arg(text) {
        None => Err("is not UTF-8"),
        Some("") => Err("is empty"),
        Some(key) if key.contains('*') => Err("holds a wildcard, which no put names"),
        Some(key) => Ok(key),
    }
}

/// Refuse a key for `told`, or by the heap's refusal of the room it is told in.
///
/// # Safety
/// `refusal` is null or writable.
unsafe fn refuse_key(
    refusal: *mut z_owned_string_t,
    told: Result<alloc::string::String, wz_heap::CapacityFull<()>>,
) -> ZResult {
    match told {
        Ok(text) => {
            write_refusal(refusal, &text);
            INVALID
        }
        Err(_) => NO_MEMORY,
    }
}

/// Bind the endpoint behind the handle word at `this_` to `session`, as each ABI's bind door
/// states: the endpoint receives every sample of its channels' keys, `keys[n]` the key of the
/// channel at `n` of the protocol's list, from the node at the far end of the link it came over;
/// a transport of the session closed ends every transfer with its node; and the drive puts what it
/// owes, to one node where the protocol says so. Nothing is declared on an error.
///
/// # Safety
/// `this_` is null or the handle word of a loaned endpoint; `session` is null or a loaned
/// session that outlives the endpoint; `keys` is readable for `count` pointers, each null or a
/// NUL-terminated C string; `options` is null or a struct of its `struct_size`; `refusal` is
/// null or writable.
pub(super) unsafe fn bind(
    this_: *const *mut c_void,
    session: *const z_loaned_session_t,
    keys: *const *const c_char,
    count: usize,
    options: *const zext_transfer_binding_options_t,
    refusal: *mut z_owned_string_t,
) -> ZResult {
    guarded(|| {
        clear_refusal(refusal);
        // Read before anything is judged: the wake is the library's from here, whose drop then
        // runs on every return that keeps none of it.
        let options = if options.is_null() {
            zext_transfer_binding_options_t::default()
        } else {
            match read_in(options) {
                Ok(options) => options,
                Err(code) => {
                    if code == INVALID {
                        tell_refusal(refusal, c"struct_size is short of the base");
                    }
                    return code;
                }
            }
        };
        let wake = Wake::of(&options);
        let Some(state) = behind::<State>(this_) else {
            return NULL;
        };
        if session.is_null() || (keys.is_null() && count != 0) {
            return NULL;
        }
        let admitted = admits(session);
        if admitted != OK {
            return admitted;
        }
        let facts = match facts(session) {
            Ok(facts) => facts,
            Err(code) => return code,
        };
        if !facts.link_peer_carried {
            return UNSUPPORTED;
        }
        let (channels, to_node) = {
            let state = locked(state);
            if state.bound.is_bound() {
                tell_refusal(refusal, c"the endpoint is bound to a session already");
                return INVALID;
            }
            let protocol = state.held.protocol();
            let plan = protocol.plan();
            let to_node = Class::ALL
                .into_iter()
                .any(|class| plan.class(class).is_some_and(|row| row.to == To::Node));
            (protocol.channels().len(), to_node)
        };
        if count != channels {
            return refuse_key(
                refusal,
                try_sentence![
                    "the protocol has ",
                    channels,
                    " channels, and ",
                    count,
                    " keys are named"
                ],
            );
        }
        let keys = if count == 0 {
            &[][..]
        } else {
            core::slice::from_raw_parts(keys, count)
        };
        let mut text = Vec::new();
        for (at, key) in keys.iter().enumerate() {
            if key.is_null() {
                return NULL;
            }
            let key = match putting_key(*key) {
                Ok(key) => key,
                Err(why) => {
                    return refuse_key(refusal, try_sentence!["the key of channel ", at, " ", why]);
                }
            };
            if [key.as_bytes(), &[0]]
                .into_iter()
                .any(|part| push_heap_bytes(&mut text, part).is_err())
            {
                return NO_MEMORY;
            }
        }
        if to_node && !facts.targeted_publication {
            return POLICY_OFF;
        }
        let clock = match Clock::of(options.time_base) {
            Ok(clock) => clock,
            Err(code) => return code,
        };
        let Ok(mut views) = heap_rows(count) else {
            return NO_MEMORY;
        };
        // A C string holds no NUL, so the text falls into the keys as they were named.
        for key in text.split(|byte| *byte == 0).take(count) {
            let mut view: z_view_keyexpr_t = core::mem::zeroed();
            let made = z_view_keyexpr_from_substr(&mut view, key.as_ptr().cast(), key.len());
            if made != OK {
                tell_refusal(refusal, c"a key is not a key expression");
                return INVALID;
            }
            views.push(view);
        }
        let sample_bytes = locked(state).endpoint.sample_bytes();
        let (Some(bytes), Some(links), Ok(subscribers)) = (
            zeroed_bytes(sample_bytes),
            PutLinks::empty(),
            heap_rows(count),
        ) else {
            return NO_MEMORY;
        };
        let Ok(shared) = Counted::try_boxed(Shared {
            link: ThreadsMutex::for_threads(Link {
                state: core::ptr::from_ref(state),
                woken: false,
                told_ms: u64::MAX,
            }),
            wake,
            out: ThreadsMutex::for_threads(Out { bytes, links }),
            times: Times::of(clock),
            session: core::ptr::read(session),
            keys: views,
            text,
        }) else {
            return NO_MEMORY;
        };
        // A binding whose declarations fail is undone as it is dropped, the ones made with it.
        let mut bound = Bound {
            shared: shared.clone(),
            subscribers,
            closed: None,
            passed_over: Default::default(),
        };
        for (at, key) in shared.keys.iter().enumerate() {
            let Ok(context) = heap_box(|| Channel {
                shared: shared.clone(),
                at,
            }) else {
                return NO_MEMORY;
            };
            let mut closure: z_owned_closure_sample_t = core::mem::zeroed();
            // The closure door refuses only a null closure.
            z_closure_sample(
                &mut closure,
                Some(on_sample),
                Some(on_channel_drop),
                Box::into_raw(context).cast::<c_void>(),
            );
            let mut subscriber: z_owned_subscriber_t = core::mem::zeroed();
            let declared = declare_subscriber(&shared.session, &mut subscriber, key, &mut closure);
            if declared != OK {
                return declared;
            }
            bound.subscribers.push(subscriber);
        }
        let gone = shared.clone();
        let watched = watch_closed(&shared.session, move |node| {
            let _ = catch(|| {
                gone.take_in(|state, now_ms| state.endpoint.node_gone(node_of(&node), now_ms));
            });
        });
        match watched {
            Ok(watch) => bound.closed = Some(watch),
            Err(refused) => return refused,
        }
        locked(state).bound = Some(bound);
        OK
    })
}

/// Drive the bound endpoint behind the handle word at `this_` at its clock's now: let what waited
/// for it happen, and put every sample it owes, saying what came of each; `next_ms` (may be
/// null) receives how many milliseconds of the clock may pass before it is driven again,
/// `UINT64_MAX` while nothing waits.
///
/// # Safety
/// `this_` is null or the handle word of a loaned endpoint; `next_ms` is null or writable.
pub(super) unsafe fn drive(this_: *const *mut c_void, next_ms: *mut u64) -> ZResult {
    guarded(|| {
        let Some(state) = behind::<State>(this_) else {
            return NULL;
        };
        let Some(shared) = locked(state)
            .bound
            .as_ref()
            .map(|bound| bound.shared.clone())
        else {
            return INVALID;
        };
        let mut out = locked(&shared.out);
        let Out { bytes, links } = &mut *out;
        // Before anything is read, so that what a callback hands in from now on wakes again.
        if shared.wake.call.is_some() {
            locked(&shared.link).woken = false;
        }
        let now_ms = shared.times.now_ms();
        locked(state).endpoint.poll(now_ms);
        loop {
            let owed = {
                let mut state = locked(state);
                state.endpoint.pending(bytes).map(|put| {
                    let node = match put.to {
                        To::Node => put.node.map(zid_of),
                        To::Key => None,
                    };
                    (put.channel, put.bytes.len(), node, put.alone)
                })
            };
            let Some((channel, len, node, alone)) = owed else {
                break;
            };
            let sample = bytes.get(..len).unwrap_or_default();
            let outcome = shared.put(channel, sample, node, alone, Some(&mut *links));
            let mut each = links
                .each()
                .map(|(node, outcome)| (node.as_ref().map(node_of), outcome));
            locked(state)
                .endpoint
                .settle_links(outcome, &mut each, now_ms);
        }
        if !next_ms.is_null() || shared.wake.call.is_some() {
            let mut link = locked(&shared.link);
            let due = locked(state).endpoint.next_due_ms();
            link.told_ms = due.unwrap_or(u64::MAX);
            if !next_ms.is_null() {
                *next_ms = due.map_or(u64::MAX, |due| due.saturating_sub(now_ms));
            }
        }
        OK
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A put's key is text that names one key: not text that is no UTF-8, none at all, or one
    /// with a wildcard. Turned red by a rule left out of `putting_key`.
    #[test]
    fn a_put_is_bound_to_a_key_that_names_one() {
        // SAFETY: each text ends with its NUL.
        unsafe {
            assert_eq!(putting_key(c"home/a".as_ptr()), Ok("home/a"));
            assert!(putting_key(c"\xff".as_ptr()).is_err());
            assert!(putting_key(c"".as_ptr()).is_err());
            assert!(putting_key(c"home/*".as_ptr()).is_err());
        }
    }

    /// Neither door reads through a null pointer or the gravestone: a bind and a drive of either
    /// answer a null argument, and the drive writes no time. Turned red by a door that takes the
    /// word's value unchecked.
    #[test]
    #[cfg_attr(
        all(miri, wz_additional_library),
        ignore = "the door reaches a C import of the core library here, which the \
                  interpreter does not call"
    )]
    fn the_gravestone_is_neither_bound_nor_driven() {
        let gravestone: *mut c_void = core::ptr::null_mut();
        let mut next_ms = 9;
        for word in [core::ptr::null(), core::ptr::from_ref(&gravestone)] {
            // SAFETY: `word` is null or a word whose value is null, and the rest is null or a
            // live local.
            unsafe {
                let bound = bind(
                    word,
                    core::ptr::null(),
                    core::ptr::null(),
                    0,
                    core::ptr::null(),
                    core::ptr::null_mut(),
                );
                assert_eq!(bound, NULL);
                assert_eq!(drive(word, &mut next_ms), NULL);
            }
        }
        assert_eq!(next_ms, 9);
    }
}
