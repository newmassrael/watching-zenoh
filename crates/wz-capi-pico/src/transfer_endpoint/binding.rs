// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `zext_transfer_endpoint_bind` and `zext_transfer_endpoint_drive`: an endpoint whose samples
//! a session carries, so that a program sends and receives with it and calls nothing else of the
//! protocol.
//!
//! The endpoint stays as it is, an engine without I/O; the binding is the adapter over it, made
//! of doors the library already has: a subscriber on each channel's key, whose samples are
//! received from the node at the far end of the link they came over (`zext_sample_get_link_peer`),
//! a transport listener, whose transport closed ends every transfer with its node
//! (`Endpoint::node_gone`), and `zext_put`, whose destination puts a sample to one node. A
//! sample the session itself made, which came over no link, is no one's to answer and is left
//! alone, so a node never hears its own puts.
//!
//! The binding keeps the endpoint's time on one clock, the program's time base or the host's
//! monotonic clock from the bind: the doors that hand the endpoint samples, puts or the time to
//! act on are refused on it, and the doors left to the program (a give-back, a cancel) act at the
//! binding's time, whatever time they are handed. The callbacks only receive; the puts are made by the drive, on the
//! program's thread, with no lock of the endpoint held, so a put the session answers at once (a
//! closed transport reported, a sample of its own) finds the endpoint free.

use alloc::boxed::Box;
use alloc::sync::Arc;
use alloc::vec;
use alloc::vec::Vec;
use core::ffi::{c_char, c_void};
use core::sync::atomic::{AtomicU64, Ordering};

use wz_app_frame::transfer_endpoint::Outcome;
use wz_app_frame::transfer_message::{Class, To};
use wz_session_core::sentence;

use super::{node_of, zid_of, State};
use crate::abi::{z_owned_bytes_t, z_owned_string_t, z_view_keyexpr_t};
use crate::connectivity::{
    z_closure_transport_event, z_closure_transport_event_move, z_declare_transport_events_listener,
    z_loaned_transport_event_t, z_owned_closure_transport_event_t,
    z_owned_transport_events_listener_t, z_transport_event_kind, z_transport_event_transport,
    z_transport_events_listener_move, z_transport_zid, z_undeclare_transport_events_listener,
};
use crate::e2e::{behind, bytes_arg, clear_refusal, locked, utf8_arg, write_refusal, Mutex};
use crate::ext_interface::zext_interface_bytes_view;
use crate::ffi::{catch, guarded};
use crate::keyexpr::{z_view_keyexpr_from_substr, z_view_keyexpr_loan};
use crate::link_peer::zext_sample_get_link_peer;
use crate::option_defaults::{write_defaults, Defaults};
use crate::publication::{
    zext_put, zext_put_options_t, zext_send_report_t, ZEXT_SEND_DROPPED, ZEXT_SEND_NO_ROUTE,
};
use crate::pubsub::{
    z_closure_sample, z_closure_sample_move, z_declare_subscriber, z_loaned_sample_t,
    z_owned_closure_sample_t, z_owned_subscriber_t, z_sample_payload, z_subscriber_move,
    z_undeclare_subscriber, Z_SAMPLE_KIND_DELETE,
};
use crate::result::{
    ZResult, ZEXT_ERR_POLICY_OFF, ZEXT_ERR_UNSUPPORTED, Z_EINVAL, Z_ERR_NULL, Z_OK,
};
use crate::session::z_loaned_session_t;
use crate::zid::z_id_t;

use crate::door_reads::{Clock, TimeBaseLoan};

/// How an endpoint is bound to its session, sized by the program (`crate::sized_options`): 16
/// bytes on every target, with no padding.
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
unsafe impl crate::sized_in::SizedIn for zext_transfer_binding_options_t {
    const BASE: usize = core::mem::size_of::<Self>();
}

static BINDING_DEFAULTS: Defaults = Defaults::sized::<zext_transfer_binding_options_t>(&[]);

/// Fill in the default binding options: the host's monotonic clock.
///
/// # Safety
/// `this_` is null or holds `struct_size` writable bytes, which the defaults go no further than
/// (`crate::option_defaults::write_defaults`).
#[no_mangle]
pub unsafe extern "C" fn zext_transfer_binding_options_default(
    this_: *mut zext_transfer_binding_options_t,
) {
    // SAFETY: the caller's.
    unsafe { write_defaults(this_.cast(), &BINDING_DEFAULTS) };
}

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

