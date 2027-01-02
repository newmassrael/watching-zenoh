// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `wz_capi_c_transfer_endpoint_*`: the endpoint of a transfer protocol, the node that sends and
//! receives messages larger than a sample as a protocol the program describes says. A wz-own door
//! zenoh-c has no counterpart of, behind `transfer-endpoint`, off by default.
//!
//! The doors are the pico ABI's `zext_transfer_endpoint_*` under this library's names and result
//! codes: the body of every door, the structs it reads and writes and the numbers it takes are the
//! pico ABI's file (`body`), which this module takes in by `#[path]`, so the two libraries cannot
//! differ in what an endpoint does. What is this module's own is the names, the codes (`codes`),
//! and the ownership of the handle by this library's rule (`crate::abi`).
//!
//! An endpoint may be bound to a session (`binding`, the pico ABI's file too), which then carries
//! its samples and keeps its time; what is this library's own of a binding is the doors of a
//! session it is made of (`port`): a subscriber, a watch of its transports and a put to one node.

use std::ffi::{c_char, c_void};

use crate::abi::{check_owned, retire, z_owned_string_t, Handle};
use crate::ffi::guarded;
use crate::handle_word::{adopt_in, behind, bytes_arg, free_held, locked, utf8_arg};
use crate::option_defaults::write_defaults;
use crate::result::ZResult;
use crate::sized::Out;
use crate::sized_in::read_in;
use crate::string::{clear_refusal, tell_refusal, write_refusal};
use crate::zid::z_id_t;

#[path = "../../wz-capi-pico/src/transfer_endpoint/body.rs"]
mod body;

#[path = "../../wz-capi-pico/src/transfer_endpoint/binding.rs"]
mod binding;

pub(crate) use body::*;

/// The codes of this ABI the body answers with.
mod codes {
    use crate::result::{
        WZ_CAPI_C_E_FULL, WZ_CAPI_C_E_NOT_FOUND, WZ_CAPI_C_E_UNSUPPORTED, Z_EDESERIALIZE, Z_EINVAL,
        Z_ENULL, Z_EPARSE, Z_OK,
    };

    pub(super) use crate::result::ZResult;

    pub(super) const OK: ZResult = Z_OK;
    /// A null argument, or the gravestone.
    pub(super) const NULL: ZResult = Z_ENULL;
    /// An argument the door does not take.
    pub(super) const INVALID: ZResult = Z_EINVAL;
    /// Nothing of what the door names is there.
    pub(super) const NOT_FOUND: ZResult = WZ_CAPI_C_E_NOT_FOUND;
    /// A protocol, or options, no endpoint is made of; the refusal says why. A protocol is a
    /// document the program hands over, refused as a segment sender's profile is.
    pub(super) const REFUSED: ZResult = Z_EPARSE;
    /// A reserved byte set.
    pub(super) const UNSUPPORTED: ZResult = WZ_CAPI_C_E_UNSUPPORTED;
    /// No room for another message or receiver.
    pub(super) const FULL: ZResult = WZ_CAPI_C_E_FULL;
    /// No room on the heap for what the door makes, which there may be once some is given back.
    pub(super) const NO_MEMORY: ZResult = WZ_CAPI_C_E_FULL;
    /// A payload that is no message of its channel.
    pub(super) const WIRE: ZResult = Z_EDESERIALIZE;

    /// Storage of the program's of `len` bytes, short of the `need` the endpoint takes: this ABI
    /// tells a refusal by its code alone.
    pub(super) fn short_storage(need: usize, len: usize) -> ZResult {
        let _ = (need, len);
        INVALID
    }
}

/// What binds an endpoint to a session: the binding's.
type Bound = Option<binding::Bound>;

/// The doors of this ABI a binding is made of, under the names the binding calls them by.
mod port {
    use super::binding::LINKS_NAMED;
    use wz_app_frame::transfer_endpoint::Outcome;
    use wz_capi_port::FanoutError;
    use wz_host_sync::ThreadsMutex;
    use wz_session_core::bounded::heap_rows;
    use wz_session_core::session_zid::SessionZid;

    pub(super) use crate::abi::{
        z_loaned_sample_t, z_loaned_session_t, z_owned_closure_sample_t, z_owned_subscriber_t,
        z_view_keyexpr_t,
    };
    pub(super) use crate::keyexpr::z_view_keyexpr_from_substr;
    pub(super) use crate::result::WZ_CAPI_C_E_POLICY_OFF as POLICY_OFF;
    pub(super) use crate::sub::z_closure_sample;

    use super::codes::{ZResult, NO_MEMORY, NULL, OK};
    use super::z_id_t;
    use crate::abi::{
        z_moved_bytes_t, z_moved_closure_sample_t, z_moved_subscriber_t, z_owned_bytes_t,
    };
    use crate::declared::{Declared, FaceWatch};
    use crate::keyexpr::z_view_keyexpr_loan;
    use crate::result::watch_refusal;
    use crate::sub::{z_declare_subscriber, z_undeclare_subscriber};
    use wz_capi_port::SessionApi;
    use wz_session_core::face::{FaceEventKind, FaceEventSink, FaceSnapshot};
    use wz_session_core::kept::Shared;
    use wz_session_core::link_report::{LinkOutcome, LinkReport};
    use wz_session_core::link_restriction::LinkSlot;
    use wz_session_core::publish_options::PublishOptions;

    /// What a binding asks of its session.
    pub(super) struct Facts {
        /// Whether the session's engine names the node at the far end of the link each sample came
        /// over: this library's engine does, in a build with the endpoint.
        pub(super) link_peer_carried: bool,
        /// Whether a put may be addressed to one node (`targeted-publication`).
        pub(super) targeted_publication: bool,
    }

    /// What the core answers a binding of a session opened without it: no open of this library
    /// names the behaviours a session is opened with, so every session is admitted.
    ///
    /// # Safety
    /// `session` is a loaned session.
    pub(super) unsafe fn admits(_session: *const z_loaned_session_t) -> ZResult {
        OK
    }

    /// What `session` carries for a binding; `Err` with the code of a session that is gone.
    ///
    /// # Safety
    /// `session` is a loaned session.
    pub(super) unsafe fn facts(session: *const z_loaned_session_t) -> Result<Facts, ZResult> {
        let held = crate::session::session_handle(session).ok_or(NULL)?;
        Ok(Facts {
            link_peer_carried: true,
            targeted_publication: held.session_policy().targeted_publication(),
        })
    }

    /// A callback's body, a panic in it stopped at the C boundary it was called across.
    pub(super) fn catch<R>(body: impl FnOnce() -> R) -> Option<R> {
        crate::ffi::guard_val(None, || Some(body()))
    }

    /// Whether the subscribers of a binding are handed the samples of other nodes alone.
    pub(super) const HEARS_OTHERS_ALONE: bool = true;

    /// What a binding keeps of whether its log was told of what it says once.
    pub(super) type Told = bool;

    /// Whether the log is told of any.
    pub(super) const TELLS: bool = wz_session_core::diag::WRITES;

    /// Write `text` to the library's log as a warning.
    pub(super) fn warn(text: &str) {
        wz_session_core::diag_warn!("{text}");
    }

    /// Declare `subscriber` on `key`, handing it `closure` ([`HEARS_OTHERS_ALONE`]).
    ///
    /// # Safety
    /// `session` is a loaned session; `key` a view of a live key.
    pub(super) unsafe fn declare_subscriber(
        session: &z_loaned_session_t,
        subscriber: &mut z_owned_subscriber_t,
        key: &z_view_keyexpr_t,
        closure: &mut z_owned_closure_sample_t,
    ) -> ZResult {
        let mut stated = crate::sub::z_subscriber_options_t {
            allowed_origin: crate::publisher::ZC_LOCALITY_REMOTE,
        };
        z_declare_subscriber(
            session,
            subscriber,
            z_view_keyexpr_loan(key),
            core::ptr::from_mut(closure).cast::<z_moved_closure_sample_t>(),
            &mut stated,
        )
    }

    /// Undeclare `subscriber`, leaving the gravestone, which a second undeclaration takes as done.
    ///
    /// # Safety
    /// `subscriber` is one this ABI declared, or the gravestone.
    pub(super) unsafe fn undeclare_subscriber(subscriber: &mut z_owned_subscriber_t) {
        z_undeclare_subscriber(core::ptr::from_mut(subscriber).cast::<z_moved_subscriber_t>());
    }

    /// A watch of the session's transports ([`watch_closed`]), which stops as it is let go of.
    pub(super) type ClosedWatch = Declared<FaceWatch>;

