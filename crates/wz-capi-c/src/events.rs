// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The LINK and TRANSPORT event planes — the surface a C program uses to ask
//! which peers a session is connected to, over which links, and to be told when
//! that changes.
//!
//! ## What this closes
//!
//! open-debt item 593 recorded that zenoh-c 1.10.0 added three planes wz builds
//! none of, and that a C program naming their symbols dies at LINK. R2257 built
//! the first (cancellation tokens, nine symbols) and R2258 answered two strays.
//! This module is the remaining large piece: NINETY-TWO symbols on the
//! `unstable` and `unstable-shm` arms, measured as the set difference between
//! upstream's `libzenohc.so` and wz's cdylib rather than counted off a prefix —
//! link 31, transport 25, closures 26, declare 4, info 3, undeclare 2, and
//! `zc_internal_create_transport`.
//!
//! It is ONE plane rather than seven despite that family split, and taking it
//! whole is deliberate. The families are not separable: a `z_link_event_t` is
//! only reachable through a `z_owned_closure_link_event_t`, which is only
//! installed by `z_declare_link_events_listener`, which is only undeclared by
//! `z_undeclare_link_events_listener`. Shipping any verb alone leaves a header
//! that promises a link which fails — the exact defect the item names.
//!
//! ## Gating is MEASURED per arm, not inferred from the header
//!
//! Upstream exports all ninety-two only where `Z_FEATURE_UNSTABLE_API` is set:
//! measured with `nm -D` against all four provisioned arms, the `nounstable` and
//! `nounstable-shm` oracles define ZERO of them. So the module is
//! `zenoh-c-no-unstable-api`-gated, and exporting it unconditionally would put wz
//! ABOVE its reference and red `wz_exports_nothing_the_reference_does_not` —
//! which is what R2257 measured when it made the same call for the cancellation
//! plane.
//!
//! ## Where the values come from
//!
//! Every field is READ off an established face, through the port's
//! [`wz_capi_port::SessionApi::face_snapshots`], which each engine answers from the faces it
//! keeps, and every listener is the port's watch of them
//! ([`wz_capi_port::SessionApi::watch_faces`]). Nothing here is invented:
//!
//! - `src` / `dst` come from `SessionLinkActions::link_endpoints_all`, the
//!   feature-free form of the walk the adminspace renderer already used — one
//!   entry per PHYSICAL link, which is the load-bearing count.
//! - `interfaces` keeps `LinkSubject`'s THREE-state answer. Upstream cannot
//!   express "could not determine" and maps a failed lookup to an empty array;
//!   wz distinguishes them internally, and this ABI has to flatten the two
//!   because the C type has no third state. It flattens toward the EMPTY array
//!   upstream also produces, so a C program sees no shape upstream does not.
//! - `is_streamed` / `reliability` are derived from the link's KIND, which is
//!   where the property lives; see
//!   [`LinkKind::is_streamed`](wz_session_core::link::LinkKind::is_streamed).
//!   R2794 — not from the protocol a rule sees: the datagram link is `quic` to a
//!   rule and still unstreamed, and this line used to name the rule enum.
//! - `mtu` is the negotiated batch budget, the same value the fragmenter sizes
//!   against.
//!
//! ## What a transport and a switch decide
//!
//! The priorities and the reliability are the transport's to state: on one that negotiated QoS,
//! the band and the class its handshake settled, every priority and what the link's kind delivers
//! where it settled none; on one that did not, neither, which `z_link_priorities` and
//! `z_link_reliability` answer with `false` (`zenoh/src/api/info.rs` @
//! `let priorities = if is_qos {`).
//!
//! `z_link_group` writes the group of a group member's link and the null string for a unicast
//! link, which has none (open-debt item 913); `z_link_auth_identifier` the common name of the
//! certificate a `tls/` or `quic/` link's peer presented and the null string for every other
//! link, as zenoh-c writes an absent text.
//!
//! The name and the band are kept in a link's value only with `link-accessors`, on in zenoh-c's
//! preset as zenoh-c answers both. Without it the build reads no certificate and keeps neither, and
//! the two accessors answer as for a link that has none.

use std::ffi::c_void;
use std::sync::Arc;

use wz_capi_port::Refusal;
use wz_session_core::face::{FaceEventKind, FaceEventSink, FaceSnapshot, LinkSnapshot};

use crate::abi::{
    z_closure_drop_callback_t, z_loaned_session_t, z_moved_string_t, z_owned_string_array_t,
    z_owned_string_t, z_sample_kind_t, Handle, Z_SAMPLE_KIND_DELETE, Z_SAMPLE_KIND_PUT,
};
use crate::ffi::{guard_val, guarded};
use crate::option_defaults::{write_defaults, Defaults};
use crate::publisher::{z_reliability_t, Z_RELIABILITY_BEST_EFFORT, Z_RELIABILITY_RELIABLE};
use crate::result::{ZResult, Z_EGENERIC, Z_EINVAL, Z_ENULL, Z_EUNAVAILABLE, Z_OK};
use crate::session::{session_handle, EngineHold, ZENOH_UDP_MTU};
use crate::zid::z_id_t;

// ---------------------------------------------------------------------------
// The opaque families
// ---------------------------------------------------------------------------

crate::abi::define_opaque!(z_owned_link_t, z_loaned_link_t, z_moved_link_t, 144);
crate::abi::define_opaque!(
    z_owned_link_event_t,
    z_loaned_link_event_t,
    z_moved_link_event_t,
    152
);
crate::abi::define_opaque!(
    z_owned_link_events_listener_t,
    z_loaned_link_events_listener_t,
    z_moved_link_events_listener_t,
    24
);
crate::abi::define_opaque!(
    z_owned_transport_events_listener_t,
    z_loaned_transport_events_listener_t,
    z_moved_transport_events_listener_t,
    24
);

/// Owned transport (zenoh-c `z_owned_transport_t`, `zenoh_opaque.h`:
/// `ALIGN(1) uint8_t _0[19]`, or `[20]` on a shared-memory build).
///
/// A VALUE, not a handle, and the nineteen bytes are why: 16 for the zid plus
/// three one-byte scalars is exactly the whole of upstream's type. That is also
/// why `zc_internal_create_transport` can build one from four arguments and why
/// `z_transport_drop` frees nothing — there is no owned allocation to free, and
/// writing one anyway would make `z_transport_clone` a deep copy of nothing.
///
/// ⚠ THE TYPE ITSELF DIFFERS BY ARM, which is not something the other three
/// families in this module do: `Z_FEATURE_SHARED_MEMORY` adds a twentieth byte
/// for `is_shm`, renames the constructor to `zc_internal_create_transport_shm`
/// (six parameters, not five) and adds `z_transport_is_shm`. MEASURED from
/// `zenoh_opaque.h` on both provisioned oracles rather than inferred: the
/// no-SHM header says 19/20 for transport/event and the SHM one says 20/21.
/// R2258's lesson, applied a round later — a plane's gating is read per arm from
/// the artifact, and this is the case where reading it changed the LAYOUT and
/// not merely the export list.
#[repr(C)]
pub struct z_owned_transport_t {
    pub(crate) zid: [u8; 16],
    pub(crate) whatami: u8,
    pub(crate) is_qos: u8,
    pub(crate) is_multicast: u8,
    /// The SHM arm's twentieth byte. See the type's own note.
    #[cfg(feature = "zenoh-c-shared-memory")]
    pub(crate) is_shm: u8,
}

/// Loaned transport — the same bytes, borrowed.
#[repr(C)]
pub struct z_loaned_transport_t {
    pub(crate) zid: [u8; 16],
    pub(crate) whatami: u8,
    pub(crate) is_qos: u8,
    pub(crate) is_multicast: u8,
    /// See [`z_owned_transport_t::is_shm`].
    #[cfg(feature = "zenoh-c-shared-memory")]
    pub(crate) is_shm: u8,
}

/// Moved transport.
#[repr(C)]
pub struct z_moved_transport_t {
    pub(crate) _this: z_owned_transport_t,
}

// A transport is a copy of a face's facts, which holds nothing to let go of.
crate::abi::owned_type!(z_owned_transport_t, z_moved_transport_t, |_v| false);

/// Owned transport event (zenoh-c `z_owned_transport_event_t`,
/// `zenoh_opaque.h`: `ALIGN(1) uint8_t _0[20]`) — a transport plus which way it
/// moved.
#[repr(C)]
pub struct z_owned_transport_event_t {
    pub(crate) transport: z_owned_transport_t,
    pub(crate) kind: u8,
}

/// Loaned transport event.
#[repr(C)]
pub struct z_loaned_transport_event_t {
    pub(crate) transport: z_owned_transport_t,
    pub(crate) kind: u8,
}

/// Moved transport event.
#[repr(C)]
pub struct z_moved_transport_event_t {
    pub(crate) _this: z_owned_transport_event_t,
}

impl z_owned_transport_event_t {
    /// The gravestone: the transport's, and no kind.
    #[inline]
    pub(crate) fn null_value() -> Self {
        Self {
            transport: z_owned_transport_t::null_value(),
            kind: 0,
        }
    }
}

// An event is a copy of a transport's facts and a kind, which hold nothing to let go of.
crate::abi::owned_type!(z_owned_transport_event_t, z_moved_transport_event_t, |_v| {
    false
});

/// The transport footprint this arm's header declares — 19 without SHM, 20 with
/// it. Named once so the four assertions below cannot drift apart.
#[cfg(not(feature = "zenoh-c-shared-memory"))]
const TRANSPORT_BYTES: usize = 19;
/// See the no-SHM twin.
#[cfg(feature = "zenoh-c-shared-memory")]
const TRANSPORT_BYTES: usize = 20;

const _: () = {
    assert!(std::mem::size_of::<z_owned_transport_t>() == TRANSPORT_BYTES);
    assert!(std::mem::align_of::<z_owned_transport_t>() == 1);
    assert!(std::mem::size_of::<z_loaned_transport_t>() == TRANSPORT_BYTES);
    assert!(std::mem::size_of::<z_moved_transport_t>() == TRANSPORT_BYTES);
    // An event is a transport plus one kind byte, on either arm.
    assert!(std::mem::size_of::<z_owned_transport_event_t>() == TRANSPORT_BYTES + 1);
    assert!(std::mem::align_of::<z_owned_transport_event_t>() == 1);
    assert!(std::mem::size_of::<z_loaned_transport_event_t>() == TRANSPORT_BYTES + 1);
    assert!(std::mem::size_of::<z_moved_transport_event_t>() == TRANSPORT_BYTES + 1);
};

impl z_owned_transport_t {
    /// The gravestone: all zero, a zid and a role that are both absent, which is the value
    /// `z_internal_transport_check` reads as "not a transport".
    ///
    /// A transport that a session reports has a zid (wz mints one from entropy and refuses a
    /// zero) and always a role, so this needs no separate valid flag, which is what lets the
    /// type stay nineteen bytes.
    #[inline]
    pub(crate) fn null_value() -> Self {
        Self {
            zid: [0u8; 16],
            whatami: 0,
            is_qos: 0,
            is_multicast: 0,
            #[cfg(feature = "zenoh-c-shared-memory")]
            is_shm: 0,
        }
    }

    #[inline]
    fn from_snapshot(snapshot: &FaceSnapshot) -> Self {
        Self {
            zid: snapshot.zid,
            whatami: whatami_c_from_wire(snapshot.whatami),
            is_qos: u8::from(snapshot.is_qos),
            is_multicast: u8::from(snapshot.is_multicast),
            #[cfg(feature = "zenoh-c-shared-memory")]
            is_shm: u8::from(snapshot.is_shm),
        }
    }

    /// Whether this holds a transport and not the gravestone. A transport has a role (1, 2 or 4),
    /// which the gravestone does not (it is all zero), and a program can build one over a zero
    /// zid (`zc_internal_create_transport`, which zenoh-c's `z_api_info` does and then checks),
    /// so the zid alone is not the test.
    #[inline]
    fn is_live(&self) -> bool {
        self.zid != [0u8; 16] || self.whatami != 0
    }
}

/// zenoh-c's `z_whatami_t` — `Z_WHATAMI_ROUTER = 1`, `PEER = 2`, `CLIENT = 4`
/// (`zenoh_commons.h:228-232`). A BITMASK, unlike wz's dense wire form.
pub type z_whatami_t = std::ffi::c_int;
/// `Z_WHATAMI_ROUTER` = 1.
pub const Z_WHATAMI_ROUTER: z_whatami_t = 1;
/// `Z_WHATAMI_PEER` = 2.
pub const Z_WHATAMI_PEER: z_whatami_t = 2;
/// `Z_WHATAMI_CLIENT` = 4.
pub const Z_WHATAMI_CLIENT: z_whatami_t = 4;

/// Map wz's 2-bit INIT wire role (0 Router, 1 Peer, 2 Client) onto zenoh-c's
/// bitmask spelling.
///
/// The two encodings are genuinely different and the conversion has to happen
/// SOMEWHERE: the wire form is dense because it rides two bits of a header, and
/// the C form is a mask because `z_scout` takes a union of roles. Doing it here,
/// at the ABI boundary, is the same split `peer_identities` documents for the
/// `z_info_*` exports.
///
/// An unrecognised wire value maps to `Z_WHATAMI_PEER` rather than to zero:
/// zero is not a role in upstream's enum, and handing a C `switch` a value none
/// of its cases match is worse than naming the role a session that both
/// publishes and answers is.
#[inline]
fn whatami_c_from_wire(wire: u8) -> u8 {
    let mask = match wire {
        0 => Z_WHATAMI_ROUTER,
        2 => Z_WHATAMI_CLIENT,
        _ => Z_WHATAMI_PEER,
    };
    // Every one of the three fits a byte, which is what makes the 19-byte
    // layout possible; the C accessor widens it back to the enum's `int`.
    mask as u8
}

// ---------------------------------------------------------------------------
// Link state
// ---------------------------------------------------------------------------

/// What an owned link's handle points at — one physical link's readable facts,
/// captured at the moment the snapshot was taken.
///
/// A COPY rather than a borrow of the live face, because upstream's ownership
/// says so: `z_link_clone` produces a link that outlives the callback it was
/// handed to, and a link whose accessors reached into a face would answer
/// differently — or crash — once that face went down. A link value is a reading,
/// and a reading does not change.
#[derive(Clone)]
struct LinkState {
    src: wz_session_core::face::LinkLocator,
    dst: wz_session_core::face::LinkLocator,
    /// The group locator of a group member's link, `None` on a unicast one.
    group: Option<wz_session_core::face::GroupText>,
    interfaces: wz_session_core::link::InterfaceNames,
    mtu: u16,
    is_streamed: bool,
    reliability: Option<z_reliability_t>,
    zid: [u8; 16],
    /// The common name of the end certificate a `tls/` or `quic/` link's peer presented
    /// ([`LinkSnapshot::auth_identifier`]).
    #[cfg(feature = "link-accessors")]
    auth_identifier: Option<wz_session_core::credential_identity::CommonName>,
    /// The priorities the link serves, as upstream's link reports them
    /// ([`LinkSnapshot::reported_priorities`]).
    #[cfg(feature = "link-accessors")]
    priorities: Option<(u8, u8)>,
}