/// What the callbacks and the drive of a binding share.
struct Shared {
    /// The endpoint's state, null once the binding is undone: a callback that comes after finds
    /// nothing to hand on. Locked before the state, never after it.
    endpoint: Mutex<*const Mutex<State>>,
    /// The area the drive copies a sample into before it puts it, and the lock that makes one
    /// drive at a time.
    out: Mutex<Vec<u8>>,
    times: Times,
    /// The session's loan, as a C program copies the struct its header declares.
    session: z_loaned_session_t,
    /// The view a put names each channel's key by, by the channel's place in the protocol's list.
    keys: Vec<z_view_keyexpr_t>,
    /// The text the views are of, never written again: each key and the NUL that ends it.
    _text: Vec<u8>,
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
    /// it. A put no link took to its node is unreachable; one dropped for congestion is put later;
    /// any other the session took, or lost as the network loses one, which the protocol's answers
    /// and times recover.
    fn put(&self, channel: usize, bytes: &[u8], node: Option<z_id_t>) -> Outcome {
        let Some(key) = self.keys.get(channel) else {
            return Outcome::Unreachable;
        };
        let mut report = zext_send_report_t {
            struct_size: core::mem::size_of::<zext_send_report_t>(),
            outcome: ZEXT_SEND_NO_ROUTE,
            reserved: [0; 7],
        };
        // SAFETY: a local the door writes, then moves into the put; the session's loan, a key
        // view of this binding's and the bytes of the call, all live for it.
        let code = unsafe {
            let mut payload: z_owned_bytes_t = core::mem::zeroed();
            let copied =
                crate::bytes::z_bytes_copy_from_buf(&mut payload, bytes.as_ptr(), bytes.len());
            if copied != Z_OK {
                return Outcome::Unreachable;
            }
            let ext = zext_put_options_t {
                destination: node.as_ref().map_or(core::ptr::null(), core::ptr::from_ref),
                report: &mut report,
                ..zext_put_options_t::default()
            };
            zext_put(
                &self.session,
                z_view_keyexpr_loan(key),
                crate::bytes::z_bytes_move(&mut payload),
                core::ptr::null(),
                &ext,
            )
        };
        match (code, report.outcome) {
            // Congestion: the same sample is put again, and a receiver that takes none for its
            // `stall_ms` is given up.
            (_, ZEXT_SEND_DROPPED) => Outcome::Later,
            (Z_OK, outcome) if outcome != ZEXT_SEND_NO_ROUTE => Outcome::Sent,
            _ => Outcome::Unreachable,
        }
    }
}

/// The context of one channel's subscriber.
struct Channel {
    shared: Arc<Shared>,
    at: usize,
}

/// What a bound endpoint holds of its session: the declarations, undone before the endpoint goes.
pub(super) struct Bound {
    shared: Arc<Shared>,
    subscribers: Vec<z_owned_subscriber_t>,
    listener: z_owned_transport_events_listener_t,
}

// SAFETY: the owned declarations are handles the session's doors undo from any thread.
unsafe impl Send for Bound {}

impl Bound {
    /// The binding's clock's now, which the endpoint's times are kept by.
    pub(super) fn now_ms(&self) -> u64 {
        self.shared.times.now_ms()
    }

    /// Undo the binding: no callback hands the endpoint anything once this returns, and the
    /// session holds no declaration of it. Called with no lock of the endpoint held, as a callback
    /// running meanwhile takes that lock.
    fn undo(&mut self) {
        *locked(&self.shared.endpoint) = core::ptr::null();
        // SAFETY: the declarations this binding made, each undone once: a moved gravestone is
        // answered `Z_OK` and nothing more.
        unsafe {
            for subscriber in &mut self.subscribers {
                z_undeclare_subscriber(z_subscriber_move(subscriber));
            }
            z_undeclare_transport_events_listener(z_transport_events_listener_move(
                &mut self.listener,
            ));
        }
        self.subscribers.clear();
    }
}

impl Drop for Bound {
    fn drop(&mut self) {
        self.undo();
    }
}

/// Undo the binding of the endpoint behind `state`, if it is bound: called before the endpoint
/// is let go.
pub(super) fn unbind(state: &Mutex<State>) {
    let bound = locked(state).bound.take();
    drop(bound);
}

/// A sample of a channel's key: received from the node at the far end of its link.
unsafe extern "C" fn on_sample(sample: *const z_loaned_sample_t, context: *mut c_void) {
    let channel = &*context.cast_const().cast::<Channel>();
    let _ = catch(|| {
        let mut peer = z_id_t { id: [0; 16] };
        // A sample of the session's own came over no link.
        if zext_sample_get_link_peer(sample, &mut peer) != Z_OK {
            return;
        }
        let mut data = core::ptr::null();
        let mut len = 0usize;
        if zext_interface_bytes_view(z_sample_payload(sample), &mut data, &mut len) != Z_OK {
            return;
        }
        let payload = bytes_arg(data, len);
        channel.shared.with_state(|state, now_ms| {
            // A sample that is no message of the channel is not the endpoint's to answer.
            let from = Some(node_of(&peer));
            let _ = state.endpoint.receive(channel.at, payload, from, now_ms);
        });
    });
}

/// A channel's subscriber's drop: release its context.
unsafe extern "C" fn on_channel_drop(context: *mut c_void) {
    drop(Box::from_raw(context.cast::<Channel>()));
}

/// A transport of the session opened or closed: a closed one ends every transfer with its node.
unsafe extern "C" fn on_transport(event: *mut z_loaned_transport_event_t, context: *mut c_void) {
    let shared = &*context.cast_const().cast::<Shared>();
    let _ = catch(|| {
        if z_transport_event_kind(event) != Z_SAMPLE_KIND_DELETE {
            return;
        }
        let node = node_of(&z_transport_zid(z_transport_event_transport(event)));
        shared.with_state(|state, now_ms| {
            state.endpoint.node_gone(node, now_ms);
        });
    });
}