    /// Tell `told` the node of each transport of the session that closes from now on, until the
    /// watch is let go of; `Err` with the code of the watch refused, `told` let go of. The
    /// session's engine is watched itself: the listener zenoh-c declares over the same watch is of
    /// its unstable API, which a build may leave out.
    ///
    /// # Safety
    /// `session` is a loaned session.
    pub(super) unsafe fn watch_closed<F: Fn(z_id_t) + Send + Sync + 'static>(
        session: &z_loaned_session_t,
        told: F,
    ) -> Result<ClosedWatch, ZResult> {
        let engine = crate::session::session_handle(session)
            .ok_or(NULL)?
            .engine();
        let sink = Shared::try_boxed(move |kind: FaceEventKind, transport: &FaceSnapshot| {
            // A link lost under a transport that stands closes no transport.
            if matches!(kind, FaceEventKind::Down) {
                told(z_id_t { id: transport.zid });
            }
        })
        .map_err(|_| NO_MEMORY)?;
        let watcher = SessionApi::watch_faces(&*engine, FaceEventSink::of_shared(sink)).map_err(
            |refusal| match refusal {
                wz_capi_port::Refusal::NoRoom => NO_MEMORY,
                refusal => watch_refusal(refusal),
            },
        )?;
        Ok(Declared {
            engine,
            row: FaceWatch(watcher),
        })
    }

    /// The node at the far end of the link `sample` came over; `None` for one that came over a
    /// group, and for a sample of the session's own, which came over no link.
    ///
    /// # Safety
    /// `sample` is a loaned sample of this ABI's.
    pub(super) unsafe fn link_peer(sample: *const z_loaned_sample_t) -> Option<z_id_t> {
        crate::sample::link_peer(sample).map(|zid| z_id_t::from_wire(zid.as_slice()))
    }

    /// The bytes of `sample`'s payload, lent for the callback.
    ///
    /// # Safety
    /// `sample` is a loaned sample of this ABI's, which outlives the bytes.
    pub(super) unsafe fn payload<'a>(sample: *const z_loaned_sample_t) -> Option<&'a [u8]> {
        crate::bytes::bytes_slice(crate::sample::z_sample_payload(sample))
    }

    /// The links the last put was made for, as the engine reports each. Made once, when the binding
    /// is.
    pub(super) struct PutLinks(ThreadsMutex<Noted>);

    struct Noted {
        /// The first links noted, and what came of the put on each.
        named: Vec<(Option<z_id_t>, LinkOutcome)>,
        /// The ones past them, counted alone.
        past: usize,
    }

    impl PutLinks {
        /// Room for the links of a put, none noted yet; `None` where the heap has none for it.
        pub(super) fn empty() -> Option<Self> {
            Some(Self(ThreadsMutex::for_threads(Noted {
                named: heap_rows(LINKS_NAMED).ok()?,
                past: 0,
            })))
        }

        /// Note the links of another put.
        fn clear(&mut self) {
            let mut noted = self.0.lock();
            noted.named.clear();
            noted.past = 0;
        }

        /// Whether a link was there for the put: a send past those told apart counts as one's.
        pub(super) fn linked(&self) -> bool {
            let noted = self.0.lock();
            let mut named = noted.named.iter();
            noted.past > 0 || named.any(|(_, outcome)| *outcome != LinkOutcome::NoRoute)
        }

        /// The node at the far end of each link, `None` for a group or a peer that named none, and
        /// what came of the put on it. The ones past those told apart are one link that had no
        /// room.
        pub(super) fn each(&self) -> impl Iterator<Item = (Option<z_id_t>, Outcome)> + '_ {
            let link = |at: usize| {
                let noted = self.0.lock();
                let past =
                    (at == noted.named.len() && noted.past > 0).then_some((None, Outcome::Later));
                let named = noted.named.get(at).map(|(node, outcome)| {
                    let outcome = match outcome {
                        LinkOutcome::Sent => Outcome::Sent,
                        LinkOutcome::Dropped => Outcome::Later,
                        LinkOutcome::NoRoute | LinkOutcome::Aborted | LinkOutcome::Refused(_) => {
                            Outcome::Unreachable
                        }
                    };
                    (*node, outcome)
                });
                named.or(past)
            };
            (0..=LINKS_NAMED).map_while(link)
        }
    }

    impl LinkReport for PutLinks {
        fn note(
            &self,
            _slot: Option<LinkSlot>,
            node: Option<&SessionZid>,
            outcome: LinkOutcome,
        ) -> Option<usize> {
            let mut noted = self.0.lock();
            let at = noted.named.len();
            if at < LINKS_NAMED {
                let node = node.map(|node| z_id_t::from_wire(node.as_slice()));
                noted.named.push((node, outcome));
                Some(at)
            } else {
                noted.past += 1;
                Some(LINKS_NAMED)
            }
        }

        fn settle(&self, entry: usize, outcome: LinkOutcome) {
            if let Some((_, noted)) = self.0.lock().named.get_mut(entry) {
                *noted = outcome;
            }
        }
    }

    /// What came of a put the session's fan-out answered `sent` of ([`Outcome::of_put`]), a link
    /// there for it where `linked`: short of room where a link that is up had none, whether the put was dropped, waited
    /// its time out, was not let wait, spent its retry or is to come again.
    pub(super) fn outcome_of(sent: Result<usize, FanoutError>, linked: bool) -> Outcome {
        let (took, no_room) = match sent {
            // `PutLinks::each` says which of the links did not take it.
            Ok(_) | Err(FanoutError::TookInPart | FanoutError::LostInPart) => (true, false),
            Err(
                FanoutError::HeldConduit
                | FanoutError::RetrySpent
                | FanoutError::Expired
                | FanoutError::NoRoom
                | FanoutError::ComesBack
                | FanoutError::NotBegun,
            ) => (false, true),
            Err(
                FanoutError::ExceedsCapacity
                | FanoutError::NotHonoured(_)
                | FanoutError::RetriedChain
                | FanoutError::NoPush
                | FanoutError::EntityGone
                | FanoutError::SessionClosed
                | FanoutError::LinkLost,
            ) => (false, false),
        };
        Outcome::of_put(took, linked, no_room)
    }

    /// Put `bytes` on `key`, to `node` alone where it names one, and say what came of it: a put
    /// addressed to a node no established link of the session reaches, or that the session's
    /// `targeted-publication` refuses, is sent nothing and is unreachable; any other is as
    /// [`outcome_of`] reads the session's answer. `links`, where the caller asks it, says what came
    /// of it on each link; without it a put the session took counts as one a link was there for.
    /// `targeted-publication` says whether a program may name a node, and is not asked of one the
    /// endpoint chose itself, where `alone`.
    ///
    /// # Safety
    /// `session` is a loaned session; `key` a view of a live key.
    pub(super) unsafe fn put(
        session: &z_loaned_session_t,
        key: &z_view_keyexpr_t,
        bytes: &[u8],
        node: Option<z_id_t>,
        alone: bool,
        links: Option<&mut PutLinks>,
    ) -> Outcome {
        let links = links.map(|links| {
            links.clear();
            &*links
        });
        let Some(held) = crate::session::session_handle(session) else {
            return Outcome::Unreachable;
        };
        let target_peer = match node {
            Some(id) => {
                let Ok(zid) = SessionZid::new(&id.id) else {
                    return Outcome::Unreachable;
                };
                let admitted = alone
                    || wz_session_core::peer_target::admit_publication_by(
                        Some(zid.as_slice()),
                        held.session_policy(),
                    )
                    .is_ok();
                if !admitted || !SessionApi::reaches_node(held.engine_ref(), zid.as_slice(), false)
                {
                    return Outcome::Unreachable;
                }
                Some(zid)
            }
            None => None,
        };
        let mut payload: z_owned_bytes_t = core::mem::zeroed();
        if crate::bytes::z_bytes_copy_from_buf(&mut payload, bytes.as_ptr(), bytes.len())
            != super::codes::OK
        {
            return Outcome::Unreachable;
        }
        let statement = match links {
            Some(links) => PublishOptions::default().with_link_report(links),
            None => PublishOptions::default(),
        };
        let statement = match target_peer {
            Some(zid) => statement.with_target_peer(zid),
            None => statement,
        };
        let mut options: crate::put::z_put_options_t = core::mem::zeroed();
        crate::put::z_put_options_default(&mut options);
        // An endpoint's puts are for other nodes: the session's own subscribers, the endpoint's
        // among them, are not handed them.
        options.allowed_destination = crate::publisher::ZC_LOCALITY_REMOTE;
        match crate::put::put_published(
            session,
            z_view_keyexpr_loan(key),
            core::ptr::from_mut(&mut payload).cast::<z_moved_bytes_t>(),
            &mut options,
            Ok(statement),
        ) {
            Ok(sent) => outcome_of(sent, links.is_none_or(PutLinks::linked)),
            Err(_) => Outcome::Unreachable,
        }
    }

    /// The time base a binding is handed, by pointer: this library's loan in a build with the time
    /// base's doors, and in one without, where no program can make one, a pointer only ever null.
    #[cfg(feature = "time-base")]
    pub(super) type TimeBaseLoan = *const crate::time_base::wz_capi_c_loaned_time_base_t;
    /// The time base a binding is handed, by pointer: this library's loan in a build with the time
    /// base's doors, and in one without, where no program can make one, a pointer only ever null.
    #[cfg(not(feature = "time-base"))]
    pub(super) type TimeBaseLoan = *const std::ffi::c_void;

    /// The clock a binding keeps its endpoint's times by: the program's time base, held, or the
    /// host's monotonic clock from the bind.
    pub(super) enum Clock {
        #[cfg(feature = "time-base")]
        Program(wz_node_time::time_base::TimeBaseHold),
        Host(wz_host_sync::Instant),
    }

    impl Clock {
        /// The clock of `time_base`: a hold of it, or the host's clock from now for a null one.
        /// `Err` with `NULL` for the gravestone, and in a build without the time base's doors
        /// `UNSUPPORTED` for any time base at all.
        ///
        /// # Safety
        /// `time_base` is null or a loan of a live time base.
        pub(super) unsafe fn of(time_base: TimeBaseLoan) -> Result<Self, ZResult> {
            if time_base.is_null() {
                return Ok(Self::Host(wz_host_sync::Instant::now()));
            }
            #[cfg(feature = "time-base")]
            {
                crate::time_base::hold_of(time_base)
                    .map(|hold| Self::Program(wz_node_time::time_base::TimeBaseHold::clone(&hold)))
                    .ok_or(NULL)
            }
            #[cfg(not(feature = "time-base"))]
            {
                Err(super::codes::UNSUPPORTED)
            }
        }

        /// Whole milliseconds from the clock's origin.
        pub(super) fn now_ms64(&self) -> Option<u64> {
            match self {
                #[cfg(feature = "time-base")]
                Self::Program(hold) => Some(hold.now_ns() / 1_000_000),
                Self::Host(origin) => {
                    Some(u64::try_from(origin.elapsed().as_millis()).unwrap_or(u64::MAX))
                }
            }
        }
    }
}