impl LinkState {
    /// The link `link` of the transport `face`, as zenoh's link reads one: what a transport that
    /// negotiated QoS states of its priorities and its reliability is the transport's to say
    /// (`zenoh/src/api/info.rs` @ `pub(crate) fn new(zid: ZenohId, link: &zenoh_link_commons::Link, is_qos: bool) -> Self {`).
    fn from_snapshot(link: &LinkSnapshot, face: &FaceSnapshot) -> Self {
        let zid = face.zid;
        let reliability = link.reported_reliable(face.is_qos).map(|reliable| {
            if reliable {
                Z_RELIABILITY_RELIABLE
            } else {
                Z_RELIABILITY_BEST_EFFORT
            }
        });
        if let Some(group) = &link.group {
            // Open-debt item 913 — a group member's link, as zenoh builds one from its
            // multicast link: this node's locator to the member's, over the group, with the
            // link's MTU, no interfaces, no auth identifier, and the priorities and reliability its
            // transport states (`io/zenoh-link-commons/src/lib.rs` @
            // `pub fn new_multicast(link: &LinkMulticast) -> Self {`).
            return Self {
                src: link.src.clone(),
                dst: link.dst.clone(),
                group: Some(group.locator.clone()),
                interfaces: wz_session_core::link::InterfaceNames::NONE,
                mtu: ZENOH_UDP_MTU,
                is_streamed: false,
                reliability,
                zid,
                #[cfg(feature = "link-accessors")]
                auth_identifier: None,
                #[cfg(feature = "link-accessors")]
                priorities: link.reported_priorities(face.is_qos),
            };
        }
        Self {
            group: None,
            src: link.src.clone(),
            dst: link.dst.clone(),
            // The three-state answer flattens HERE and nowhere else: upstream's
            // array has no "undetermined", so an undetermined lookup reports the
            // same empty array upstream reports for one.
            interfaces: link
                .interfaces
                .clone()
                .unwrap_or(wz_session_core::link::InterfaceNames::NONE),
            mtu: link.mtu,
            // A driver that cannot name its protocol cannot be called streamed;
            // upstream's `z_link_is_streamed` has no third answer, and `false`
            // is the one that does not claim framing wz cannot show.
            // R2794 — read off the link's KIND. The rule protocol cannot answer
            // this: the datagram link is `quic` to a rule and still unstreamed.
            is_streamed: link.kind.map(|k| k.is_streamed()).unwrap_or(false),
            reliability,
            zid,
            #[cfg(feature = "link-accessors")]
            auth_identifier: link.auth_identifier().and(link.cert_common_name.clone()),
            #[cfg(feature = "link-accessors")]
            priorities: link.reported_priorities(face.is_qos),
        }
    }
}

/// Borrow the state behind a loaned link.
///
/// # Safety
/// `link` must be null or a live loaned link whose handle this crate minted.
#[inline]
unsafe fn link_state<'a>(link: *const z_loaned_link_t) -> Option<&'a LinkState> {
    if link.is_null() {
        return None;
    }
    // SAFETY: the caller's contract.
    let handle = unsafe { (*link).handle };
    if handle.is_null() {
        return None;
    }
    // SAFETY: a live `Box<LinkState>` this module leaked.
    Some(unsafe { &*(handle as *const LinkState) })
}

/// Mint an owned link over `state`.
#[inline]
fn owned_link(state: LinkState) -> z_owned_link_t {
    z_owned_link_t::from_handle(Box::into_raw(Box::new(state)) as Handle)
}

/// Write `text` into `str_out`, or leave a gravestone when it is null.
///
/// # Safety
/// `str_out` must be null or valid and writable.
#[inline]
unsafe fn write_string(str_out: *mut z_owned_string_t, text: &str) {
    if str_out.is_null() {
        return;
    }
    // SAFETY: the caller's contract.
    unsafe { *str_out = crate::string::owned_string_from(text.as_bytes()) };
}

/// Write `text` into `str_out`, or the null string where there is none, as zenoh-c writes an
/// optional text of a link (`src/info.rs` @ `.unwrap_or(CStringOwned::gravestone()),`).
///
/// # Safety
/// `str_out` must be null or valid and writable.
#[inline]
unsafe fn write_optional_string(str_out: *mut z_owned_string_t, text: Option<&str>) {
    if str_out.is_null() {
        return;
    }
    let value = match text {
        Some(text) => crate::string::owned_string_from(text.as_bytes()),
        None => crate::string::null_string(),
    };
    // SAFETY: the caller's contract.
    unsafe { *str_out = value };
}

// ---------------------------------------------------------------------------
// The four closures
// ---------------------------------------------------------------------------

/// The C call a link closure carries (`zenoh_commons.h:573`).
pub type z_closure_link_callback_t =
    Option<unsafe extern "C" fn(link: *mut z_loaned_link_t, context: *mut c_void)>;
/// The C call a link-event closure carries (`zenoh_commons.h:606`).
pub type z_closure_link_event_callback_t =
    Option<unsafe extern "C" fn(event: *mut z_loaned_link_event_t, context: *mut c_void)>;
/// The C call a transport closure carries (`zenoh_commons.h:714`).
pub type z_closure_transport_callback_t =
    Option<unsafe extern "C" fn(transport: *mut z_loaned_transport_t, context: *mut c_void)>;
/// The C call a transport-event closure carries (`zenoh_commons.h:747`).
pub type z_closure_transport_event_callback_t =
    Option<unsafe extern "C" fn(event: *mut z_loaned_transport_event_t, context: *mut c_void)>;

/// Define one of the four closure families.
///
/// TRANSPARENT rather than opaque, for the reason
/// [`z_owned_closure_sample_t`](crate::abi::z_owned_closure_sample_t) states:
/// upstream declares the three fields inline because the C side builds the value
/// itself through the `z_closure` macro, so the layout must match field for
/// field and not merely in size.
macro_rules! define_event_closure {
    ($Owned:ident, $Loaned:ident, $Moved:ident, $Callback:ty) => {
        /// Owned closure — context, call, drop.
        #[repr(C)]
        pub struct $Owned {
            pub(crate) context: *mut c_void,
            pub(crate) call: $Callback,
            pub(crate) drop: z_closure_drop_callback_t,
        }

        /// Loaned closure — three `size_t` in upstream's header, the same three
        /// words borrowed.
        #[repr(C)]
        pub struct $Loaned {
            pub(crate) context: *mut c_void,
            pub(crate) call: $Callback,
            pub(crate) drop: z_closure_drop_callback_t,
        }

        /// Moved closure.
        #[repr(C)]
        pub struct $Moved {
            pub(crate) _this: $Owned,
        }

        $crate::abi::owned_type!(closure $Owned, $Moved);

        impl $Owned {
            /// The gravestone: no context, no callbacks.
            #[inline]
            pub(crate) fn null_value() -> Self {
                Self {
                    context: std::ptr::null_mut(),
                    call: None,
                    drop: None,
                }
            }

            /// Take this closure's parts, leaving a gravestone behind — the
            /// move semantics every `z_moved_*` argument has.
            #[inline]
            fn take(&mut self) -> Self {
                std::mem::replace(self, Self::null_value())
            }

            /// Run this closure's C `drop(context)`, once.
            #[inline]
            fn run_drop(&mut self) {
                let taken = self.take();
                if let Some(drop) = taken.drop {
                    // SAFETY: the C side installed both; running `drop` with the
                    // context it was installed with is the contract.
                    unsafe { drop(taken.context) };
                }
            }
        }

        const _: () = {
            assert!(std::mem::size_of::<$Owned>() == 3 * std::mem::size_of::<usize>());
            assert!(std::mem::size_of::<$Loaned>() == std::mem::size_of::<$Owned>());
            assert!(std::mem::size_of::<$Moved>() == std::mem::size_of::<$Owned>());
        };
    };
}

define_event_closure!(
    z_owned_closure_link_t,
    z_loaned_closure_link_t,
    z_moved_closure_link_t,
    z_closure_link_callback_t
);
define_event_closure!(
    z_owned_closure_link_event_t,
    z_loaned_closure_link_event_t,
    z_moved_closure_link_event_t,
    z_closure_link_event_callback_t
);
define_event_closure!(
    z_owned_closure_transport_t,
    z_loaned_closure_transport_t,
    z_moved_closure_transport_t,
    z_closure_transport_callback_t
);
define_event_closure!(
    z_owned_closure_transport_event_t,
    z_loaned_closure_transport_event_t,
    z_moved_closure_transport_event_t,
    z_closure_transport_event_callback_t
);

/// A closure the drive task invokes, held across threads.
///
/// # Safety
/// The premise is the one every C closure on this ABI rests on and it is stated
/// rather than assumed: the C application thread NEVER invokes these directly.
/// They run only where the engine tells its faces, and each call goes through
/// the closure's own lock, so there is no concurrent invocation for the C side
/// to have to synchronise, whichever thread the engine tells them from.
struct EventClosure<T> {
    closure: wz_host_sync::Mutex<T>,
    held: HeldTransitions,
}

impl<T> EventClosure<T> {
    /// `closure`, holding what its watch is told until [`Self::finish_history`] when `history`.
    fn new(closure: T, history: bool) -> Self {
        Self {
            closure: wz_host_sync::Mutex::new(closure),
            held: HeldTransitions::new(history),
        }
    }

    /// Hand a transition to `deliver`, or hold it while the history is being reported.
    fn deliver_or_hold(
        &self,
        kind: FaceEventKind,
        snapshot: &FaceSnapshot,
        deliver: fn(&Self, FaceEventKind, &FaceSnapshot),
    ) {
        if !self.held.hold(kind, snapshot) {
            deliver(self, kind, snapshot);
        }
    }

    /// Hand `deliver` what was held while the history was reported, in order, and let what
    /// comes after go straight through.
    fn finish_history(&self, deliver: fn(&Self, FaceEventKind, &FaceSnapshot)) {
        while let Some((kind, snapshot)) = self.held.release_next() {
            deliver(self, kind, &snapshot);
        }
    }
}

/// While a listener declared with `history` reports the faces connected at its declaration,
/// the transitions its watch is told, in the order it was told them; `None` once they go
/// straight to the closure. Held only briefly, never across a call.
///
/// Not generic over the closure, so the hold is compiled once for every listener kind rather
/// than once per closure type. Measured on one machine, capic-client: the hold written inside
/// `EventClosure<T>` cost 4,608 bytes of text, and 3,320 once moved here.
struct HeldTransitions(
    wz_host_sync::Mutex<Option<std::collections::VecDeque<(FaceEventKind, FaceSnapshot)>>>,
);

impl HeldTransitions {
    fn new(history: bool) -> Self {
        Self(wz_host_sync::Mutex::new(
            history.then(std::collections::VecDeque::new),
        ))
    }

    /// Hold the transition if the history is still being reported; `false` when it goes
    /// straight through.
    fn hold(&self, kind: FaceEventKind, snapshot: &FaceSnapshot) -> bool {
        let mut held = self.0.lock();
        match held.as_mut() {
            Some(queue) => {
                queue.push_back((kind, snapshot.clone()));
                true
            }
            None => false,
        }
    }

    /// The next held transition. The hold ends only when it is found empty under its lock, so
    /// no transition overtakes one still held; from then on nothing is held.
    fn release_next(&self) -> Option<(FaceEventKind, FaceSnapshot)> {
        let mut held = self.0.lock();
        let next = held.as_mut()?.pop_front();
        if next.is_none() {
            *held = None;
        }
        next
    }
}

// SAFETY: as stated on `EventClosure` — a single invoking role.
unsafe impl<T> Send for EventClosure<T> {}
// SAFETY: as above.
unsafe impl<T> Sync for EventClosure<T> {}

// ---------------------------------------------------------------------------
// Listener state
// ---------------------------------------------------------------------------

/// What a listener handle points at: the session's engine it watches and the
/// id that undeclares it.
///
/// A count of the engine is held so `z_undeclare_*` works after the C program
/// has dropped its session handle — upstream's listeners are independently
/// owned, and a listener that could not undeclare itself once its session
/// variable went out of scope would leak the C closure's context forever.
struct ListenerState {
    engine: EngineHold,
    watcher: u64,
}

impl Drop for ListenerState {
    fn drop(&mut self) {
        wz_capi_port::SessionApi::unwatch_faces(&*self.engine, self.watcher);
    }
}

/// What a declare answers when the engine refused its watch: the error zenoh-c
/// declares on a closed session with, and `Z_EUNAVAILABLE` for an engine that has
/// no room for another watcher, as the other declares of this ABI answer.
fn watch_refused(refusal: Refusal) -> ZResult {
    match refusal {
        Refusal::Closed => Z_EGENERIC,
        _ => Z_EUNAVAILABLE,
    }
}

// ---------------------------------------------------------------------------
// Options
// ---------------------------------------------------------------------------

/// zenoh-c `z_link_events_listener_options_t` (`zenoh_commons.h:801-810`).
#[repr(C)]
pub struct z_link_events_listener_options_t {
    /// Replay the links already established when the listener is declared.
    pub history: bool,
    /// Restrict to one transport's links, or NULL for all. OWNERSHIP IS TAKEN.
    pub transport: *mut z_moved_transport_t,
}

/// zenoh-c `z_transport_events_listener_options_t` (`zenoh_commons.h:845-851`).
#[repr(C)]
pub struct z_transport_events_listener_options_t {
    /// Replay the transports already connected when the listener is declared.
    pub history: bool,
}

/// zenoh-c `z_info_links_options_t` (`zenoh_commons.h:1047-1054`).
#[repr(C)]
pub struct z_info_links_options_t {
    /// Restrict to one transport's links, or NULL for all. OWNERSHIP IS TAKEN.
    pub transport: *mut z_moved_transport_t,
}

/// The transport a links filter keeps: its zid and whether it is multicast. Both, because a
/// node can hold a unicast and a multicast transport to one peer, and zenoh keeps the links of
/// the one the filter names (`zenoh/src/net/runtime/mod.rs` @
/// `Some(t) if t.is_multicast => self.get_links_transport_multicast(&t.zid),`).
type TransportFilter = Option<([u8; 16], bool)>;

/// Read a moved-transport filter, taking ownership as upstream's doc says it
/// does, and answer the transport to keep.
///
/// # Safety
/// `moved` must be null or a valid moved transport.
#[inline]
unsafe fn take_transport_filter(moved: *mut z_moved_transport_t) -> TransportFilter {
    if moved.is_null() {
        return None;
    }
    // SAFETY: the caller's contract. The transport is a VALUE, so "taking
    // ownership" is reading it and gravestoning the source — there is nothing to
    // free, which is exactly why `z_transport_drop` is also a no-op.
    let taken =
        unsafe { std::mem::replace(&mut (*moved)._this, z_owned_transport_t::null_value()) };
    taken
        .is_live()
        .then_some((taken.zid, taken.is_multicast != 0))
}

// ---------------------------------------------------------------------------
// link accessors
// ---------------------------------------------------------------------------

/// Borrow an owned link (zenoh-c `z_link_loan`).
///
/// # Safety
/// `this_` must be null or a valid owned link.
#[no_mangle]
pub unsafe extern "C" fn z_link_loan(this_: *const z_owned_link_t) -> *const z_loaned_link_t {
    this_.cast()
}

/// Mutably borrow an owned link (zenoh-c `z_link_loan_mut`).
///
/// # Safety
/// `this_` must be null or a valid owned link.
#[no_mangle]
pub unsafe extern "C" fn z_link_loan_mut(this_: *mut z_owned_link_t) -> *mut z_loaned_link_t {
    this_.cast()
}

/// Deep-copy a link (zenoh-c `z_link_clone`).
///
/// # Safety
/// `this_` must be writable; `link` must be null or a live loaned link.
#[no_mangle]
pub unsafe extern "C" fn z_link_clone(this_: *mut z_owned_link_t, link: *const z_loaned_link_t) {
    guard_val((), || {
        if this_.is_null() {
            return;
        }
        // Written first so a null source leaves a gravestone rather than a stale
        // stack value.
        // SAFETY: the caller's contract.
        unsafe { *this_ = z_owned_link_t::null_value() };
        // SAFETY: the caller's contract, delegated.
        if let Some(state) = unsafe { link_state(link) } {
            // SAFETY: the caller's contract.
            unsafe { *this_ = owned_link(state.clone()) };
        }
    });
}