/// The transport listener's drop: release its share.
unsafe extern "C" fn on_share_drop(context: *mut c_void) {
    drop(Arc::from_raw(context.cast_const().cast::<Shared>()));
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

/// Bind the endpoint to `session`: the endpoint receives every sample of its channels' keys,
/// `keys[n]` the key of the channel at `n` of the protocol's list (`count` of them, one for
/// each channel), from the node at the far end of the link it came over; a transport of the
/// session closed ends every transfer with its node; and `zext_transfer_endpoint_drive` puts what
/// it owes, to one node over `zext_put`'s destination where the protocol says so. Its times are
/// kept by the clock `options` names (null: the defaults), and the doors that hand it samples,
/// puts or a time are refused on it from now on. The binding lasts until the endpoint is
/// dropped, which undoes it first. `refusal` may be null; when it is not it holds the gravestone
/// on success and the reason on `Z_EINVAL`.
///
/// Returns `Z_ERR_NULL` for a null endpoint, the gravestone, a null session or `keys` with a
/// count, a null key, or a time base that is the gravestone; `Z_EINVAL` for an endpoint bound
/// already, a count that is not the protocol's number of channels, a key that is not UTF-8 or
/// that no put names (empty, or with a wildcard), or a `struct_size` short of the options;
/// `ZEXT_ERR_UNSUPPORTED` for a reserved byte of the options set, a session whose engine names no
/// link's node, and a time base in a build without the time base's doors; `ZEXT_ERR_POLICY_OFF`
/// for a protocol that puts to one node on a session whose `targeted-publication` is off; the
/// code of a declaration the session refused; `Z_OK` otherwise. Nothing is declared on an error.
///
/// # Safety
/// `this_` is null or a loaned endpoint; `session` is null or a loaned session that outlives the
/// endpoint; `keys` is readable for `count` pointers, each null or a NUL-terminated C string;
/// `options` is null or a struct of its `struct_size`; `refusal` is null or writable.
#[no_mangle]
pub unsafe extern "C" fn zext_transfer_endpoint_bind(
    this_: *const super::zext_loaned_transfer_endpoint_t,
    session: *const z_loaned_session_t,
    keys: *const *const c_char,
    count: usize,
    options: *const zext_transfer_binding_options_t,
    refusal: *mut z_owned_string_t,
) -> ZResult {
    guarded(|| {
        clear_refusal(refusal);
        let Some(state) = behind::<State>(super::word(this_)) else {
            return Z_ERR_NULL;
        };
        if session.is_null() || (keys.is_null() && count != 0) {
            return Z_ERR_NULL;
        }
        let options = if options.is_null() {
            zext_transfer_binding_options_t::default()
        } else {
            match crate::sized_in::read_in(options) {
                Ok(options) => options,
                Err(code) => return code,
            }
        };
        if options
            .reserved_size
            .iter()
            .chain(&options.reserved_tail)
            .any(|byte| *byte != 0)
        {
            return ZEXT_ERR_UNSUPPORTED;
        }
        // A core of an earlier minor version leaves both facts as this zeroed struct had them:
        // off, which refuses the binding as a session that carries neither.
        let facts = match crate::e2e::session_facts(session) {
            Ok(facts) => facts,
            Err(code) => return code,
        };
        if !facts.link_peer_carried {
            return ZEXT_ERR_UNSUPPORTED;
        }
        let (channels, to_node) = {
            let state = locked(state);
            if state.bound.is_some() {
                write_refusal(refusal, "the endpoint is bound to a session already");
                return Z_EINVAL;
            }
            let protocol = state.held.protocol();
            let plan = protocol.plan();
            let to_node = Class::ALL
                .into_iter()
                .any(|class| plan.class(class).is_some_and(|row| row.to == To::Node));
            (protocol.channels().len(), to_node)
        };
        if count != channels {
            write_refusal(
                refusal,
                &sentence![
                    "the protocol has ",
                    channels,
                    " channels, and ",
                    count,
                    " keys are named"
                ],
            );
            return Z_EINVAL;
        }
        let keys = if count == 0 {
            &[][..]
        } else {
            core::slice::from_raw_parts(keys, count)
        };
        let mut text = Vec::new();
        for (at, key) in keys.iter().enumerate() {
            if key.is_null() {
                return Z_ERR_NULL;
            }
            match putting_key(*key) {
                Ok(key) => text.extend_from_slice(key.as_bytes()),
                Err(why) => {
                    write_refusal(refusal, &sentence!["the key of channel ", at, " ", why]);
                    return Z_EINVAL;
                }
            }
            text.push(0);
        }
        if to_node && !facts.targeted_publication {
            return ZEXT_ERR_POLICY_OFF;
        }
        let clock = match Clock::of(options.time_base) {
            Ok(clock) => clock,
            Err(code) => return code,
        };
        let mut views = Vec::with_capacity(count);
        // A C string holds no NUL, so the text falls into the keys as they were named.
        for key in text.split(|byte| *byte == 0).take(count) {
            let mut view: z_view_keyexpr_t = core::mem::zeroed();
            let made = z_view_keyexpr_from_substr(&mut view, key.as_ptr().cast(), key.len());
            if made != Z_OK {
                write_refusal(refusal, "a key is not a key expression");
                return Z_EINVAL;
            }
            views.push(view);
        }
        let sample_bytes = locked(state).endpoint.sample_bytes();
        let shared = Arc::new(Shared {
            endpoint: Mutex::new(core::ptr::from_ref(state)),
            out: Mutex::new(vec![0; sample_bytes]),
            times: Times::of(clock),
            session: core::ptr::read(session),
            keys: views,
            _text: text,
        });
        // A binding whose declarations fail is undone as it is dropped, the ones made with it.
        let mut bound = Bound {
            shared: Arc::clone(&shared),
            subscribers: Vec::with_capacity(count),
            listener: core::mem::zeroed(),
        };
        for (at, key) in shared.keys.iter().enumerate() {
            let context = Box::into_raw(Box::new(Channel {
                shared: Arc::clone(&shared),
                at,
            }));
            let mut closure: z_owned_closure_sample_t = core::mem::zeroed();
            // The closure door refuses only a null closure.
            z_closure_sample(
                &mut closure,
                Some(on_sample),
                Some(on_channel_drop),
                context.cast::<c_void>(),
            );
            let mut subscriber: z_owned_subscriber_t = core::mem::zeroed();
            let declared = z_declare_subscriber(
                &shared.session,
                &mut subscriber,
                z_view_keyexpr_loan(key),
                z_closure_sample_move(&mut closure),
                core::ptr::null(),
            );
            if declared != Z_OK {
                return declared;
            }
            bound.subscribers.push(subscriber);
        }
        let mut closure: z_owned_closure_transport_event_t = core::mem::zeroed();
        // The closure door refuses only a null closure.
        z_closure_transport_event(
            &mut closure,
            Some(on_transport),
            Some(on_share_drop),
            Arc::into_raw(Arc::clone(&shared))
                .cast_mut()
                .cast::<c_void>(),
        );
        let listened = z_declare_transport_events_listener(
            &shared.session,
            &mut bound.listener,
            z_closure_transport_event_move(&mut closure),
            core::ptr::null(),
        );
        if listened != Z_OK {
            return listened;
        }
        locked(state).bound = Some(bound);
        Z_OK
    })
}

/// Drive a bound endpoint at its clock's now: let what waited for it happen, and put every sample
/// it owes, saying what came of each; `next_ms` (may be null) receives how many milliseconds of
/// the clock may pass before it is driven again, `UINT64_MAX` while nothing waits. A program
/// drives it after its session's step, after a call that sends or cancels, and when `next_ms`
/// has passed.
///
/// Returns `Z_ERR_NULL` for a null endpoint or the gravestone; `Z_EINVAL` for an endpoint bound
/// to no session; `Z_OK` otherwise.
///
/// # Safety
/// `this_` is null or a loaned endpoint; `next_ms` is null or writable.
#[no_mangle]
pub unsafe extern "C" fn zext_transfer_endpoint_drive(
    this_: *const super::zext_loaned_transfer_endpoint_t,
    next_ms: *mut u64,
) -> ZResult {
    guarded(|| {
        let Some(state) = behind::<State>(super::word(this_)) else {
            return Z_ERR_NULL;
        };
        let Some(shared) = locked(state)
            .bound
            .as_ref()
            .map(|bound| Arc::clone(&bound.shared))
        else {
            return Z_EINVAL;
        };
        let mut out = locked(&shared.out);
        let now_ms = shared.times.now_ms();
        locked(state).endpoint.poll(now_ms);
        loop {
            let owed = {
                let mut state = locked(state);
                state.endpoint.pending(&mut out).map(|put| {
                    let node = match put.to {
                        To::Node => put.node.map(zid_of),
                        To::Key => None,
                    };
                    (put.channel, put.bytes.len(), node)
                })
            };
            let Some((channel, len, node)) = owed else {
                break;
            };
            let outcome = shared.put(channel, out.get(..len).unwrap_or_default(), node);
            locked(state).endpoint.settle(outcome, now_ms);
        }
        if !next_ms.is_null() {
            *next_ms = locked(state)
                .endpoint
                .next_due_ms()
                .map_or(u64::MAX, |due| due.saturating_sub(now_ms));
        }
        Z_OK
    })
}

/// Bound endpoints over sessions of the simulated world, reached as the binding reaches the core:
/// through its C surface (`zext_internal_sim_world_*`), on the world's time base.
#[cfg(all(
    test,
    feature = "peer",
    feature = "config-policy",
    feature = "config-limits",
    feature = "app-transport",
    feature = "session-step",
    feature = "config-drive",
    feature = "multi-thread",
    feature = "time-base"
))]
mod tests {
    use alloc::string::String;
    use core::ffi::CStr;
    use core::sync::atomic::{AtomicUsize, Ordering};