/// `zext_transfer_class_t` under this library's name.
pub type wz_capi_c_transfer_class_t = zext_transfer_class_t;
/// `zext_transfer_to_t` under this library's name.
pub type wz_capi_c_transfer_to_t = zext_transfer_to_t;
/// `zext_transfer_put_outcome_t` under this library's name.
pub type wz_capi_c_transfer_put_outcome_t = zext_transfer_put_outcome_t;
/// `zext_transfer_endpoint_event_kind_t` under this library's name.
pub type wz_capi_c_transfer_endpoint_event_kind_t = zext_transfer_endpoint_event_kind_t;
/// `zext_transfer_endpoint_end_t` under this library's name.
pub type wz_capi_c_transfer_endpoint_end_t = zext_transfer_endpoint_end_t;
/// `zext_transfer_answer_t` under this library's name.
pub type wz_capi_c_transfer_answer_t = zext_transfer_answer_t;
/// `zext_transfer_failure_t` under this library's name.
pub type wz_capi_c_transfer_failure_t = zext_transfer_failure_t;
/// `zext_transfer_abort_reason_t` under this library's name.
pub type wz_capi_c_transfer_abort_reason_t = zext_transfer_abort_reason_t;
/// `zext_transfer_has_t` under this library's name.
pub type wz_capi_c_transfer_has_t = zext_transfer_has_t;
/// `zext_transfer_endpoint_shape_t` under this library's name.
pub type wz_capi_c_transfer_endpoint_shape_t = zext_transfer_endpoint_shape_t;
/// `zext_transfer_endpoint_options_t` under this library's name.
pub type wz_capi_c_transfer_endpoint_options_t = zext_transfer_endpoint_options_t;
/// `zext_transfer_recipient_t` under this library's name.
pub type wz_capi_c_transfer_recipient_t = zext_transfer_recipient_t;
/// `zext_transfer_send_options_t` under this library's name.
pub type wz_capi_c_transfer_send_options_t = zext_transfer_send_options_t;
/// `zext_transfer_put_t` under this library's name.
pub type wz_capi_c_transfer_put_t = zext_transfer_put_t;
/// `zext_transfer_endpoint_event_t` under this library's name.
pub type wz_capi_c_transfer_endpoint_event_t = zext_transfer_endpoint_event_t;
/// `zext_transfer_endpoint_counts_t` under this library's name.
pub type wz_capi_c_transfer_endpoint_counts_t = zext_transfer_endpoint_counts_t;

/// An owned endpoint: the handle in its one word, null for the gravestone.
#[repr(C)]
pub struct wz_capi_c_owned_transfer_endpoint_t {
    pub(crate) handle: Handle,
}

/// A loaned endpoint: the owned layout, so the loan is a pointer cast.
#[repr(C)]
pub struct wz_capi_c_loaned_transfer_endpoint_t {
    pub(crate) handle: Handle,
}

/// A moved endpoint.
#[repr(C)]
pub struct wz_capi_c_moved_transfer_endpoint_t {
    pub(crate) _this: wz_capi_c_owned_transfer_endpoint_t,
}

crate::abi::owned_type!(handle wz_capi_c_owned_transfer_endpoint_t, wz_capi_c_moved_transfer_endpoint_t);

impl wz_capi_c_owned_transfer_endpoint_t {
    fn null_value() -> Self {
        Self {
            handle: std::ptr::null_mut(),
        }
    }
}

/// The handle word of a loaned endpoint.
fn word(this_: *const wz_capi_c_loaned_transfer_endpoint_t) -> *const *mut c_void {
    this_.cast::<*mut c_void>()
}

/// The bytes of storage an endpoint of `shape` takes, written to `out`.
///
/// The pico ABI's `zext_transfer_endpoint_storage_size`; its cases and codes are in `wz_capi_c.h`.
///
/// # Safety
/// `shape` is null or a struct of `struct_size` readable bytes; `out` is null or writable.
#[no_mangle]
pub unsafe extern "C" fn wz_capi_c_transfer_endpoint_storage_size(
    shape: *const wz_capi_c_transfer_endpoint_shape_t,
    out: *mut usize,
) -> ZResult {
    body::storage_size(shape, out)
}

/// Fill in the default endpoint options, the pico ABI's `zext_transfer_endpoint_options_default`.
///
/// # Safety
/// `this_` is null or holds `struct_size` writable bytes, which the defaults go no further than.
#[no_mangle]
pub unsafe extern "C" fn wz_capi_c_transfer_endpoint_options_default(
    this_: *mut wz_capi_c_transfer_endpoint_options_t,
) {
    // SAFETY: the caller's.
    unsafe { write_defaults(this_.cast(), ENDPOINT_DEFAULTS) };
}

/// Fill in the default send options, the pico ABI's `zext_transfer_send_options_default`: no key.
///
/// # Safety
/// `this_` is null or holds `struct_size` writable bytes, which the defaults go no further than.
#[no_mangle]
pub unsafe extern "C" fn wz_capi_c_transfer_send_options_default(
    this_: *mut wz_capi_c_transfer_send_options_t,
) {
    // SAFETY: the caller's.
    unsafe { write_defaults(this_.cast(), SEND_DEFAULTS) };
}

/// An endpoint of the transfer protocol `protocol_json` describes, holding as much at once as
/// `shape` says, the messages it receives in the `len` bytes at `storage`, made as `options` says
/// (null: the defaults); `refusal` (may be null) holds the reason of a `Z_EPARSE`.
///
/// The pico ABI's `zext_transfer_endpoint_new_in`; its cases and codes are in `wz_capi_c.h`.
///
/// # Safety
/// `this_` is null or writable; `storage` is null or writable for `len` bytes, left to the
/// endpoint until it is dropped; `shape` and `options` are null or structs of their `struct_size`;
/// `protocol_json` is null or a NUL-terminated C string; `refusal` is null or writable.
#[no_mangle]
pub unsafe extern "C" fn wz_capi_c_transfer_endpoint_new_in(
    this_: *mut wz_capi_c_owned_transfer_endpoint_t,
    storage: *mut u8,
    len: usize,
    shape: *const wz_capi_c_transfer_endpoint_shape_t,
    protocol_json: *const c_char,
    options: *const wz_capi_c_transfer_endpoint_options_t,
    refusal: *mut z_owned_string_t,
) -> ZResult {
    body::new_in(
        this_.cast(),
        storage,
        len,
        shape,
        protocol_json,
        options,
        refusal,
    )
}

/// The place of the channel called `name` in the protocol's list, written to `out`.
///
/// The pico ABI's `zext_transfer_endpoint_find_channel`; its cases and codes are in `wz_capi_c.h`.
///
/// # Safety
/// `this_` is null or a loaned endpoint; `name` is null or a NUL-terminated C string; `out` is
/// null or writable.
#[no_mangle]
pub unsafe extern "C" fn wz_capi_c_transfer_endpoint_find_channel(
    this_: *const wz_capi_c_loaned_transfer_endpoint_t,
    name: *const c_char,
    out: *mut usize,
) -> ZResult {
    body::find_channel(word(this_), name, out)
}

/// Hand the endpoint, at `now_ms`, the sample received on the key of the channel at `channel`.
///
/// The pico ABI's `zext_transfer_endpoint_receive`; its cases and codes are in `wz_capi_c.h`.
///
/// # Safety
/// `this_` is null or a loaned endpoint; `payload` is readable for `len` bytes; `from` is null or
/// a node id.
#[no_mangle]
pub unsafe extern "C" fn wz_capi_c_transfer_endpoint_receive(
    this_: *const wz_capi_c_loaned_transfer_endpoint_t,
    channel: usize,
    payload: *const u8,
    len: usize,
    from: *const z_id_t,
    now_ms: u64,
) -> ZResult {
    body::receive(word(this_), channel, payload, len, from, now_ms)
}

/// Send the `len` bytes at `message`, the message the protocol knows by `target`, to the `count`
/// receivers at `recipients`, under the key `options` names (null: none).
///
/// The pico ABI's `zext_transfer_endpoint_send`; its cases and codes are in `wz_capi_c.h`.
///
/// # Safety
/// `this_` is null or a loaned endpoint; `message` is readable for `len` bytes and left as it is
/// until the message is over; `recipients` is readable for `count` of them; `options` is null or a
/// struct of its `struct_size`; `out_message` and `refusal` are null or writable.
#[no_mangle]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "C" fn wz_capi_c_transfer_endpoint_send(
    this_: *const wz_capi_c_loaned_transfer_endpoint_t,
    message: *const u8,
    len: usize,
    target: u64,
    recipients: *const wz_capi_c_transfer_recipient_t,
    count: usize,
    options: *const wz_capi_c_transfer_send_options_t,
    out_message: *mut u32,
    refusal: *mut z_owned_string_t,
) -> ZResult {
    let to = (recipients, count);
    body::send_message(
        word(this_),
        (message, len),
        target,
        to,
        options,
        out_message,
        refusal,
    )
}

/// No link reaches the node `node` names any more, at `now_ms`.
///
/// The pico ABI's `zext_transfer_endpoint_node_gone`; its cases and codes are in `wz_capi_c.h`.
///
/// # Safety
/// `this_` is null or a loaned endpoint; `node` is null or a node id.
#[no_mangle]
pub unsafe extern "C" fn wz_capi_c_transfer_endpoint_node_gone(
    this_: *const wz_capi_c_loaned_transfer_endpoint_t,
    node: *const z_id_t,
    now_ms: u64,
) -> ZResult {
    body::node_gone(word(this_), node, now_ms)
}

/// Give up the message sent that `message` names.
///
/// The pico ABI's `zext_transfer_endpoint_cancel`; its cases and codes are in `wz_capi_c.h`.
///
/// # Safety
/// `this_` is null or a loaned endpoint.
#[no_mangle]
pub unsafe extern "C" fn wz_capi_c_transfer_endpoint_cancel(
    this_: *const wz_capi_c_loaned_transfer_endpoint_t,
    message: u32,
    reason: u64,
) -> ZResult {
    body::cancel(word(this_), message, reason)
}