/// Free a link (zenoh-c `z_link_drop`).
///
/// # Safety
/// `this_` must be null or a valid moved link whose handle is live.
#[no_mangle]
pub unsafe extern "C" fn z_link_drop(this_: *mut z_moved_link_t) {
    crate::abi::owned_row!(drop z_owned_link_t, z_moved_link_t, z_internal_link_null, z_internal_link_check, z_link_drop);
    guard_val((), || {
        // SAFETY: the caller's contract; a live handle is a leaked `Box<LinkState>`.
        unsafe { crate::abi::retire(this_, |v| drop(Box::from_raw(v.handle as *mut LinkState))) };
    });
}

/// Take a loaned link into an owned one (zenoh-c `z_link_take_from_loaned`).
///
/// # Safety
/// `dst` must be writable; `src` must be null or a live loaned link.
#[no_mangle]
pub unsafe extern "C" fn z_link_take_from_loaned(
    dst: *mut z_owned_link_t,
    src: *mut z_loaned_link_t,
) {
    guard_val((), || {
        if dst.is_null() {
            return;
        }
        // SAFETY: the caller's contract.
        unsafe { *dst = z_owned_link_t::null_value() };
        if src.is_null() {
            return;
        }
        // SAFETY: the caller's contract. The handle MOVES: the loaned view is
        // gravestoned so the same `Box` is not freed twice.
        let handle = unsafe { std::mem::replace(&mut (*src).handle, std::ptr::null_mut()) };
        // SAFETY: as above.
        unsafe { *dst = z_owned_link_t::from_handle(handle) };
    });
}

/// Write this end's locator (zenoh-c `z_link_src`).
///
/// # Safety
/// `link` must be null or live; `str_out` must be null or writable.
#[no_mangle]
pub unsafe extern "C" fn z_link_src(link: *const z_loaned_link_t, str_out: *mut z_owned_string_t) {
    guard_val((), || {
        // SAFETY: the caller's contract, delegated.
        let text = unsafe { link_state(link) }
            .map(|s| s.src.as_str())
            .unwrap_or("");
        // SAFETY: the caller's contract.
        unsafe { write_string(str_out, text) };
    });
}

/// Write the peer end's locator (zenoh-c `z_link_dst`).
///
/// # Safety
/// `link` must be null or live; `str_out` must be null or writable.
#[no_mangle]
pub unsafe extern "C" fn z_link_dst(link: *const z_loaned_link_t, str_out: *mut z_owned_string_t) {
    guard_val((), || {
        // SAFETY: the caller's contract, delegated.
        let text = unsafe { link_state(link) }
            .map(|s| s.dst.as_str())
            .unwrap_or("");
        // SAFETY: the caller's contract.
        unsafe { write_string(str_out, text) };
    });
}

/// Write this link's multicast GROUP (zenoh-c `z_link_group`): the group locator of a group
/// member's link (open-debt item 913), and the null string for a unicast link, which has none,
/// as zenoh-c writes it (`src/info.rs` @ `link.group()`).
///
/// # Safety
/// `link` must be null or live; `str_out` must be null or writable.
#[no_mangle]
pub unsafe extern "C" fn z_link_group(
    link: *const z_loaned_link_t,
    str_out: *mut z_owned_string_t,
) {
    guard_val((), || {
        // SAFETY: the caller's contract, delegated.
        let group = unsafe { link_state(link) }.and_then(|s| s.group.as_deref());
        // SAFETY: the caller's contract.
        unsafe { write_optional_string(str_out, group) };
    });
}

/// Write this link's AUTH IDENTIFIER (zenoh-c `z_link_auth_identifier`): with `link-accessors`,
/// the common name of the end certificate a `tls/` or `quic/` link's peer presented, as zenoh
/// names it (`zenoh/src/api/info.rs` @
/// `LinkAuthId::Tls(Some(s)) | LinkAuthId::Quic(Some(s)) => Some(s.clone()),`). The null string,
/// as zenoh-c writes a link of none (`src/info.rs` @ `link.auth_identifier()`), for every other
/// link, for a peer that presented none or a certificate whose subject names none, and for every
/// link of a build without the switch, which keeps no name.
///
/// # Safety
/// `link` must be null or live; `str_out` must be null or writable.
#[no_mangle]
pub unsafe extern "C" fn z_link_auth_identifier(
    link: *const z_loaned_link_t,
    str_out: *mut z_owned_string_t,
) {
    guard_val((), || {
        #[cfg(feature = "link-accessors")]
        // SAFETY: the caller's contract, delegated.
        let name = unsafe { link_state(link) }.and_then(|s| s.auth_identifier.as_deref());
        #[cfg(not(feature = "link-accessors"))]
        let name = {
            let _ = link;
            None
        };
        // SAFETY: the caller's contract.
        unsafe { write_optional_string(str_out, name) };
    });
}

/// Write this link's NIC names (zenoh-c `z_link_interfaces`).
///
/// # Safety
/// `link` must be null or live; `interfaces_out` must be null or writable.
#[no_mangle]
pub unsafe extern "C" fn z_link_interfaces(
    link: *const z_loaned_link_t,
    interfaces_out: *mut z_owned_string_array_t,
) {
    guard_val((), || {
        if interfaces_out.is_null() {
            return;
        }
        // SAFETY: the caller's contract, delegated.
        let names: Vec<String> = unsafe { link_state(link) }
            .map(|s| s.interfaces.iter().map(String::from).collect())
            .unwrap_or_default();
        // SAFETY: the caller's contract.
        unsafe { *interfaces_out = crate::string_array::owned_string_array_from(&names) };
    });
}

/// Whether this link carries a byte stream (zenoh-c `z_link_is_streamed`).
///
/// # Safety
/// `link` must be null or a live loaned link.
#[no_mangle]
pub unsafe extern "C" fn z_link_is_streamed(link: *const z_loaned_link_t) -> bool {
    guard_val(false, || {
        // SAFETY: the caller's contract, delegated.
        unsafe { link_state(link) }
            .map(|s| s.is_streamed)
            .unwrap_or(false)
    })
}

/// This link's MTU (zenoh-c `z_link_mtu`).
///
/// # Safety
/// `link` must be null or a live loaned link.
#[no_mangle]
pub unsafe extern "C" fn z_link_mtu(link: *const z_loaned_link_t) -> u16 {
    guard_val(0, || {
        // SAFETY: the caller's contract, delegated.
        unsafe { link_state(link) }.map(|s| s.mtu).unwrap_or(0)
    })
}

/// This link's reliability (zenoh-c `z_link_reliability`), as zenoh-c answers it (`src/info.rs` @
/// `if let Some(reliability) = link.reliability() {`): on a transport that negotiated QoS, the
/// class its handshake settled, else what the link's kind delivers, written with `true`; `false`,
/// nothing written, on a transport that negotiated none (`zenoh/src/api/info.rs` @
/// `let reliability = if is_qos {`).
///
/// # Safety
/// `link` must be null or live; `reliability_out` must be null or writable.
#[no_mangle]
pub unsafe extern "C" fn z_link_reliability(
    link: *const z_loaned_link_t,
    reliability_out: *mut z_reliability_t,
) -> bool {
    guard_val(false, || {
        if reliability_out.is_null() {
            return false;
        }
        // SAFETY: the caller's contract, delegated.
        match unsafe { link_state(link) }.and_then(|s| s.reliability) {
            Some(value) => {
                // SAFETY: the caller's contract.
                unsafe { *reliability_out = value };
                true
            }
            None => false,
        }
    })
}

/// This link's priority range (zenoh-c `z_link_priorities`). With `link-accessors`, as zenoh-c
/// answers it (`src/info.rs` @ `if let Some((min, max)) = link.priorities() {`): on a transport
/// that negotiated QoS, the band its handshake settled, or every priority from `Control` (0) to
/// `Background` (7) where it settled none, written to `min_out` and `max_out` with `true`;
/// `false`, nothing written, on a transport that negotiated none. Without the switch, and for a
/// null link or a null out, `false` and nothing written.
///
/// # Safety
/// `link` must be null or live; both outputs must be null or writable.
#[no_mangle]
pub unsafe extern "C" fn z_link_priorities(
    link: *const z_loaned_link_t,
    min_out: *mut u8,
    max_out: *mut u8,
) -> bool {
    guard_val(false, || {
        #[cfg(feature = "link-accessors")]
        if !min_out.is_null() && !max_out.is_null() {
            // SAFETY: the caller's contract, delegated.
            if let Some((min, max)) = unsafe { link_state(link) }.and_then(|s| s.priorities) {
                // SAFETY: the caller's contract.
                unsafe {
                    *min_out = min;
                    *max_out = max;
                }
                return true;
            }
        }
        #[cfg(not(feature = "link-accessors"))]
        let _ = (link, min_out, max_out);
        false
    })
}

/// The peer zid this link reaches (zenoh-c `z_link_zid`).
///
/// # Safety
/// `link` must be null or a live loaned link.
#[no_mangle]
pub unsafe extern "C" fn z_link_zid(link: *const z_loaned_link_t) -> z_id_t {
    guard_val(z_id_t { id: [0u8; 16] }, || {
        // SAFETY: the caller's contract, delegated.
        z_id_t {
            id: unsafe { link_state(link) }
                .map(|s| s.zid)
                .unwrap_or([0u8; 16]),
        }
    })
}

/// Whether an owned link holds a live value (zenoh-c `z_internal_link_check`).
///
/// # Safety
/// `this_` must be null or a valid owned link.
#[no_mangle]
pub unsafe extern "C" fn z_internal_link_check(this_: *const z_owned_link_t) -> bool {
    guard_val(false, || {
        // SAFETY: the caller's contract.
        !this_.is_null() && !unsafe { (*this_).handle }.is_null()
    })
}

/// Gravestone an owned link (zenoh-c `z_internal_link_null`).
///
/// # Safety
/// `this_` must be null or writable.
#[no_mangle]
pub unsafe extern "C" fn z_internal_link_null(this_: *mut z_owned_link_t) {
    guard_val((), || {
        if !this_.is_null() {
            // SAFETY: the caller's contract.
            unsafe { *this_ = z_owned_link_t::null_value() };
        }
    });
}

// ---------------------------------------------------------------------------
// link event
// ---------------------------------------------------------------------------

/// What an owned link event's handle points at.
///
/// The loaned link is held INLINE so `z_link_event_link` can hand back a pointer
/// into it: upstream's accessor returns a borrow of the event's own link, not a
/// copy, and a `z_owned_link_t` built on the stack per call would dangle the
/// moment the accessor returned.
struct LinkEventState {
    loaned: z_loaned_link_t,
    kind: z_sample_kind_t,
}

impl Drop for LinkEventState {
    fn drop(&mut self) {
        let handle = std::mem::replace(&mut self.loaned.handle, std::ptr::null_mut());
        if !handle.is_null() {
            // SAFETY: a `Box<LinkState>` this module leaked into the event;
            // dropped once because the slot is cleared above.
            drop(unsafe { Box::from_raw(handle as *mut LinkState) });
        }
    }
}

/// Borrow the state behind a loaned link event.
///
/// # Safety
/// `event` must be null or a live loaned link event.
#[inline]
unsafe fn link_event_state<'a>(event: *const z_loaned_link_event_t) -> Option<&'a LinkEventState> {
    if event.is_null() {
        return None;
    }
    // SAFETY: the caller's contract.
    let handle = unsafe { (*event).handle };
    if handle.is_null() {
        return None;
    }
    // SAFETY: a live `Box<LinkEventState>` this module leaked.
    Some(unsafe { &*(handle as *const LinkEventState) })
}

/// Borrow an owned link event (zenoh-c `z_link_event_loan`).
///
/// # Safety
/// `this_` must be null or a valid owned link event.
#[no_mangle]
pub unsafe extern "C" fn z_link_event_loan(
    this_: *const z_owned_link_event_t,
) -> *const z_loaned_link_event_t {
    this_.cast()
}

/// Mutably borrow an owned link event (zenoh-c `z_link_event_loan_mut`).
///
/// # Safety
/// `this_` must be null or a valid owned link event.
#[no_mangle]
pub unsafe extern "C" fn z_link_event_loan_mut(
    this_: *mut z_owned_link_event_t,
) -> *mut z_loaned_link_event_t {
    this_.cast()
}

/// Free a link event (zenoh-c `z_link_event_drop`).
///
/// # Safety
/// `this_` must be null or a valid moved link event whose handle is live.
#[no_mangle]
pub unsafe extern "C" fn z_link_event_drop(this_: *mut z_moved_link_event_t) {
    crate::abi::owned_row!(
        drop z_owned_link_event_t,
        z_moved_link_event_t,
        z_internal_link_event_null,
        z_internal_link_event_check,
        z_link_event_drop,
    );
    guard_val((), || {
        // SAFETY: the caller's contract; a live handle is a leaked `Box<LinkEventState>`.
        unsafe {
            crate::abi::retire(this_, |v| {
                drop(Box::from_raw(v.handle as *mut LinkEventState))
            })
        };
    });
}

/// Take a loaned link event into an owned one (zenoh-c
/// `z_link_event_take_from_loaned`).
///
/// # Safety
/// `dst` must be writable; `src` must be null or a live loaned link event.
#[no_mangle]
pub unsafe extern "C" fn z_link_event_take_from_loaned(
    dst: *mut z_owned_link_event_t,
    src: *mut z_loaned_link_event_t,
) {
    guard_val((), || {
        if dst.is_null() {
            return;
        }
        // SAFETY: the caller's contract.
        unsafe { *dst = z_owned_link_event_t::null_value() };
        if src.is_null() {
            return;
        }
        // SAFETY: the caller's contract; the handle MOVES.
        let handle = unsafe { std::mem::replace(&mut (*src).handle, std::ptr::null_mut()) };
        // SAFETY: as above.
        unsafe { *dst = z_owned_link_event_t::from_handle(handle) };
    });
}

/// Which way the link moved (zenoh-c `z_link_event_kind`).
///
/// # Safety
/// `event` must be null or a live loaned link event.
#[no_mangle]
pub unsafe extern "C" fn z_link_event_kind(event: *const z_loaned_link_event_t) -> z_sample_kind_t {
    guard_val(Z_SAMPLE_KIND_PUT, || {
        // SAFETY: the caller's contract, delegated.
        unsafe { link_event_state(event) }
            .map(|s| s.kind)
            .unwrap_or(Z_SAMPLE_KIND_PUT)
    })
}

/// Borrow the link this event is about (zenoh-c `z_link_event_link`).
///
/// # Safety
/// `event` must be null or a live loaned link event.
#[no_mangle]
pub unsafe extern "C" fn z_link_event_link(
    event: *const z_loaned_link_event_t,
) -> *const z_loaned_link_t {
    guard_val(std::ptr::null(), || {
        // SAFETY: the caller's contract, delegated.
        match unsafe { link_event_state(event) } {
            Some(state) => &state.loaned as *const z_loaned_link_t,
            None => std::ptr::null(),
        }
    })
}

/// Mutably borrow the link this event is about (zenoh-c
/// `z_link_event_link_mut`).
///
/// # Safety
/// `event` must be null or a live loaned link event.
#[no_mangle]
pub unsafe extern "C" fn z_link_event_link_mut(
    event: *mut z_loaned_link_event_t,
) -> *mut z_loaned_link_t {
    guard_val(std::ptr::null_mut(), || {
        // SAFETY: the caller's contract, delegated.
        match unsafe { link_event_state(event) } {
            Some(state) => &state.loaned as *const z_loaned_link_t as *mut z_loaned_link_t,
            None => std::ptr::null_mut(),
        }
    })
}

/// Whether an owned link event holds a live value (zenoh-c
/// `z_internal_link_event_check`).
///
/// # Safety
/// `this_` must be null or a valid owned link event.
#[no_mangle]
pub unsafe extern "C" fn z_internal_link_event_check(this_: *const z_owned_link_event_t) -> bool {
    guard_val(false, || {
        // SAFETY: the caller's contract.
        !this_.is_null() && !unsafe { (*this_).handle }.is_null()
    })
}