    use super::super::tests::{message, take_text, PLACE_BYTES, PROTOCOL, TARGET};
    use super::super::{
        zext_owned_transfer_endpoint_t, zext_transfer_endpoint_drop,
        zext_transfer_endpoint_event_t, zext_transfer_endpoint_get_next_due,
        zext_transfer_endpoint_give_back, zext_transfer_endpoint_loan, zext_transfer_endpoint_move,
        zext_transfer_endpoint_new_in, zext_transfer_endpoint_next_event,
        zext_transfer_endpoint_next_put, zext_transfer_endpoint_node_gone,
        zext_transfer_endpoint_options_t, zext_transfer_endpoint_poll,
        zext_transfer_endpoint_receive, zext_transfer_endpoint_send, zext_transfer_endpoint_settle,
        zext_transfer_endpoint_shape_t, zext_transfer_put_t, zext_transfer_recipient_t,
        ZEXT_TRANSFER_END_GONE, ZEXT_TRANSFER_EVENT_FAILED, ZEXT_TRANSFER_EVENT_OVER,
        ZEXT_TRANSFER_EVENT_RECEIVED, ZEXT_TRANSFER_EVENT_RECEIVER_ENDED,
        ZEXT_TRANSFER_FAILURE_GONE, ZEXT_TRANSFER_PUT_SENT,
    };
    use super::*;
    use crate::config_policy::zext_config_set_policy;
    use crate::result::ZEXT_ERR_NOT_FOUND;
    use crate::zid::z_info_zid;
    use crate::{
        z_bytes_copy_from_str, z_loaned_config_t, z_owned_session_t, z_put, z_session_loan,
        zp_config_insert,
    };