/// Give up, at `now_ms`, the message being received in the transfer `id` of the sender
/// `sender` names.
///
/// The pico ABI's `zext_transfer_endpoint_cancel_received`; its cases and codes are in `wz_capi_c.h`.
///
/// # Safety
/// `this_` is null or a loaned endpoint; `sender` is null or readable.
#[no_mangle]
pub unsafe extern "C" fn wz_capi_c_transfer_endpoint_cancel_received(
    this_: *const wz_capi_c_loaned_transfer_endpoint_t,
    id: u64,
    sender: *const u64,
    reason: u64,
    now_ms: u64,
) -> ZResult {
    body::cancel_received(word(this_), id, sender, reason, now_ms)
}

/// Let what waited for `now_ms` happen.
///
/// The pico ABI's `zext_transfer_endpoint_poll`; its cases and codes are in `wz_capi_c.h`.
///
/// # Safety
/// `this_` is null or a loaned endpoint.
#[no_mangle]
pub unsafe extern "C" fn wz_capi_c_transfer_endpoint_poll(
    this_: *const wz_capi_c_loaned_transfer_endpoint_t,
    now_ms: u64,
) -> ZResult {
    body::poll(word(this_), now_ms)
}

/// When the endpoint next has something to do, written to `out`.
///
/// The pico ABI's `zext_transfer_endpoint_get_next_due`; its cases and codes are in `wz_capi_c.h`.
///
/// # Safety
/// `this_` is null or a loaned endpoint; `out` is null or writable.
#[no_mangle]
pub unsafe extern "C" fn wz_capi_c_transfer_endpoint_get_next_due(
    this_: *const wz_capi_c_loaned_transfer_endpoint_t,
    out: *mut u64,
) -> ZResult {
    body::get_next_due(word(this_), out)
}

/// The sample the endpoint owes next, written to `out`.
///
/// The pico ABI's `zext_transfer_endpoint_next_put`; its cases and codes are in `wz_capi_c.h`.
///
/// # Safety
/// `this_` is null or a loaned endpoint; `out` is null or a struct of `struct_size` writable
/// bytes.
#[no_mangle]
pub unsafe extern "C" fn wz_capi_c_transfer_endpoint_next_put(
    this_: *const wz_capi_c_loaned_transfer_endpoint_t,
    out: *mut wz_capi_c_transfer_put_t,
) -> ZResult {
    body::next_put(word(this_), out)
}

/// Say, at `now_ms`, what came of the sample `wz_capi_c_transfer_endpoint_next_put` last wrote.
///
/// The pico ABI's `zext_transfer_endpoint_settle`; its cases and codes are in `wz_capi_c.h`.
///
/// # Safety
/// `this_` is null or a loaned endpoint.
#[no_mangle]
pub unsafe extern "C" fn wz_capi_c_transfer_endpoint_settle(
    this_: *const wz_capi_c_loaned_transfer_endpoint_t,
    outcome: wz_capi_c_transfer_put_outcome_t,
    now_ms: u64,
) -> ZResult {
    body::settle(word(this_), outcome, now_ms)
}

/// What the endpoint counted since it was made, written to `out`.
///
/// The pico ABI's `zext_transfer_endpoint_get_counts`; its cases and codes are in `wz_capi_c.h`.
///
/// # Safety
/// `this_` is null or a loaned endpoint; `out` is null or a struct of `struct_size` writable
/// bytes.
#[no_mangle]
pub unsafe extern "C" fn wz_capi_c_transfer_endpoint_get_counts(
    this_: *const wz_capi_c_loaned_transfer_endpoint_t,
    out: *mut wz_capi_c_transfer_endpoint_counts_t,
) -> ZResult {
    body::get_counts(word(this_), out)
}

/// What came of a message since the last event, written to `out`.
///
/// The pico ABI's `zext_transfer_endpoint_next_event`; its cases and codes are in `wz_capi_c.h`.
///
/// # Safety
/// `this_` is null or a loaned endpoint; `out` is null or a struct of `struct_size` writable
/// bytes.
#[no_mangle]
pub unsafe extern "C" fn wz_capi_c_transfer_endpoint_next_event(
    this_: *const wz_capi_c_loaned_transfer_endpoint_t,
    out: *mut wz_capi_c_transfer_endpoint_event_t,
) -> ZResult {
    body::next_event(word(this_), out)
}

/// The program's word, at `now_ms`, on the transfer offered that holds `place`.
///
/// The pico ABI's `zext_transfer_endpoint_admit`; its cases and codes are in `wz_capi_c.h`.
///
/// # Safety
/// `this_` is null or a loaned endpoint.
#[no_mangle]
pub unsafe extern "C" fn wz_capi_c_transfer_endpoint_admit(
    this_: *const wz_capi_c_loaned_transfer_endpoint_t,
    place: u32,
    answer: wz_capi_c_transfer_answer_t,
    room: u64,
    now_ms: u64,
) -> ZResult {
    body::admit(word(this_), place, answer, room, now_ms)
}

/// The program's word, at `now_ms`, on the message received whole in `place`.
///
/// The pico ABI's `zext_transfer_endpoint_judge`; its cases and codes are in `wz_capi_c.h`.
///
/// # Safety
/// `this_` is null or a loaned endpoint.
#[no_mangle]
pub unsafe extern "C" fn wz_capi_c_transfer_endpoint_judge(
    this_: *const wz_capi_c_loaned_transfer_endpoint_t,
    place: u32,
    reason: wz_capi_c_transfer_abort_reason_t,
    stated: u64,
    now_ms: u64,
) -> ZResult {
    body::judge(word(this_), place, reason, stated, now_ms)
}

/// Give back, at `now_ms`, the message received whole in `place`.
///
/// The pico ABI's `zext_transfer_endpoint_give_back`; its cases and codes are in `wz_capi_c.h`.
///
/// # Safety
/// `this_` is null or a loaned endpoint.
#[no_mangle]
pub unsafe extern "C" fn wz_capi_c_transfer_endpoint_give_back(
    this_: *const wz_capi_c_loaned_transfer_endpoint_t,
    place: u32,
    now_ms: u64,
) -> ZResult {
    body::give_back(word(this_), place, now_ms)
}

/// Borrow an endpoint. The loaned form has the owned layout, so this is a pointer cast.
///
/// # Safety
/// `this_` is null or an owned endpoint.
#[no_mangle]
pub unsafe extern "C" fn wz_capi_c_transfer_endpoint_loan(
    this_: *const wz_capi_c_owned_transfer_endpoint_t,
) -> *const wz_capi_c_loaned_transfer_endpoint_t {
    this_.cast::<wz_capi_c_loaned_transfer_endpoint_t>()
}

/// The moved form of an endpoint, for `wz_capi_c_transfer_endpoint_drop`: a cast, which nulls
/// nothing.
///
/// # Safety
/// `this_` is null or an owned endpoint.
#[no_mangle]
pub unsafe extern "C" fn wz_capi_c_transfer_endpoint_move(
    this_: *mut wz_capi_c_owned_transfer_endpoint_t,
) -> *mut wz_capi_c_moved_transfer_endpoint_t {
    this_.cast::<wz_capi_c_moved_transfer_endpoint_t>()
}

/// `zext_transfer_binding_options_t` under this library's name.
pub type wz_capi_c_transfer_binding_options_t = binding::zext_transfer_binding_options_t;

/// Fill in the default binding options, the pico ABI's `zext_transfer_binding_options_default`:
/// the host's monotonic clock.
///
/// # Safety
/// `this_` is null or holds `struct_size` writable bytes, which the defaults go no further than.
#[no_mangle]
pub unsafe extern "C" fn wz_capi_c_transfer_binding_options_default(
    this_: *mut wz_capi_c_transfer_binding_options_t,
) {
    // SAFETY: the caller's.
    unsafe { write_defaults(this_.cast(), binding::BINDING_DEFAULTS) };
}

/// Bind the endpoint to `session`, which then carries its samples and keeps its time: the pico
/// ABI's `zext_transfer_endpoint_bind`; its cases and codes are in `wz_capi_c.h`.
///
/// # Safety
/// `this_` is null or a loaned endpoint; `session` is null or a loaned session that outlives the
/// endpoint; `keys` is readable for `count` pointers, each null or a NUL-terminated C string;
/// `options` is null or a struct of its `struct_size`; `refusal` is null or writable.
#[no_mangle]
pub unsafe extern "C" fn wz_capi_c_transfer_endpoint_bind(
    this_: *const wz_capi_c_loaned_transfer_endpoint_t,
    session: *const crate::abi::z_loaned_session_t,
    keys: *const *const c_char,
    count: usize,
    options: *const wz_capi_c_transfer_binding_options_t,
    refusal: *mut z_owned_string_t,
) -> ZResult {
    binding::bind(word(this_), session, keys, count, options, refusal)
}

/// Drive a bound endpoint at its clock's now, the pico ABI's `zext_transfer_endpoint_drive`; its
/// cases and codes are in `wz_capi_c.h`.
///
/// # Safety
/// `this_` is null or a loaned endpoint; `next_ms` is null or writable.
#[no_mangle]
pub unsafe extern "C" fn wz_capi_c_transfer_endpoint_drive(
    this_: *const wz_capi_c_loaned_transfer_endpoint_t,
    next_ms: *mut u64,
) -> ZResult {
    binding::drive(word(this_), next_ms)
}