/// Gravestone an owned link event (zenoh-c `z_internal_link_event_null`).
///
/// # Safety
/// `this_` must be null or writable.
#[no_mangle]
pub unsafe extern "C" fn z_internal_link_event_null(this_: *mut z_owned_link_event_t) {
    guard_val((), || {
        if !this_.is_null() {
            // SAFETY: the caller's contract.
            unsafe { *this_ = z_owned_link_event_t::null_value() };
        }
    });
}

// ---------------------------------------------------------------------------
// transport accessors
// ---------------------------------------------------------------------------

/// Borrow an owned transport (zenoh-c `z_transport_loan`).
///
/// # Safety
/// `this_` must be null or a valid owned transport.
#[no_mangle]
pub unsafe extern "C" fn z_transport_loan(
    this_: *const z_owned_transport_t,
) -> *const z_loaned_transport_t {
    this_.cast()
}

/// Mutably borrow an owned transport (zenoh-c `z_transport_loan_mut`).
///
/// # Safety
/// `this_` must be null or a valid owned transport.
#[no_mangle]
pub unsafe extern "C" fn z_transport_loan_mut(
    this_: *mut z_owned_transport_t,
) -> *mut z_loaned_transport_t {
    this_.cast()
}

/// Copy a transport (zenoh-c `z_transport_clone`).
///
/// # Safety
/// `this_` must be writable; `transport` must be null or valid.
#[no_mangle]
pub unsafe extern "C" fn z_transport_clone(
    this_: *mut z_owned_transport_t,
    transport: *const z_loaned_transport_t,
) {
    guard_val((), || {
        if this_.is_null() {
            return;
        }
        // SAFETY: the caller's contract.
        unsafe { *this_ = z_owned_transport_t::null_value() };
        if transport.is_null() {
            return;
        }
        // SAFETY: the caller's contract. A transport is nineteen POD bytes, so
        // the clone is a copy and there is nothing to deep-copy.
        let src = unsafe { &*transport };
        // SAFETY: as above.
        unsafe {
            *this_ = z_owned_transport_t {
                zid: src.zid,
                whatami: src.whatami,
                is_qos: src.is_qos,
                is_multicast: src.is_multicast,
                #[cfg(feature = "zenoh-c-shared-memory")]
                is_shm: src.is_shm,
            }
        };
    });
}

/// Free a transport (zenoh-c `z_transport_drop`).
///
/// A gravestone write and nothing else: the type owns no allocation — see
/// [`z_owned_transport_t`].
///
/// # Safety
/// `this_` must be null or a valid moved transport.
#[no_mangle]
pub unsafe extern "C" fn z_transport_drop(this_: *mut z_moved_transport_t) {
    crate::abi::owned_row!(
        drop z_owned_transport_t,
        z_moved_transport_t,
        z_internal_transport_null,
        z_internal_transport_check,
        z_transport_drop,
    );
    // SAFETY: the caller's contract; the gravestone is written and nothing is let go.
    unsafe { crate::abi::retire(this_, |_| ()) };
}

/// Take a loaned transport into an owned one (zenoh-c
/// `z_transport_take_from_loaned`).
///
/// # Safety
/// `dst` must be writable; `src` must be null or valid.
#[no_mangle]
pub unsafe extern "C" fn z_transport_take_from_loaned(
    dst: *mut z_owned_transport_t,
    src: *mut z_loaned_transport_t,
) {
    guard_val((), || {
        if dst.is_null() {
            return;
        }
        // SAFETY: the caller's contract.
        unsafe { *dst = z_owned_transport_t::null_value() };
        if src.is_null() {
            return;
        }
        // SAFETY: the caller's contract. The source is gravestoned so a caller
        // that takes twice gets one live value, which is the move semantics even
        // though nothing is freed.
        unsafe {
            *dst = z_owned_transport_t {
                zid: std::mem::take(&mut (*src).zid),
                // The role goes with the zid: the gravestone has neither (`is_live`).
                whatami: std::mem::take(&mut (*src).whatami),
                is_qos: (*src).is_qos,
                is_multicast: (*src).is_multicast,
                #[cfg(feature = "zenoh-c-shared-memory")]
                is_shm: (*src).is_shm,
            }
        };
    });
}

/// This transport's peer zid (zenoh-c `z_transport_zid`).
///
/// # Safety
/// `transport` must be null or a valid loaned transport.
#[no_mangle]
pub unsafe extern "C" fn z_transport_zid(transport: *const z_loaned_transport_t) -> z_id_t {
    guard_val(z_id_t { id: [0u8; 16] }, || {
        if transport.is_null() {
            return z_id_t { id: [0u8; 16] };
        }
        // SAFETY: the caller's contract.
        z_id_t {
            id: unsafe { (*transport).zid },
        }
    })
}

/// This transport's peer role (zenoh-c `z_transport_whatami`).
///
/// # Safety
/// `transport` must be null or a valid loaned transport.
#[no_mangle]
pub unsafe extern "C" fn z_transport_whatami(
    transport: *const z_loaned_transport_t,
) -> z_whatami_t {
    guard_val(Z_WHATAMI_PEER, || {
        if transport.is_null() {
            return Z_WHATAMI_PEER;
        }
        // SAFETY: the caller's contract.
        z_whatami_t::from(unsafe { (*transport).whatami })
    })
}

/// Whether QoS was negotiated on this transport (zenoh-c `z_transport_is_qos`).
///
/// # Safety
/// `transport` must be null or a valid loaned transport.
#[no_mangle]
pub unsafe extern "C" fn z_transport_is_qos(transport: *const z_loaned_transport_t) -> bool {
    guard_val(false, || {
        // SAFETY: the caller's contract.
        !transport.is_null() && unsafe { (*transport).is_qos } != 0
    })
}

/// Whether this is a multicast transport (zenoh-c `z_transport_is_multicast`).
///
/// # Safety
/// `transport` must be null or a valid loaned transport.
#[no_mangle]
pub unsafe extern "C" fn z_transport_is_multicast(transport: *const z_loaned_transport_t) -> bool {
    guard_val(false, || {
        // SAFETY: the caller's contract.
        !transport.is_null() && unsafe { (*transport).is_multicast } != 0
    })
}

/// Whether an owned transport holds a live value (zenoh-c
/// `z_internal_transport_check`).
///
/// # Safety
/// `this_` must be null or a valid owned transport.
#[no_mangle]
pub unsafe extern "C" fn z_internal_transport_check(this_: *const z_owned_transport_t) -> bool {
    guard_val(false, || {
        // SAFETY: the caller's contract.
        !this_.is_null() && unsafe { (*this_).is_live() }
    })
}

/// Gravestone an owned transport (zenoh-c `z_internal_transport_null`).
///
/// # Safety
/// `this_` must be null or writable.
#[no_mangle]
pub unsafe extern "C" fn z_internal_transport_null(this_: *mut z_owned_transport_t) {
    guard_val((), || {
        if !this_.is_null() {
            // SAFETY: the caller's contract.
            unsafe { *this_ = z_owned_transport_t::null_value() };
        }
    });
}

/// Construct a transport value from its four scalars (zenoh-c
/// `zc_internal_create_transport`).
///
/// Upstream's own test door, and the only producer of a MULTICAST transport
/// value on this ABI — see [`FaceSnapshot::is_multicast`].
///
/// ⚠ NO-SHM ARM ONLY. Upstream's header says so in words — "This function is
/// only available when shared memory is NOT enabled" — and in a
/// `#if (defined(Z_FEATURE_UNSTABLE_API) && !defined(Z_FEATURE_SHARED_MEMORY))`.
/// The SHM arm gets [`zc_internal_create_transport_shm`] instead, which takes a
/// sixth argument.
///
/// # Safety
/// `this_` must be null or writable.
#[cfg(not(feature = "zenoh-c-shared-memory"))]
#[no_mangle]
pub unsafe extern "C" fn zc_internal_create_transport(
    this_: *mut z_owned_transport_t,
    zid: z_id_t,
    whatami: z_whatami_t,
    is_qos: bool,
    is_multicast: bool,
) {
    guard_val((), || {
        if this_.is_null() {
            return;
        }
        // SAFETY: the caller's contract.
        unsafe {
            *this_ = z_owned_transport_t {
                zid: zid.id,
                // Truncating is safe by the enum's own domain: 1, 2 and 4 all
                // fit a byte. A caller passing something else round-trips
                // whatever fits, which is what upstream's `as u8` does too.
                whatami: whatami as u8,
                is_qos: u8::from(is_qos),
                is_multicast: u8::from(is_multicast),
            }
        };
    });
}

/// Construct a transport value on the SHM arm (zenoh-c
/// `zc_internal_create_transport_shm`).
///
/// The `zc_internal_create_transport` twin, with the sixth argument the
/// twentieth byte needs. See [`z_owned_transport_t`] for why the type differs by
/// arm at all.
///
/// # Safety
/// `this_` must be null or writable.
#[cfg(feature = "zenoh-c-shared-memory")]
#[no_mangle]
pub unsafe extern "C" fn zc_internal_create_transport_shm(
    this_: *mut z_owned_transport_t,
    zid: z_id_t,
    whatami: z_whatami_t,
    is_qos: bool,
    is_multicast: bool,
    is_shm: bool,
) {
    guard_val((), || {
        if this_.is_null() {
            return;
        }
        // SAFETY: the caller's contract.
        unsafe {
            *this_ = z_owned_transport_t {
                zid: zid.id,
                whatami: whatami as u8,
                is_qos: u8::from(is_qos),
                is_multicast: u8::from(is_multicast),
                is_shm: u8::from(is_shm),
            }
        };
    });
}

/// Whether SHM was negotiated on this transport (zenoh-c `z_transport_is_shm`).
///
/// SHM arm only, like the byte it reads.
///
/// # Safety
/// `transport` must be null or a valid loaned transport.
#[cfg(feature = "zenoh-c-shared-memory")]
#[no_mangle]
pub unsafe extern "C" fn z_transport_is_shm(transport: *const z_loaned_transport_t) -> bool {
    guard_val(false, || {
        // SAFETY: the caller's contract.
        !transport.is_null() && unsafe { (*transport).is_shm } != 0
    })
}

// ---------------------------------------------------------------------------
// transport event
// ---------------------------------------------------------------------------

/// Borrow an owned transport event (zenoh-c `z_transport_event_loan`).
///
/// # Safety
/// `this_` must be null or a valid owned transport event.
#[no_mangle]
pub unsafe extern "C" fn z_transport_event_loan(
    this_: *const z_owned_transport_event_t,
) -> *const z_loaned_transport_event_t {
    this_.cast()
}

/// Mutably borrow an owned transport event (zenoh-c
/// `z_transport_event_loan_mut`).
///
/// # Safety
/// `this_` must be null or a valid owned transport event.
#[no_mangle]
pub unsafe extern "C" fn z_transport_event_loan_mut(
    this_: *mut z_owned_transport_event_t,
) -> *mut z_loaned_transport_event_t {
    this_.cast()
}

/// Free a transport event (zenoh-c `z_transport_event_drop`).
///
/// A gravestone write: like the transport inside it, the type owns nothing.
///
/// # Safety
/// `this_` must be null or a valid moved transport event.
#[no_mangle]
pub unsafe extern "C" fn z_transport_event_drop(this_: *mut z_moved_transport_event_t) {
    crate::abi::owned_row!(
        drop z_owned_transport_event_t,
        z_moved_transport_event_t,
        z_internal_transport_event_null,
        z_internal_transport_event_check,
        z_transport_event_drop,
    );
    // SAFETY: the caller's contract; the gravestone is written and nothing is let go.
    unsafe { crate::abi::retire(this_, |_| ()) };
}

/// Take a loaned transport event into an owned one (zenoh-c
/// `z_transport_event_take_from_loaned`).
///
/// # Safety
/// `dst` must be writable; `src` must be null or valid.
#[no_mangle]
pub unsafe extern "C" fn z_transport_event_take_from_loaned(
    dst: *mut z_owned_transport_event_t,
    src: *mut z_loaned_transport_event_t,
) {
    guard_val((), || {
        if dst.is_null() {
            return;
        }
        // SAFETY: the caller's contract.
        unsafe {
            *dst = z_owned_transport_event_t {
                transport: z_owned_transport_t::null_value(),
                kind: 0,
            }
        };
        if src.is_null() {
            return;
        }
        // SAFETY: the caller's contract; the source is gravestoned.
        unsafe {
            *dst = z_owned_transport_event_t {
                transport: z_owned_transport_t {
                    zid: std::mem::take(&mut (*src).transport.zid),
                    // The role goes with the zid: the gravestone has neither (`is_live`).
                    whatami: std::mem::take(&mut (*src).transport.whatami),
                    is_qos: (*src).transport.is_qos,
                    is_multicast: (*src).transport.is_multicast,
                    #[cfg(feature = "zenoh-c-shared-memory")]
                    is_shm: (*src).transport.is_shm,
                },
                kind: (*src).kind,
            }
        };
    });
}

/// Which way the transport moved (zenoh-c `z_transport_event_kind`).
///
/// # Safety
/// `event` must be null or a valid loaned transport event.
#[no_mangle]
pub unsafe extern "C" fn z_transport_event_kind(
    event: *const z_loaned_transport_event_t,
) -> z_sample_kind_t {
    guard_val(Z_SAMPLE_KIND_PUT, || {
        if event.is_null() {
            return Z_SAMPLE_KIND_PUT;
        }
        // SAFETY: the caller's contract.
        z_sample_kind_t::from(unsafe { (*event).kind })
    })
}

/// Borrow the transport this event is about (zenoh-c
/// `z_transport_event_transport`).
///
/// # Safety
/// `event` must be null or a valid loaned transport event.
#[no_mangle]
pub unsafe extern "C" fn z_transport_event_transport(
    event: *const z_loaned_transport_event_t,
) -> *const z_loaned_transport_t {
    guard_val(std::ptr::null(), || {
        if event.is_null() {
            return std::ptr::null();
        }
        // SAFETY: the caller's contract. Owned and loaned transports share a
        // layout, so this is a field borrow rather than a reinterpretation.
        unsafe { std::ptr::addr_of!((*event).transport) }.cast()
    })
}

/// Mutably borrow the transport this event is about (zenoh-c
/// `z_transport_event_transport_mut`).
///
/// # Safety
/// `event` must be null or a valid loaned transport event.
#[no_mangle]
pub unsafe extern "C" fn z_transport_event_transport_mut(
    event: *mut z_loaned_transport_event_t,
) -> *mut z_loaned_transport_t {
    guard_val(std::ptr::null_mut(), || {
        if event.is_null() {
            return std::ptr::null_mut();
        }
        // SAFETY: as above.
        unsafe { std::ptr::addr_of_mut!((*event).transport) }.cast()
    })
}

/// Whether an owned transport event holds a live value (zenoh-c
/// `z_internal_transport_event_check`).
///
/// # Safety
/// `this_` must be null or a valid owned transport event.
#[no_mangle]
pub unsafe extern "C" fn z_internal_transport_event_check(
    this_: *const z_owned_transport_event_t,
) -> bool {
    guard_val(false, || {
        // SAFETY: the caller's contract.
        !this_.is_null() && unsafe { (*this_).transport.is_live() }
    })
}

/// Gravestone an owned transport event (zenoh-c
/// `z_internal_transport_event_null`).
///
/// # Safety
/// `this_` must be null or writable.
#[no_mangle]
pub unsafe extern "C" fn z_internal_transport_event_null(this_: *mut z_owned_transport_event_t) {
    guard_val((), || {
        if !this_.is_null() {
            // SAFETY: the caller's contract.
            unsafe { *this_ = z_owned_transport_event_t::null_value() };
        }
    });
}

// ---------------------------------------------------------------------------
// the four closure families' verbs
// ---------------------------------------------------------------------------