    const CONTROL: &CStr = c"demo/transfer/control";
    const PIECES: &CStr = c"demo/transfer/pieces";
    const READY: &CStr = c"demo/transfer/ready";

    // The simulated world's C surface, declared as a C program that links the test build declares
    // it: a world is a pointer only.
    extern "C-unwind" {
        fn zext_internal_sim_world_new() -> *mut c_void;
        fn zext_internal_sim_world_drop(world: *mut c_void);
        fn zext_internal_sim_world_time_base(world: *const c_void) -> TimeBaseLoan;
        fn zext_internal_sim_world_configure_next_open(
            world: *const c_void,
            configure: unsafe extern "C-unwind" fn(*mut c_void, *mut z_loaned_config_t),
            context: *mut c_void,
        );
        fn zext_internal_sim_world_listening(world: *const c_void) -> *mut z_owned_session_t;
        fn zext_internal_sim_world_dialling(world: *const c_void) -> *mut z_owned_session_t;
        fn zext_internal_sim_world_turns_until(
            world: *const c_void,
            what: *const c_char,
            done: unsafe extern "C-unwind" fn(*mut c_void) -> bool,
            context: *mut c_void,
        );
        fn zext_internal_sim_world_close(
            world: *const c_void,
            session: *mut z_owned_session_t,
        ) -> ZResult;
        fn zext_internal_sim_world_end(
            world: *const c_void,
            sessions: *const *mut z_owned_session_t,
            count: usize,
        );
    }

    /// A world of the C surface, let go of with the test's frame.
    struct Sim(*mut c_void);

    impl Sim {
        fn new() -> Self {
            // SAFETY: a call of no argument, whose world `drop` lets go of.
            Self(unsafe { zext_internal_sim_world_new() })
        }

        /// Turn the world until `done` holds, failing the test as the world's turns do.
        fn turns_until<F: FnMut() -> bool>(&self, what: &CStr, mut done: F) {
            // SAFETY: a live world, a C string and the closure, lent for the call.
            unsafe {
                zext_internal_sim_world_turns_until(
                    self.0,
                    what.as_ptr(),
                    holds::<F>,
                    core::ptr::from_mut(&mut done).cast(),
                );
            }
        }

        fn close(&self, session: *mut z_owned_session_t) -> ZResult {
            // SAFETY: a live world and a session it handed out.
            unsafe { zext_internal_sim_world_close(self.0, session) }
        }

        /// Let go of `sessions`, then of the world's transports and time base.
        fn end(&self, sessions: &[*mut z_owned_session_t]) {
            // SAFETY: a live world and sessions it handed out, each let go of once, here.
            unsafe { zext_internal_sim_world_end(self.0, sessions.as_ptr(), sessions.len()) }
        }
    }

    impl Drop for Sim {
        fn drop(&mut self) {
            // SAFETY: the world `new` made, let go of once.
            unsafe { zext_internal_sim_world_drop(self.0) }
        }
    }

    /// Whether the closure `context` lends holds.
    unsafe extern "C-unwind" fn holds<F: FnMut() -> bool>(context: *mut c_void) -> bool {
        (*context.cast::<F>())()
    }

    /// What the next open of a world states: its limits, a C string, and its
    /// `targeted-publication`.
    struct Statement {
        limits: String,
        targeted: &'static CStr,
    }

    unsafe extern "C-unwind" fn state(context: *mut c_void, config: *mut z_loaned_config_t) {
        let statement = &*context.cast_const().cast::<Statement>();
        assert_eq!(
            zp_config_insert(
                config,
                crate::config_limits::ZEXT_CONFIG_LIMITS_KEY,
                statement.limits.as_ptr().cast(),
            ),
            Z_OK
        );
        assert_eq!(
            zext_config_set_policy(
                config,
                c"targeted-publication".as_ptr(),
                statement.targeted.as_ptr()
            ),
            Z_OK
        );
    }

    /// A session of `world`, listening or dialling the listener, its `targeted-publication`
    /// stated `targeted`, with room for `subscriptions` subscribers.
    fn open(
        world: &Sim,
        listening: bool,
        targeted: &'static CStr,
        subscriptions: u8,
    ) -> *mut z_owned_session_t {
        let mut statement = Statement {
            limits: alloc::format!("MAX_SUBSCRIPTIONS={subscriptions}\0"),
            targeted,
        };
        // SAFETY: a live world, and a statement that stands until the open it is read in returns.
        unsafe {
            zext_internal_sim_world_configure_next_open(
                world.0,
                state,
                core::ptr::from_mut(&mut statement).cast(),
            );
            if listening {
                zext_internal_sim_world_listening(world.0)
            } else {
                zext_internal_sim_world_dialling(world.0)
            }
        }
    }