/// Release an endpoint and leave the gravestone: the storage and every message sent are the
/// program's again once this returns, and an endpoint bound to a session is unbound first. A second
/// drop, and a drop of the gravestone, do nothing.
///
/// # Safety
/// `this_` is null or a moved endpoint.
#[no_mangle]
pub unsafe extern "C" fn wz_capi_c_transfer_endpoint_drop(
    this_: *mut wz_capi_c_moved_transfer_endpoint_t,
) {
    crate::abi::owned_row!(
        drop wz_capi_c_owned_transfer_endpoint_t,
        wz_capi_c_moved_transfer_endpoint_t,
        wz_capi_c_internal_transfer_endpoint_null,
        wz_capi_c_internal_transfer_endpoint_check,
        wz_capi_c_transfer_endpoint_drop,
    );
    let _ = guarded(|| {
        // SAFETY: the caller's contract; a live handle is the state `adopt_in` boxed, let go of
        // once, here.
        unsafe { retire(this_, |endpoint| free_endpoint(endpoint.handle)) };
        codes::OK
    });
}

/// Let go of the endpoint a live handle holds, unbound from its session first.
///
/// # Safety
/// `handle` is a live handle of the type, let go of once.
unsafe fn free_endpoint(handle: *mut c_void) {
    if let Some(state) = behind::<State>(&handle) {
        binding::unbind(state);
    }
    free_held::<State>(handle);
}

/// Write the gravestone.
///
/// # Safety
/// `this_` is null or writable.
#[no_mangle]
pub unsafe extern "C" fn wz_capi_c_internal_transfer_endpoint_null(
    this_: *mut wz_capi_c_owned_transfer_endpoint_t,
) {
    if !this_.is_null() {
        // SAFETY: the caller's contract.
        unsafe { *this_ = wz_capi_c_owned_transfer_endpoint_t::null_value() };
    }
}

/// Whether the slot holds an endpoint.
///
/// # Safety
/// `this_` is null or an owned endpoint.
#[no_mangle]
pub unsafe extern "C" fn wz_capi_c_internal_transfer_endpoint_check(
    this_: *const wz_capi_c_owned_transfer_endpoint_t,
) -> bool {
    // SAFETY: the caller's contract.
    unsafe { check_owned(this_) }
}