/// Emit the seven verbs a closure family carries.
macro_rules! closure_verbs {
    (
        $Owned:ident, $Loaned:ident, $Moved:ident, $Callback:ty,
        $ctor:ident, $call:ident, $drop:ident, $loan:ident,
        $check:ident, $null:ident
        $(, $loan_mut:ident)?
    ) => {
        /// Construct this closure from its parts (zenoh-c `
        #[doc = stringify!($ctor)]
        /// `).
        ///
        /// # Safety
        /// `this_` must be writable; the two callbacks must be null or valid C
        /// function pointers, and `context` whatever they were written for.
        #[no_mangle]
        pub unsafe extern "C" fn $ctor(
            this_: *mut $Owned,
            call: $Callback,
            drop: z_closure_drop_callback_t,
            context: *mut c_void,
        ) {
            guard_val((), || {
                if this_.is_null() {
                    return;
                }
                // SAFETY: the caller's contract.
                unsafe {
                    *this_ = $Owned {
                        context,
                        call,
                        drop,
                    }
                };
            });
        }

        /// Free this closure, running its C `drop(context)` (zenoh-c `
        #[doc = stringify!($drop)]
        /// `).
        ///
        /// # Safety
        /// `closure_` must be null or a valid moved closure.
        #[no_mangle]
        pub unsafe extern "C" fn $drop(closure_: *mut $Moved) {
            $crate::abi::owned_row!(drop $Owned, $Moved, $null, $check, $drop);
            guard_val((), || {
                // SAFETY: the caller's contract.
                unsafe {
                    $crate::abi::retire(closure_, |v| {
                        $crate::abi::release_closure(v.context, v.drop)
                    })
                };
            });
        }

        /// Borrow this closure (zenoh-c `
        #[doc = stringify!($loan)]
        /// `).
        ///
        /// # Safety
        /// `closure` must be null or a valid owned closure.
        #[no_mangle]
        pub unsafe extern "C" fn $loan(closure: *const $Owned) -> *const $Loaned {
            closure.cast()
        }

        $(
            /// Mutably borrow this closure (zenoh-c `
            #[doc = stringify!($loan_mut)]
            /// `).
            ///
            /// # Safety
            /// `closure` must be null or a valid owned closure.
            #[no_mangle]
            pub unsafe extern "C" fn $loan_mut(closure: *mut $Owned) -> *mut $Loaned {
                closure.cast()
            }
        )?

        /// Whether this closure holds a callback (zenoh-c `
        #[doc = stringify!($check)]
        /// `).
        ///
        /// # Safety
        /// `this_` must be null or a valid owned closure.
        #[no_mangle]
        pub unsafe extern "C" fn $check(this_: *const $Owned) -> bool {
            guard_val(false, || {
                // SAFETY: the caller's contract.
                unsafe { $crate::abi::check_owned(this_) }
            })
        }

        /// Gravestone this closure (zenoh-c `
        #[doc = stringify!($null)]
        /// `).
        ///
        /// # Safety
        /// `this_` must be null or writable.
        #[no_mangle]
        pub unsafe extern "C" fn $null(this_: *mut $Owned) {
            guard_val((), || {
                if !this_.is_null() {
                    // SAFETY: the caller's contract.
                    unsafe { *this_ = $Owned::null_value() };
                }
            });
        }

        // The `_call` verb is written per family rather than generated: each one
        // takes a different loaned argument, and threading that through the
        // macro would buy nothing over four four-line functions.
        const _: () = {
            assert!(std::mem::size_of::<$Loaned>() == std::mem::size_of::<$Owned>());
        };
    };
}

closure_verbs!(
    z_owned_closure_link_t,
    z_loaned_closure_link_t,
    z_moved_closure_link_t,
    z_closure_link_callback_t,
    z_closure_link,
    z_closure_link_call,
    z_closure_link_drop,
    z_closure_link_loan,
    z_internal_closure_link_check,
    z_internal_closure_link_null,
    z_closure_link_loan_mut
);
closure_verbs!(
    z_owned_closure_link_event_t,
    z_loaned_closure_link_event_t,
    z_moved_closure_link_event_t,
    z_closure_link_event_callback_t,
    z_closure_link_event,
    z_closure_link_event_call,
    z_closure_link_event_drop,
    z_closure_link_event_loan,
    z_internal_closure_link_event_check,
    z_internal_closure_link_event_null
);
closure_verbs!(
    z_owned_closure_transport_t,
    z_loaned_closure_transport_t,
    z_moved_closure_transport_t,
    z_closure_transport_callback_t,
    z_closure_transport,
    z_closure_transport_call,
    z_closure_transport_drop,
    z_closure_transport_loan,
    z_internal_closure_transport_check,
    z_internal_closure_transport_null,
    z_closure_transport_loan_mut
);
closure_verbs!(
    z_owned_closure_transport_event_t,
    z_loaned_closure_transport_event_t,
    z_moved_closure_transport_event_t,
    z_closure_transport_event_callback_t,
    z_closure_transport_event,
    z_closure_transport_event_call,
    z_closure_transport_event_drop,
    z_closure_transport_event_loan,
    z_internal_closure_transport_event_check,
    z_internal_closure_transport_event_null
);

/// Invoke a link closure (zenoh-c `z_closure_link_call`).
///
/// # Safety
/// `closure` must be null or a valid loaned closure; `link` whatever its call
/// was written to accept.
#[no_mangle]
pub unsafe extern "C" fn z_closure_link_call(
    closure: *const z_loaned_closure_link_t,
    link: *mut z_loaned_link_t,
) {
    guard_val((), || {
        if closure.is_null() {
            return;
        }
        // SAFETY: the caller's contract.
        let held = unsafe { &*closure };
        if let Some(call) = held.call {
            // SAFETY: the C side installed `call` for `context`.
            unsafe { call(link, held.context) };
        }
    });
}

/// Invoke a link-event closure (zenoh-c `z_closure_link_event_call`).
///
/// # Safety
/// As [`z_closure_link_call`].
#[no_mangle]
pub unsafe extern "C" fn z_closure_link_event_call(
    closure: *const z_loaned_closure_link_event_t,
    event: *mut z_loaned_link_event_t,
) {
    guard_val((), || {
        if closure.is_null() {
            return;
        }
        // SAFETY: the caller's contract.
        let held = unsafe { &*closure };
        if let Some(call) = held.call {
            // SAFETY: as above.
            unsafe { call(event, held.context) };
        }
    });
}

/// Invoke a transport closure (zenoh-c `z_closure_transport_call`).
///
/// # Safety
/// As [`z_closure_link_call`].
#[no_mangle]
pub unsafe extern "C" fn z_closure_transport_call(
    closure: *const z_loaned_closure_transport_t,
    transport: *mut z_loaned_transport_t,
) {
    guard_val((), || {
        if closure.is_null() {
            return;
        }
        // SAFETY: the caller's contract.
        let held = unsafe { &*closure };
        if let Some(call) = held.call {
            // SAFETY: as above.
            unsafe { call(transport, held.context) };
        }
    });
}

/// Invoke a transport-event closure (zenoh-c `z_closure_transport_event_call`).
///
/// # Safety
/// As [`z_closure_link_call`].
#[no_mangle]
pub unsafe extern "C" fn z_closure_transport_event_call(
    closure: *const z_loaned_closure_transport_event_t,
    event: *mut z_loaned_transport_event_t,
) {
    guard_val((), || {
        if closure.is_null() {
            return;
        }
        // SAFETY: the caller's contract.
        let held = unsafe { &*closure };
        if let Some(call) = held.call {
            // SAFETY: as above.
            unsafe { call(event, held.context) };
        }
    });
}

// ---------------------------------------------------------------------------
// listeners
// ---------------------------------------------------------------------------

/// Build the loaned link event a C callback is handed, run it, and free it.
///
/// The event is built on this stack frame and torn down before returning, which
/// is upstream's borrow contract: a callback that wants the link past its return
/// calls `z_link_clone` or `z_link_event_take_from_loaned`, and one that does
/// not costs nothing.
fn deliver_link_event(
    closure: &EventClosure<z_owned_closure_link_event_t>,
    kind: FaceEventKind,
    snapshot: &FaceSnapshot,
) {
    // A transport closed whole tells no link of its going: upstream's `delete` calls the peer
    // handler's `closed` alone (`io/zenoh-transport/src/unicast/universal/transport.rs` @
    // `pub(super) async fn delete(&self) -> ZResult<()> {`),
    // where a transport lost with its last link tells that link first (`:185-221`).
    if kind == FaceEventKind::Down && snapshot.closed_whole {
        return;
    }
    let held = closure.closure.lock();
    let Some(call) = held.call else {
        return;
    };
    for link in &snapshot.links {
        let state = LinkEventState {
            loaned: z_loaned_link_t::from_handle(Box::into_raw(Box::new(LinkState::from_snapshot(
                link, snapshot,
            ))) as Handle),
            kind: kind_of(kind),
        };
        let mut event = z_owned_link_event_t::from_handle(Box::into_raw(Box::new(state)) as Handle);
        // SAFETY: `event` is a live owned event this frame built; the C side
        // installed `call` for `context`.
        unsafe {
            call(
                (&mut event as *mut z_owned_link_event_t).cast(),
                held.context,
            )
        };
        let mut moved = z_moved_link_event_t { _this: event };
        // SAFETY: dropped exactly once — nothing else holds this handle.
        unsafe { z_link_event_drop(&mut moved) };
    }
}

/// Build the loaned transport event a C callback is handed, run it, and free it.
fn deliver_transport_event(
    closure: &EventClosure<z_owned_closure_transport_event_t>,
    kind: FaceEventKind,
    snapshot: &FaceSnapshot,
) {
    let held = closure.closure.lock();
    let Some(call) = held.call else {
        return;
    };
    let mut event = z_owned_transport_event_t {
        transport: z_owned_transport_t::from_snapshot(snapshot),
        // The kind is a byte here because the type is nineteen-plus-one bytes
        // wide; the accessor widens it to the `int` upstream returns.
        kind: kind_of(kind) as u8,
    };
    // SAFETY: `event` is a live owned event this frame built.
    unsafe {
        call(
            (&mut event as *mut z_owned_transport_event_t).cast(),
            held.context,
        )
    };
}

/// The sample kind a face transition reports as: an arrival, of a face or of a link that joined
/// one, a put, a departure a delete.
#[inline]
fn kind_of(kind: FaceEventKind) -> z_sample_kind_t {
    if kind.is_arrival() {
        Z_SAMPLE_KIND_PUT
    } else {
        Z_SAMPLE_KIND_DELETE
    }
}

/// Whether a snapshot passes a transport filter.
#[inline]
fn passes(filter: TransportFilter, snapshot: &FaceSnapshot) -> bool {
    filter.is_none_or(|(zid, multicast)| zid == snapshot.zid && multicast == snapshot.is_multicast)
}

/// Default link-events listener options (zenoh-c
/// `z_link_events_listener_options_default`).
///
/// # Safety
/// `this_` must be null or writable.
#[no_mangle]
pub unsafe extern "C" fn z_link_events_listener_options_default(
    this_: *mut z_link_events_listener_options_t,
) {
    // SAFETY: the caller's contract.
    unsafe { write_defaults(this_.cast(), &LINK_EVENTS_DEFAULTS) };
}

/// The defaults [`z_link_events_listener_options_default`] writes: no history, any transport.
static LINK_EVENTS_DEFAULTS: Defaults = Defaults::of::<z_link_events_listener_options_t>(&[]);

/// Default transport-events listener options (zenoh-c
/// `z_transport_events_listener_options_default`).
///
/// # Safety
/// `this_` must be null or writable.
#[no_mangle]
pub unsafe extern "C" fn z_transport_events_listener_options_default(
    this_: *mut z_transport_events_listener_options_t,
) {
    // SAFETY: the caller's contract.
    unsafe { write_defaults(this_.cast(), &TRANSPORT_EVENTS_DEFAULTS) };
}

/// The defaults [`z_transport_events_listener_options_default`] writes: no history.
static TRANSPORT_EVENTS_DEFAULTS: Defaults =
    Defaults::of::<z_transport_events_listener_options_t>(&[]);

/// Default `z_info_links` options (zenoh-c `z_info_links_options_default`).
///
/// # Safety
/// `this_` must be null or writable.
#[no_mangle]
pub unsafe extern "C" fn z_info_links_options_default(this_: *mut z_info_links_options_t) {
    // SAFETY: the caller's contract.
    unsafe { write_defaults(this_.cast(), &INFO_LINKS_DEFAULTS) };
}

/// The defaults [`z_info_links_options_default`] writes: any transport.
static INFO_LINKS_DEFAULTS: Defaults = Defaults::of::<z_info_links_options_t>(&[]);

/// Install a link-events listener, shared by the owned and background forms.
///
/// # Safety
/// As the two public wrappers.
unsafe fn declare_link_listener(
    session: *const z_loaned_session_t,
    callback: *mut z_moved_closure_link_event_t,
    options: *mut z_link_events_listener_options_t,
) -> Result<Handle, ZResult> {
    if callback.is_null() {
        return Err(Z_ENULL);
    }
    // The callback is TAKEN whatever happens next: upstream's `z_moved_*`
    // contract is that the callee owns it, and a failure path that left it
    // behind would leak the C context on every rejected declare.
    // SAFETY: the caller's contract.
    let taken = unsafe { (*callback)._this.take() };
    let Some(held) = (unsafe { session_handle(session) }) else {
        let mut held = taken;
        held.run_drop();
        return Err(Z_ENULL);
    };
    let (history, filter) = if options.is_null() {
        (false, None)
    } else {
        // SAFETY: the caller's contract.
        let opts = unsafe { &mut *options };
        // Taking the filter gravestones it, honouring the "ownership is taken"
        // upstream documents on the field.
        (opts.history, unsafe {
            take_transport_filter(opts.transport)
        })
    };
    let closure = Arc::new(EventClosure::new(taken, history));
    let engine = held.engine();
    let sink = closure.clone();
    // A group member's arrival and departure are TRANSPORT events alone: zenoh's multicast
    // handler announces the member's transport and hands it a peer handler whose link hooks
    // its multicast transport never calls
    // (`zenoh/src/api/connectivity.rs` @ `impl TransportMulticastEventHandler for ConnectivityMulticastHandler {`).
    // Its link is reported by the listing and by the history below, which read the links.
    //
    // The watch is installed BEFORE the links are read, as upstream installs a listener and then
    // reports its history (`zenoh/src/api/session.rs` @
    // `for link in self.runtime().get_links(transport.as_ref()) {`): a link that comes up between
    // the two is reported, where reading first lost it. What the watch is told meanwhile is held
    // and reported after the history, in order, so a link's going never precedes its report.
    let watcher = wz_capi_port::SessionApi::watch_faces(
        &*engine,
        FaceEventSink::of_arc(Arc::new(
            move |kind: FaceEventKind, snapshot: &FaceSnapshot| {
                if !snapshot.is_multicast && passes(filter, snapshot) {
                    sink.deliver_or_hold(kind, snapshot, deliver_link_event);
                }
            },
        )),
    )
    .map_err(watch_refused)?;
    if history {
        for snapshot in wz_capi_port::SessionApi::face_snapshots(&*engine) {
            if passes(filter, &snapshot) {
                deliver_link_event(&closure, FaceEventKind::Up, &snapshot);
            }
        }
        closure.finish_history(deliver_link_event);
    }
    Ok(Box::into_raw(Box::new(ListenerState { engine, watcher })) as Handle)
}