    /// An endpoint of the test protocol known by `me`, receiving one message at once.
    unsafe fn endpoint(me: u64, storage: &mut [u8]) -> zext_owned_transfer_endpoint_t {
        let shape = zext_transfer_endpoint_shape_t {
            messages: 1,
            receivers: 1,
            places: 1,
            place_bytes: PLACE_BYTES,
            ..zext_transfer_endpoint_shape_t::default()
        };
        let options = zext_transfer_endpoint_options_t {
            me,
            piece_bytes: 10,
            continues: 1,
            ..zext_transfer_endpoint_options_t::default()
        };
        let mut this: zext_owned_transfer_endpoint_t = core::mem::zeroed();
        assert_eq!(
            zext_transfer_endpoint_new_in(
                &mut this,
                storage.as_mut_ptr(),
                storage.len(),
                &shape,
                PROTOCOL.as_ptr().cast(),
                &options,
                core::ptr::null_mut(),
            ),
            Z_OK
        );
        this
    }

    /// Bind `this` to `session` with `keys` and `options`: the code and the refusal.
    unsafe fn bind(
        this: &zext_owned_transfer_endpoint_t,
        session: *const z_loaned_session_t,
        keys: &[*const c_char],
        options: &zext_transfer_binding_options_t,
    ) -> (ZResult, String) {
        let mut refusal: z_owned_string_t = core::mem::zeroed();
        let code = zext_transfer_endpoint_bind(
            zext_transfer_endpoint_loan(this),
            session,
            keys.as_ptr(),
            keys.len(),
            options,
            &mut refusal,
        );
        (code, take_text(&mut refusal))
    }

    /// A node of the world with an endpoint bound to its session on the world's time base.
    struct End {
        session: *mut z_owned_session_t,
        this: zext_owned_transfer_endpoint_t,
        _storage: Vec<u8>,
    }

    impl End {
        unsafe fn bound(world: &Sim, session: *mut z_owned_session_t, me: u64) -> Self {
            let mut storage = vec![0u8; PLACE_BYTES];
            let this = endpoint(me, &mut storage);
            let options = zext_transfer_binding_options_t {
                time_base: zext_internal_sim_world_time_base(world.0),
                ..zext_transfer_binding_options_t::default()
            };
            let (code, said) = bind(
                &this,
                z_session_loan(session),
                &[CONTROL.as_ptr(), PIECES.as_ptr()],
                &options,
            );
            assert_eq!(code, Z_OK, "{said}");
            Self {
                session,
                this,
                _storage: storage,
            }
        }

        fn loan(&self) -> *const super::super::zext_loaned_transfer_endpoint_t {
            // SAFETY: a cast of a live endpoint of this frame's.
            unsafe { zext_transfer_endpoint_loan(&self.this) }
        }

        fn drive(&self) {
            // SAFETY: a live bound endpoint.
            assert_eq!(
                unsafe { zext_transfer_endpoint_drive(self.loan(), core::ptr::null_mut()) },
                Z_OK
            );
        }

        /// Every event since the last read, each message received given back.
        fn events(&self) -> Vec<(zext_transfer_endpoint_event_t, Vec<u8>)> {
            let mut events = Vec::new();
            loop {
                let mut event = zext_transfer_endpoint_event_t::default();
                // SAFETY: a live endpoint and a local event of this build's size.
                if unsafe { zext_transfer_endpoint_next_event(self.loan(), &mut event) } != Z_OK {
                    return events;
                }
                let mut whole = Vec::new();
                if event.kind == ZEXT_TRANSFER_EVENT_RECEIVED {
                    // SAFETY: the message lies in the storage until it is given back, below.
                    whole = unsafe { bytes_arg(event.whole, event.whole_len) }.to_vec();
                    // SAFETY: as above.
                    assert_eq!(
                        unsafe { zext_transfer_endpoint_give_back(self.loan(), event.place, 0) },
                        Z_OK
                    );
                }
                events.push((event, whole));
            }
        }

        fn zid(&self) -> z_id_t {
            // SAFETY: a live session of the world's.
            unsafe { z_info_zid(z_session_loan(self.session)) }
        }

        /// Send `whole` to the endpoint of `to`, known as 2.
        fn send(&self, whole: &[u8], to: &End) {
            let recipients = [zext_transfer_recipient_t {
                number: 2,
                node: to.zid(),
            }];
            // SAFETY: a live endpoint, the message left as it is until the test ends, and a local
            // list.
            let code = unsafe {
                zext_transfer_endpoint_send(
                    self.loan(),
                    whole.as_ptr(),
                    whole.len(),
                    TARGET,
                    recipients.as_ptr(),
                    recipients.len(),
                    core::ptr::null_mut(),
                    core::ptr::null_mut(),
                )
            };
            assert_eq!(code, Z_OK);
        }

        /// Drop the endpoint, which undoes its binding, then the session.
        fn end(mut self, world: &Sim) {
            // SAFETY: the endpoint of this frame's, dropped once.
            unsafe { zext_transfer_endpoint_drop(zext_transfer_endpoint_move(&mut self.this)) };
            world.end(&[self.session]);
        }
    }