#[cfg(all(
    test,
    feature = "app-transport",
    feature = "config-drive",
    feature = "session-step"
))]
mod binding_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::result::{
        WZ_CAPI_C_E_NOT_FOUND, WZ_CAPI_C_E_UNSUPPORTED, Z_EINVAL, Z_ENULL, Z_EPARSE, Z_OK,
    };
    use crate::string::{
        z_internal_string_check, z_string_data, z_string_drop, z_string_len, z_string_loan,
    };

    /// Control messages on one key and pieces on another, each piece put to its receiver: the
    /// protocol the pico ABI's tests of the same body move their messages by.
    pub(super) const PROTOCOL: &str = concat!(
        r#"{"name":"asked","transfer":{"layouts":{"#,
        r#""control":{"record":[{"name":"op","bytes":1},{"name":"id","bytes":2},"#,
        r#"{"name":"by","bytes":2},{"name":"for","bytes":2},{"name":"about","bytes":2},"#,
        r#"{"name":"bytes","bytes":4},{"name":"word","bytes":1},{"name":"ms","bytes":2}]},"#,
        r#""chunk":{"record":[{"name":"id","bytes":2},{"name":"at","bytes":2},"#,
        r#"{"name":"end","bytes":1}]}},"#,
        r#""channels":{"control":{"layout":"control","classes":{"#,
        r#""offer":{"when":{"op":1},"roles":{"id":"id","sender":"by","receiver":"for","#,
        r#""target":"about","total":"bytes","lease_ms":"ms"}},"#,
        r#""answer":{"when":{"op":2},"roles":{"id":"id","sender":"by","receiver":"for","#,
        r#""result":"word","retry_ms":"ms"}},"#,
        r#""end":{"when":{"op":3},"roles":{"id":"id","sender":"by","receiver":"for","moved":"bytes"}},"#,
        r#""end_answer":{"when":{"op":4},"roles":{"id":"id","sender":"by","receiver":"for","#,
        r#""result":"word","moved":"bytes"}},"#,
        r#""abort":{"when":{"op":5},"roles":{"id":"id","sender":"by","receiver":"for","#,
        r#""reason":"word"}},"#,
        r#""abort_answer":{"when":{"op":6},"roles":{"id":"id","sender":"by","receiver":"for"}}}},"#,
        r#""pieces":{"layout":"chunk","to":"node","classes":{"#,
        r#""piece":{"roles":{"id":"id","index":"at","last":"end"}}}}},"#,
        r#""pieces":{"size":"first","order":"strict"},"id":{"lsb":0,"width":4},"#,
        r#""results":{"accepted":1,"busy":2,"no_room":3,"invalid_size":5},"#,
        r#""reasons":{"broken":7,"lease":8},"#,
        r#""target":{"keys":"targets"},"total_max":1024}}"#,
        "\0"
    );

    /// Every message says which message it moves and under which key: a protocol whose sends name one.
    const KEYED: &str = concat!(
        r#"{"name":"keyed","transfer":{"layouts":{"#,
        r#""control":{"record":[{"name":"op","bytes":1},{"name":"about","bytes":2},"#,
        r#"{"name":"key","bytes":2},{"name":"bytes","bytes":2}]},"#,
        r#""chunk":{"record":[{"name":"about","bytes":2},{"name":"key","bytes":2},"#,
        r#"{"name":"at","bytes":2}]}},"#,
        r#""channels":{"control":{"layout":"control","classes":{"#,
        r#""offer":{"when":{"op":1},"roles":{"target":"about","key":"key","total":"bytes"}},"#,
        r#""answer":{"when":{"op":2},"roles":{"target":"about","key":"key","result":"bytes"}},"#,
        r#""end":{"when":{"op":3},"roles":{"target":"about","key":"key"}},"#,
        r#""end_answer":{"when":{"op":4},"roles":{"target":"about","key":"key","#,
        r#""result":"bytes"}}}},"#,
        r#""pieces":{"layout":"chunk","classes":{"#,
        r#""piece":{"roles":{"target":"about","key":"key","offset":"at"}}}}},"#,
        r#""results":{"accepted":1,"busy":2},"target":{"keys":"targets"}}}"#,
        "\0"
    );

    /// The number the message is announced by.
    pub(super) const TARGET: u64 = 5;

    /// The longest message the receiving end takes.
    pub(super) const PLACE_BYTES: usize = 200;

    /// The node known by `number`.
    fn zid(number: u64) -> z_id_t {
        let mut id = [0; 16];
        id[..8].copy_from_slice(&number.to_le_bytes());
        id[15] = 0x5A;
        z_id_t { id }
    }

    /// The text of a refusal, the slot dropped; empty for the gravestone.
    pub(super) unsafe fn take_text(slot: &mut z_owned_string_t) -> String {
        if !z_internal_string_check(slot) {
            return String::new();
        }
        let text = z_string_loan(slot);
        let bytes = bytes_arg(z_string_data(text).cast::<u8>(), z_string_len(text));
        let out = String::from_utf8_lossy(bytes).into_owned();
        z_string_drop(core::ptr::from_mut(slot).cast());
        out
    }

    fn shape(messages: usize, places: usize) -> wz_capi_c_transfer_endpoint_shape_t {
        wz_capi_c_transfer_endpoint_shape_t {
            messages,
            receivers: messages,
            places,
            place_bytes: PLACE_BYTES,
            ..wz_capi_c_transfer_endpoint_shape_t::default()
        }
    }

    fn options(me: u64) -> wz_capi_c_transfer_endpoint_options_t {
        wz_capi_c_transfer_endpoint_options_t {
            me,
            piece_bytes: 10,
            continues: 1,
            ..wz_capi_c_transfer_endpoint_options_t::default()
        }
    }

    /// An endpoint made through the door over `storage` of `protocol`, or the code and the
    /// refusal it answered, the slot then the gravestone.
    unsafe fn made(
        storage: &mut [u8],
        shape: &wz_capi_c_transfer_endpoint_shape_t,
        protocol: &str,
        options: &wz_capi_c_transfer_endpoint_options_t,
    ) -> Result<wz_capi_c_owned_transfer_endpoint_t, (ZResult, String)> {
        let mut owned = wz_capi_c_owned_transfer_endpoint_t {
            handle: core::ptr::NonNull::<c_void>::dangling().as_ptr(),
        };
        let mut refusal = crate::string::null_string();
        let code = wz_capi_c_transfer_endpoint_new_in(
            &mut owned,
            storage.as_mut_ptr(),
            storage.len(),
            shape,
            protocol.as_ptr().cast(),
            options,
            &mut refusal,
        );
        let said = take_text(&mut refusal);
        if code == Z_OK {
            assert!(said.is_empty(), "{said}");
            Ok(owned)
        } else {
            assert!(!wz_capi_c_internal_transfer_endpoint_check(&owned));
            Err((code, said))
        }
    }

    /// Hand every sample `from` owes to `to`, each settled as sent; how many there were.
    unsafe fn carry(
        from: *const wz_capi_c_loaned_transfer_endpoint_t,
        from_node: u64,
        to: *const wz_capi_c_loaned_transfer_endpoint_t,
        now: u64,
    ) -> usize {
        let mut carried = 0;
        loop {
            let mut put = wz_capi_c_transfer_put_t::default();
            let code = wz_capi_c_transfer_endpoint_next_put(from, &mut put);
            if code == WZ_CAPI_C_E_NOT_FOUND {
                assert!(put.bytes.is_null() && put.len == 0);
                return carried;
            }
            assert_eq!(code, Z_OK);
            let bytes = core::slice::from_raw_parts(put.bytes, put.len).to_vec();
            let settled = wz_capi_c_transfer_endpoint_settle(from, ZEXT_TRANSFER_PUT_SENT, now);
            assert_eq!(settled, Z_OK);
            let sender = zid(from_node);
            let read = wz_capi_c_transfer_endpoint_receive(
                to,
                put.channel,
                bytes.as_ptr(),
                bytes.len(),
                &sender,
                now,
            );
            assert_eq!(read, Z_OK);
            carried += 1;
        }
    }

    /// Every event `this_` holds, in order.
    unsafe fn events(
        this_: *const wz_capi_c_loaned_transfer_endpoint_t,
    ) -> Vec<wz_capi_c_transfer_endpoint_event_t> {
        let mut told = Vec::new();
        loop {
            let mut event = wz_capi_c_transfer_endpoint_event_t::default();
            let code = wz_capi_c_transfer_endpoint_next_event(this_, &mut event);
            if code == WZ_CAPI_C_E_NOT_FOUND {
                assert_eq!(event.kind, ZEXT_TRANSFER_EVENT_NONE);
                return told;
            }
            assert_eq!(code, Z_OK);
            told.push(event);
        }
    }

    /// A message sent by one endpoint through this library's doors is received whole by another,
    /// given back, and its sender told the receiver has it before the message is over: the
    /// send, receive and settle of the pico ABI's endpoint, under this library's names and codes.
    /// Turned red by a door that reaches another body than the pico ABI's, or a code of the pico
    /// ABI's answered here (`WZ_CAPI_C_E_NOT_FOUND` read as the end of the puts and events).
    #[test]
    fn two_endpoints_move_a_message_through_the_doors() {
        // SAFETY: every pointer is a live local; each endpoint is dropped once, at the end.
        unsafe {
            let mut needed = 0usize;
            let receiving = shape(0, 1);
            assert_eq!(
                wz_capi_c_transfer_endpoint_storage_size(&receiving, &mut needed),
                Z_OK
            );
            assert_eq!(needed, PLACE_BYTES);
            let mut room = vec![0u8; needed];
            let mut low =
                made(&mut [], &shape(1, 0), PROTOCOL, &options(1)).expect("the sender is made");
            let mut high =
                made(&mut room, &receiving, PROTOCOL, &options(2)).expect("the receiver is made");
            let (sender, receiver) = (
                wz_capi_c_transfer_endpoint_loan(&low),
                wz_capi_c_transfer_endpoint_loan(&high),
            );

            let mut channel = usize::MAX;
            let name = c"pieces";
            assert_eq!(
                wz_capi_c_transfer_endpoint_find_channel(sender, name.as_ptr(), &mut channel),
                Z_OK
            );
            assert_eq!(channel, 1);

            let whole: Vec<u8> = (0..45u8).collect();
            let to = [wz_capi_c_transfer_recipient_t {
                number: 2,
                node: zid(2),
            }];
            let mut number = u32::MAX;
            let sent = wz_capi_c_transfer_endpoint_send(
                sender,
                whole.as_ptr(),
                whole.len(),
                TARGET,
                to.as_ptr(),
                to.len(),
                core::ptr::null(),
                &mut number,
                core::ptr::null_mut(),
            );
            assert_eq!(sent, Z_OK);
            assert_ne!(number, u32::MAX, "the number its events name it by");

            let mut received = Vec::new();
            let mut told = Vec::new();
            for _ in 0..64 {
                let puts = carry(sender, 1, receiver, 0) + carry(receiver, 2, sender, 0);
                for event in events(receiver) {
                    if event.kind == ZEXT_TRANSFER_EVENT_RECEIVED {
                        received.push(
                            core::slice::from_raw_parts(event.whole, event.whole_len).to_vec(),
                        );
                        assert_eq!(
                            wz_capi_c_transfer_endpoint_give_back(receiver, event.place, 0),
                            Z_OK
                        );
                    }
                }
                told.extend(events(sender));
                if puts == 0 {
                    break;
                }
            }
            assert_eq!(received, [whole], "the message is received whole, once");
            let ends: Vec<_> = told
                .iter()
                .filter(|event| event.kind == ZEXT_TRANSFER_EVENT_RECEIVER_ENDED)
                .map(|event| (event.message, event.receiver, event.end))
                .collect();
            assert_eq!(ends, [(number, 2, ZEXT_TRANSFER_END_RELEASED)]);
            let last = told.last().expect("the sender is told");
            assert_eq!(
                (last.kind, last.message),
                (ZEXT_TRANSFER_EVENT_OVER, number)
            );

            wz_capi_c_transfer_endpoint_drop(wz_capi_c_transfer_endpoint_move(&mut low));
            wz_capi_c_transfer_endpoint_drop(wz_capi_c_transfer_endpoint_move(&mut high));
            assert!(!wz_capi_c_internal_transfer_endpoint_check(&low));
            assert!(!wz_capi_c_internal_transfer_endpoint_check(&high));
            // A second drop of the gravestone does nothing.
            wz_capi_c_transfer_endpoint_drop(wz_capi_c_transfer_endpoint_move(&mut low));
        }
    }

    /// A receiver of no places answers an offer `unsupported` through this library's doors, and
    /// its sender ends on it at once, refused with that answer. The protocol names the result.
    /// Turned red by a receiver of no places that answers `busy`, or nothing.
    #[test]
    fn a_receiver_of_no_places_answers_unsupported_through_the_doors() {
        let text = PROTOCOL.replacen(r#""busy":2,"#, r#""busy":2,"unsupported":4,"#, 1);
        assert_ne!(text, PROTOCOL, "CONTROL: the protocol names the result");
        // SAFETY: every pointer is a live local; each endpoint is dropped once, at the end.
        unsafe {
            let mut low =
                made(&mut [], &shape(1, 0), &text, &options(1)).expect("the sender is made");
            let mut high =
                made(&mut [], &shape(0, 0), &text, &options(2)).expect("the receiver is made");
            let (sender, receiver) = (
                wz_capi_c_transfer_endpoint_loan(&low),
                wz_capi_c_transfer_endpoint_loan(&high),
            );
            let whole: Vec<u8> = (0..45u8).collect();
            let to = [wz_capi_c_transfer_recipient_t {
                number: 2,
                node: zid(2),
            }];
            let mut number = u32::MAX;
            let sent = wz_capi_c_transfer_endpoint_send(
                sender,
                whole.as_ptr(),
                whole.len(),
                TARGET,
                to.as_ptr(),
                to.len(),
                core::ptr::null(),
                &mut number,
                core::ptr::null_mut(),
            );
            assert_eq!(sent, Z_OK);
            assert_eq!(carry(sender, 1, receiver, 0), 1, "the offer");
            assert_eq!(carry(receiver, 2, sender, 0), 1, "the answer");
            let ends: Vec<_> = events(sender)
                .into_iter()
                .filter(|event| event.kind == ZEXT_TRANSFER_EVENT_RECEIVER_ENDED)
                .map(|event| (event.message, event.end, event.answer))
                .collect();
            assert_eq!(
                ends,
                [(
                    number,
                    ZEXT_TRANSFER_END_REFUSED,
                    ZEXT_TRANSFER_ANSWER_UNSUPPORTED
                )]
            );
            wz_capi_c_transfer_endpoint_drop(wz_capi_c_transfer_endpoint_move(&mut low));
            wz_capi_c_transfer_endpoint_drop(wz_capi_c_transfer_endpoint_move(&mut high));
        }
    }

    /// A message the program judges is rejected through this library's door for a value of the
    /// protocol's own, which its sender hears; one the abort's reason does not hold is turned away
    /// and the message still judged. Turned red by a door that hands the body another reason.
    #[test]
    fn a_message_is_rejected_for_a_value_of_the_protocol_s_own() {
        // SAFETY: every pointer is a live local; each endpoint is dropped once, at the end.
        unsafe {
            let mut room = vec![0u8; PLACE_BYTES];
            let judges = wz_capi_c_transfer_endpoint_options_t {
                judges: 1,
                ..options(2)
            };
            let mut low =
                made(&mut [], &shape(1, 0), PROTOCOL, &options(1)).expect("the sender is made");
            let mut high =
                made(&mut room, &shape(0, 1), PROTOCOL, &judges).expect("the receiver is made");
            let sender = wz_capi_c_transfer_endpoint_loan(&low);
            let receiver = wz_capi_c_transfer_endpoint_loan(&high);
            let whole = [7u8; 30];
            let to = wz_capi_c_transfer_recipient_t {
                number: 2,
                node: zid(2),
            };
            let sent = wz_capi_c_transfer_endpoint_send(
                sender,
                whole.as_ptr(),
                whole.len(),
                TARGET,
                &to,
                1,
                core::ptr::null(),
                core::ptr::null_mut(),
                core::ptr::null_mut(),
            );
            assert_eq!(sent, Z_OK);
            while carry(sender, 1, receiver, 0) + carry(receiver, 2, sender, 0) > 0 {}
            let asked = events(receiver);
            assert_eq!(asked.len(), 1);
            assert_eq!(
                (asked[0].kind, asked[0].asks),
                (ZEXT_TRANSFER_EVENT_RECEIVED, true)
            );
            let place = asked[0].place;
            let reject = |stated| {
                let own = ZEXT_TRANSFER_ABORT_REASON_STATED;
                wz_capi_c_transfer_endpoint_judge(receiver, place, own, stated, 0)
            };
            assert_eq!(reject(256), Z_EINVAL);
            assert_eq!(reject(42), Z_OK);
            assert_eq!(reject(42), WZ_CAPI_C_E_NOT_FOUND, "it has said");
            while carry(sender, 1, receiver, 0) + carry(receiver, 2, sender, 0) > 0 {}
            let ended: Vec<_> = events(sender)
                .iter()
                .filter(|event| event.kind == ZEXT_TRANSFER_EVENT_RECEIVER_ENDED)
                .map(|event| (event.end, event.result))
                .collect();
            assert_eq!(ended, [(ZEXT_TRANSFER_END_ABORTED, 42)]);
            wz_capi_c_transfer_endpoint_drop(wz_capi_c_transfer_endpoint_move(&mut low));
            wz_capi_c_transfer_endpoint_drop(wz_capi_c_transfer_endpoint_move(&mut high));
        }
    }

    /// The offer a send with `options` puts first, on a sender of `protocol`; or the code the send is
    /// refused by, and the reason told.
    unsafe fn offered_with(
        protocol: &str,
        options_: *const wz_capi_c_transfer_send_options_t,
    ) -> Result<Vec<u8>, (ZResult, String)> {
        let whole = [7u8; 30];
        let to = [wz_capi_c_transfer_recipient_t {
            number: 2,
            node: zid(2),
        }];
        let mut owned = made(&mut [], &shape(1, 0), protocol, &options(1)).expect("made");
        let this = wz_capi_c_transfer_endpoint_loan(&owned);
        let mut refusal: z_owned_string_t = crate::string::null_string();
        let code = wz_capi_c_transfer_endpoint_send(
            this,
            whole.as_ptr(),
            whole.len(),
            TARGET,
            to.as_ptr(),
            to.len(),
            options_,
            core::ptr::null_mut(),
            &mut refusal,
        );
        let said = take_text(&mut refusal);
        let offered = if code == Z_OK {
            let mut put = wz_capi_c_transfer_put_t::default();
            assert_eq!(wz_capi_c_transfer_endpoint_next_put(this, &mut put), Z_OK);
            Ok(core::slice::from_raw_parts(put.bytes, put.len).to_vec())
        } else {
            Err((code, said))
        };
        wz_capi_c_transfer_endpoint_drop(wz_capi_c_transfer_endpoint_move(&mut owned));
        offered
    }

    /// The options of a send name its key: the offer states it, for a protocol whose messages do;
    /// null options, the defaults and a key under a false `has_key` name none, which that protocol
    /// refuses as it did, and as one with no place for a key refuses one named. Turned red by an
    /// option the send does not reach the endpoint with, or a key read where `has_key` is false.
    #[test]
    fn the_options_of_a_send_name_its_key() {
        crate::sized_options::the_default_writes_no_further_than_its_size(
            SEND_DEFAULTS,
            &wz_capi_c_transfer_send_options_t::default(),
            |a, b| a == b,
            // SAFETY: the check's buffers hold their `struct_size` bytes, or are null.
            |at| unsafe { wz_capi_c_transfer_send_options_default(at) },
        );
        let none = wz_capi_c_transfer_send_options_t::default();
        let keyed = |has_key| wz_capi_c_transfer_send_options_t {
            key: 0x0104,
            has_key,
            ..none
        };
        let unread = keyed(0);
        // SAFETY: live options, or null.
        unsafe {
            // Any value of the byte but 0 is true, so no program's bool is read as another's.
            for has_key in [1, 0x80] {
                let offer = [1, 0, TARGET as u8, 1, 4, 0, 30];
                assert_eq!(offered_with(KEYED, &keyed(has_key)), Ok(offer.to_vec()));
            }
            let mismatch = "a key is named and the protocol has no place for one, or the other way";
            let mismatched = Err((Z_EINVAL, mismatch.to_string()));
            for options in [core::ptr::null(), &none, &unread] {
                assert_eq!(offered_with(KEYED, options), mismatched);
                let offer = offered_with(PROTOCOL, options).expect("sent with no key");
                assert_eq!(
                    offer,
                    offered_with(PROTOCOL, core::ptr::null()).expect("sent")
                );
            }
            assert_eq!(offered_with(PROTOCOL, &keyed(1)), mismatched);

            let mut reserved = keyed(1);
            reserved.reserved[6] = 1;
            let refused = |code| Err((code, String::new()));
            assert_eq!(
                offered_with(KEYED, &reserved),
                refused(WZ_CAPI_C_E_UNSUPPORTED)
            );
            let mut short = keyed(1);
            short.struct_size -= 1;
            assert_eq!(offered_with(KEYED, &short), refused(Z_EINVAL));
        }
    }

    /// A receiver whose node is all zero is at the node that first answers, and what another node
    /// answers under its number is counted through this library's door, which refuses in its
    /// codes. Turned red by a count that is not the endpoint's, or a zero node read as a node.
    #[test]
    fn a_recipient_with_no_node_is_the_node_that_answers() {
        // SAFETY: every pointer is a live local; each endpoint is dropped once, at the end.
        unsafe {
            let mut room = vec![0u8; PLACE_BYTES];
            let mut low =
                made(&mut [], &shape(1, 0), PROTOCOL, &options(1)).expect("the sender is made");
            let mut high =
                made(&mut room, &shape(0, 1), PROTOCOL, &options(2)).expect("the receiver is made");
            let sender = wz_capi_c_transfer_endpoint_loan(&low);
            let receiver = wz_capi_c_transfer_endpoint_loan(&high);
            let whole = [7u8; 30];
            let to = wz_capi_c_transfer_recipient_t {
                number: 2,
                node: z_id_t { id: [0; 16] },
            };
            let sent = wz_capi_c_transfer_endpoint_send(
                sender,
                whole.as_ptr(),
                whole.len(),
                TARGET,
                &to,
                1,
                core::ptr::null(),
                core::ptr::null_mut(),
                core::ptr::null_mut(),
            );
            assert_eq!(sent, Z_OK);
            assert_eq!(carry(sender, 1, receiver, 0), 1, "the offer");
            let mut answer = wz_capi_c_transfer_put_t::default();
            let owed = wz_capi_c_transfer_endpoint_next_put(receiver, &mut answer);
            assert_eq!(owed, Z_OK);
            for from in [zid(2), zid(3)] {
                let read = wz_capi_c_transfer_endpoint_receive(
                    sender,
                    answer.channel,
                    answer.bytes,
                    answer.len,
                    &from,
                    0,
                );
                assert_eq!(read, Z_OK);
            }
            let mut counts = wz_capi_c_transfer_endpoint_counts_t::default();
            let read = wz_capi_c_transfer_endpoint_get_counts(sender, &mut counts);
            assert_eq!((read, counts.other_answers), (Z_OK, 1));
            let mut piece = wz_capi_c_transfer_put_t::default();
            let owed = wz_capi_c_transfer_endpoint_next_put(sender, &mut piece);
            assert_eq!((owed, piece.has_node), (Z_OK, true));
            assert_eq!(piece.node.id, zid(2).id);

            counts.struct_size -= 1;
            let short = wz_capi_c_transfer_endpoint_get_counts(sender, &mut counts);
            assert_eq!(short, Z_EINVAL);
            let nowhere = wz_capi_c_transfer_endpoint_get_counts(sender, core::ptr::null_mut());
            assert_eq!(nowhere, Z_ENULL);
            wz_capi_c_transfer_endpoint_drop(wz_capi_c_transfer_endpoint_move(&mut low));
            wz_capi_c_transfer_endpoint_drop(wz_capi_c_transfer_endpoint_move(&mut high));
            let mut counts = wz_capi_c_transfer_endpoint_counts_t::default();
            let gone = wz_capi_c_transfer_endpoint_loan(&low);
            assert_eq!(
                wz_capi_c_transfer_endpoint_get_counts(gone, &mut counts),
                Z_ENULL
            );
        }
    }

    /// Each door refuses in this library's codes: null arguments and the gravestone with
    /// `Z_ENULL`, a protocol no endpoint is made of with `Z_EPARSE` and its reason, a reserved
    /// byte set with `WZ_CAPI_C_E_UNSUPPORTED`, a name or an event not there with
    /// `WZ_CAPI_C_E_NOT_FOUND`, and a shape larger than storage with `Z_EINVAL`. Turned red by a
    /// code of the pico ABI's (`Z_ERR_CONFIG_INVALID_VALUE`, `ZEXT_ERR_NOT_FOUND`) answered here.
    #[test]
    fn the_doors_refuse_in_this_library_s_codes() {
        // SAFETY: every pointer is a live local or null, as each door takes.
        unsafe {
            let mut needed = 0usize;
            assert_eq!(
                wz_capi_c_transfer_endpoint_storage_size(core::ptr::null(), &mut needed),
                Z_ENULL
            );
            let mut room = vec![0u8; PLACE_BYTES];
            let short = made(
                &mut room[..PLACE_BYTES - 1],
                &shape(0, 1),
                PROTOCOL,
                &options(2),
            );
            assert_eq!(short.err().map(|(code, _)| code), Some(Z_EINVAL));

            let refused = made(
                &mut room,
                &shape(0, 1),
                "{\"name\":\"none\"}\0",
                &options(2),
            );
            let (code, said) = refused
                .err()
                .expect("a document that is no protocol is refused");
            assert_eq!(code, Z_EPARSE);
            assert!(said.starts_with("transfer protocol: "), "{said}");

            let mut reserved = options(2);
            reserved.reserved[4] = 1;
            let unsupported = made(&mut room, &shape(0, 1), PROTOCOL, &reserved);
            assert_eq!(
                unsupported.err().map(|(code, _)| code),
                Some(WZ_CAPI_C_E_UNSUPPORTED)
            );

            assert_eq!(
                wz_capi_c_transfer_endpoint_new_in(
                    core::ptr::null_mut(),
                    room.as_mut_ptr(),
                    room.len(),
                    &shape(0, 1),
                    PROTOCOL.as_ptr().cast(),
                    core::ptr::null(),
                    core::ptr::null_mut(),
                ),
                Z_ENULL
            );

            let mut owned = made(&mut room, &shape(0, 1), PROTOCOL, &options(2)).expect("made");
            let this_ = wz_capi_c_transfer_endpoint_loan(&owned);
            let mut at = 0usize;
            let name = c"nowhere";
            assert_eq!(
                wz_capi_c_transfer_endpoint_find_channel(this_, name.as_ptr(), &mut at),
                WZ_CAPI_C_E_NOT_FOUND
            );
            assert!(events(this_).is_empty());
            assert_eq!(
                wz_capi_c_transfer_endpoint_give_back(this_, 0, 0),
                WZ_CAPI_C_E_NOT_FOUND
            );
            assert_eq!(
                wz_capi_c_transfer_endpoint_judge(this_, 0, ZEXT_TRANSFER_ABORT_REASON_NONE, 0, 0),
                WZ_CAPI_C_E_NOT_FOUND
            );
            wz_capi_c_transfer_endpoint_drop(wz_capi_c_transfer_endpoint_move(&mut owned));

            let gone = wz_capi_c_transfer_endpoint_loan(&owned);
            assert_eq!(wz_capi_c_transfer_endpoint_poll(gone, 0), Z_ENULL);
            let word =
                wz_capi_c_transfer_endpoint_judge(gone, 0, ZEXT_TRANSFER_ABORT_REASON_NONE, 0, 0);
            assert_eq!(word, Z_ENULL);
            assert_eq!(
                wz_capi_c_transfer_endpoint_poll(core::ptr::null(), 0),
                Z_ENULL
            );
            let mut put = wz_capi_c_transfer_put_t::default();
            assert_eq!(
                wz_capi_c_transfer_endpoint_next_put(gone, &mut put),
                Z_ENULL
            );
            assert!(!wz_capi_c_internal_transfer_endpoint_check(
                core::ptr::null()
            ));
        }
    }

    /// The default is written by its own row through the one writer, no further than the
    /// program's `struct_size`, and states what the endpoint's own defaults state. Turned red by a
    /// door that writes another row than the pico ABI's.
    #[test]
    fn the_options_default_to_the_endpoint_s() {
        crate::sized_options::the_default_writes_no_further_than_its_size(
            ENDPOINT_DEFAULTS,
            &wz_capi_c_transfer_endpoint_options_t::default(),
            |a, b| a == b,
            // SAFETY: the check's buffers hold their `struct_size` bytes, or are null.
            |at| unsafe { wz_capi_c_transfer_endpoint_options_default(at) },
        );
    }

    /// The numbers the body takes and writes, by the suffix their header names share.
    fn values() -> Vec<(&'static str, u64)> {
        vec![
            ("CLASS_OFFER", u64::from(ZEXT_TRANSFER_CLASS_OFFER)),
            ("CLASS_ANSWER", u64::from(ZEXT_TRANSFER_CLASS_ANSWER)),
            ("CLASS_PIECE", u64::from(ZEXT_TRANSFER_CLASS_PIECE)),
            ("CLASS_END", u64::from(ZEXT_TRANSFER_CLASS_END)),
            (
                "CLASS_END_ANSWER",
                u64::from(ZEXT_TRANSFER_CLASS_END_ANSWER),
            ),
            ("CLASS_ABORT", u64::from(ZEXT_TRANSFER_CLASS_ABORT)),
            (
                "CLASS_ABORT_ANSWER",
                u64::from(ZEXT_TRANSFER_CLASS_ABORT_ANSWER),
            ),
            ("TO_KEY", u64::from(ZEXT_TRANSFER_TO_KEY)),
            ("TO_NODE", u64::from(ZEXT_TRANSFER_TO_NODE)),
            ("PUT_SENT", u64::from(ZEXT_TRANSFER_PUT_SENT)),
            ("PUT_UNREACHABLE", u64::from(ZEXT_TRANSFER_PUT_UNREACHABLE)),
            ("PUT_LATER", u64::from(ZEXT_TRANSFER_PUT_LATER)),
            ("EVENT_NONE", u64::from(ZEXT_TRANSFER_EVENT_NONE)),
            ("EVENT_RECEIVED", u64::from(ZEXT_TRANSFER_EVENT_RECEIVED)),
            ("EVENT_FAILED", u64::from(ZEXT_TRANSFER_EVENT_FAILED)),
            (
                "EVENT_RECEIVER_ENDED",
                u64::from(ZEXT_TRANSFER_EVENT_RECEIVER_ENDED),
            ),
            ("EVENT_OVER", u64::from(ZEXT_TRANSFER_EVENT_OVER)),
            ("EVENT_OFFERED", u64::from(ZEXT_TRANSFER_EVENT_OFFERED)),
            ("END_RELEASED", u64::from(ZEXT_TRANSFER_END_RELEASED)),
            ("END_SENT", u64::from(ZEXT_TRANSFER_END_SENT)),
            ("END_UNCONFIRMED", u64::from(ZEXT_TRANSFER_END_UNCONFIRMED)),
            ("END_REFUSED", u64::from(ZEXT_TRANSFER_END_REFUSED)),
            ("END_UNANSWERED", u64::from(ZEXT_TRANSFER_END_UNANSWERED)),
            ("END_ABORTED", u64::from(ZEXT_TRANSFER_END_ABORTED)),
            ("END_GONE", u64::from(ZEXT_TRANSFER_END_GONE)),
            ("END_CANCELLED", u64::from(ZEXT_TRANSFER_END_CANCELLED)),
            ("END_STALLED", u64::from(ZEXT_TRANSFER_END_STALLED)),
            ("ANSWER_NONE", u64::from(ZEXT_TRANSFER_ANSWER_NONE)),
            ("ANSWER_ACCEPTED", u64::from(ZEXT_TRANSFER_ANSWER_ACCEPTED)),
            ("ANSWER_NO_ROOM", u64::from(ZEXT_TRANSFER_ANSWER_NO_ROOM)),
            ("ANSWER_BUSY", u64::from(ZEXT_TRANSFER_ANSWER_BUSY)),
            (
                "ANSWER_UNSUPPORTED",
                u64::from(ZEXT_TRANSFER_ANSWER_UNSUPPORTED),
            ),
            (
                "ANSWER_INVALID_SIZE",
                u64::from(ZEXT_TRANSFER_ANSWER_INVALID_SIZE),
            ),
            (
                "ANSWER_INVALID_PARAMETER",
                u64::from(ZEXT_TRANSFER_ANSWER_INVALID_PARAMETER),
            ),
            ("ANSWER_NOT_HELD", u64::from(ZEXT_TRANSFER_ANSWER_NOT_HELD)),
            ("FAILURE_BROKEN", u64::from(ZEXT_TRANSFER_FAILURE_BROKEN)),
            (
                "FAILURE_INCOMPLETE",
                u64::from(ZEXT_TRANSFER_FAILURE_INCOMPLETE),
            ),
            ("FAILURE_ABORTED", u64::from(ZEXT_TRANSFER_FAILURE_ABORTED)),
            ("FAILURE_LEASE", u64::from(ZEXT_TRANSFER_FAILURE_LEASE)),
            (
                "FAILURE_CANCELLED",
                u64::from(ZEXT_TRANSFER_FAILURE_CANCELLED),
            ),
            ("FAILURE_VERSION", u64::from(ZEXT_TRANSFER_FAILURE_VERSION)),
            ("FAILURE_GONE", u64::from(ZEXT_TRANSFER_FAILURE_GONE)),
            (
                "FAILURE_REJECTED",
                u64::from(ZEXT_TRANSFER_FAILURE_REJECTED),
            ),
            (
                "ABORT_REASON_NONE",
                u64::from(ZEXT_TRANSFER_ABORT_REASON_NONE),
            ),
            (
                "ABORT_REASON_BROKEN",
                u64::from(ZEXT_TRANSFER_ABORT_REASON_BROKEN),
            ),
            (
                "ABORT_REASON_LEASE",
                u64::from(ZEXT_TRANSFER_ABORT_REASON_LEASE),
            ),
            (
                "ABORT_REASON_GONE",
                u64::from(ZEXT_TRANSFER_ABORT_REASON_GONE),
            ),
            (
                "ABORT_REASON_STATED",
                u64::from(ZEXT_TRANSFER_ABORT_REASON_STATED),
            ),
            ("HAS_SENDER", u64::from(ZEXT_TRANSFER_HAS_SENDER)),
            ("HAS_TARGET", u64::from(ZEXT_TRANSFER_HAS_TARGET)),
            ("HAS_TOTAL", u64::from(ZEXT_TRANSFER_HAS_TOTAL)),
            ("HAS_REASON", u64::from(ZEXT_TRANSFER_HAS_REASON)),
            ("HAS_RESULT", u64::from(ZEXT_TRANSFER_HAS_RESULT)),
            ("HAS_KEY", u64::from(ZEXT_TRANSFER_HAS_KEY)),
        ]
    }

    /// Every `WZ_CAPI_C_TRANSFER_*` the header defines has the value of the body's number of the
    /// same name, and every number of the body is defined: the header states this library's names
    /// of the pico ABI's numbers, which no Rust test reads otherwise. The code of a thing not
    /// there is the header's too. Turned red by a number added to the body and not the header,
    /// or a header value that differs.
    #[test]
    fn the_header_states_the_body_s_numbers() {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/include/wz_capi_c.h");
        let header = std::fs::read_to_string(path).expect("the header");
        let mut defined: Vec<(String, u64)> = header
            .lines()
            .filter_map(|line| line.strip_prefix("#define WZ_CAPI_C_TRANSFER_"))
            .map(|rest| {
                let (name, value) = rest.split_once(' ').expect("a name and a value");
                let digits = value
                    .trim_end_matches(')')
                    .rsplit(')')
                    .next()
                    .expect("a cast value");
                (name.to_string(), digits.parse().expect("a number"))
            })
            .collect();
        defined.sort();
        let mut values: Vec<(String, u64)> = values()
            .into_iter()
            .map(|(name, value)| (name.to_string(), value))
            .collect();
        values.sort();
        assert_eq!(defined, values);
        let not_found = format!("#define WZ_CAPI_C_E_NOT_FOUND ({WZ_CAPI_C_E_NOT_FOUND})");
        assert!(header.lines().any(|line| line == not_found), "{not_found}");
    }
}