/// Declare a link-events listener (zenoh-c `z_declare_link_events_listener`).
///
/// # Safety
/// `session` must be null or a live loaned session; `listener` writable;
/// `callback` a valid moved closure; `options` null or valid.
#[no_mangle]
pub unsafe extern "C" fn z_declare_link_events_listener(
    session: *const z_loaned_session_t,
    listener: *mut z_owned_link_events_listener_t,
    callback: *mut z_moved_closure_link_event_t,
    options: *mut z_link_events_listener_options_t,
) -> ZResult {
    guarded(|| {
        if listener.is_null() {
            return Z_ENULL;
        }
        // SAFETY: the caller's contract.
        unsafe { *listener = z_owned_link_events_listener_t::null_value() };
        // SAFETY: the caller's contract, delegated.
        match unsafe { declare_link_listener(session, callback, options) } {
            Ok(handle) => {
                // SAFETY: the caller's contract.
                unsafe { *listener = z_owned_link_events_listener_t::from_handle(handle) };
                Z_OK
            }
            Err(rc) => rc,
        }
    })
}

/// Declare a link-events listener with no handle (zenoh-c
/// `z_declare_background_link_events_listener`).
///
/// The listener lives as long as the session: the `ListenerState` is LEAKED
/// deliberately, which is what "background" means here. There is no handle to
/// undeclare it with, so nothing else could end it.
///
/// # Safety
/// As [`z_declare_link_events_listener`].
#[no_mangle]
pub unsafe extern "C" fn z_declare_background_link_events_listener(
    session: *const z_loaned_session_t,
    callback: *mut z_moved_closure_link_event_t,
    options: *mut z_link_events_listener_options_t,
) -> ZResult {
    guarded(|| {
        // SAFETY: the caller's contract, delegated.
        match unsafe { declare_link_listener(session, callback, options) } {
            Ok(handle) => {
                // The `Box<ListenerState>` behind it stays leaked, which is what
                // "background" means: `ListenerState::drop` is the only thing
                // that unwatches, and no handle exists to reach it.
                let _ = handle;
                Z_OK
            }
            Err(rc) => rc,
        }
    })
}

/// Install a transport-events listener, shared by the owned and background
/// forms.
///
/// # Safety
/// As the two public wrappers.
unsafe fn declare_transport_listener(
    session: *const z_loaned_session_t,
    callback: *mut z_moved_closure_transport_event_t,
    options: *const z_transport_events_listener_options_t,
) -> Result<Handle, ZResult> {
    if callback.is_null() {
        return Err(Z_ENULL);
    }
    // SAFETY: the caller's contract — taken unconditionally, as above.
    let taken = unsafe { (*callback)._this.take() };
    let Some(held) = (unsafe { session_handle(session) }) else {
        let mut held = taken;
        held.run_drop();
        return Err(Z_ENULL);
    };
    // SAFETY: the caller's contract.
    let history = !options.is_null() && unsafe { (*options).history };
    let closure = Arc::new(EventClosure::new(taken, history));
    let engine = held.engine();
    let sink = closure.clone();
    // Installed BEFORE the transports are read, as upstream installs a listener and then reports
    // its history (`zenoh/src/api/session.rs` @
    // `for transport in self.runtime().get_transports() {`): a transport that comes up between the
    // two is reported, where reading first lost it, and one that went there was reported up and
    // never down. What the watch is told meanwhile is held and reported after the history.
    let watcher = wz_capi_port::SessionApi::watch_faces(
        &*engine,
        FaceEventSink::of_arc(Arc::new(
            move |kind: FaceEventKind, snapshot: &FaceSnapshot| {
                // A link that joined a transport that stands, or left one, changes no transport:
                // upstream's transport events listener is told no link
                // (`zenoh/src/api/connectivity.rs` @ `fn new_link(&self, link: zenoh_link::Link) {`).
                if !kind.of_face() {
                    return;
                }
                if snapshot.is_multicast {
                    sink.deliver_or_hold(kind, &as_announced(snapshot), deliver_transport_event);
                } else {
                    sink.deliver_or_hold(kind, snapshot, deliver_transport_event);
                }
            },
        )),
    )
    .map_err(watch_refused)?;
    if history {
        for snapshot in wz_capi_port::SessionApi::face_snapshots(&*engine) {
            deliver_transport_event(&closure, FaceEventKind::Up, &snapshot);
        }
        closure.finish_history(deliver_transport_event);
    }
    Ok(Box::into_raw(Box::new(ListenerState { engine, watcher })) as Handle)
}

/// A group member as zenoh ANNOUNCES it, which is not as zenoh lists it: the announced
/// transport is built from the member's JOIN, whose shared-memory extension says whether it is a
/// shared-memory one (`io/zenoh-transport/src/multicast/transport.rs` @
/// `let is_shm = zcondfeat!("shared-memory", join.ext_shm.is_some(), false);`), and zenoh's
/// own JOIN never carries the extension (`io/zenoh-transport/src/multicast/link.rs` @
/// `ext_shm: None,`), while the listing and the history read the session's shared-memory
/// context. MEASURED on the real library: a zenohd member listed with `is_shm: true` was
/// announced with `is_shm: false`.
fn as_announced(member: &FaceSnapshot) -> FaceSnapshot {
    FaceSnapshot {
        is_shm: false,
        ..member.clone()
    }
}

/// Declare a transport-events listener (zenoh-c
/// `z_declare_transport_events_listener`).
///
/// # Safety
/// As [`z_declare_link_events_listener`].
#[no_mangle]
pub unsafe extern "C" fn z_declare_transport_events_listener(
    session: *const z_loaned_session_t,
    listener: *mut z_owned_transport_events_listener_t,
    callback: *mut z_moved_closure_transport_event_t,
    options: *const z_transport_events_listener_options_t,
) -> ZResult {
    guarded(|| {
        if listener.is_null() {
            return Z_ENULL;
        }
        // SAFETY: the caller's contract.
        unsafe { *listener = z_owned_transport_events_listener_t::null_value() };
        // SAFETY: the caller's contract, delegated.
        match unsafe { declare_transport_listener(session, callback, options) } {
            Ok(handle) => {
                // SAFETY: the caller's contract.
                unsafe { *listener = z_owned_transport_events_listener_t::from_handle(handle) };
                Z_OK
            }
            Err(rc) => rc,
        }
    })
}

/// Declare a transport-events listener with no handle (zenoh-c
/// `z_declare_background_transport_events_listener`).
///
/// # Safety
/// As [`z_declare_background_link_events_listener`].
#[no_mangle]
pub unsafe extern "C" fn z_declare_background_transport_events_listener(
    session: *const z_loaned_session_t,
    callback: *mut z_moved_closure_transport_event_t,
    options: *const z_transport_events_listener_options_t,
) -> ZResult {
    guarded(|| {
        // SAFETY: the caller's contract, delegated.
        match unsafe { declare_transport_listener(session, callback, options) } {
            Ok(handle) => {
                // The `Box<ListenerState>` behind it stays leaked, which is what
                // "background" means: `ListenerState::drop` is the only thing
                // that unwatches, and no handle exists to reach it.
                let _ = handle;
                Z_OK
            }
            Err(rc) => rc,
        }
    })
}

/// Borrow a link-events listener (zenoh-c `z_link_events_listener_loan`).
///
/// # Safety
/// `this_` must be null or a valid owned listener.
#[no_mangle]
pub unsafe extern "C" fn z_link_events_listener_loan(
    this_: *const z_owned_link_events_listener_t,
) -> *const z_loaned_link_events_listener_t {
    this_.cast()
}

/// Borrow a transport-events listener (zenoh-c
/// `z_transport_events_listener_loan`).
///
/// # Safety
/// `this_` must be null or a valid owned listener.
#[no_mangle]
pub unsafe extern "C" fn z_transport_events_listener_loan(
    this_: *const z_owned_transport_events_listener_t,
) -> *const z_loaned_transport_events_listener_t {
    this_.cast()
}

/// Free a listener handle, undeclaring it.
///
/// # Safety
/// `handle` must be null or a live `Box<ListenerState>`.
#[inline]
unsafe fn drop_listener(handle: Handle) {
    if !handle.is_null() {
        // SAFETY: the caller's contract. `ListenerState::drop` unwatches.
        drop(unsafe { Box::from_raw(handle as *mut ListenerState) });
    }
}

/// Free a link-events listener (zenoh-c `z_link_events_listener_drop`).
///
/// # Safety
/// `this_` must be null or a valid moved listener.
#[no_mangle]
pub unsafe extern "C" fn z_link_events_listener_drop(this_: *mut z_moved_link_events_listener_t) {
    crate::abi::owned_row!(
        drop z_owned_link_events_listener_t,
        z_moved_link_events_listener_t,
        z_internal_link_events_listener_null,
        z_internal_link_events_listener_check,
        z_link_events_listener_drop,
    );
    guard_val((), || {
        // SAFETY: the caller's contract; a live handle is a leaked listener.
        unsafe { crate::abi::retire(this_, |v| drop_listener(v.handle)) };
    });
}

/// Free a transport-events listener (zenoh-c
/// `z_transport_events_listener_drop`).
///
/// # Safety
/// `this_` must be null or a valid moved listener.
#[no_mangle]
pub unsafe extern "C" fn z_transport_events_listener_drop(
    this_: *mut z_moved_transport_events_listener_t,
) {
    crate::abi::owned_row!(
        drop z_owned_transport_events_listener_t,
        z_moved_transport_events_listener_t,
        z_internal_transport_events_listener_null,
        z_internal_transport_events_listener_check,
        z_transport_events_listener_drop,
    );
    guard_val((), || {
        // SAFETY: the caller's contract; a live handle is a leaked listener.
        unsafe { crate::abi::retire(this_, |v| drop_listener(v.handle)) };
    });
}

/// Undeclare a link-events listener (zenoh-c
/// `z_undeclare_link_events_listener`).
///
/// # Safety
/// `this_` must be null or a valid moved listener.
#[no_mangle]
pub unsafe extern "C" fn z_undeclare_link_events_listener(
    this_: *mut z_moved_link_events_listener_t,
) -> ZResult {
    guarded(|| {
        if this_.is_null() {
            return Z_ENULL;
        }
        // SAFETY: the caller's contract.
        let taken = unsafe {
            std::mem::replace(
                &mut (*this_)._this,
                z_owned_link_events_listener_t::null_value(),
            )
        };
        if taken.handle.is_null() {
            // An already-undeclared listener is not a live one, and saying so is
            // what lets a C program tell a double-undeclare from a first.
            return Z_EINVAL;
        }
        // SAFETY: as above.
        unsafe { drop_listener(taken.handle) };
        Z_OK
    })
}

/// Undeclare a transport-events listener (zenoh-c
/// `z_undeclare_transport_events_listener`).
///
/// # Safety
/// `this_` must be null or a valid moved listener.
#[no_mangle]
pub unsafe extern "C" fn z_undeclare_transport_events_listener(
    this_: *mut z_moved_transport_events_listener_t,
) -> ZResult {
    guarded(|| {
        if this_.is_null() {
            return Z_ENULL;
        }
        // SAFETY: the caller's contract.
        let taken = unsafe {
            std::mem::replace(
                &mut (*this_)._this,
                z_owned_transport_events_listener_t::null_value(),
            )
        };
        if taken.handle.is_null() {
            return Z_EINVAL;
        }
        // SAFETY: as above.
        unsafe { drop_listener(taken.handle) };
        Z_OK
    })
}

/// Whether an owned link-events listener is live (zenoh-c
/// `z_internal_link_events_listener_check`).
///
/// # Safety
/// `this_` must be null or a valid owned listener.
#[no_mangle]
pub unsafe extern "C" fn z_internal_link_events_listener_check(
    this_: *const z_owned_link_events_listener_t,
) -> bool {
    guard_val(false, || {
        // SAFETY: the caller's contract.
        !this_.is_null() && !unsafe { (*this_).handle }.is_null()
    })
}

/// Gravestone an owned link-events listener (zenoh-c
/// `z_internal_link_events_listener_null`).
///
/// # Safety
/// `this_` must be null or writable.
#[no_mangle]
pub unsafe extern "C" fn z_internal_link_events_listener_null(
    this_: *mut z_owned_link_events_listener_t,
) {
    guard_val((), || {
        if !this_.is_null() {
            // SAFETY: the caller's contract.
            unsafe { *this_ = z_owned_link_events_listener_t::null_value() };
        }
    });
}

/// Whether an owned transport-events listener is live (zenoh-c
/// `z_internal_transport_events_listener_check`).
///
/// # Safety
/// `this_` must be null or a valid owned listener.
#[no_mangle]
pub unsafe extern "C" fn z_internal_transport_events_listener_check(
    this_: *const z_owned_transport_events_listener_t,
) -> bool {
    guard_val(false, || {
        // SAFETY: the caller's contract.
        !this_.is_null() && !unsafe { (*this_).handle }.is_null()
    })
}

/// Gravestone an owned transport-events listener (zenoh-c
/// `z_internal_transport_events_listener_null`).
///
/// # Safety
/// `this_` must be null or writable.
#[no_mangle]
pub unsafe extern "C" fn z_internal_transport_events_listener_null(
    this_: *mut z_owned_transport_events_listener_t,
) {
    guard_val((), || {
        if !this_.is_null() {
            // SAFETY: the caller's contract.
            unsafe { *this_ = z_owned_transport_events_listener_t::null_value() };
        }
    });
}

// ---------------------------------------------------------------------------
// info
// ---------------------------------------------------------------------------

/// Enumerate this session's links (zenoh-c `z_info_links`).
///
/// The callback is TAKEN and dropped before returning — upstream's `z_moved_*`
/// contract — so a C program's `drop(context)` runs on the way out of this call
/// rather than at some later, unnamed moment.
///
/// # Safety
/// `session` must be null or live; `callback` a valid moved closure; `options`
/// null or valid.
#[no_mangle]
pub unsafe extern "C" fn z_info_links(
    session: *const z_loaned_session_t,
    callback: *mut z_moved_closure_link_t,
    options: *mut z_info_links_options_t,
) -> ZResult {
    guarded(|| {
        if callback.is_null() {
            return Z_ENULL;
        }
        // SAFETY: the caller's contract.
        let mut held = unsafe { (*callback)._this.take() };
        let filter = if options.is_null() {
            None
        } else {
            // SAFETY: the caller's contract.
            unsafe { take_transport_filter((*options).transport) }
        };
        let rc = match unsafe { session_handle(session) } {
            Some(handle) => {
                if let Some(call) = held.call {
                    for snapshot in wz_capi_port::SessionApi::face_snapshots(handle.engine_ref()) {
                        if !passes(filter, &snapshot) {
                            continue;
                        }
                        for link in &snapshot.links {
                            let mut owned = owned_link(LinkState::from_snapshot(link, &snapshot));
                            // SAFETY: a live owned link this frame built.
                            unsafe {
                                call((&mut owned as *mut z_owned_link_t).cast(), held.context)
                            };
                            let mut moved = z_moved_link_t { _this: owned };
                            // SAFETY: dropped exactly once.
                            unsafe { z_link_drop(&mut moved) };
                        }
                    }
                }
                Z_OK
            }
            None => Z_ENULL,
        };
        held.run_drop();
        rc
    })
}

/// Enumerate this session's transports (zenoh-c `z_info_transports`).
///
/// # Safety
/// `session` must be null or live; `callback` a valid moved closure.
#[no_mangle]
pub unsafe extern "C" fn z_info_transports(
    session: *const z_loaned_session_t,
    callback: *mut z_moved_closure_transport_t,
) -> ZResult {
    guarded(|| {
        if callback.is_null() {
            return Z_ENULL;
        }
        // SAFETY: the caller's contract.
        let mut held = unsafe { (*callback)._this.take() };
        let rc = match unsafe { session_handle(session) } {
            Some(handle) => {
                if let Some(call) = held.call {
                    for snapshot in wz_capi_port::SessionApi::face_snapshots(handle.engine_ref()) {
                        let mut owned = z_owned_transport_t::from_snapshot(&snapshot);
                        // SAFETY: a live owned transport this frame built.
                        unsafe {
                            call(
                                (&mut owned as *mut z_owned_transport_t).cast(),
                                held.context,
                            )
                        };
                    }
                }
                Z_OK
            }
            None => Z_ENULL,
        };
        held.run_drop();
        rc
    })
}