    unsafe extern "C" fn heard(_: *const z_loaned_sample_t, context: *mut c_void) {
        (*context.cast_const().cast::<AtomicUsize>()).fetch_add(1, Ordering::SeqCst);
    }

    /// Wait until `from`'s puts reach `to`: a subscriber `to` declares after its binding's is
    /// heard, and the link carries declarations in order, so `from` knows the binding's too.
    unsafe fn ready(world: &Sim, from: &End, to: &End) {
        let count = AtomicUsize::new(0);
        let mut closure: z_owned_closure_sample_t = core::mem::zeroed();
        z_closure_sample(
            &mut closure,
            Some(heard),
            None,
            core::ptr::from_ref(&count).cast_mut().cast(),
        );
        let mut view: z_view_keyexpr_t = core::mem::zeroed();
        let ready = READY.to_bytes();
        assert_eq!(
            z_view_keyexpr_from_substr(&mut view, ready.as_ptr().cast(), ready.len()),
            Z_OK
        );
        let mut subscriber: z_owned_subscriber_t = core::mem::zeroed();
        assert_eq!(
            z_declare_subscriber(
                z_session_loan(to.session),
                &mut subscriber,
                z_view_keyexpr_loan(&view),
                z_closure_sample_move(&mut closure),
                core::ptr::null(),
            ),
            Z_OK
        );
        world.turns_until(c"the link", || {
            let mut payload: z_owned_bytes_t = core::mem::zeroed();
            assert_eq!(z_bytes_copy_from_str(&mut payload, c"x".as_ptr()), Z_OK);
            z_put(
                z_session_loan(from.session),
                z_view_keyexpr_loan(&view),
                crate::bytes::z_bytes_move(&mut payload),
                core::ptr::null(),
            );
            count.load(Ordering::SeqCst) > 0
        });
        z_undeclare_subscriber(z_subscriber_move(&mut subscriber));
    }

    /// Two endpoints bound to the sessions of a link move a message of five pieces, the offer and
    /// the word on the end put to the control key and every piece to the receiving node alone,
    /// with no sample handed to either by the test: the receiver gets the message whole and the
    /// sender hears it is over. Turned red by a binding that hands a sample on from no node (the
    /// receiver answers no one), puts a piece to the key or to no node, or settles a put wrongly.
    #[test]
    fn bound_endpoints_move_a_message_over_their_sessions() {
        let world = Sim::new();
        // SAFETY: every endpoint and session is let go of before the world ends.
        unsafe {
            let sender = End::bound(&world, open(&world, true, c"on", 4), 1);
            let receiver = End::bound(&world, open(&world, false, c"on", 4), 2);
            ready(&world, &sender, &receiver);
            let whole = message(50);
            sender.send(&whole, &receiver);
            let mut received = Vec::new();
            let mut over = false;
            world.turns_until(c"the message moved", || {
                sender.drive();
                receiver.drive();
                for (event, bytes) in receiver.events() {
                    if event.kind == ZEXT_TRANSFER_EVENT_RECEIVED {
                        received.push(bytes);
                    }
                }
                over |= sender
                    .events()
                    .iter()
                    .any(|(event, _)| event.kind == ZEXT_TRANSFER_EVENT_OVER);
                !received.is_empty() && over
            });
            assert_eq!(received, [whole], "the message, received once and whole");
            sender.end(&world);
            receiver.end(&world);
        }
    }

    /// A transport closed ends the transfer with its node at once: a sender whose receiver's
    /// session closes after the offer is told the receiver is gone, and a receiver holding an
    /// offer whose sender's session closes fails the transfer as gone. Turned red by a binding
    /// that listens to no transport, or takes an opened one for a closed one.
    #[test]
    fn a_closed_transport_ends_the_transfer_at_either_end() {
        // The receiver goes.
        let world = Sim::new();
        // SAFETY: every endpoint and session is let go of before the world ends.
        unsafe {
            let sender = End::bound(&world, open(&world, true, c"on", 4), 1);
            let receiver = End::bound(&world, open(&world, false, c"on", 4), 2);
            ready(&world, &sender, &receiver);
            let whole = message(50);
            sender.send(&whole, &receiver);
            sender.drive();
            assert_eq!(world.close(receiver.session), Z_OK);
            let mut ends = Vec::new();
            world.turns_until(c"the receiver gone", || {
                ends.extend(
                    sender
                        .events()
                        .into_iter()
                        .filter(|(event, _)| event.kind == ZEXT_TRANSFER_EVENT_RECEIVER_ENDED)
                        .map(|(event, _)| event.end),
                );
                !ends.is_empty()
            });
            assert_eq!(ends, [ZEXT_TRANSFER_END_GONE]);
            sender.end(&world);
            receiver.end(&world);
        }

        // The sender goes.
        let world = Sim::new();
        // SAFETY: as above.
        unsafe {
            let sender = End::bound(&world, open(&world, true, c"on", 4), 1);
            let receiver = End::bound(&world, open(&world, false, c"on", 4), 2);
            ready(&world, &sender, &receiver);
            let whole = message(50);
            sender.send(&whole, &receiver);
            sender.drive();
            let mut due = 0u64;
            world.turns_until(c"the offer received", || {
                zext_transfer_endpoint_get_next_due(receiver.loan(), &mut due) == Z_OK
            });
            assert_eq!(world.close(sender.session), Z_OK);
            let mut failures = Vec::new();
            world.turns_until(c"the sender gone", || {
                failures.extend(
                    receiver
                        .events()
                        .into_iter()
                        .filter(|(event, _)| event.kind == ZEXT_TRANSFER_EVENT_FAILED)
                        .map(|(event, _)| event.failure),
                );
                !failures.is_empty()
            });
            assert_eq!(failures, [ZEXT_TRANSFER_FAILURE_GONE]);
            sender.end(&world);
            receiver.end(&world);
        }
    }

