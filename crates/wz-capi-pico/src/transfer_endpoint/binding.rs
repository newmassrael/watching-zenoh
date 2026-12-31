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

use alloc::boxed::Box;
use alloc::vec::Vec;
use core::ffi::{c_char, c_void};
use core::sync::atomic::{AtomicU64, Ordering};

use wz_app_frame::transfer_endpoint::{Outcome, ANSWER_SAMPLE_BYTES};
use wz_app_frame::transfer_message::{Class, To};
use wz_host_sync::ThreadsMutex;
use wz_session_core::bounded::{heap_box, heap_rows, push_heap_bytes};
use wz_session_core::byte_cells::zeroed_bytes;
use wz_session_core::diag::Doublings;
use wz_session_core::kept::Shared as Counted;
use wz_session_core::try_sentence;

use super::codes::{ZResult, INVALID, NO_MEMORY, NULL, OK, UNSUPPORTED};
use super::port::{
    catch, declare_subscriber, facts, link_peer, payload, put, undeclare_subscriber, watch_closed,
    z_closure_sample, z_loaned_sample_t, z_loaned_session_t, z_owned_closure_sample_t,
    z_owned_subscriber_t, z_view_keyexpr_from_substr, z_view_keyexpr_t, Clock, ClosedWatch,
    PutLinks, TimeBaseLoan, HEARS_OTHERS_ALONE, POLICY_OFF,
};
use super::{
    behind, clear_refusal, guarded, locked, node_of, read_in, tell_refusal, utf8_arg,
    write_refusal, z_owned_string_t, zid_of, Binding, State,
};
use crate::option_defaults::{defaults, Defaults};

/// How an endpoint is bound to its session, sized by the program: 16 bytes on every target, with
/// no padding.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct zext_transfer_binding_options_t {
    /// The bytes of the struct the program was compiled with.
    pub struct_size: usize,
    /// Zero: `struct_size` takes 8 bytes on every target.
    pub reserved_size: [u8; 8 - core::mem::size_of::<usize>()],
    /// The clock of the endpoint's times, held while it is bound; null for the host's monotonic
    /// clock from the bind.
    pub time_base: TimeBaseLoan,
    /// Zero: the pointer takes 8 bytes on every target.
    pub reserved_tail: [u8; 8 - core::mem::size_of::<usize>()],
}

const _: () = {
    use core::mem::{offset_of, size_of};
    assert!(offset_of!(zext_transfer_binding_options_t, time_base) == 8);
    assert!(size_of::<zext_transfer_binding_options_t>() == 16);
};

impl Default for zext_transfer_binding_options_t {
    fn default() -> Self {
        Self {
            struct_size: core::mem::size_of::<Self>(),
            reserved_size: [0; 8 - core::mem::size_of::<usize>()],
            time_base: core::ptr::null(),
            reserved_tail: [0; 8 - core::mem::size_of::<usize>()],
        }
    }
}

// SAFETY: `#[repr(C)]`, `struct_size` first, and all-zero bytes are a valid struct.
crate::sized_in::sized_in!(unsafe zext_transfer_binding_options_t, reserved: [
    reserved_size,
    reserved_tail,
]);

/// The options at `at`, read under the size rule: its codes, and `UNSUPPORTED` for a reserved byte
/// set.
///
/// # Safety
/// `at` is null or a struct of `struct_size` readable bytes.
pub(super) unsafe fn binding_options(
    at: *const zext_transfer_binding_options_t,
) -> Result<zext_transfer_binding_options_t, ZResult> {
    // SAFETY: the caller's.
    let options = unsafe { read_in(at) }?;
    let mut reserved = options.reserved_size.iter().chain(&options.reserved_tail);
    if reserved.any(|byte| *byte != 0) {
        return Err(UNSUPPORTED);
    }
    Ok(options)
}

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

/// What the callbacks and the drive of a binding share.
struct Shared {
    /// The endpoint's state, null once the binding is undone: a callback that comes after finds
    /// nothing to hand on. Locked before the state, never after it.
    endpoint: ThreadsMutex<*const ThreadsMutex<State>>,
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
// session's loan and the key views are read-only words the session's doors take from any thread.
unsafe impl Send for Shared {}
// SAFETY: as for `Send`.
unsafe impl Sync for Shared {}

impl Shared {
    /// Hand `what` the endpoint's state, unless the binding is undone.
    fn with_state(&self, what: impl FnOnce(&mut State, u64)) {
        let endpoint = locked(&self.endpoint);
        if endpoint.is_null() {
            return;
        }
        // SAFETY: not null while the binding stands, and the binding is undone, under this lock,
        // before the state is let go.
        let state = unsafe { &**endpoint };
        what(&mut locked(state), self.times.now_ms());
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
            first = bound.is_some_and(|bound| bound.passed_over.count() == Some(1));
        });
        if first {
            wz_session_core::diag_warn!(
                "transfer: a sample of {} came over a multicast group, and an endpoint bound to a \
                 session receives none of a group: its senders are to reach it over a unicast link",
                self.key(at)
            );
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
    /// The samples that came over a group, of which the log is told the first.
    passed_over: Doublings,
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
        *locked(&self.shared.endpoint) = core::ptr::null();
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
            if Doublings::TELLS && HEARS_OTHERS_ALONE {
                channel.shared.passed_over(channel.at);
            }
            return;
        };
        let Some(payload) = payload(sample) else {
            return;
        };
        let mut full = false;
        channel.shared.with_state(|state, now_ms| {
            // A sample that is no message of the channel is not the endpoint's to answer.
            let from = Some(node_of(&peer));
            let _ = state.endpoint.receive(channel.at, payload, from, now_ms);
            full = state.endpoint.answers_full();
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
    told: Result<alloc::string::String, wz_session_core::bounded::CapacityFull<()>>,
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
        let Some(state) = behind::<State>(this_) else {
            return NULL;
        };
        if session.is_null() || (keys.is_null() && count != 0) {
            return NULL;
        }
        let options = if options.is_null() {
            zext_transfer_binding_options_t::default()
        } else {
            match binding_options(options) {
                Ok(options) => options,
                Err(code) => {
                    if code == INVALID {
                        tell_refusal(refusal, c"struct_size is short of the options");
                    }
                    return code;
                }
            }
        };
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
            endpoint: ThreadsMutex::for_threads(core::ptr::from_ref(state)),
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
            passed_over: Doublings::new(),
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
                gone.with_state(|state, now_ms| {
                    state.endpoint.node_gone(node_of(&node), now_ms);
                });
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
        if !next_ms.is_null() {
            *next_ms = locked(state)
                .endpoint
                .next_due_ms()
                .map_or(u64::MAX, |due| due.saturating_sub(now_ms));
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