// Keep the two imports the string path needs visible to the compiler even when
// no arm below happens to name them directly.
const _: () = {
    let _ = std::mem::size_of::<z_moved_string_t>();
};

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    /// A unicast transport to the peer `zid`, QoS negotiated on it where `is_qos`, listing no link.
    fn transport(zid: u8, is_qos: bool) -> FaceSnapshot {
        FaceSnapshot {
            zid: [zid; 16],
            whatami: 1,
            is_qos,
            is_multicast: false,
            is_shm: false,
            links: wz_session_core::face::FaceLinks::new(),
            closed_whole: false,
        }
    }

    /// The text an owned string holds, `None` for the null string; the string is dropped.
    fn text_of(mut out: z_owned_string_t) -> Option<String> {
        let text = (!out.ptr.is_null()).then(|| {
            // SAFETY: a live owned string of this crate holds `len` bytes at `ptr`.
            let bytes = unsafe { std::slice::from_raw_parts(out.ptr.cast::<u8>(), out.len) };
            String::from_utf8(bytes.to_vec()).expect("a text of UTF-8")
        });
        let mut moved = z_moved_string_t {
            _this: std::mem::replace(&mut out, crate::string::null_string()),
        };
        // SAFETY: the string is this test's, dropped once.
        unsafe { crate::string::z_string_drop(&mut moved) };
        text
    }

    /// What the string accessor `read` writes of `link`.
    fn read_text(
        link: *const z_loaned_link_t,
        read: unsafe extern "C" fn(*const z_loaned_link_t, *mut z_owned_string_t),
    ) -> Option<String> {
        let stale = crate::string::owned_string_from(b"stale");
        // SAFETY: a bitwise copy the accessor writes over without reading, so the stale text,
        // which shows that it wrote, is still `stale`'s alone to drop.
        let mut out = unsafe { std::ptr::read(&stale) };
        // SAFETY: the out is a local the accessor writes.
        unsafe { read(link, &mut out) };
        assert_ne!(out.ptr, stale.ptr, "the accessor writes its out");
        assert_eq!(text_of(stale).as_deref(), Some("stale"));
        text_of(out)
    }

    /// A transport built through upstream's own constructor reads back through
    /// every accessor, INCLUDING the two booleans a session never sets.
    ///
    /// `is_multicast` is the one worth a test on its own: a unicast face reports
    /// `false` for it, so an accessor that ignored the field would pass every
    /// face-derived check; this constructor and a group member are the producers of
    /// a multicast transport value on this ABI.
    #[test]
    fn a_constructed_transport_reads_back_through_every_accessor() {
        let mut owned = z_owned_transport_t::null_value();
        assert!(!unsafe { z_internal_transport_check(&owned) });

        let zid = z_id_t { id: [7u8; 16] };
        #[cfg(not(feature = "zenoh-c-shared-memory"))]
        unsafe {
            zc_internal_create_transport(&mut owned, zid, Z_WHATAMI_ROUTER, true, true)
        };
        #[cfg(feature = "zenoh-c-shared-memory")]
        unsafe {
            zc_internal_create_transport_shm(&mut owned, zid, Z_WHATAMI_ROUTER, true, true, true)
        };

        assert!(unsafe { z_internal_transport_check(&owned) });
        let loaned = unsafe { z_transport_loan(&owned) };
        assert_eq!(unsafe { z_transport_zid(loaned) }.id, [7u8; 16]);
        assert_eq!(unsafe { z_transport_whatami(loaned) }, Z_WHATAMI_ROUTER);
        assert!(unsafe { z_transport_is_qos(loaned) });
        assert!(unsafe { z_transport_is_multicast(loaned) });
        #[cfg(feature = "zenoh-c-shared-memory")]
        assert!(unsafe { z_transport_is_shm(loaned) });

        // A clone copies the value; the ORIGINAL is untouched, which is what
        // makes `z_info_transports` able to hand the same transport to a
        // callback that clones and one that does not.
        let mut copy = z_owned_transport_t::null_value();
        unsafe { z_transport_clone(&mut copy, loaned) };
        assert_eq!(
            unsafe { z_transport_zid(z_transport_loan(&copy)) }.id,
            [7u8; 16]
        );
        assert!(unsafe { z_internal_transport_check(&owned) });

        let mut moved = z_moved_transport_t { _this: owned };
        unsafe { z_transport_drop(&mut moved) };
        assert!(!unsafe { z_internal_transport_check(&moved._this) });
    }

    /// `z_transport_take_from_loaned` MOVES: the source is gravestoned, so a
    /// caller that takes twice gets one live value.
    ///
    /// Nothing is freed here — a transport owns no allocation — which is exactly
    /// why the move has to be observable some other way. If it were not, "take"
    /// and "clone" would be the same function under two names.
    #[test]
    fn taking_a_transport_gravestones_the_source() {
        let mut owned = z_owned_transport_t::null_value();
        let zid = z_id_t { id: [3u8; 16] };
        #[cfg(not(feature = "zenoh-c-shared-memory"))]
        unsafe {
            zc_internal_create_transport(&mut owned, zid, Z_WHATAMI_PEER, false, false)
        };
        #[cfg(feature = "zenoh-c-shared-memory")]
        unsafe {
            zc_internal_create_transport_shm(&mut owned, zid, Z_WHATAMI_PEER, false, false, false)
        };

        let loaned = unsafe { z_transport_loan_mut(&mut owned) };
        let mut first = z_owned_transport_t::null_value();
        unsafe { z_transport_take_from_loaned(&mut first, loaned) };
        assert!(unsafe { z_internal_transport_check(&first) });

        let mut second = z_owned_transport_t::null_value();
        unsafe { z_transport_take_from_loaned(&mut second, loaned) };
        assert!(
            !unsafe { z_internal_transport_check(&second) },
            "the second take must find a gravestone, not a second live transport"
        );
    }

    /// A link built from a snapshot answers every accessor, and a CLONE outlives
    /// the original.
    ///
    /// The clone half is the load-bearing one: upstream hands a link to a
    /// callback as a borrow, and a C program that wants it afterwards clones.
    /// If the clone shared the original's box, dropping either would leave the
    /// other dangling.
    #[test]
    fn a_link_answers_its_accessors_and_survives_its_original() {
        use wz_session_core::face::LinkSnapshot;
        let snapshot = LinkSnapshot {
            cause: wz_session_core::link::LinkCause::UNSTATED,
            src: "tcp/127.0.0.1:7447".try_into().expect("a locator"),
            dst: "tcp/127.0.0.1:35000".try_into().expect("a locator"),
            kind: Some(wz_session_core::link::LinkKind::Udp),
            interfaces: wz_session_core::link::InterfaceNames::one(
                wz_session_core::link::InterfaceBounds::BUILD,
                "lo",
            ),
            mtu: 65535,
            group: None,
            cert_common_name: None,
            priorities: None,
            reliable: None,
        };
        let owned = owned_link(LinkState::from_snapshot(&snapshot, &transport(9, true)));
        assert!(unsafe { z_internal_link_check(&owned) });

        let mut clone = z_owned_link_t::null_value();
        unsafe { z_link_clone(&mut clone, z_link_loan(&owned)) };

        // Drop the ORIGINAL, then read the clone. A shared box would be a
        // use-after-free here rather than a wrong answer.
        let mut moved = z_moved_link_t { _this: owned };
        unsafe { z_link_drop(&mut moved) };
        assert!(!unsafe { z_internal_link_check(&moved._this) });

        let loaned = unsafe { z_link_loan(&clone) };
        assert_eq!(unsafe { z_link_mtu(loaned) }, 65535);
        assert_eq!(unsafe { z_link_zid(loaned) }.id, [9u8; 16]);
        // `udp` is one of the two datagram schemes, so BOTH derived answers are
        // the non-default ones — a stub that returned `false`/`RELIABLE` would
        // pass a tcp fixture and fail this one.
        assert!(!unsafe { z_link_is_streamed(loaned) });
        let mut reliability = 0;
        assert!(unsafe { z_link_reliability(loaned, &mut reliability) });
        assert_eq!(reliability, Z_RELIABILITY_BEST_EFFORT);
        // Its transport negotiated QoS and settled no band: every priority with the switch,
        // which reads them, and none without it.
        let (mut min, mut max) = (9u8, 9u8);
        assert_eq!(
            unsafe { z_link_priorities(loaned, &mut min, &mut max) },
            cfg!(feature = "link-accessors")
        );
        if cfg!(feature = "link-accessors") {
            assert_eq!((min, max), (0, 7));
        } else {
            assert_eq!((min, max), (9, 9), "nothing written");
        }

        let mut moved = z_moved_link_t { _this: clone };
        unsafe { z_link_drop(&mut moved) };
    }

    /// Open-debt item 913 — a group member's link reads as zenoh's multicast link does:
    /// its group, the UDP link's MTU whatever the snapshot carried, unstreamed, and no
    /// reliability at all, where a unicast UDP link reports best-effort. A links filter
    /// keeps the transport it names, multicast or not, of the zid it names.
    ///
    /// # Control
    ///
    /// Building the group link through the unicast arm reds the group and reliability
    /// asserts; dropping the multicast half of the filter reds the last assert.
    #[test]
    fn a_group_members_link_reads_as_zenohs_multicast_link() {
        use wz_session_core::face::{GroupLink, LinkSnapshot};
        let snapshot = LinkSnapshot {
            cause: wz_session_core::link::LinkCause::UNSTATED,
            src: "udp/127.0.0.1:40000".try_into().expect("a locator"),
            dst: "udp/127.0.0.1:40001".try_into().expect("a locator"),
            kind: Some(wz_session_core::link::LinkKind::Udp),
            interfaces: None,
            mtu: 0,
            group: Some(GroupLink {
                locator: "udp/224.0.0.224:7447".try_into().expect("a locator"),
                endpoint: "udp/224.0.0.224:7447#iface=lo"
                    .try_into()
                    .expect("a locator"),
            }),
            cert_common_name: None,
            priorities: None,
            reliable: None,
        };
        let state = LinkState::from_snapshot(&snapshot, &transport(5, false));
        assert_eq!(state.group.as_deref(), Some("udp/224.0.0.224:7447"));
        assert_eq!(state.src, "udp/127.0.0.1:40000");
        assert_eq!(state.dst, "udp/127.0.0.1:40001");
        assert_eq!(state.mtu, ZENOH_UDP_MTU);
        assert!(!state.is_streamed);
        assert_eq!(state.reliability, None);
        assert!(state.interfaces.is_empty());

        let member = FaceSnapshot {
            zid: [5u8; 16],
            whatami: 1,
            is_qos: false,
            is_multicast: true,
            is_shm: false,
            links: wz_session_core::face::FaceLinks::one(snapshot),
            closed_whole: false,
        };
        assert!(passes(None, &member));
        assert!(passes(Some(([5u8; 16], true)), &member));
        assert!(
            !passes(Some(([5u8; 16], false)), &member),
            "a unicast filter kept a member"
        );
    }

    /// R2794 (open-debt item 814) — zenoh-c's `z_link_is_streamed` and
    /// `z_link_reliability` answer from the link's KIND, so the QUIC-datagram
    /// link still reports itself unstreamed and best-effort after it became
    /// `quic` to every rule.
    ///
    /// This is the regression a one-line fix for the ACL bypass would have
    /// caused: this snapshot used to take its value off the ACL subject, so
    /// setting the datagram subject to `Quic` would have made zenoh-c call a
    /// datagram link streamed and reliable. The stream sibling is asserted
    /// beside it -- the two share a rule protocol and must NOT share these
    /// answers, and only a test holding both can see a snapshot that read the
    /// protocol instead of the kind.
    #[test]
    fn the_datagram_link_reports_its_own_axes_to_c_not_its_rule_protocol() {
        use wz_session_core::face::LinkSnapshot;
        use wz_session_core::link::LinkKind;
        for (kind, streamed, want) in [
            (LinkKind::QuicDatagram, false, Z_RELIABILITY_BEST_EFFORT),
            (LinkKind::Quic, true, Z_RELIABILITY_RELIABLE),
            // R2810 — the mirror pair: both `udp` to a rule, and upstream's udp
            // link answers these two per variant, so the reliable kind must reach
            // C as a reliable stream and the datagram kind as neither.
            (LinkKind::UdpReliable, true, Z_RELIABILITY_RELIABLE),
            (LinkKind::Udp, false, Z_RELIABILITY_BEST_EFFORT),
        ] {
            let snapshot = LinkSnapshot {
                cause: wz_session_core::link::LinkCause::UNSTATED,
                src: "quic/127.0.0.1:7447".try_into().expect("a locator"),
                dst: "quic/127.0.0.1:35000".try_into().expect("a locator"),
                kind: Some(kind),
                interfaces: None,
                mtu: 1200,
                group: None,
                cert_common_name: None,
                priorities: None,
                reliable: None,
            };
            let owned = owned_link(LinkState::from_snapshot(&snapshot, &transport(3, true)));
            let loaned = unsafe { z_link_loan(&owned) };
            assert_eq!(
                unsafe { z_link_is_streamed(loaned) },
                streamed,
                "{kind:?}: z_link_is_streamed"
            );
            let mut reliability = 0;
            assert!(unsafe { z_link_reliability(loaned, &mut reliability) });
            assert_eq!(reliability, want, "{kind:?}: z_link_reliability");
            let mut moved = z_moved_link_t { _this: owned };
            unsafe { z_link_drop(&mut moved) };
        }
    }

    /// A snapshot of a link of `kind` whose peer presented a certificate named `router.example`,
    /// whose handshake settled the band `6-7`.
    fn link_of(kind: wz_session_core::link::LinkKind) -> LinkSnapshot {
        LinkSnapshot {
            cause: wz_session_core::link::LinkCause::UNSTATED,
            src: "tls/127.0.0.1:7447".try_into().expect("a locator"),
            dst: "tls/127.0.0.1:35000".try_into().expect("a locator"),
            kind: Some(kind),
            interfaces: None,
            mtu: 1024,
            group: None,
            cert_common_name: wz_session_core::credential_identity::held_common_name(
                "router.example",
            )
            .ok(),
            priorities: Some((6, 7)),
            reliable: None,
        }
    }

    /// A unicast link writes the null string for its group, which it has none of, and for its auth
    /// identifier where it has none, as zenoh-c writes both
    /// (`src/info.rs` @ `.unwrap_or(CStringOwned::gravestone()),`), so `z_internal_string_check`
    /// reads them absent; a member's link writes its group. Turned red by the empty string written
    /// for an absent text, which checks as present.
    #[test]
    fn an_absent_group_or_auth_identifier_is_the_null_string() {
        use wz_session_core::face::GroupLink;
        use wz_session_core::link::LinkKind;
        let tcp = owned_link(LinkState::from_snapshot(
            &link_of(LinkKind::Tcp),
            &transport(2, false),
        ));
        let loaned = unsafe { z_link_loan(&tcp) };
        assert_eq!(
            read_text(loaned, z_link_group),
            None,
            "a unicast link's group"
        );
        assert_eq!(
            read_text(loaned, z_link_auth_identifier),
            None,
            "a tcp link has no auth identifier, whatever name its subject holds"
        );
        assert_eq!(
            read_text(loaned, z_link_src).as_deref(),
            Some("tls/127.0.0.1:7447"),
            "CONTROL: the reader reads a text that is there"
        );
        assert_eq!(read_text(core::ptr::null(), z_link_group), None);
        let mut moved = z_moved_link_t { _this: tcp };
        unsafe { z_link_drop(&mut moved) };

        let mut member = link_of(LinkKind::Udp);
        member.group = Some(GroupLink {
            locator: "udp/224.0.0.224:7447".try_into().expect("a locator"),
            endpoint: "udp/224.0.0.224:7447#iface=lo"
                .try_into()
                .expect("a locator"),
        });
        let member = owned_link(LinkState::from_snapshot(&member, &transport(2, false)));
        assert_eq!(
            read_text(unsafe { z_link_loan(&member) }, z_link_group).as_deref(),
            Some("udp/224.0.0.224:7447")
        );
        let mut moved = z_moved_link_t { _this: member };
        unsafe { z_link_drop(&mut moved) };
    }

    /// A link of a transport that negotiated no QoS states no reliability, as zenoh-c answers
    /// (`zenoh/src/api/info.rs` @ `let reliability = if is_qos {`): `false`, nothing written,
    /// whatever its kind delivers. The CONTROL: the same link of a transport of QoS states what its
    /// kind delivers, and the class its handshake settled over it. Turned red by a reliability read
    /// off the kind alone.
    #[test]
    fn a_link_of_a_transport_without_qos_states_no_reliability() {
        use wz_session_core::link::LinkKind;
        for (kind, want) in [
            (LinkKind::Tcp, Z_RELIABILITY_RELIABLE),
            (LinkKind::Udp, Z_RELIABILITY_BEST_EFFORT),
        ] {
            let mut link = link_of(kind);
            for (is_qos, answer) in [(false, None), (true, Some(want))] {
                let owned = owned_link(LinkState::from_snapshot(&link, &transport(6, is_qos)));
                let mut reliability = 99;
                let stated = unsafe { z_link_reliability(z_link_loan(&owned), &mut reliability) };
                assert_eq!(
                    stated.then_some(reliability),
                    answer,
                    "{kind:?}, QoS {is_qos}"
                );
                if !stated {
                    assert_eq!(reliability, 99, "{kind:?}: nothing written");
                }
                let mut moved = z_moved_link_t { _this: owned };
                unsafe { z_link_drop(&mut moved) };
            }
            link.reliable = Some(want == Z_RELIABILITY_BEST_EFFORT);
            let owned = owned_link(LinkState::from_snapshot(&link, &transport(6, true)));
            let mut reliability = 99;
            assert!(unsafe { z_link_reliability(z_link_loan(&owned), &mut reliability) });
            assert_ne!(
                reliability, want,
                "{kind:?}: the settled class over its kind's"
            );
            let mut moved = z_moved_link_t { _this: owned };
            unsafe { z_link_drop(&mut moved) };
        }
    }

    /// With `link-accessors` a `tls/` or `quic/` link names the common name of its peer's
    /// certificate and a link of a transport of QoS the band its handshake settled, as zenoh-c
    /// answers both (`src/info.rs` @ `link.auth_identifier()`, `link.priorities()`); a link of a
    /// transport of no QoS states no band, and a clone keeps both. Turned red by a name or a band
    /// not kept in the link's value, or a band stated without QoS.
    #[cfg(feature = "link-accessors")]
    #[test]
    fn a_secure_link_names_its_peer_and_a_qos_link_its_band() {
        use wz_session_core::link::LinkKind;
        for kind in [LinkKind::Tls, LinkKind::Quic, LinkKind::QuicDatagram] {
            let owned = owned_link(LinkState::from_snapshot(
                &link_of(kind),
                &transport(4, true),
            ));
            let mut clone = z_owned_link_t::null_value();
            unsafe { z_link_clone(&mut clone, z_link_loan(&owned)) };
            let mut moved = z_moved_link_t { _this: owned };
            unsafe { z_link_drop(&mut moved) };
            let loaned = unsafe { z_link_loan(&clone) };
            assert_eq!(
                read_text(loaned, z_link_auth_identifier).as_deref(),
                Some("router.example"),
                "{kind:?}"
            );
            let (mut min, mut max) = (9, 9);
            assert!(unsafe { z_link_priorities(loaned, &mut min, &mut max) });
            assert_eq!((min, max), (6, 7), "{kind:?}");
            assert!(!unsafe { z_link_priorities(loaned, core::ptr::null_mut(), &mut max) });
            let mut moved = z_moved_link_t { _this: clone };
            unsafe { z_link_drop(&mut moved) };
        }
        let owned = owned_link(LinkState::from_snapshot(
            &link_of(LinkKind::Tls),
            &transport(4, false),
        ));
        let (mut min, mut max) = (9, 9);
        assert!(!unsafe { z_link_priorities(z_link_loan(&owned), &mut min, &mut max) });
        assert_eq!((min, max), (9, 9), "nothing written");
        let mut moved = z_moved_link_t { _this: owned };
        unsafe { z_link_drop(&mut moved) };
    }

    /// Without `link-accessors` no link names its peer or states a band, as the build keeps
    /// neither: the null string and `false`, nothing written, for a `tls/` link of a transport of
    /// QoS whose snapshot holds both. Turned red by an answer the switch does not carry.
    #[cfg(not(feature = "link-accessors"))]
    #[test]
    fn a_build_without_the_link_accessors_names_no_peer_and_no_band() {
        use wz_session_core::link::LinkKind;
        let owned = owned_link(LinkState::from_snapshot(
            &link_of(LinkKind::Tls),
            &transport(4, true),
        ));
        let loaned = unsafe { z_link_loan(&owned) };
        assert_eq!(read_text(loaned, z_link_auth_identifier), None);
        let (mut min, mut max) = (9, 9);
        assert!(!unsafe { z_link_priorities(loaned, &mut min, &mut max) });
        assert_eq!((min, max), (9, 9), "nothing written");
        let mut moved = z_moved_link_t { _this: owned };
        unsafe { z_link_drop(&mut moved) };
    }

    /// A link event lends the link it is about, and freeing the event frees that
    /// link with it.
    #[test]
    fn a_link_event_lends_its_link() {
        use wz_session_core::face::LinkSnapshot;
        let snapshot = LinkSnapshot {
            cause: wz_session_core::link::LinkCause::UNSTATED,
            src: "tcp/a".try_into().expect("a locator"),
            dst: "tcp/b".try_into().expect("a locator"),
            kind: None,
            interfaces: None,
            mtu: 1024,
            group: None,
            cert_common_name: None,
            priorities: None,
            reliable: None,
        };
        let state = LinkEventState {
            loaned: z_loaned_link_t::from_handle(Box::into_raw(Box::new(LinkState::from_snapshot(
                &snapshot,
                &transport(1, false),
            ))) as Handle),
            kind: Z_SAMPLE_KIND_DELETE,
        };
        let owned = z_owned_link_event_t::from_handle(Box::into_raw(Box::new(state)) as Handle);
        let loaned = unsafe { z_link_event_loan(&owned) };
        assert_eq!(unsafe { z_link_event_kind(loaned) }, Z_SAMPLE_KIND_DELETE);

        let link = unsafe { z_link_event_link(loaned) };
        assert!(!link.is_null());
        assert_eq!(unsafe { z_link_mtu(link) }, 1024);
        // An undetermined protocol reports the two conservative answers rather
        // than guessing.
        assert!(!unsafe { z_link_is_streamed(link) });
        let mut reliability = 0;
        assert!(!unsafe { z_link_reliability(link, &mut reliability) });

        let mut moved = z_moved_link_event_t { _this: owned };
        unsafe { z_link_event_drop(&mut moved) };
        assert!(!unsafe { z_internal_link_event_check(&moved._this) });
    }

    unsafe extern "C" fn count_drop(context: *mut c_void) {
        // SAFETY: the tests below pass an `AtomicUsize` that outlives the call.
        unsafe { (*(context as *const AtomicUsize)).fetch_add(1, Ordering::SeqCst) };
    }

    /// Dropping a closure runs its C `drop(context)` EXACTLY once, however many
    /// times a caller drops it.
    ///
    /// The double-drop half is not hypothetical: `z_declare_*` takes the closure
    /// on both its success and its failure path, and a C program that then drops
    /// its own copy would run the context's destructor a second time.
    #[test]
    fn dropping_a_closure_runs_its_c_drop_once() {
        let runs = AtomicUsize::new(0);
        let mut owned = z_owned_closure_link_event_t::null_value();
        unsafe {
            z_closure_link_event(
                &mut owned,
                None,
                Some(count_drop),
                &runs as *const AtomicUsize as *mut c_void,
            )
        };
        // No `call`, but a drop and a context: the closure holds something, as zenoh-c's check
        // reads one (the closure arm of `crate::abi::owned_type!`), and its drop has to run.
        assert!(unsafe { z_internal_closure_link_event_check(&owned) });

        let mut moved = z_moved_closure_link_event_t { _this: owned };
        unsafe { z_closure_link_event_drop(&mut moved) };
        assert_eq!(runs.load(Ordering::SeqCst), 1);
        assert!(
            !unsafe { z_internal_closure_link_event_check(&moved._this) },
            "a dropped closure is left its gravestone"
        );
        unsafe { z_closure_link_event_drop(&mut moved) };
        assert_eq!(
            runs.load(Ordering::SeqCst),
            1,
            "a second drop must be a no-op"
        );
    }

    /// Declaring a listener against a NULL session still consumes the callback.
    ///
    /// This is the leak the `z_moved_*` contract exists to prevent: the callee
    /// owns the closure from the moment it is passed, so a rejected declare that
    /// left the C context un-dropped would leak it on every failure.
    #[test]
    fn a_rejected_declare_still_drops_the_callback() {
        let runs = AtomicUsize::new(0);
        let mut closure = z_owned_closure_transport_event_t::null_value();
        unsafe {
            z_closure_transport_event(
                &mut closure,
                None,
                Some(count_drop),
                &runs as *const AtomicUsize as *mut c_void,
            )
        };
        let mut moved = z_moved_closure_transport_event_t { _this: closure };
        let mut listener = z_owned_transport_events_listener_t::null_value();
        let rc = unsafe {
            z_declare_transport_events_listener(
                std::ptr::null(),
                &mut listener,
                &mut moved,
                std::ptr::null(),
            )
        };
        assert_eq!(rc, Z_ENULL);
        assert!(!unsafe { z_internal_transport_events_listener_check(&listener) });
        assert_eq!(
            runs.load(Ordering::SeqCst),
            1,
            "the callback is taken on the failure path too, and must be dropped there"
        );
    }

    /// Undeclaring a listener twice reports the second as invalid rather than OK.
    ///
    /// A `Z_OK` there would tell a C program it had just released a listener it
    /// had already released, which is the same silence a double-free hides in.
    #[test]
    fn undeclaring_twice_is_distinguishable() {
        let mut listener = z_owned_link_events_listener_t::null_value();
        let mut moved = z_moved_link_events_listener_t { _this: listener };
        assert_eq!(
            unsafe { z_undeclare_link_events_listener(&mut moved) },
            Z_EINVAL
        );
        listener = z_owned_link_events_listener_t::null_value();
        let _ = listener;
    }

    /// wz's dense 2-bit INIT role maps onto upstream's BITMASK spelling, and the
    /// three are distinct.
    ///
    /// Measured because the two encodings genuinely disagree — wire 1 is Peer and
    /// C 1 is Router — so an identity mapping would be wrong in a way that only
    /// shows up against a real peer.
    #[test]
    fn the_wire_role_maps_onto_upstreams_bitmask() {
        assert_eq!(z_whatami_t::from(whatami_c_from_wire(0)), Z_WHATAMI_ROUTER);
        assert_eq!(z_whatami_t::from(whatami_c_from_wire(1)), Z_WHATAMI_PEER);
        assert_eq!(z_whatami_t::from(whatami_c_from_wire(2)), Z_WHATAMI_CLIENT);
    }

    /// What the watch of a listener declared with `history` is told while the history is being
    /// reported is held and reported after it, in order; once the history ends a transition goes
    /// straight to the closure. The watch is installed before the faces are read, so a face that
    /// came up in between reaches the program this way, where reading first lost it.
    ///
    /// # Control
    ///
    /// A closure declared without `history` holds nothing: the same transition reaches the
    /// program at once.
    #[test]
    fn a_transition_told_during_the_history_is_reported_after_it_in_order() {
        static SEEN: std::sync::Mutex<Vec<(u8, u8)>> = std::sync::Mutex::new(Vec::new());
        unsafe extern "C" fn record(event: *mut z_loaned_transport_event_t, _: *mut c_void) {
            let event = unsafe { &*event.cast::<z_owned_transport_event_t>() };
            SEEN.lock()
                .unwrap()
                .push((event.transport.zid[0], event.kind));
        }
        fn face(zid: u8) -> FaceSnapshot {
            FaceSnapshot {
                zid: [zid; 16],
                whatami: 1,
                is_qos: false,
                is_multicast: false,
                is_shm: false,
                links: wz_session_core::face::FaceLinks::new(),
                closed_whole: false,
            }
        }
        fn closure() -> z_owned_closure_transport_event_t {
            z_owned_closure_transport_event_t {
                context: std::ptr::null_mut(),
                call: Some(record),
                drop: None,
            }
        }
        let up = kind_of(FaceEventKind::Up) as u8;
        let down = kind_of(FaceEventKind::Down) as u8;

        let listener = EventClosure::new(closure(), true);
        listener.deliver_or_hold(FaceEventKind::Up, &face(9), deliver_transport_event);
        listener.deliver_or_hold(FaceEventKind::Down, &face(9), deliver_transport_event);
        assert!(
            SEEN.lock().unwrap().is_empty(),
            "held while the history is reported"
        );
        deliver_transport_event(&listener, FaceEventKind::Up, &face(1));
        listener.finish_history(deliver_transport_event);
        assert_eq!(*SEEN.lock().unwrap(), [(1, up), (9, up), (9, down)]);
        listener.deliver_or_hold(FaceEventKind::Up, &face(5), deliver_transport_event);
        assert_eq!(
            SEEN.lock().unwrap().last(),
            Some(&(5, up)),
            "live after the history"
        );

        SEEN.lock().unwrap().clear();
        let control = EventClosure::new(closure(), false);
        control.deliver_or_hold(FaceEventKind::Up, &face(7), deliver_transport_event);
        assert_eq!(*SEEN.lock().unwrap(), [(7, up)]);
    }

    /// A transport lost with its last link tells the link's going, and one closed whole tells no
    /// link of it, as upstream's transport does; a face's coming tells its link either way.
    /// Turned red by a link listener told the links of every face that goes.
    #[test]
    fn a_transport_closed_whole_tells_no_link_of_its_going() {
        use wz_session_core::face::LinkSnapshot;
        static TOLD: AtomicUsize = AtomicUsize::new(0);
        unsafe extern "C" fn record(_: *mut z_loaned_link_event_t, _: *mut c_void) {
            TOLD.fetch_add(1, Ordering::SeqCst);
        }
        let link = LinkSnapshot {
            cause: wz_session_core::link::LinkCause::UNSTATED,
            src: "tcp/127.0.0.1:7447".try_into().expect("a locator"),
            dst: "tcp/127.0.0.1:35000".try_into().expect("a locator"),
            kind: Some(wz_session_core::link::LinkKind::Tcp),
            interfaces: None,
            mtu: 65535,
            group: None,
            cert_common_name: None,
            priorities: None,
            reliable: None,
        };
        let mut face = FaceSnapshot {
            zid: [3; 16],
            whatami: 1,
            is_qos: false,
            is_multicast: false,
            is_shm: false,
            links: wz_session_core::face::FaceLinks::one(link),
            closed_whole: false,
        };
        let listener = EventClosure::new(
            z_owned_closure_link_event_t {
                context: std::ptr::null_mut(),
                call: Some(record),
                drop: None,
            },
            false,
        );
        deliver_link_event(&listener, FaceEventKind::Down, &face);
        assert_eq!(TOLD.load(Ordering::SeqCst), 1, "a lost link is told");
        face.closed_whole = true;
        deliver_link_event(&listener, FaceEventKind::Down, &face);
        assert_eq!(
            TOLD.load(Ordering::SeqCst),
            1,
            "a transport closed whole tells no link"
        );
        deliver_link_event(&listener, FaceEventKind::Up, &face);
        assert_eq!(
            TOLD.load(Ordering::SeqCst),
            2,
            "a coming face tells its link"
        );
    }
}