    /// A binding is refused what it cannot carry, nothing declared: a null endpoint or session, a
    /// count of keys that is not the protocol's channels, a key with a wildcard, a reserved byte,
    /// a protocol that puts to one node on a session whose `targeted-publication` is off, and an
    /// endpoint bound already. An unbound endpoint is not driven, and a bound one is not handed
    /// samples, puts or the time, while what is left to the program still answers. The drop undoes
    /// the binding: a second endpoint binds in the two subscribers the session has room for, which
    /// the first held. The CONTROL is the same binding on that session, taken.
    #[test]
    fn a_binding_is_refused_what_it_cannot_carry() {
        let world = Sim::new();
        // SAFETY: every endpoint and session is let go of before the world ends.
        unsafe {
            let on = open(&world, true, c"on", 2);
            let off = open(&world, false, c"off", 2);
            let zs = z_session_loan(on);
            let keys = [CONTROL.as_ptr(), PIECES.as_ptr()];
            let defaults = zext_transfer_binding_options_t::default();
            let mut storage = vec![0u8; PLACE_BYTES];
            let mut this = endpoint(1, &mut storage);

            let gravestone: zext_owned_transfer_endpoint_t = core::mem::zeroed();
            assert_eq!(bind(&gravestone, zs, &keys, &defaults).0, Z_ERR_NULL);
            assert_eq!(
                bind(&this, core::ptr::null(), &keys, &defaults).0,
                Z_ERR_NULL
            );
            let (code, said) = bind(&this, zs, &keys[..1], &defaults);
            assert_eq!(code, Z_EINVAL);
            assert_eq!(said, "the protocol has 2 channels, and 1 keys are named");
            let (code, said) = bind(
                &this,
                zs,
                &[CONTROL.as_ptr(), c"demo/*".as_ptr()],
                &defaults,
            );
            assert_eq!(code, Z_EINVAL);
            assert_eq!(
                said,
                "the key of channel 1 holds a wildcard, which no put names"
            );
            let reserved = zext_transfer_binding_options_t {
                reserved_tail: [1; 8 - core::mem::size_of::<usize>()],
                reserved_size: [1; 8 - core::mem::size_of::<usize>()],
                ..defaults
            };
            if core::mem::size_of::<usize>() < 8 {
                assert_eq!(bind(&this, zs, &keys, &reserved).0, ZEXT_ERR_UNSUPPORTED);
            }
            assert_eq!(
                bind(&this, z_session_loan(off), &keys, &defaults).0,
                ZEXT_ERR_POLICY_OFF
            );
            assert_eq!(
                zext_transfer_endpoint_drive(
                    zext_transfer_endpoint_loan(&this),
                    core::ptr::null_mut()
                ),
                Z_EINVAL,
                "an endpoint bound to no session is not driven"
            );

            // The CONTROL: the same binding, on the session that admits it.
            let (code, said) = bind(&this, zs, &keys, &defaults);
            assert_eq!(code, Z_OK, "{said}");
            let (code, said) = bind(&this, zs, &keys, &defaults);
            assert_eq!(code, Z_EINVAL);
            assert_eq!(said, "the endpoint is bound to a session already");

            let loan = zext_transfer_endpoint_loan(&this);
            let node = z_id_t { id: [7; 16] };
            assert_eq!(
                zext_transfer_endpoint_receive(loan, 0, [1u8].as_ptr(), 1, &node, 0),
                Z_EINVAL
            );
            assert_eq!(zext_transfer_endpoint_node_gone(loan, &node, 0), Z_EINVAL);
            assert_eq!(zext_transfer_endpoint_poll(loan, 0), Z_EINVAL);
            let mut put = zext_transfer_put_t::default();
            assert_eq!(zext_transfer_endpoint_next_put(loan, &mut put), Z_EINVAL);
            assert_eq!(
                zext_transfer_endpoint_settle(loan, ZEXT_TRANSFER_PUT_SENT, 0),
                Z_EINVAL
            );
            let mut due = 0u64;
            assert_eq!(
                zext_transfer_endpoint_get_next_due(loan, &mut due),
                ZEXT_ERR_NOT_FOUND
            );
            let mut next_ms = 0u64;
            assert_eq!(zext_transfer_endpoint_drive(loan, &mut next_ms), Z_OK);
            assert_eq!(next_ms, u64::MAX, "nothing waits");

            zext_transfer_endpoint_drop(zext_transfer_endpoint_move(&mut this));
            let mut storage = vec![0u8; PLACE_BYTES];
            let mut again = endpoint(1, &mut storage);
            let (code, said) = bind(&again, zs, &keys, &defaults);
            assert_eq!(code, Z_OK, "the drop gave the subscribers back: {said}");
            zext_transfer_endpoint_drop(zext_transfer_endpoint_move(&mut again));
            world.end(&[on, off]);
        }
    }
}
