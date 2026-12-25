// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! R311y530 — the SCOUTING plane: `z_scout`, and what a hello it hands a C callback holds and
//! answers. The hello's own ownership doors are every build's ([`crate::hello`]).
//!
//! The measurement that selected it: of the ten upstream examples that did not
//! link, `z_scout` was the only one whose whole missing set was EIGHT symbols
//! with no shared mechanism owed to any other program — the channel bundle
//! needs a refcounted handler collection (six programs behind one ~30-symbol
//! mechanism), advanced pub/sub needs a cache. This plane is self-contained and
//! its counterparty is a REAL zenohd, which answers a multicast Scout with a
//! Hello carrying its own zid, role and listeners — so every field the callback
//! prints is chosen by a foreign process.
//!
//! ## What is wz's and what is upstream's
//!
//! Nothing here re-implements scouting. `wz_session_core::scouting_host`
//! owns the Scout emit / Hello decode window (`§scouting-active`), the engine
//! the build runs pumps it over its own sockets (`window`), and this module is
//! the C-ABI adapter over them: read the config, run the window for the
//! caller's budget, and project each scouted hello into the borrowed pico
//! shape.
//!
//! ## Sizes are measured, not guessed
//!
//! A C program stack-allocates `z_owned_closure_hello_t` (24 B) and, in the
//! ownership family, `z_owned_hello_t` (56 B) / `z_owned_string_array_t`
//! (32 B). Those are pico's numbers, measured against the pinned headers, and
//! `hello_and_string_array_abi` pins them here. The CONTENTS are wz's: pico's
//! header never dereferences these structs' fields (every read goes through an
//! exported accessor), so a handle in slot 0 with zero padding to the pico size
//! is a faithful representation.
//!
//! ## The cycle divergence, retired — and the claim it rested on, corrected
//!
//! This module used to carry a named divergence: "pico's `z_scout` calls the
//! user closure the instant a Hello decodes", while wz drove discovery in
//! CYCLES and emitted each cycle's new hellos when that cycle returned, so a
//! callback could lag the wire by up to one cycle.
//!
//! The cycling is gone — it existed only because the scouting statechart left
//! `AwaitingHello` on the FIRST Hello, so one window could report one peer, and
//! the FSM now carries pico's `exit_on_first == false` arm
//! (`src/session/scout.c:121-123`). One Scout goes out for the caller's whole
//! budget instead of one per cycle, and the zid set that suppressed the
//! duplicate answers the re-scouting provoked is gone with it.
//!
//! The premise was ALSO wrong, and reading `_z_scout` to close the divergence
//! is what found it: upstream does NOT call the closure from inside its
//! scouting loop. `_z_scout_inner` runs the whole window and RETURNS a list,
//! which `_z_scout` then drains (`src/net/primitives.c:81-90`) — after the
//! window, and newest-first, because the list is built by prepending. So the
//! shape that looked like a wz concession is upstream's own, and wz matches it
//! deliberately in `wz_session_core::scouting_host::hello_table::HelloTable::
//! deliver_in_upstream_order` rather than firing per-Hello, which would have been a
//! divergence in wz's favour. The order is the session's too, so both engines hand the peers over the same way.

use crate::lent::{Lent, Unfit};
use core::ffi::c_void;
use wz_capi_port::ScoutAsk;

#[cfg(test)]
use crate::prelude::*;

use wz_session_core::caps;
use wz_session_core::group_locator::{read_udp_endpoint, PairRule, UdpEndpoint};
use wz_session_core::integer_text::read_c_u32;
use wz_session_core::scouting_host::hello_table::{HelloTable, TableHello};
use wz_session_core::scouting_host::{
    MULTICAST_LOCATOR_DEFAULT, SCOUTING_TIMEOUT_DEFAULT_MS, SCOUTING_WHAT_DEFAULT,
};

use wz_session_core::policy::SessionPolicy;
use wz_session_core::session_zid::SessionZid;

use crate::abi::{z_loaned_string_t, z_view_string_t};
#[cfg(test)]
use crate::bytes::{try_box, NoRoom};
use crate::config::{ConfigState, Z_CONFIG_SESSION_ZID_KEY};
use crate::config_policy::PolicyStatements;
use crate::result::ZResult;
#[cfg(test)]
use crate::string_array::HeldArray;
use crate::string_array::{z_loaned_string_array_t, z_owned_string_array_t, StringArrayState};
use crate::whatami::z_whatami_t;
use crate::zid::z_id_t;

/// The hello and the hello closure a scout hands and is handed, whose families every build has.
pub use crate::hello::*;

/// pico `Z_CONFIG_MULTICAST_LOCATOR_KEY` (config.h.in:132) — the scouting group
/// locator (`udp/224.0.0.224:7446` by default).
pub const Z_CONFIG_MULTICAST_LOCATOR_KEY: u8 = 0x46;
/// pico `Z_CONFIG_SCOUTING_TIMEOUT_KEY` (config.h.in:140) — the scout budget in
/// milliseconds, as a decimal string.
pub const Z_CONFIG_SCOUTING_TIMEOUT_KEY: u8 = 0x47;
/// pico `Z_CONFIG_SCOUTING_WHAT_KEY` (config.h.in:148) — the `z_what_t` bitmask,
/// as a decimal string.
pub const Z_CONFIG_SCOUTING_WHAT_KEY: u8 = 0x48;
// The defaults pico's config carries (`Z_CONFIG_MULTICAST_LOCATOR_DEFAULT`,
// `Z_CONFIG_SCOUTING_TIMEOUT_DEFAULT`, `Z_CONFIG_SCOUTING_WHAT_DEFAULT`), the locator grammar and the
// window itself are the session's (`wz_session_core::scouting_host`): both C ABIs and both engines
// read one set of them. What differs per engine is the host that pumps the window, which is the
// `window` module below.

/// The scouting window of the engine this build runs its sessions on, by the same rule `z_open`
/// picks the engine with: a build has one engine, the tokio engine or the cooperative one. A scout
/// needs no session, so the window is a plane beside the engine and not one of its methods; each
/// engine's is the host that pumps the session's window rules over its sockets.
///
/// Each window is handed the ask, which carries what the session's policies say of the window (its
/// group socket, its verdicts and how it reads a Hello's chain), and the two snapshots of the
/// scout's config. The tokio engine opens its sockets under its policies; the cooperative engine's
/// windows read each datagram into the bytes of their table, where the Hello it carries is kept
/// (`SCOUT_RECORD_BYTES`, by default the unicast batch zenoh-pico reads a scout into).
mod window {
    use wz_capi_port::ScoutAsk;

    use wz_session_core::policy::SessionPolicy;
    use wz_session_core::scouting_host::hello_table::HelloTable;

    use crate::config::ConfigState;

    /// Where a window's table lies in the storage a scout is lent for its call: its marks, and the
    /// bytes it reads each datagram into and keeps the Hellos it takes in, the build's
    /// `SCOUT_RECORD_BYTES`.
    /// Nothing of them outlives the call: the library keeps no table of its own, so no image
    /// carries a scout's memory past a scout, and two scouts, on two threads or one asked from
    /// another's callback, run over two storages and wait for nothing.
    pub(crate) mod storage {
        use crate::lent::Lent;
        use wz_session_core::caps;
        use wz_session_core::scouting_host::hello_table::MARKS_BYTES;

        /// The alignment the storage is held to, as a placed channel's is: the door's contract, so
        /// a later layout of the window may place aligned parts in it.
        pub(crate) const ALIGN: usize = 16;

        /// The bytes a window takes: its table's marks and the bytes it records in.
        pub(crate) const BYTES: usize = MARKS_BYTES.saturating_add(caps::SCOUT_RECORD_BYTES);

        /// The [`BYTES`] of `storage` a table is laid over, zeroed there and nowhere else. `None`
        /// for storage that does not hold them.
        pub(crate) fn lay(mut storage: Lent<'_>) -> Option<&mut [u8]> {
            storage.carve(BYTES, || 0)
        }
    }

    /// The clock a window runs on: a session's, as the one opener makes it.
    pub(super) type Clock = wz_capi_coop::session_time::SessionClock<crate::coop_host::Clock>;

    /// The time base `cfg` names, which it holds for the scout's call, or none for the host's
    /// clock.
    #[cfg(feature = "time-base")]
    pub(super) fn time_base(
        cfg: Option<&ConfigState>,
    ) -> Option<&wz_capi_coop::session_time::TimeBaseHold> {
        cfg.and_then(|cfg| cfg.time_base.as_ref())
    }

    /// None: a build without `time-base` reads the host's clock.
    #[cfg(not(feature = "time-base"))]
    pub(super) fn time_base(
        _cfg: Option<&ConfigState>,
    ) -> Option<&wz_capi_coop::session_time::TimeBaseHold> {
        None
    }

    /// A window over the clock the scout's call runs it on
    /// (`wz_capi_coop::session_time::TimedLinks::within_call`): its ask, what it leaves by, and
    /// the table it records the peers that answered in.
    pub(super) struct Window<'a, 't> {
        pub(super) ask: ScoutAsk,
        pub(super) leaving: Leaving<'a>,
        pub(super) table: &'a mut HelloTable<'t>,
    }

    // SAFETY: the window reads the clock within `links` alone and answers nothing that holds it.
    unsafe impl wz_capi_coop::session_time::MakeLinks<Clock> for Window<'_, '_> {
        type Parts = Self;
        type Links = ();
        type Refused = core::convert::Infallible;

        fn parts(
            self,
            _clock: &Clock,
            place: &mut core::mem::MaybeUninit<Self>,
        ) -> Result<(), core::convert::Infallible> {
            place.write(self);
            Ok(())
        }

        fn links(window: Self, clock: &Clock, _place: &mut core::mem::MaybeUninit<()>) {
            // A test that stands up a scouting group of its own scouts there.
            #[cfg(test)]
            if crate::scout_world::stands() {
                return crate::scout_world::window(clock, window.ask, window.table);
            }
            host_window(clock, window.ask, window.leaving, window.table);
        }
    }

    /// What a window's Scout leaves by: with `scout`, the sockets of the interface the locator's
    /// `#iface=` names, or of every interface, each set under the session's `multicast-loopback`
    /// policy.
    #[cfg(feature = "scout")]
    pub(super) type Leaving<'a> = wz_capi_coop::scout::AskSockets<'a>;
    /// With `scout-mcu` alone, nothing: the window's one datagram socket leaves by the stack's
    /// route, as zenoh-pico's link does where it has no interface iterator, whatever interface the
    /// locator names (`vendor/zenoh-pico/src/link/transport/udp/udp_zephyr.c` @
    /// `_ZP_UNUSED(iface);`).
    #[cfg(not(feature = "scout"))]
    pub(super) type Leaving<'a> = core::marker::PhantomData<&'a str>;

    /// What a window of a scout whose locator names `iface` leaves by under `policy`.
    #[cfg(feature = "scout")]
    pub(super) fn leaving<'a>(iface: Option<&'a str>, policy: &SessionPolicy) -> Leaving<'a> {
        wz_capi_coop::scout::AskSockets {
            interface: iface,
            ttl: None,
            loopback: policy.multicast_loopback(),
        }
    }

    /// See the twin with `scout`.
    #[cfg(not(feature = "scout"))]
    pub(super) fn leaving<'a>(_iface: Option<&'a str>, _policy: &SessionPolicy) -> Leaving<'a> {
        core::marker::PhantomData
    }

    /// One window of the host's for the whole budget of `ask`, recording the peers that answered in
    /// `table` ([`storage::lay`]): over a socket for each interface the window `leaving` asks by
    /// with `scout`.
    #[cfg(feature = "scout")]
    pub(super) fn host_window(
        clock: &Clock,
        ask: ScoutAsk,
        leaving: Leaving<'_>,
        table: &mut HelloTable<'_>,
    ) {
        wz_capi_coop::scout::scout_window::<crate::coop_host::Multicast, _>(
            clock, ask, leaving, table,
        );
    }

    /// Over one datagram socket of the stack the links run on with `scout-mcu` alone ([`Leaving`]).
    #[cfg(not(feature = "scout"))]
    pub(super) fn host_window(
        clock: &Clock,
        ask: ScoutAsk,
        _leaving: Leaving<'_>,
        table: &mut HelloTable<'_>,
    ) {
        crate::coop_host::scout_window(clock, ask, table);
    }
}

// ---------------------------------------------------------------------------
// z_owned_hello_t
// ---------------------------------------------------------------------------

/// The payload behind a hello handle: one decoded `Hello`, plus the
/// locator array it lends out.
///
/// `locators_loan` is a PRE-BUILT loaned handle rather than something
/// `zp_hello_locators` synthesises per call, because that function returns a
/// POINTER and a stack temporary would dangle the moment it returned.
///
/// It owns nothing: its array is one another object keeps (the frame of a delivery, a kept hello's
/// own text, or an [`OwnedHello`] that holds it first), so it is plain data with nothing to let go
/// of.
pub(crate) struct HelloState {
    zid: z_id_t,
    whatami: z_whatami_t,
    locators_loan: z_loaned_string_array_t,
}

/// A hello that owns its locators: the hello, and the array its loan names, which lies in a block
/// of its own, so its address is stable when this moves. A hello the tokio engine hands its callback, or that a build without
/// the process pools keeps (`z_hello_clone`). `repr(C)` with the hello first, so a handle to it is
/// a handle to the hello.
#[cfg(test)]
#[repr(C)]
pub(crate) struct OwnedHello {
    hello: HelloState,
    /// Held for the hello, which reads it through its loan.
    _locators: HeldArray,
}

#[cfg(test)]
impl OwnedHello {
    /// A hello that owns copies of `locators`, at most `count` of them, or [`NoRoom`] with
    /// nothing kept when there is no room for a copy or the hello.
    #[cfg(test)]
    fn new<'a>(
        zid: z_id_t,
        whatami: z_whatami_t,
        count: usize,
        locators: impl Iterator<Item = &'a [u8]>,
    ) -> Result<Box<Self>, NoRoom> {
        Self::owning(zid, whatami, HeldArray::of_copies(count, locators)?)
    }

    /// A hello that owns `locators`, or [`NoRoom`] when the heap refuses its box.
    fn owning(zid: z_id_t, whatami: z_whatami_t, locators: HeldArray) -> Result<Box<Self>, NoRoom> {
        let hello = HelloState::lent(zid, whatami, &locators);
        try_box(Self {
            hello,
            _locators: locators,
        })
    }
}

#[cfg(test)]
impl core::ops::Deref for OwnedHello {
    type Target = HelloState;

    fn deref(&self) -> &HelloState {
        &self.hello
    }
}

impl HelloState {
    /// A hello over `locators`, an array its caller keeps for as long as it lends the hello.
    fn lent(zid: z_id_t, whatami: z_whatami_t, locators: &StringArrayState) -> Self {
        Self {
            zid,
            whatami,
            locators_loan: loan_of(locators),
        }
    }

    /// The array the hello lends its locators in.
    fn locators(&self) -> &StringArrayState {
        // SAFETY: the loan's handle is the array the hello was made over, which the caller of
        // `Self::lent` keeps for as long as it lends the hello.
        unsafe { &*(self.locators_loan.handle as *const StringArrayState) }
    }
}

/// The loaned handle of `locators`.
fn loan_of(locators: &StringArrayState) -> z_loaned_string_array_t {
    z_loaned_string_array_t {
        handle: locators as *const StringArrayState as *mut c_void,
        _pad: [core::ptr::null_mut(); 3],
    }
}

/// Hand `on_hello` a Hello the window's table recorded as pico's callback reads it, its locators
/// lent from the table's own bytes through a table of views on this frame, so a delivery copies
/// none. The table keeps the Hello whole; a delivery lends at most `SCOUT_HELLO_LOCATORS` of its
/// locators, as many as a kept hello holds, and allocates nothing.
fn lend_hello(hello: TableHello<'_>, on_hello: &mut dyn FnMut(&mut HelloState)) {
    const EMPTY: z_loaned_string_t = z_loaned_string_t {
        _start: core::ptr::null(),
        _len: 0,
    };
    let mut views = [EMPTY; caps::SCOUT_HELLO_LOCATORS];
    let Some(read) = hello.read_each(caps::SCOUT_HELLO_LOCATORS, &mut |at, locator| {
        if let Some(view) = views.get_mut(at) {
            *view = z_loaned_string_t {
                _start: locator.as_ptr(),
                _len: locator.len(),
            };
        }
    }) else {
        return;
    };
    // SAFETY: `views` and the table's bytes they view outlive the array, which this frame keeps.
    let array = unsafe { StringArrayState::lent(views.get(..read.kept).unwrap_or_default()) };
    on_hello(&mut HelloState::lent(
        z_id_t::from_wire(read.zid),
        z_whatami_t::from(read.whatami.to_api()),
        &array,
    ));
}

/// The program's hello closure as a scout calls it: its callback, none for a closure that has
/// none, and its context.
struct HelloCall {
    call: z_closure_hello_callback_t,
    context: *mut c_void,
}

/// Hand each Hello of `table` to the program's `closure` after the window that took them, last
/// responder first, as upstream's list does (`HelloTable::deliver_in_upstream_order`). The callback
/// takes a MUTABLE loaned pointer (pico's signature), but this side keeps ownership: the state
/// lives in [`lend_hello`]'s frame for the call, matching upstream, where the hello is owned by the
/// scouting task and only borrowed by the user.
///
/// # Safety
/// `closure` is a live closure's, whose callback may be called with its context.
unsafe fn deliver(table: &HelloTable<'_>, closure: &HelloCall) {
    let Some(call) = closure.call else {
        return;
    };
    table.deliver_in_upstream_order(|hello| {
        lend_hello(hello, &mut |state| {
            let mut loaned = z_loaned_hello_t {
                handle: state as *mut HelloState as *mut c_void,
                _pad: [core::ptr::null_mut(); 6],
            };
            // SAFETY: the caller's; the hello is live for the call.
            unsafe { call(&mut loaned, closure.context) };
        });
    });
}

unsafe fn hello_state<'a>(hello: *const z_loaned_hello_t) -> Option<&'a HelloState> {
    let hello = hello.as_ref()?;
    (hello.handle as *const HelloState).as_ref()
}

/// The peer's zid (pico `z_hello_zid`), BY VALUE.
///
/// 16 bytes, so SysV returns it in a register pair rather than through a hidden
/// out-pointer — the trap that bit the y529 harness on 32-byte returns does not
/// apply here, but the size is load-bearing either way.
///
/// # Safety
/// `hello` must be a live loaned hello (or null, which reads the empty id).
#[no_mangle]
pub unsafe extern "C" fn z_hello_zid(hello: *const z_loaned_hello_t) -> z_id_t {
    hello_state(hello).map_or_else(z_id_t::empty, |s| s.zid)
}

/// The peer's role (pico `z_hello_whatami`).
///
/// 0 for a null hello, which `z_whatami_to_view_string` renders `"Other"`. A Hello whose role
/// bits name no role is never handed over: a scout takes none.
///
/// # Safety
/// See [`z_hello_zid`].
#[no_mangle]
pub unsafe extern "C" fn z_hello_whatami(hello: *const z_loaned_hello_t) -> z_whatami_t {
    hello_state(hello).map_or(0, |s| s.whatami)
}

/// pico `WHAT_AM_I_TO_STRING_MAP` (`src/api/api.c:742-750`), transcribed with
/// its index semantics intact: the index IS the bitmask, so slot 3 is the
/// router-and-peer combination rather than a third role. Slot 0 is the
/// out-of-range / zero answer and pairs with an ERROR return, which is upstream
/// behaviour worth preserving — a caller that ignores the result still gets a
/// printable string rather than an empty view.
const WHATAMI_STRINGS: [&str; 8] = [
    "Other",
    "Router",
    "Peer",
    "Router|Peer",
    "Client",
    "Router|Client",
    "Peer|Client",
    "Router|Peer|Client",
];

/// Render a whatami bitmask into a caller-provided view string (pico
/// `z_whatami_to_view_string`).
///
/// Returns `Z_EINVAL` for 0 or an out-of-range mask AND still writes `"Other"`,
/// which is upstream's contract verbatim (`api.c:753-762`).
///
/// # Safety
/// `str_out` must point to writable `z_view_string_t` storage.
#[no_mangle]
pub unsafe extern "C" fn z_whatami_to_view_string(
    whatami: z_whatami_t,
    str_out: *mut z_view_string_t,
) -> ZResult {
    if str_out.is_null() {
        return crate::result::Z_EINVAL;
    }
    // zenoh-pico's index is the value's low byte (`api.c` @ `uint8_t idx = (uint8_t)whatami;`).
    let idx = usize::from(whatami as u8);
    let (text, res) = match WHATAMI_STRINGS.get(idx) {
        Some(text) if idx != 0 => (*text, crate::result::Z_OK),
        _ => (WHATAMI_STRINGS[0], crate::result::Z_EINVAL),
    };
    // The rendered strings are `'static`, so the view aliases program storage
    // that outlives any caller — the same lifetime pico's own map has.
    *str_out = z_view_string_t {
        _start: text.as_ptr(),
        _len: text.len(),
        _pad: [0usize; 2],
    };
    res
}

/// The peer's advertised locators (pico `zp_hello_locators`).
///
/// # Safety
/// `hello` must be a live loaned hello; the returned array borrows it.
#[no_mangle]
pub unsafe extern "C" fn zp_hello_locators(
    hello: *const z_loaned_hello_t,
) -> *const z_loaned_string_array_t {
    match hello_state(hello) {
        Some(state) => &state.locators_loan as *const z_loaned_string_array_t,
        None => core::ptr::null(),
    }
}

/// The peer's advertised locators as an OWNED copy (pico `z_hello_locators`).
///
/// Distinct from [`zp_hello_locators`], which borrows: upstream ships both, and
/// the owned form is what a caller keeps after the hello goes away.
///
/// # Safety
/// `hello` must be a live loaned hello; `out` must point to writable storage.
#[no_mangle]
pub unsafe extern "C" fn z_hello_locators(
    hello: *const z_loaned_hello_t,
    out: *mut z_owned_string_array_t,
) {
    if out.is_null() {
        return;
    }
    let items = hello_state(hello).map_or_else(StringArrayState::empty, |s| s.locators().copied());
    *out = z_owned_string_array_t::or_null(items);
}

/// Keep a copy of the loaned hello at `src` and write its handle at `dst`, as
/// [`crate::abi::element_copy_into`] reads a type's copy: the empty hello for an empty one, as
/// zenoh-pico copies a hello of no locators to one (`vendor/zenoh-pico/src/protocol/core.c` @
/// `*dst = _z_hello_null();`, its vector copy answering `_Z_RES_OK` at a capacity of 0,
/// `src/collections/vec.c` @ `if (src->_capacity == 0) {`), and `_Z_ERR_SYSTEM_OUT_OF_MEMORY`
/// with `dst` left null when [`keep`] has no room for it.
///
/// # Safety
/// `dst` is a nulled owned hello; `src` a loaned hello, not null.
pub(crate) unsafe fn keep_hello(
    dst: *mut u8,
    src: *const c_void,
    _into: crate::bytes::LayIn<'_>,
) -> ZResult {
    let Some(state) = hello_state(src.cast()) else {
        return crate::result::Z_OK;
    };
    match keep(state) {
        Some(kept) => {
            dst.cast::<*mut c_void>().write(kept);
            crate::result::Z_OK
        }
        None => crate::result::Z_ERR_SYSTEM_OUT_OF_MEMORY,
    }
}

/// A hello a program keeps (`z_hello_clone`): the hello, the array it lends its locators in, and
/// the locators' views and text, in one object of the build's size, in a slot of the process pool
/// of kept hellos (`HELD_HELLOS`). The slot never moves, so the hello's loan of the array and the
/// array's views of the text stay where they point. It holds as many locators as a scouting
/// window keeps of one Hello, `SCOUT_HELLO_LOCATORS`, of at most `MAX_LOCATOR_LEN` bytes each
/// taken together, as the window keeps them.
///
/// `repr(C)` with the hello first, so the handle is the hello's address as well as this object's.
///
/// The hello and the array are the forms that own nothing, over the object's own text, so letting
/// go of a kept hello is giving its slot back, with no drop to run: zenoh-pico's `_z_hello_clear`
/// frees only what its hello owns, and this one owns nothing apart from its slot.
#[repr(C)]
pub(crate) struct KeptHello {
    hello: HelloState,
    array: StringArrayState,
    views: [z_loaned_string_t; caps::SCOUT_HELLO_LOCATORS],
    text: KeptHelloText,
}

/// The locator text a kept hello holds: `SCOUT_HELLO_LOCATORS` locators of the build's
/// `MAX_LOCATOR_LEN` bytes each, as many as a delivery lends.
type KeptHelloText = [u8; caps::SCOUT_HELLO_LOCATORS * caps::MAX_LOCATOR_LEN];

/// The bytes of [`KeptHelloText`].
const KEPT_HELLO_TEXT: usize = core::mem::size_of::<KeptHelloText>();

impl KeptHello {
    /// Write a kept copy of `hello`, whose `count` locators fit, at `at`.
    ///
    /// # Safety
    /// `at` is a place for a `KeptHello` that holds none and never moves while it lives, and
    /// `count` locators of `hello`'s array, their bytes together, fit what one holds.
    unsafe fn write_at(at: *mut KeptHello, hello: &HelloState, count: usize) {
        let source = hello.locators();
        let text = core::ptr::addr_of_mut!((*at).text).cast::<u8>();
        let views = core::ptr::addr_of_mut!((*at).views).cast::<z_loaned_string_t>();
        let mut used = 0;
        // Over the hello's own count, not the build's bound: a loop over the bound is unrolled
        // once per locator the build holds.
        for k in 0..count {
            let bytes = locator_bytes(source, k);
            let start = text.add(used);
            core::ptr::copy_nonoverlapping(bytes.as_ptr(), start, bytes.len());
            views.add(k).write(z_loaned_string_t {
                _start: start,
                _len: bytes.len(),
            });
            // The locators fit the text together (the contract above), so no sum saturates.
            used = used.saturating_add(bytes.len());
        }
        // No view past the count is read (the array lends the first `count`); each is left the
        // empty string, all zero bits, in one write.
        views
            .add(count)
            .write_bytes(0, caps::SCOUT_HELLO_LOCATORS.saturating_sub(count));
        text.add(used)
            .write_bytes(0, KEPT_HELLO_TEXT.saturating_sub(used));
        let array = core::ptr::addr_of_mut!((*at).array);
        array.write(StringArrayState::lent(core::slice::from_raw_parts(
            views, count,
        )));
        core::ptr::addr_of_mut!((*at).hello).write(HelloState::lent(
            hello.zid,
            hello.whatami,
            &*array,
        ));
    }
}

/// The bytes of the `k`th locator of `source`, none past its count: the one body every reader of
/// a hello's locators for a kept copy calls, out of line, so each of their loops holds a call and
/// not both kinds of the array's view.
#[inline(never)]
fn locator_bytes(source: &StringArrayState, k: usize) -> &[u8] {
    let Some(view) = source.view(k) else {
        return &[];
    };
    // SAFETY: an entry's view reads its own bytes, and a lent view a string its lender keeps for
    // as long as it lends the array (`StringArrayState::lent`).
    unsafe { crate::abi::view_bytes(view._start, view._len) }.unwrap_or(&[])
}

/// A kept copy of `hello` in a slot of the pool of kept hellos, as the handle an owned hello
/// holds; `None` when the pool has no free slot or the hello's locators do not fit one.
fn keep(hello: &HelloState) -> Option<*mut c_void> {
    let source = hello.locators();
    let count = source.len();
    if count > caps::SCOUT_HELLO_LOCATORS {
        return None;
    }
    let text: usize = (0..count).map(|k| locator_bytes(source, k).len()).sum();
    if text > KEPT_HELLO_TEXT {
        return None;
    }
    let slot = crate::object_slot::Slot::<KeptHello>::take(crate::object_slot::Kind::Hello)?;
    // SAFETY: `write_at` writes every field at the slot's place, which never moves, and the
    // locators fit, as checked above.
    let kept = unsafe { slot.fill_in_place(|at| KeptHello::write_at(at, hello, count)) };
    Some(kept.cast::<c_void>())
}

/// Let go of a kept hello made by [`keep`].
///
/// # Safety
/// `handle` is a live handle [`keep`] made, not used again.
pub(crate) unsafe fn drop_kept(handle: *mut c_void) {
    crate::object_slot::release(handle.cast::<KeptHello>());
}

// ---------------------------------------------------------------------------
// z_scout
// ---------------------------------------------------------------------------

/// pico `z_what_t`, the bitmask of roles a scout asks for: a C enum, as wide as the target's C ABI
/// makes it (`crate::c_enum`).
pub type z_what_t = crate::c_enum::PicoEnum;

/// pico `z_scout_options_t` (`api/types.h:553-556`), 8 B measured on a host:
/// `{ uint32_t timeout_ms; z_what_t what; }`.
#[repr(C)]
pub struct z_scout_options_t {
    /// Total discovery budget in milliseconds.
    pub timeout_ms: u32,
    /// `z_what_t` bitmask of roles to scout for.
    pub what: z_what_t,
}

/// The scouting timeout's default as the options' `u32` holds it: the largest it holds for a
/// default past it.
const SCOUTING_TIMEOUT_DEFAULT_MS_U32: u32 = if SCOUTING_TIMEOUT_DEFAULT_MS > u32::MAX as u64 {
    u32::MAX
} else {
    SCOUTING_TIMEOUT_DEFAULT_MS as u32
};

/// The defaults [`z_scout_options_default`] writes: the configuration's scouting timeout and
/// what it scouts for, by default.
const SCOUT_DEFAULTS: crate::option_defaults::Defaults = crate::option_defaults::defaults!(
    z_scout_options_t,
    &[
        crate::option_defaults::preset!(z_scout_options_t, timeout_ms: u32 = SCOUTING_TIMEOUT_DEFAULT_MS_U32),
        crate::option_defaults::preset!(z_scout_options_t, what: z_what_t = SCOUTING_WHAT_DEFAULT as z_what_t),
    ]
);

/// Default scout options (pico `z_scout_options_default`) — the same values
/// pico's config defaults carry, so the options form and the config form agree.
///
/// # Safety
/// `options` must point to writable storage.
#[no_mangle]
pub unsafe extern "C" fn z_scout_options_default(options: *mut z_scout_options_t) {
    // SAFETY: the caller's.
    unsafe { crate::option_defaults::write_defaults(options.cast(), SCOUT_DEFAULTS) };
}

/// What a scout reads from a pico config: each key's value, or pico's default for it.
/// `z_scout` with NULL options and `z_open`'s lookup read the same four keys
/// (`vendor/zenoh-pico/src/net/session.c` @ `static z_result_t _z_locators_by_scout(`), so
/// they read them here, once.
struct ScoutConfig<'a> {
    what: u8,
    budget_ms: u64,
    locator: &'a str,
    /// The id the config states for the session, read as `z_open` reads it
    /// (`crate::session::stated_zid`), or `None` when it states none.
    zid: Option<SessionZid>,
}

impl<'a> ScoutConfig<'a> {
    /// The config's scouting keys, or `Z_EINVAL` when it states an id `z_open` refuses or a number
    /// that is none ([`config_number`]): a caller that named an identity and scouted as another,
    /// or a budget and scouted for another, would not know it. pico reads whatever its fixed
    /// indexes land on for an id (`vendor/zenoh-pico/src/api/api.c` @
    /// `_z_uuid_to_bytes(zid.id, zid_str);`), which is no id the caller named.
    ///
    /// `asked` is the `what` and the budget the program's options name, which the config's two
    /// keys are not read beside, as pico's `z_scout` does not read them
    /// (`vendor/zenoh-pico/src/api/api.c` @ `what = options->what;` and
    /// `timeout = options->timeout_ms;`).
    fn read(cfg: Option<&'a ConfigState>, asked: Option<(u8, u32)>) -> Result<Self, ZResult> {
        let (what, budget_ms) = match asked {
            Some(asked) => asked,
            // The budget is a `u32` because it is one in zenoh-pico's options and its config read is
            // cast to one (`vendor/zenoh-pico/src/api/api.c` @
            // `timeout = (uint32_t)strtoul(opt_as_str, NULL, 10);`).
            None => (
                config_number(
                    cfg,
                    Z_CONFIG_SCOUTING_WHAT_KEY,
                    u32::from(SCOUTING_WHAT_DEFAULT),
                    u32::from(u8::MAX),
                )? as u8,
                config_number(
                    cfg,
                    Z_CONFIG_SCOUTING_TIMEOUT_KEY,
                    SCOUTING_TIMEOUT_DEFAULT_MS_U32,
                    u32::MAX,
                )?,
            ),
        };
        Ok(Self {
            what,
            budget_ms: u64::from(budget_ms),
            locator: config_text(cfg, Z_CONFIG_MULTICAST_LOCATOR_KEY)
                .unwrap_or(MULTICAST_LOCATOR_DEFAULT),
            zid: crate::session::stated_zid(cfg.and_then(|c| c.get(Z_CONFIG_SESSION_ZID_KEY)))?,
        })
    }
}

/// The number `cfg` states for the scout's `key`, `unstated` where it states none, and
/// `Z_EINVAL`, named in the log, for text that is no whole number or is one past `most`.
///
/// The text zenoh-pico's `strtoul` reads whole is read as it reads it. Text it stops inside
/// (`250ms`, `3x`) or a number its cast wraps is no value its header takes, an integer in
/// milliseconds and a mask of the three roles
/// (`vendor/zenoh-pico/include/zenoh-pico/config.h.in` @
/// `#define Z_CONFIG_SCOUTING_TIMEOUT_KEY 0x47`), and is refused here: the cell
/// `z_scout 0 scene-unreadable-number` and the cell `z_open 0 scene-unreadable-number`.
#[inline(never)]
fn config_number(
    cfg: Option<&ConfigState>,
    key: u8,
    unstated: u32,
    most: u32,
) -> Result<u32, ZResult> {
    let Some(text) = config_text(cfg, key) else {
        return Ok(unstated);
    };
    read_c_u32(text).filter(|n| *n <= most).ok_or_else(|| {
        let name = if key == Z_CONFIG_SCOUTING_WHAT_KEY {
            "Z_CONFIG_SCOUTING_WHAT_KEY"
        } else {
            "Z_CONFIG_SCOUTING_TIMEOUT_KEY"
        };
        let shown = text.as_bytes().escape_ascii();
        wz_session_core::diag_warn!("scout: {name} is refused, it states no number: {shown}");
        crate::result::Z_EINVAL
    })
}

/// The text `cfg` states for the scout's `key`, ASCII whitespace taken off as the config's other
/// readers take it (a reader of C text has no use for Unicode's, whose table a trim of it links),
/// or `None` when it states none. Out of line: the scout's three keys are read through it, where a
/// lookup and a trim inlined at each was a copy of both for each.
#[inline(never)]
fn config_text(cfg: Option<&ConfigState>, key: u8) -> Option<&str> {
    cfg?.get(key).map(str::trim_ascii)
}

/// The sockets a session's lookup asks by: a socket for each interface, as the window's, where
/// the build scouts by them (`scout`), and one datagram socket of the stack the links run on
/// otherwise (`scout-mcu`), as zenoh-pico's open scouts where it has no interface iterator.
#[cfg(feature = "scout")]
type LookupSockets = wz_capi_coop::scout::LookMembers<crate::coop_host::Multicast>;
/// See the twin with `scout`.
#[cfg(not(feature = "scout"))]
type LookupSockets = wz_capi_coop::scout_datagram::LookSocket<crate::coop_host::Datagram>;

/// The calls of the sockets a session's lookup asks by ([`LookupSockets`]).
pub(crate) const LOOKUP: wz_capi_coop::look_up::LookupPort =
    wz_capi_coop::look_up::LookupPort::of::<LookupSockets>();

/// The place a session's lookup holds its sockets and its record in, which a region of the build
/// has room for (`crate::session_places::engine_places`).
#[cfg(any(wz_preset_regions, test))]
pub(crate) const LOOKUP_PLACE: core::alloc::Layout =
    wz_capi_coop::look_up::lookup_place_of::<LookupSockets>();

/// The address and the interface a scout's `locator` names, read by the one reader of a `udp/`
/// endpoint under the build's `endpoint-pair-rule`, as the session's links and groups are read
/// (`wz_session_core::group_locator::read_udp_endpoint`), or `None` for one the reader refuses,
/// the refusal named in the log. A refused locator is a scout that finds nobody, as zenoh-pico's scout that cannot open a link on its
/// locator sends nothing and returns no Hello (`vendor/zenoh-pico/src/session/scout.c` @
/// `if (_z_scout_init(&scout, locator) != _Z_RES_OK) {`): its callers answer what zenoh-pico's
/// answer for no Hello, never a code of their own.
fn scouting_locator(locator: &str) -> Option<UdpEndpoint<'_>> {
    read_udp_endpoint(locator, PairRule::OF_THE_BUILD)
        .map_err(|refused| {
            // Its cause in a word, so the log takes no `Debug` form of it.
            let why = refused.as_str();
            let shown = wz_session_core::endpoint::ShownEndpoint(locator);
            wz_session_core::diag_warn!("scout: the locator {shown} is refused: {why}");
        })
        .ok()
}

/// The address a scout asks, as its ask names it.
fn scouted_address(locator: &UdpEndpoint<'_>) -> (core::net::IpAddr, u16) {
    (locator.address.ip(), locator.address.port())
}

/// The lookup a `z_open` whose config names no locator runs as the first dial of its walk:
/// pico's `_z_locators_by_scout`, which scouts with the config's `what`, group and budget in one
/// window, stops at the first Hello, and dials that node's locators
/// (`vendor/zenoh-pico/src/net/session.c` @
/// `ret = _z_locators_by_scout(config, zid, &connect_locators);`), each Scout naming the session's
/// zid and leaving by the interface the group's `#iface=` names, or by every interface. Under `policy`'s `lookup-after-loss` it looks again each time the walk starts again after
/// a loss, as pico's reopen runs the whole open again (`vendor/zenoh-pico/src/net/session.c` @
/// `z_result_t ret = _z_open(&zs, &s->_config, &s->_local_zid);`). A group this crate cannot
/// scout on finds nobody, and the open answers `_Z_ERR_SCOUT_NO_RESULTS` at once, as zenoh-pico's
/// open answers a lookup that returned no Hello (`vendor/zenoh-pico/src/net/session.c` @
/// `ret = _Z_ERR_SCOUT_NO_RESULTS;`).
pub(crate) fn look_ask(
    cfg: &ConfigState,
    policy: &SessionPolicy,
) -> Result<wz_capi_coop::look_up::LookAsk, ZResult> {
    let read = ScoutConfig::read(Some(cfg), None)?;
    let locator = scouting_locator(read.locator).ok_or(crate::result::Z_ERR_SCOUT_NO_RESULTS)?;
    // A test that stands up a scouting group of its own looks there.
    #[cfg(test)]
    let port = crate::scout_world::lookup().unwrap_or(LOOKUP);
    #[cfg(not(test))]
    let port = LOOKUP;
    Ok(wz_capi_coop::look_up::LookAsk {
        port,
        scout: ScoutAsk::under(
            scouted_address(&locator),
            read.what,
            None,
            read.budget_ms,
            policy,
        ),
        sockets: wz_capi_coop::look_up::LookSockets {
            interface: locator.iface().map(alloc::string::String::from),
            ttl: None,
            loopback: policy.multicast_loopback(),
        },
        names_session: true,
        asks_again: false,
        after_loss: policy.lookup_after_loss(),
        // A pico session's open states no runtime limit of its own: it opens under the build's.
        dials: wz_capi_coop::look_up::LookAsk::dials_under(
            &wz_session_core::limits::RuntimeLimits::defaults(),
        ),
    })
}

/// Active multicast scouting (pico `z_scout`).
///
/// BLOCKS for the resolved budget, invoking `callback` once per Hello decoded,
/// then runs the closure's `drop` on its context and consumes both the config
/// and the closure — upstream's ownership contract verbatim
/// (`src/api/api.c:773-830`).
///
/// Resolution order for `what` / `timeout_ms` follows upstream: the `options`
/// struct when non-NULL, else the config keys, else pico's documented defaults.
/// The group comes from `Z_CONFIG_MULTICAST_LOCATOR_KEY` either way — upstream
/// gives it no options field.
///
/// The Scout names the id `Z_CONFIG_SESSION_ZID_KEY` states, and no asker when
/// it states none, as upstream's starts from `_z_id_empty()`; an id `z_open`
/// would refuse is refused here with the same `Z_EINVAL`, and so is a config key read for the
/// `what` or the `timeout_ms` whose text is no number (`config_number`).
///
/// The window's table of Hellos, which it reads each datagram into, lies in
/// this call's frame (`WindowFrame`), where zenoh-pico keeps its Hellos on the
/// heap: nothing of the scout outlives the call, and a scout asked on another
/// thread or from inside this one's callback runs a window of its own.
///
/// # Safety
/// `config` and `callback` must be live moved values; both are consumed.
#[no_mangle]
pub unsafe extern "C" fn z_scout(
    config: *mut crate::abi::z_moved_config_t,
    callback: *mut z_moved_closure_hello_t,
    options: *const z_scout_options_t,
) -> ZResult {
    let mut frame = WindowFrame([core::mem::MaybeUninit::uninit(); window::storage::BYTES]);
    // SAFETY: the caller's; the frame outlives the call it is lent for.
    unsafe { scout_lent(config, callback, options, Some(Lent::over(&mut frame.0))) }
}

/// The storage `z_scout` lends its window for the call, in its own frame: the library keeps no
/// table of its own and takes nothing from a heap, and a program that lends memory of its own
/// scouts through `zext_scout_in`.
#[repr(C, align(16))]
struct WindowFrame([core::mem::MaybeUninit<u8>; window::storage::BYTES]);

const _: () = assert!(core::mem::align_of::<WindowFrame>() == window::storage::ALIGN);

/// The bytes `zext_scout_in` takes for a scout of `config`, in `out`: its window's table of
/// Hellos, which it reads each datagram into, the build's `SCOUT_RECORD_BYTES` and the table's
/// marks. `Z_OK`;
/// `Z_ERR_NULL` for a null `out` or `config`; the open's code for a config whose policies or
/// limits the build refuses, resolved as `z_open` resolves them, as the scout refuses it. `out`
/// is 0 on each error. The config is read, not consumed.
///
/// # Safety
/// `config` is null or a live loaned config; `out` is null or writable.
#[cfg(feature = "scout-storage")]
#[no_mangle]
pub unsafe extern "C" fn zext_scout_storage_size(
    config: *const crate::abi::z_loaned_config_t,
    out: *mut usize,
) -> ZResult {
    crate::ffi::guarded(|| {
        if out.is_null() {
            return crate::result::Z_ERR_NULL;
        }
        // SAFETY: the caller's: `out` is writable and `config` null or live.
        unsafe {
            out.write(0);
            let Some(cfg) =
                crate::abi::handle_ref::<crate::abi::z_loaned_config_t, ConfigState>(config)
            else {
                return crate::result::Z_ERR_NULL;
            };
            match crate::session::resolve_snapshots(&cfg.policies) {
                Ok(_) => {
                    out.write(window::storage::BYTES);
                    crate::result::Z_OK
                }
                Err(code) => code,
            }
        }
    })
}

/// `z_scout` with its window laid in `len` bytes at `storage` that the program lends for the
/// call, in place of `z_scout`'s own frame: when it returns, nothing of the scout is held and the
/// storage is the program's again. It answers as `z_scout` does, and `Z_ERR_NULL` for a null
/// `storage`, `Z_EINVAL` for storage not aligned to 16 and `_Z_ERR_SYSTEM_OUT_OF_MEMORY` for a
/// `len` under what `zext_scout_storage_size` answers for the config, each before anything is
/// sent or written at `storage`; the config and the closure are consumed on every answer, as
/// `z_scout` consumes them.
///
/// # Safety
/// As `z_scout`'s; `storage` is null or `len` writable bytes nothing else reaches during the call.
#[cfg(feature = "scout-storage")]
#[no_mangle]
pub unsafe extern "C" fn zext_scout_in(
    config: *mut crate::abi::z_moved_config_t,
    callback: *mut z_moved_closure_hello_t,
    options: *const z_scout_options_t,
    storage: *mut c_void,
    len: usize,
) -> ZResult {
    // SAFETY: the caller's.
    unsafe { scout_lent(config, callback, options, Lent::new(storage, len)) }
}

/// The body of `z_scout` and `zext_scout_in`: the scout over the window laid in `storage`,
/// `config` and `callback` consumed on every answer.
///
/// # Safety
/// `config` and `callback` are null or live moved values; `options` is null or live.
unsafe fn scout_lent(
    config: *mut crate::abi::z_moved_config_t,
    callback: *mut z_moved_closure_hello_t,
    options: *const z_scout_options_t,
    storage: Option<Lent<'_>>,
) -> ZResult {
    if config.is_null() || callback.is_null() {
        crate::z_config_drop(config);
        z_closure_hello_drop(callback);
        return crate::result::Z_ERR_NULL;
    }
    // Take the closure APART first, exactly as upstream does: the context is
    // lifted out and the slot nulled, so the `drop` this function runs at the
    // end cannot also be run by a later `z_closure_hello_drop` on the same
    // storage.
    let closure = HelloCall {
        call: (*callback)._this.call,
        context: (*callback)._this.context,
    };
    let user_drop = (*callback)._this.drop;
    (*callback)._this = z_owned_closure_hello_t::null_value();

    // Consume the config: read what we need, then release the handle. Done
    // before the scout runs so an early return cannot leak it.
    let config_handle = (*config)._this.handle;
    (*config)._this = crate::abi::z_owned_config_t::null_value();
    let cfg = crate::object_slot::Placed::from_raw(config_handle as *mut ConfigState);
    let scouted = scout_for(cfg.as_deref(), options, storage, &closure);
    drop(cfg);

    // The closure's `drop` runs exactly once, AFTER the last callback, and on every refusal too
    // — the signal `z_scout.c` uses to print its "found nothing" / "dropping" line, so emitting
    // it early would reorder that program's own output.
    if let Some(drop_fn) = user_drop {
        drop_fn(closure.context);
    }
    // What the scout told the library's log is handed on as it returns, on the caller's thread.
    wz_session_core::diag::flush();
    scouted
}

/// The scout `z_scout` asks of `cfg` and `options` over the window laid in `storage`, each Hello
/// handed to `closure`: `Z_OK`, or the code of a config the scout refuses, `Z_ERR_NULL` for no
/// storage, `Z_EINVAL` for storage not aligned to 16 and `_Z_ERR_SYSTEM_OUT_OF_MEMORY` for less
/// than the window takes under the config's limits, nothing written there. The caller lets go of
/// the config and the closure after it, whatever it answers.
///
/// # Safety
/// `options` is null or a live `z_scout_options_t` the program handed `z_scout`; `closure` is the
/// program's live one.
unsafe fn scout_for(
    cfg: Option<&ConfigState>,
    options: *const z_scout_options_t,
    storage: Option<Lent<'_>>,
    closure: &HelloCall,
) -> ZResult {
    // Widened first: `what` is one byte on a bare Arm core and a word elsewhere.
    let asked = options
        .as_ref()
        .map(|o| (i64::from(o.what) as u8, o.timeout_ms));
    let ScoutConfig {
        what,
        budget_ms,
        locator,
        zid,
    } = match ScoutConfig::read(cfg, asked) {
        Ok(read) => read,
        Err(code) => return code,
    };
    // The scout's two snapshots, resolved as `z_open` resolves them from its config: a scout
    // handed no config reads pico's defaults, the empty config, and one whose policies or limits
    // the build refuses is refused with the open's code.
    let unstated = PolicyStatements::none();
    let policy = match crate::session::resolve_snapshots(cfg.map_or(&unstated, |cfg| &cfg.policies))
    {
        Ok((policy, _)) => policy,
        Err(code) => return code,
    };
    let Some(storage) = storage else {
        return crate::result::Z_ERR_NULL;
    };
    match storage.fits(window::storage::ALIGN, window::storage::BYTES) {
        Ok(()) => {}
        Err(Unfit::Misaligned) => return crate::result::Z_EINVAL,
        Err(Unfit::Short) => return crate::result::Z_ERR_SYSTEM_OUT_OF_MEMORY,
    }
    // zenoh-pico's `z_scout` answers `Z_OK` whatever its scout found, a scout whose locator opens
    // no link included (`vendor/zenoh-pico/src/api/api.c` @ `return _Z_RES_OK;`), and returns at
    // once, its window never opened.
    let Some(scouting) = scouting_locator(locator) else {
        return crate::result::Z_OK;
    };
    let ask = ScoutAsk::under(scouted_address(&scouting), what, zid, budget_ms, &policy);
    let leaving = window::leaving(scouting.iface(), &policy);
    let Some(bytes) = window::storage::lay(storage) else {
        return crate::result::Z_ERR_SYSTEM_OUT_OF_MEMORY;
    };
    let Some(mut table) = HelloTable::over(bytes) else {
        return crate::result::Z_ERR_SYSTEM_OUT_OF_MEMORY;
    };
    // The window runs on the clock of the time base the config names, which `cfg` holds and the
    // caller keeps for this call, or on the system's.
    match (wz_capi_coop::session_time::TimedLinks {
        time_base: window::time_base(cfg),
        host: crate::coop_host::clock(),
        links: window::Window {
            ask,
            leaving,
            table: &mut table,
        },
    })
    .within_call()
    {
        Ok(()) => {}
        Err(never) => match never {},
    }
    // SAFETY: the caller's.
    unsafe { deliver(&table, closure) };
    crate::result::Z_OK
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::string_array::{z_string_array_get, z_string_array_len};
    use wz_session_core::ext_admit::ScoutingExtRule;
    use wz_session_core::scouting_host::hello_table::{HelloTable, MARKS_BYTES};
    use wz_session_core::scouting_host::window::HelloRecord;

    /// The whatami map is an INDEXED BITMASK, not an ordinal list: index 3 is
    /// "Router|Peer", not a third role. Transcribing it as a role list is the
    /// mistake this pins against, and it would be invisible for the two
    /// single-bit values a test that only checked Router and Peer would use.
    #[test]
    fn whatami_renders_the_bitmask_combinations() {
        let render = |w: u32| -> String {
            let mut out = z_view_string_t {
                _start: core::ptr::null(),
                _len: 0,
                _pad: [0usize; 2],
            };
            let res = unsafe { z_whatami_to_view_string(w, &mut out) };
            let text = unsafe {
                core::str::from_utf8(core::slice::from_raw_parts(out._start, out._len)).unwrap()
            };
            format!("{res}:{text}")
        };
        assert_eq!(render(1), "0:Router");
        assert_eq!(render(2), "0:Peer");
        assert_eq!(render(3), "0:Router|Peer");
        assert_eq!(render(4), "0:Client");
        assert_eq!(render(7), "0:Router|Peer|Client");
        // Upstream returns an ERROR for 0 and for out-of-range, and still
        // writes "Other" — both halves, or a caller that ignores the result
        // reads uninitialised stack.
        assert!(render(0).starts_with("-8:Other") || render(0).ends_with(":Other"));
        assert!(render(99).ends_with(":Other"));
        // zenoh-pico indexes the map by the value's low byte
        // (`vendor/zenoh-pico/src/api/api.c` @ `uint8_t idx = (uint8_t)whatami;`): a
        // value past it renders as that byte does.
        assert_eq!(render(0x101), "0:Router");
        assert_eq!(render(0x107), "0:Router|Peer|Client");
        assert!(render(0x100).ends_with(":Other"));
        assert!(
            !render(0x100).starts_with("0:"),
            "a low byte of 0 is an error"
        );
    }

    /// A scout takes its interface by the build's `endpoint-pair-rule`, `tout` and `join` read
    /// beside it and joining nothing, a key after it never refusing the locator, and any
    /// `udp/` address, a unicast one as zenoh-pico's scout dials it
    /// (`vendor/zenoh-pico/src/session/scout.c` @ `_z_endpoint_from_string`). Turned red by a
    /// scout that refuses one of zenoh-pico's keys, takes a repeated key's other value, or refuses
    /// a unicast address.
    #[test]
    fn a_scout_takes_its_interface_by_the_builds_rule() {
        use wz_session_core::locator_grammar::RepeatedKey;
        let iface = |locator| scouting_locator(locator).map(|read| read.iface());
        assert_eq!(
            iface("udp/224.0.0.224:7446#iface=lo;tout=100;join=224.0.0.225"),
            Some(Some("lo"))
        );
        assert_eq!(iface("udp/224.0.0.224:7446#tout=100"), Some(None));
        assert_eq!(iface("udp/224.0.0.224:7446#iface="), Some(None));
        assert_eq!(
            iface("udp/224.0.0.224:7446#iface=lo;ttl=1"),
            Some(Some("lo"))
        );
        assert_eq!(iface("udp/192.0.2.9:7446#iface=lo"), Some(Some("lo")));
        let repeated = match PairRule::OF_THE_BUILD.repeated {
            RepeatedKey::First => "eth0",
            RepeatedKey::Last => "lo",
        };
        assert_eq!(
            iface("udp/224.0.0.224:7446#iface=eth0;iface=lo"),
            Some(Some(repeated))
        );
        assert_eq!(iface("tcp/224.0.0.224:7446"), None);
    }

    /// A scout reads its locator as a session reads the group it joins: zenoh-pico's scout reads
    /// its locator by the reader its group link reads one by (`vendor/zenoh-pico/src/session/scout.c`
    /// @ `_Z_RETURN_IF_ERR(_z_endpoint_from_string(&endpoint, locator));`), and the group reader
    /// is held to that reader on the same texts (`wz-integration-tests`,
    /// `layer3_udp_endpoint_keys`). Turned red by a scout that refuses a locator the group reader
    /// takes, takes one it refuses, or names another group or interface.
    #[test]
    fn a_scout_reads_its_locator_as_a_group_is_read() {
        use wz_session_core::group_locator::parse_group_locator;
        let texts = [
            "udp/224.0.0.224:7446",
            "udp/224.0.0.224:7446#",
            "udp/224.0.0.224:7446#iface=lo",
            "udp/224.0.0.224:7446#iface=eth0;iface=lo",
            "udp/224.0.0.224:7446#iface=lo;join=224.0.0.1|224.0.0.2",
            "udp/224.0.0.224:7446#tout=100;iface=lo",
            "udp/224.0.0.224:7446#other=1;iface=lo",
            "udp/224.0.0.224:7446#iface=lo;other=1",
            "udp/224.0.0.224:7446#iface=lo;bare",
            "udp/224.0.0.224:7446#iface=lo;bare;join=224.0.0.1",
            "udp/224.0.0.224:7446#;iface=lo",
            "udp/224.0.0.224:7446?rel=1#iface=lo",
            "udp/224.0.0.224:7446?bare#iface=lo",
            "udp/[ff02::1]:7446#iface=lo",
            "tcp/224.0.0.224:7446",
        ];
        for text in texts {
            let scout = scouting_locator(text)
                .map(|read| (scouted_address(&read), read.iface().map(String::from)));
            let group = parse_group_locator(text, PairRule::OF_THE_BUILD)
                .ok()
                .map(|group| {
                    let udp = group.udp().expect("a udp text reads as a udp group");
                    (
                        (udp.group().ip(), udp.group().port()),
                        udp.iface().map(String::from),
                    )
                });
            assert_eq!(scout, group, "{text}: the scout's reading, the group's");
        }
    }

    /// An open's lookup on a group it cannot scout on finds nobody, and the open answers
    /// zenoh-pico's `_Z_ERR_SCOUT_NO_RESULTS`, which zenoh-pico's open answers when its scout
    /// opened no link and returned no Hello (`vendor/zenoh-pico/src/net/session.c` @
    /// `ret = _Z_ERR_SCOUT_NO_RESULTS;`), and which its reopen takes as one to try again. Turned
    /// red by a lookup that answers a code zenoh-pico's open never does for it, as `Z_EINVAL`.
    #[test]
    fn a_lookup_on_a_group_it_cannot_scout_on_finds_nobody() {
        for locator in ["tcp/224.0.0.224:7446", "udp/224.0.0.224"] {
            let mut cfg = ConfigState::default();
            cfg.insert(Z_CONFIG_MULTICAST_LOCATOR_KEY, locator);
            assert_eq!(
                look_ask(&cfg, &SessionPolicy::defaults()).err(),
                Some(crate::result::Z_ERR_SCOUT_NO_RESULTS),
                "{locator}"
            );
        }
        let cfg = ConfigState::default();
        assert!(
            look_ask(&cfg, &SessionPolicy::defaults()).is_ok(),
            "the control: the default group is looked up on"
        );
    }

    /// The scout's default is written by its own row through the one writer: the configuration's
    /// timeout and what it scouts for. Turned red by a default door that writes its struct itself
    /// or by another door's row, or a default that parts from the configuration's.
    #[test]
    fn the_scout_default_is_written_by_its_row() {
        // SAFETY: the door fills a struct of its own type.
        let bytes = crate::option_defaults::defaulted(SCOUT_DEFAULTS, |at| unsafe {
            z_scout_options_default(at.cast());
        });
        // SAFETY: `bytes` holds the struct the door wrote, every field written.
        let options = unsafe { bytes.as_ptr().cast::<z_scout_options_t>().read_unaligned() };
        assert_eq!(u64::from(options.timeout_ms), SCOUTING_TIMEOUT_DEFAULT_MS);
        assert_eq!(options.what, z_what_t::from(SCOUTING_WHAT_DEFAULT));
    }

    /// The three C-allocated structs of this plane, pinned against the sizes
    /// MEASURED off the pinned zenoh-pico headers on a 64-bit host (56 / 32 / 24). A C
    /// program stack-allocates each, so a drift here corrupts its frame — and the
    /// linker cannot see it, because a size mismatch is not a symbol mismatch.
    ///
    /// Each is held as the words it is declared in: seven, four and three, which are those
    /// sizes on a 64-bit host. On a 32-bit one pico's hello keeps its 16-byte id and its two
    /// small fields, so it is larger than the seven words the handle model writes into it,
    /// which is the direction that cannot write past a program's storage.
    #[test]
    fn hello_and_string_array_abi() {
        let word = std::mem::size_of::<*mut c_void>();
        assert_eq!(std::mem::size_of::<z_owned_hello_t>(), 7 * word);
        assert_eq!(std::mem::size_of::<z_owned_string_array_t>(), 4 * word);
        assert_eq!(std::mem::size_of::<z_owned_closure_hello_t>(), 3 * word);
        assert_eq!(std::mem::size_of::<z_scout_options_t>(), 8);
        // Every loan in this crate is an offset-0 identity cast, which is only
        // sound while the loaned form has the owned form's layout.
        assert_eq!(
            std::mem::size_of::<z_loaned_hello_t>(),
            std::mem::size_of::<z_owned_hello_t>()
        );
        assert_eq!(
            std::mem::size_of::<z_loaned_string_array_t>(),
            std::mem::size_of::<z_owned_string_array_t>()
        );
    }

    /// A scout reads the id its config states as `z_open` reads it, a UUID in the order written,
    /// asks as nobody when it states none, and refuses what the open refuses: text pico's reader
    /// was not written for (hex without the dashes among it) and the id of sixteen zero bytes.
    #[test]
    fn a_scout_reads_the_stated_id_as_the_open_does() {
        let stated = |text: Option<&str>| {
            let mut cfg = ConfigState::default();
            if let Some(text) = text {
                cfg.insert(Z_CONFIG_SESSION_ZID_KEY, text);
            }
            ScoutConfig::read(Some(&cfg), None).map(|read| read.zid)
        };
        assert_eq!(stated(None), Ok(None), "no id stated: no asker");
        assert_eq!(ScoutConfig::read(None, None).map(|read| read.zid), Ok(None));
        assert_eq!(
            stated(Some("01020304-0506-0708-090a-0b0c0d0e0f10")),
            Ok(Some(SessionZid::from([
                1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16
            ])))
        );
        assert_eq!(
            stated(Some("aabbccdd-eeff-0000-0000-000000000000")),
            Ok(Some(SessionZid::from([0xaa, 0xbb, 0xcc, 0xdd, 0xee, 0xff]))),
            "trimmed to the last non-zero byte, as the open's INIT carries it"
        );
        for refused in [
            "",
            "ff000000000000000000000000000001",
            "00000000-0000-0000-0000-000000000000",
        ] {
            assert_eq!(
                stated(Some(refused)),
                Err(crate::result::Z_EINVAL),
                "the stated id `{refused}`"
            );
        }
    }

    /// A scout's config values are read with the ASCII whitespace around them taken off, as the
    /// config's other readers take it, and a non-ASCII space is part of the value, which is then no
    /// number. Turned red by a Unicode trim, or by none.
    #[test]
    fn a_scout_config_value_is_trimmed_of_ascii_whitespace_alone() {
        let read = |key: u8, text: &str| {
            let mut cfg = ConfigState::default();
            cfg.insert(key, text);
            ScoutConfig::read(Some(&cfg), None).map(|read| (read.what, read.budget_ms))
        };
        assert_eq!(
            read(Z_CONFIG_SCOUTING_WHAT_KEY, " \t1\n"),
            Ok((1, SCOUTING_TIMEOUT_DEFAULT_MS))
        );
        assert_eq!(
            read(Z_CONFIG_SCOUTING_TIMEOUT_KEY, " 250 "),
            Ok((SCOUTING_WHAT_DEFAULT, 250))
        );
        assert_eq!(
            read(Z_CONFIG_SCOUTING_TIMEOUT_KEY, "\u{a0}250"),
            Err(crate::result::Z_EINVAL),
            "a no-break space is no ASCII whitespace"
        );
    }

    /// The scout's budget is read at the width zenoh-pico's options give it: the most a `u32`
    /// holds is taken, and a number past it, or text that is none, is refused. Turned red by a
    /// budget read at another width, which takes a number past it or refuses one within it, and by
    /// a default taken for text that states another.
    #[test]
    fn a_scout_budget_is_read_at_the_width_of_picos_options() {
        let budget = |text: &str| {
            let mut cfg = ConfigState::default();
            cfg.insert(Z_CONFIG_SCOUTING_TIMEOUT_KEY, text);
            ScoutConfig::read(Some(&cfg), None).map(|read| read.budget_ms)
        };
        assert_eq!(budget("4294967295"), Ok(u64::from(u32::MAX)));
        assert_eq!(budget("0"), Ok(0));
        assert_eq!(budget(""), Ok(0), "as strtoul reads no text");
        for refused in ["4294967296", "250ms", "-1", "ms"] {
            assert_eq!(budget(refused), Err(crate::result::Z_EINVAL), "{refused}");
        }
    }

    /// The scout's `what` is the number its value names when it fits a byte (leading zeros and a
    /// `+` taken), and a number past a byte, or text that is none, is refused. Turned red by a
    /// mask cut to its low byte or left the default, which would scout for a set of roles the
    /// caller did not name.
    #[test]
    fn a_scout_mask_is_its_number_when_it_fits_a_byte() {
        let what = |text: &str| {
            let mut cfg = ConfigState::default();
            cfg.insert(Z_CONFIG_SCOUTING_WHAT_KEY, text);
            ScoutConfig::read(Some(&cfg), None).map(|read| read.what)
        };
        assert_eq!(what("0003"), Ok(3));
        assert_eq!(what("+3"), Ok(3));
        assert_eq!(what("255"), Ok(255));
        assert_eq!(what(""), Ok(0), "as strtol reads no text");
        for refused in ["256", "-1", "3x", "router"] {
            assert_eq!(what(refused), Err(crate::result::Z_EINVAL), "{refused}");
        }
    }

    /// The options a program hands `z_scout` name its roles and its budget, and the config's two
    /// keys are not read beside them: text the config's reading refuses refuses no such scout.
    /// Turned red by a config read whatever the options.
    #[test]
    fn a_scout_of_the_options_reads_neither_number_of_the_config() {
        let mut cfg = ConfigState::default();
        cfg.insert(Z_CONFIG_SCOUTING_TIMEOUT_KEY, "250ms");
        cfg.insert(Z_CONFIG_SCOUTING_WHAT_KEY, "3x");
        assert_eq!(
            ScoutConfig::read(Some(&cfg), Some((1, 70))).map(|read| (read.what, read.budget_ms)),
            Ok((1, 70))
        );
        assert_eq!(
            ScoutConfig::read(Some(&cfg), None).map(|read| read.what),
            Err(crate::result::Z_EINVAL),
            "the control: with no options they are read"
        );
    }

    /// An open whose lookup reads a number that is none is refused before it looks up. Turned red
    /// by a lookup for the default budget.
    #[test]
    fn a_lookup_for_a_budget_that_is_no_number_is_refused() {
        let mut cfg = ConfigState::default();
        cfg.insert(Z_CONFIG_SCOUTING_TIMEOUT_KEY, "250ms");
        assert_eq!(
            look_ask(&cfg, &SessionPolicy::defaults()).err(),
            Some(crate::result::Z_EINVAL)
        );
    }

    /// A scout reads the scouting group's own socket only under the session's
    /// `scout-group-socket` policy: off, zenoh-pico's scout, its ask names no group socket; a
    /// build carrying the capability turns it on, and one without it refuses on. Turned red by an
    /// ask that reads the build rather than the policy (`ScoutAsk::under`).
    #[test]
    fn a_scout_reads_the_group_socket_only_under_its_policy() {
        use wz_session_core::policy::ScoutGroupSocket;
        let at = (core::net::IpAddr::from([224, 0, 0, 224]), 7446);
        let mut policy = SessionPolicy::defaults();
        policy
            .select_scout_group_socket(ScoutGroupSocket::Off)
            .expect("every build admits scout-group-socket off");
        assert!(
            !ScoutAsk::under(at, 3, None, 100, &policy).on_group,
            "off, as zenoh-pico"
        );
        #[cfg(feature = "scout-group-socket")]
        {
            policy
                .select_scout_group_socket(ScoutGroupSocket::On)
                .expect("a build carrying scout-group-socket admits it on");
            assert!(ScoutAsk::under(at, 3, None, 100, &policy).on_group);
        }
        #[cfg(not(feature = "scout-group-socket"))]
        assert!(
            policy
                .select_scout_group_socket(ScoutGroupSocket::On)
                .is_err(),
            "a build without the capability refuses it on"
        );
    }

    /// A scout reads a datagram it does not take for its verdict only under the session's
    /// `scout-rx-verdicts` policy: off, zenoh-pico's one error, its ask reads none; a build
    /// carrying the capability turns it on, and one without it refuses on. Turned red by an ask
    /// that reads the build rather than the policy (`ScoutAsk::under`).
    #[test]
    fn a_scout_reads_verdicts_only_under_its_policy() {
        use wz_session_core::policy::ScoutRxVerdicts;
        let at = (core::net::IpAddr::from([224, 0, 0, 224]), 7446);
        let mut policy = SessionPolicy::defaults();
        policy
            .select_scout_rx_verdicts(ScoutRxVerdicts::Off)
            .expect("every build admits scout-rx-verdicts off");
        assert!(
            !ScoutAsk::under(at, 3, None, 100, &policy).rx_verdicts,
            "off, as zenoh-pico"
        );
        #[cfg(feature = "scout-rx-verdicts")]
        {
            policy
                .select_scout_rx_verdicts(ScoutRxVerdicts::On)
                .expect("a build carrying scout-rx-verdicts admits it on");
            assert!(ScoutAsk::under(at, 3, None, 100, &policy).rx_verdicts);
        }
        #[cfg(not(feature = "scout-rx-verdicts"))]
        assert!(
            policy
                .select_scout_rx_verdicts(ScoutRxVerdicts::On)
                .is_err(),
            "a build without the capability refuses it on"
        );
    }

    /// A scout reads a Hello past an unknown mandatory extension of its chain only under the
    /// session's `scouting-ext-read-past` policy: off, as zenoh-pico's scouting decode, its ask
    /// refuses such a Hello; a build carrying the capability turns it on, and one without it
    /// refuses on. Turned red by an ask that reads the build rather than the policy (`ScoutAsk::under`).
    #[test]
    fn a_scout_reads_past_a_chain_only_under_its_policy() {
        use wz_session_core::policy::ScoutingExtReadPast;
        let at = (core::net::IpAddr::from([224, 0, 0, 224]), 7446);
        let mut policy = SessionPolicy::defaults();
        policy
            .select_scouting_ext_read_past(ScoutingExtReadPast::Off)
            .expect("every build admits scouting-ext-read-past off");
        assert_eq!(
            ScoutAsk::under(at, 3, None, 100, &policy).chains,
            ScoutingExtRule::Refuse,
            "off, as zenoh-pico"
        );
        #[cfg(feature = "scouting-ext-read-past")]
        {
            policy
                .select_scouting_ext_read_past(ScoutingExtReadPast::On)
                .expect("a build carrying scouting-ext-read-past admits it on");
            assert_eq!(
                ScoutAsk::under(at, 3, None, 100, &policy).chains,
                ScoutingExtRule::ReadPast
            );
        }
        #[cfg(not(feature = "scouting-ext-read-past"))]
        assert!(
            policy
                .select_scouting_ext_read_past(ScoutingExtReadPast::On)
                .is_err(),
            "a build without the capability refuses it on"
        );
    }

    /// A scout judges a Hello's chain by C33's rules only under the session's `ext-body-rules`
    /// policy: off, as zenoh-pico's scouting decode, its ask states zenoh-pico's rules, and the
    /// policy moves nothing else it asks. Turned red by an ask that states the build's rules
    /// (`ChainRules::BUILD`) rather than the policy's (`ScoutAsk::under`).
    #[test]
    fn a_scout_judges_a_hellos_chain_by_the_rules_its_policy_states() {
        use wz_session_core::ext_admit::ChainRules;
        use wz_session_core::policy::ExtBodyRules;
        let at = (core::net::IpAddr::from([224, 0, 0, 224]), 7446);
        let defaults = ScoutAsk::under(at, 3, None, 100, &SessionPolicy::defaults());
        for value in [ExtBodyRules::Off, ExtBodyRules::On] {
            let mut policy = SessionPolicy::defaults();
            // A build without the capability has `on` outside its domain; one that carries it
            // admits both, so a refusal there is a defect and not a value passed over.
            let selected = policy.select_ext_body_rules(value);
            if !cfg!(feature = "ext-body-rules") && selected.is_err() {
                continue;
            }
            selected.expect("a build carrying ext-body-rules admits each value");
            let ask = ScoutAsk::under(at, 3, None, 100, &policy);
            let has_rules = ChainRules::BUILD.adds_body_rules();
            assert_eq!(
                !ask.chain_rules.adds_body_rules(),
                !(value == ExtBodyRules::On && has_rules),
                "under {value:?}"
            );
            assert_eq!(
                (ask.chains, ask.on_group, ask.rx_verdicts),
                (defaults.chains, defaults.on_group, defaults.rx_verdicts),
                "the policy moves the rules alone"
            );
        }
    }

    /// A scout handed no config or no closure answers `Z_ERR_NULL` and lets go of the other, the
    /// config's place given back and the closure's drop run once. Turned red by a refusal that
    /// leaves either with the caller.
    #[test]
    fn a_scout_handed_a_null_lets_go_of_the_other() {
        use core::sync::atomic::{AtomicUsize, Ordering};

        unsafe extern "C" fn count_drop(context: *mut c_void) {
            (*(context as *const AtomicUsize)).fetch_add(1, Ordering::SeqCst);
        }

        let drops = AtomicUsize::new(0);
        let mut closure = z_moved_closure_hello_t {
            _this: z_owned_closure_hello_t {
                context: &drops as *const AtomicUsize as *mut c_void,
                call: None,
                drop: Some(count_drop),
            },
        };
        let mut config = crate::abi::z_moved_config_t {
            _this: crate::abi::z_owned_config_t {
                handle: Box::into_raw(Box::new(ConfigState::default())) as *mut c_void,
                _pad: [core::ptr::null_mut(); 3],
            },
        };
        // SAFETY: each value is null or a live local, which `z_scout` consumes.
        let answered = unsafe {
            (
                z_scout(core::ptr::null_mut(), &mut closure, core::ptr::null()),
                z_scout(&mut config, core::ptr::null_mut(), core::ptr::null()),
            )
        };
        assert_eq!(
            answered,
            (crate::result::Z_ERR_NULL, crate::result::Z_ERR_NULL)
        );
        assert_eq!(drops.load(Ordering::SeqCst), 1, "the drop ran once");
        assert!(closure._this.drop.is_none(), "the closure was taken");
        assert!(config._this.handle.is_null(), "the config was taken");
    }

    /// `z_scout` with a stated id the open refuses answers `Z_EINVAL` before it scouts: the
    /// closure is never called and its drop runs once, as on every other exit.
    #[test]
    fn a_scout_refuses_a_stated_id_the_open_refuses() {
        use core::sync::atomic::{AtomicUsize, Ordering};

        unsafe extern "C" fn count_drop(context: *mut c_void) {
            (*(context as *const AtomicUsize)).fetch_add(1, Ordering::SeqCst);
        }

        let mut cfg = ConfigState::default();
        cfg.insert(
            Z_CONFIG_SESSION_ZID_KEY,
            "00000000-0000-0000-0000-000000000000",
        );
        let mut config = crate::abi::z_moved_config_t {
            _this: crate::abi::z_owned_config_t {
                handle: Box::into_raw(Box::new(cfg)) as *mut c_void,
                _pad: [core::ptr::null_mut(); 3],
            },
        };
        let drops = AtomicUsize::new(0);
        let mut closure = z_moved_closure_hello_t {
            _this: z_owned_closure_hello_t {
                context: &drops as *const AtomicUsize as *mut c_void,
                call: None,
                drop: Some(count_drop),
            },
        };
        // SAFETY: both values are live locals, and `z_scout` consumes them.
        let rc = unsafe { z_scout(&mut config, &mut closure, core::ptr::null()) };
        assert_eq!(rc, crate::result::Z_EINVAL);
        assert_eq!(drops.load(Ordering::SeqCst), 1, "the drop ran once");
        assert!(config._this.handle.is_null(), "the config was consumed");
    }

    /// `z_scout` with a group no UDP window can scout on finds nobody and answers `Z_OK`, as
    /// zenoh-pico's `z_scout` answers whatever its scout found, one whose locator opens no link
    /// included (`vendor/zenoh-pico/src/api/api.c` @ `return _Z_RES_OK;`): the closure is never
    /// called and its drop runs once. Turned red by a code zenoh-pico's `z_scout` never answers, a
    /// refusal that skips the closure's drop, or one that scouts the default group instead.
    #[test]
    fn a_scout_of_a_group_it_cannot_scout_on_finds_nobody() {
        use core::sync::atomic::{AtomicUsize, Ordering};

        struct Seen {
            calls: AtomicUsize,
            drops: AtomicUsize,
        }

        unsafe extern "C" fn count_call(_hello: *mut z_loaned_hello_t, context: *mut c_void) {
            (*(context as *const Seen))
                .calls
                .fetch_add(1, Ordering::SeqCst);
        }

        unsafe extern "C" fn count_drop(context: *mut c_void) {
            (*(context as *const Seen))
                .drops
                .fetch_add(1, Ordering::SeqCst);
        }

        let mut cfg = ConfigState::default();
        cfg.insert(Z_CONFIG_MULTICAST_LOCATOR_KEY, "tcp/224.0.0.224:7446");
        let mut config = crate::abi::z_moved_config_t {
            _this: crate::abi::z_owned_config_t {
                handle: Box::into_raw(Box::new(cfg)) as *mut c_void,
                _pad: [core::ptr::null_mut(); 3],
            },
        };
        let seen = Seen {
            calls: AtomicUsize::new(0),
            drops: AtomicUsize::new(0),
        };
        let mut closure = z_moved_closure_hello_t {
            _this: z_owned_closure_hello_t {
                context: &seen as *const Seen as *mut c_void,
                call: Some(count_call),
                drop: Some(count_drop),
            },
        };
        // SAFETY: both values are live locals, and `z_scout` consumes them.
        let rc = unsafe { z_scout(&mut config, &mut closure, core::ptr::null()) };
        assert_eq!(rc, crate::result::Z_OK);
        assert_eq!(
            seen.calls.load(Ordering::SeqCst),
            0,
            "no Hello was handed over"
        );
        assert_eq!(seen.drops.load(Ordering::SeqCst), 1, "the drop ran once");
        assert!(config._this.handle.is_null(), "the config was consumed");
        assert!(closure._this.drop.is_none(), "the closure was consumed");
    }

    /// `z_scout` with a config whose policies the build refuses answers the open's
    /// `Z_ERR_CONFIG_INVALID_VALUE` before it scouts, and runs the closure's drop once. Only a
    /// build with the policy doors holds a statement to refuse.
    #[cfg(feature = "config-policy")]
    #[test]
    fn a_scout_refuses_a_config_whose_policies_the_open_refuses() {
        use core::sync::atomic::{AtomicUsize, Ordering};

        unsafe extern "C" fn count_drop(context: *mut c_void) {
            (*(context as *const AtomicUsize)).fetch_add(1, Ordering::SeqCst);
        }

        use crate::config_policy::Against;
        let policies = match PolicyStatements::against_the_resolution() {
            Against::Refused(refused) => refused,
            // A build whose every value the resolution admits refuses no statement to a scout.
            Against::Admitted(admitted) => {
                assert!(crate::session::resolve_policy(&admitted).is_ok());
                return;
            }
        };
        let cfg = ConfigState {
            policies,
            ..ConfigState::default()
        };
        let mut config = crate::abi::z_moved_config_t {
            _this: crate::abi::z_owned_config_t {
                handle: Box::into_raw(Box::new(cfg)) as *mut c_void,
                _pad: [core::ptr::null_mut(); 3],
            },
        };
        let drops = AtomicUsize::new(0);
        let mut closure = z_moved_closure_hello_t {
            _this: z_owned_closure_hello_t {
                context: &drops as *const AtomicUsize as *mut c_void,
                call: None,
                drop: Some(count_drop),
            },
        };
        // SAFETY: both values are live locals, and `z_scout` consumes them.
        let rc = unsafe { z_scout(&mut config, &mut closure, core::ptr::null()) };
        assert_eq!(rc, crate::result::Z_ERR_CONFIG_INVALID_VALUE);
        assert_eq!(drops.load(Ordering::SeqCst), 1, "the drop ran once");
        assert!(config._this.handle.is_null(), "the config was consumed");
    }

    /// A hello lends its locator array by POINTER, so the array handle must
    /// survive the call that returns it. A `zp_hello_locators` that built its
    /// return value on the stack would pass a same-statement read and dangle
    /// the moment the caller stored it — this holds the pointer across a
    /// second call before reading through it.
    #[test]
    fn hello_lends_a_locator_array_that_outlives_the_call() {
        let state = OwnedHello::new(
            z_id_t::from_wire(&[0xAB, 0xCD]),
            2,
            1,
            [b"tcp/127.0.0.1:7447".as_slice()].into_iter(),
        )
        .expect("the test's heap");
        let loaned = z_loaned_hello_t {
            handle: (&**state) as *const HelloState as *mut c_void,
            _pad: [core::ptr::null_mut(); 6],
        };
        unsafe {
            let locs = zp_hello_locators(&loaned);
            assert_eq!(z_hello_whatami(&loaned), 2);
            assert_eq!(z_hello_zid(&loaned).id[0], 0xAB);
            assert_eq!(z_string_array_len(locs), 1);
        }
    }
    /// The bytes of each of `locators`, as a hello's copies are made from: read by the tests of a
    /// kept hello, which lies in the process pools.
    fn bytes_of(locators: &[String]) -> impl Iterator<Item = &[u8]> {
        locators.iter().map(String::as_bytes)
    }

    /// The loaned form of the hello `state`, as a scout hands it to the callback.
    fn lent_to_callback(state: &mut HelloState) -> z_loaned_hello_t {
        z_loaned_hello_t {
            handle: (state as *mut HelloState).cast::<c_void>(),
            _pad: [core::ptr::null_mut(); 6],
        }
    }

    /// The locators of a Hello of `count` of them.
    fn locators(count: usize) -> Vec<String> {
        (0..count).map(|k| format!("tcp/10.0.0.{k}:7447")).collect()
    }

    /// Room for the Hellos a test records: three, each of at most one locator past what a delivery
    /// lends, a Hello's head 20 bytes and each locator of [`locators`] at most 20 with its length.
    fn table_bytes() -> Vec<u8> {
        vec![0; MARKS_BYTES + 3 * (20 + 20 * (caps::SCOUT_HELLO_LOCATORS + 1))]
    }

    /// A table over `bytes` that recorded one Hello of `count` locators from a peer whose id is
    /// all `7`s, as the cooperative engine's window records it.
    fn recorded(bytes: &mut [u8], count: usize) -> HelloTable<'_> {
        let mut table = HelloTable::over(bytes).expect("the bytes hold the marks");
        record(&mut table, 7, count);
        assert_eq!(table.len(), 1, "the test's own Hello is recorded");
        table
    }

    /// Record in `table` a Hello of `count` locators from a peer whose id is all `id`s.
    fn record(table: &mut HelloTable<'_>, id: u8, count: usize) {
        let locators = locators(count);
        // [S_MID_HELLO | L][version][cbyte: peer, a zid of 16 bytes][zid][n]([len][locator])*
        let mut bytes = vec![0x02 | 0x20, 0x09, 0x01 | (15 << 4)];
        bytes.extend_from_slice(&[id; 16]);
        bytes.push(locators.len() as u8);
        for locator in &locators {
            bytes.push(locator.len() as u8);
            bytes.extend_from_slice(locator.as_bytes());
        }
        assert!(table.stage(&bytes, false), "the test's own Hello is taken");
        table.commit();
    }

    /// Keeps the id and the count of locators of each hello it is called with in the `Vec` its
    /// context is.
    unsafe extern "C" fn keep_seen(hello: *mut z_loaned_hello_t, context: *mut c_void) {
        let seen = &mut *context.cast::<Vec<(u8, usize)>>();
        let count = z_string_array_len(zp_hello_locators(hello));
        seen.push((z_hello_zid(hello).id[0], count));
    }

    /// A scout hands its closure the Hellos of its window newest first, each with the locators it
    /// carried, and a closure with no callback is handed none. Turned red by a delivery in the
    /// order the Hellos came, one that leaves a Hello out, or one that lends a Hello another's
    /// locators.
    #[test]
    fn a_scout_hands_its_hellos_newest_first() {
        let count = caps::MAX_SCOUT_HELLOS.min(3);
        let most = caps::SCOUT_HELLO_LOCATORS.min(2);
        let mut bytes = table_bytes();
        let mut table = HelloTable::over(&mut bytes).expect("the bytes hold the marks");
        let mut expected = Vec::new();
        for k in 0..count {
            let id = u8::try_from(k + 1).expect("a few Hellos");
            let carried = k.min(most);
            record(&mut table, id, carried);
            expected.insert(0, (id, carried));
        }
        let mut seen: Vec<(u8, usize)> = Vec::new();
        let context = (&mut seen as *mut Vec<(u8, usize)>).cast::<c_void>();
        for call in [None, Some(keep_seen as _)] {
            // SAFETY: the callback reads its context as the list it is.
            unsafe { deliver(&table, &HelloCall { call, context }) };
        }
        assert_eq!(seen, expected);
    }

    /// The locators lent to the callback, as `(start, len)` of each view, and the role it reads.
    ///
    /// # Safety
    /// `state` is a live hello, lent for this call.
    unsafe fn lent_views(state: &mut HelloState) -> (Vec<(*const u8, usize)>, z_whatami_t) {
        let loaned = lent_to_callback(state);
        let locators = zp_hello_locators(&loaned);
        let views = (0..z_string_array_len(locators))
            .map(|k| {
                let view = &*z_string_array_get(locators, k);
                (view._start, view._len)
            })
            .collect();
        assert_eq!(z_hello_zid(&loaned).id[0], 7);
        (views, z_hello_whatami(&loaned))
    }

    /// A recorded Hello is lent from the table's own bytes: each view the callback reads points
    /// into the bytes the Hello arrived in, so a delivery copies no locator, and its role is the
    /// API's. Turned red by a delivery that copies the locators or lends a view short of the
    /// Hello's count.
    #[test]
    fn a_recorded_hello_lends_the_tables_bytes() {
        for count in [
            caps::SCOUT_HELLO_LOCATORS.min(2),
            caps::SCOUT_HELLO_LOCATORS,
        ] {
            let mut bytes = table_bytes();
            let table = recorded(&mut bytes, count);
            let hello = table.first().expect("a recorded Hello");
            let span = hello.bytes().as_ptr_range();
            let wanted = locators(count);
            let mut seen = 0;
            lend_hello(hello, &mut |state: &mut HelloState| {
                // SAFETY: a live hello, lent for this call.
                let (views, whatami) = unsafe { lent_views(state) };
                assert_eq!(views.len(), count, "each of {count} locators is lent");
                for (k, ((start, len), locator)) in views.into_iter().zip(&wanted).enumerate() {
                    assert!(span.contains(&start), "locator {k} is the table's");
                    // SAFETY: the view lends `len` bytes the table keeps.
                    let bytes = unsafe { core::slice::from_raw_parts(start, len) };
                    assert_eq!(bytes, locator.as_bytes());
                }
                assert_eq!(whatami, 2, "a peer reads as the API's peer");
                seen += 1;
            });
            assert_eq!(seen, 1);
        }
    }

    /// A recorded Hello with more locators than a delivery's views lends as many as they hold, in
    /// the order it carried them, and the clone of a delivered hello owns copies that outlive the
    /// table. Turned red by a delivery that drops the Hello or lends past its views.
    #[test]
    fn a_long_recorded_hello_lends_its_first_locators_and_a_clone_outlives_the_table() {
        for count in [
            caps::SCOUT_HELLO_LOCATORS.min(2),
            caps::SCOUT_HELLO_LOCATORS + 1,
        ] {
            let lent = count.min(caps::SCOUT_HELLO_LOCATORS);
            let mut bytes = table_bytes();
            let mut table = recorded(&mut bytes, count);
            let mut cloned = z_owned_hello_t::null_value();
            let mut seen = 0;
            lend_hello(
                table.first().expect("a recorded Hello"),
                &mut |state: &mut HelloState| {
                    let loaned = lent_to_callback(state);
                    // SAFETY: a live hello, lent for this call, and a writable destination.
                    unsafe {
                        assert_eq!(z_string_array_len(zp_hello_locators(&loaned)), lent);
                        assert_eq!(z_hello_clone(&mut cloned, &loaned), crate::result::Z_OK);
                    }
                    seen += 1;
                },
            );
            assert_eq!(seen, 1, "a Hello of {count} locators is delivered");
            table.clear();
            // The bytes the Hello arrived in are written over: the clone reads none of them.
            bytes.fill(0xA5);
            // SAFETY: the clone is a live owned hello, dropped once.
            unsafe { assert_the_clone_holds(&mut cloned, lent) };
        }
    }

    /// `cloned` holds `count` locators, the first of them the first a test Hello carries; it is
    /// dropped.
    ///
    /// # Safety
    /// `cloned` is a live owned hello.
    unsafe fn assert_the_clone_holds(cloned: &mut z_owned_hello_t, count: usize) {
        let locators = zp_hello_locators(z_hello_loan(cloned));
        assert_eq!(z_string_array_len(locators), count, "{count} locators");
        if count > 0 {
            let first = &*z_string_array_get(locators, 0);
            let bytes = core::slice::from_raw_parts(first._start, first._len);
            assert_eq!(bytes, b"tcp/10.0.0.0:7447");
        }
        z_hello_drop(z_hello_move(cloned));
    }

    /// Storage a test lends a window, aligned as the window asks.
    #[repr(C, align(16))]
    #[derive(Clone, Copy)]
    struct Aligned([u8; 16]);

    /// A config of a group nobody answers, scouted for `budget_ms`, moved as a program moves one.
    fn quiet_config(budget_ms: &str) -> crate::abi::z_moved_config_t {
        let mut cfg = ConfigState::default();
        cfg.insert(Z_CONFIG_MULTICAST_LOCATOR_KEY, "udp/239.255.91.79:47481");
        cfg.insert(Z_CONFIG_SCOUTING_TIMEOUT_KEY, budget_ms);
        crate::abi::z_moved_config_t {
            _this: crate::abi::z_owned_config_t {
                handle: Box::into_raw(Box::new(cfg)) as *mut c_void,
                _pad: [core::ptr::null_mut(); 3],
            },
        }
    }

    /// Count a closure's drops in the `AtomicUsize` at `context`.
    unsafe extern "C" fn count_closure_drop(context: *mut c_void) {
        (*(context as *const core::sync::atomic::AtomicUsize))
            .fetch_add(1, core::sync::atomic::Ordering::SeqCst);
    }

    /// A closure with no call whose drop is counted in `drops`, moved as a program moves one.
    fn counted_closure(drops: &core::sync::atomic::AtomicUsize) -> z_moved_closure_hello_t {
        z_moved_closure_hello_t {
            _this: z_owned_closure_hello_t {
                context: core::ptr::from_ref(drops).cast_mut().cast(),
                call: None,
                drop: Some(count_closure_drop),
            },
        }
    }

    /// A window lent no storage, storage off its alignment or a byte short of what it takes is
    /// refused before anything is sent, writes nothing in the storage, and consumes the config and
    /// the closure as every refusal of a scout does. Turned red by a window laid over storage it
    /// was not lent whole, or a refusal that keeps the closure.
    #[test]
    fn a_window_lent_no_short_or_misplaced_storage_is_refused_and_writes_nothing_there() {
        use core::sync::atomic::{AtomicUsize, Ordering};

        let need = window::storage::BYTES;
        let mut held = vec![Aligned([0xA5; 16]); need.div_ceil(16).saturating_add(2)];
        let base = held.as_mut_ptr().cast::<u8>();
        let cases = [
            (core::ptr::null_mut(), need, crate::result::Z_ERR_NULL),
            (base.wrapping_add(1), need, crate::result::Z_EINVAL),
            (
                base,
                need.saturating_sub(1),
                crate::result::Z_ERR_SYSTEM_OUT_OF_MEMORY,
            ),
        ];
        for (at, len, refused) in cases {
            let drops = AtomicUsize::new(0);
            let mut config = quiet_config("50");
            let mut closure = counted_closure(&drops);
            // SAFETY: both values are live locals, and the scout consumes them; the storage is
            // the test's.
            let answered = unsafe {
                let storage = Lent::new(at.cast(), len);
                scout_lent(&mut config, &mut closure, core::ptr::null(), storage)
            };
            assert_eq!(answered, refused, "{len} bytes at {at:?}");
            assert_eq!(
                drops.load(Ordering::SeqCst),
                1,
                "the closure's drop ran once"
            );
            assert!(config._this.handle.is_null(), "the config was consumed");
        }
        assert!(
            held.iter().all(|chunk| chunk.0 == [0xA5; 16]),
            "a refused window writes nothing in its storage"
        );
    }

    /// A window lent exactly the bytes it takes runs to its end and writes nothing outside them.
    /// Over the host's sockets, on a group nobody answers. Turned red by a buffer or a table laid
    /// past what `zext_scout_storage_size` answers.
    #[cfg(feature = "os-host")]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test scouts over the host's interfaces and sockets, which isolation keeps from the interpreter"
    )]
    fn a_window_writes_nothing_outside_the_storage_it_is_lent() {
        use core::sync::atomic::{AtomicUsize, Ordering};

        let need = window::storage::BYTES;
        let mut held = vec![Aligned([0xA5; 16]); need.div_ceil(16).saturating_add(2)];
        let drops = AtomicUsize::new(0);
        let mut config = quiet_config("100");
        let mut closure = counted_closure(&drops);
        // SAFETY: both values are live locals, and the scout consumes them; the storage is the
        // test's, `need` bytes from the second chunk on.
        let answered = unsafe {
            let storage = Lent::new(held.as_mut_ptr().wrapping_add(1).cast(), need);
            scout_lent(&mut config, &mut closure, core::ptr::null(), storage)
        };
        assert_eq!(answered, crate::result::Z_OK);
        assert_eq!(drops.load(Ordering::SeqCst), 1);
        let bytes: Vec<u8> = held.iter().flat_map(|chunk| chunk.0).collect();
        let lent = 16..16usize.saturating_add(need);
        assert!(
            bytes
                .iter()
                .enumerate()
                .all(|(at, byte)| lent.contains(&at) || *byte == 0xA5),
            "nothing is written outside the storage"
        );
    }

    /// A config loaned as a program loans one, over `cfg`, which outlives it.
    #[cfg(feature = "scout-storage")]
    fn loaned(cfg: &ConfigState) -> crate::abi::z_loaned_config_t {
        crate::abi::z_loaned_config_t {
            handle: core::ptr::from_ref(cfg).cast_mut().cast(),
            _pad: [core::ptr::null_mut(); 3],
        }
    }

    /// `zext_scout_storage_size` answers the bytes a window takes, the build's
    /// `SCOUT_RECORD_BYTES` and its table's marks, and `Z_ERR_NULL` with 0 in `out` for no config or a null one, and
    /// for no `out`. Turned red by an answer that is not the window's bytes, or an error that
    /// leaves `out` as it was.
    #[cfg(feature = "scout-storage")]
    #[test]
    fn the_storage_size_is_what_a_window_of_the_configs_limits_takes() {
        let cfg = ConfigState::default();
        let config = loaned(&cfg);
        let mut out = 7usize;
        // SAFETY: the loaned config and `out` are live locals.
        let answered = unsafe { zext_scout_storage_size(&config, &mut out) };
        assert_eq!(answered, crate::result::Z_OK);
        assert_eq!(out, MARKS_BYTES + caps::SCOUT_RECORD_BYTES);
        // SAFETY: as above; a null `out` is refused before anything is read.
        let answered = unsafe { zext_scout_storage_size(&config, core::ptr::null_mut()) };
        assert_eq!(answered, crate::result::Z_ERR_NULL);
        let unset = crate::abi::z_loaned_config_t {
            handle: core::ptr::null_mut(),
            _pad: [core::ptr::null_mut(); 3],
        };
        for config in [core::ptr::null(), core::ptr::from_ref(&unset)] {
            let mut out = 7usize;
            // SAFETY: `config` is null or a live local, `out` a live local.
            let answered = unsafe { zext_scout_storage_size(config, &mut out) };
            assert_eq!(answered, crate::result::Z_ERR_NULL, "{config:?}");
            assert_eq!(out, 0, "an error writes 0 in out");
        }
    }

    /// `z_scout`'s frame is the window's bytes and no more: the table it reads each datagram into,
    /// its marks at its head, with no read buffer or Hello's row beside it. Turned red by a frame
    /// sized by anything but `SCOUT_RECORD_BYTES` and the marks.
    #[test]
    fn the_frame_of_z_scout_is_the_record_bytes() {
        assert_eq!(
            core::mem::size_of::<WindowFrame>(),
            (MARKS_BYTES + caps::SCOUT_RECORD_BYTES).div_ceil(window::storage::ALIGN)
                * window::storage::ALIGN
        );
    }

    /// `zext_scout_storage_size` of a config whose policies the build refuses answers the open's
    /// `Z_ERR_CONFIG_INVALID_VALUE` with 0 in `out`, as `z_scout` refuses that config. Only a
    /// build with the policy doors holds a statement to refuse. Turned red by a size answered for
    /// a config no scout runs.
    #[cfg(all(feature = "scout-storage", feature = "config-policy"))]
    #[test]
    fn the_storage_size_of_a_config_the_open_refuses_is_refused() {
        use crate::config_policy::Against;
        let policies = match PolicyStatements::against_the_resolution() {
            Against::Refused(refused) => refused,
            // A build whose every value the resolution admits refuses no statement to a scout.
            Against::Admitted(admitted) => {
                assert!(crate::session::resolve_policy(&admitted).is_ok());
                return;
            }
        };
        let cfg = ConfigState {
            policies,
            ..ConfigState::default()
        };
        let config = loaned(&cfg);
        let mut out = 7usize;
        // SAFETY: the loaned config and `out` are live locals.
        let answered = unsafe { zext_scout_storage_size(&config, &mut out) };
        assert_eq!(answered, crate::result::Z_ERR_CONFIG_INVALID_VALUE);
        assert_eq!(out, 0);
    }

    /// `zext_scout_in` over exactly the bytes `zext_scout_storage_size` answers runs its window
    /// to its end and writes nothing past them; a byte short is refused with
    /// `_Z_ERR_SYSTEM_OUT_OF_MEMORY` before anything is written, and both consume the config and
    /// drop the closure once. Over the host's sockets, on a group nobody answers. Turned red by a
    /// door that lays the window past the size it answers, or one that refuses the size it answers.
    #[cfg(all(feature = "scout-storage", feature = "os-host"))]
    #[test]
    fn a_scout_in_the_answered_size_runs_and_a_byte_short_is_refused() {
        use core::sync::atomic::{AtomicUsize, Ordering};

        let cfg = ConfigState::default();
        let mut need = 0usize;
        // SAFETY: the loaned config and `need` are live locals.
        let sized = unsafe { zext_scout_storage_size(&loaned(&cfg), &mut need) };
        assert_eq!(sized, crate::result::Z_OK);
        for (len, expected) in [
            (need, crate::result::Z_OK),
            (
                need.saturating_sub(1),
                crate::result::Z_ERR_SYSTEM_OUT_OF_MEMORY,
            ),
        ] {
            let mut held = vec![Aligned([0xA5; 16]); need.div_ceil(16).saturating_add(1)];
            let drops = AtomicUsize::new(0);
            let mut config = quiet_config("50");
            let mut closure = counted_closure(&drops);
            // SAFETY: both values are live locals the door consumes; the storage is the test's,
            // `len` bytes from its start.
            let answered = unsafe {
                zext_scout_in(
                    &mut config,
                    &mut closure,
                    core::ptr::null(),
                    held.as_mut_ptr().cast(),
                    len,
                )
            };
            assert_eq!(answered, expected, "{len} bytes of {need}");
            assert_eq!(
                drops.load(Ordering::SeqCst),
                1,
                "the closure's drop ran once"
            );
            assert!(config._this.handle.is_null(), "the config was consumed");
            let bytes: Vec<u8> = held.iter().flat_map(|chunk| chunk.0).collect();
            let written = if answered == crate::result::Z_OK {
                len
            } else {
                0
            };
            assert!(
                bytes.iter().skip(written).all(|byte| *byte == 0xA5),
                "nothing is written past what the window was lent"
            );
        }
    }

    /// Two threads that scout at once both complete, each over a window of its own, and neither is
    /// refused. Over the host's sockets, on a group nobody answers. Turned red by a scout refused
    /// because another thread scouts.
    #[cfg(feature = "os-host")]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test scouts over the host's interfaces and sockets, which isolation keeps from the interpreter"
    )]
    fn two_threads_that_scout_at_once_both_complete() {
        use core::sync::atomic::{AtomicUsize, Ordering};

        unsafe extern "C" fn count_drop(context: *mut c_void) {
            (*(context as *const AtomicUsize)).fetch_add(1, Ordering::SeqCst);
        }

        fn scout() -> (ZResult, usize) {
            let mut cfg = ConfigState::default();
            cfg.insert(Z_CONFIG_MULTICAST_LOCATOR_KEY, "udp/239.255.91.79:47479");
            cfg.insert(Z_CONFIG_SCOUTING_TIMEOUT_KEY, "150");
            let mut config = crate::abi::z_moved_config_t {
                _this: crate::abi::z_owned_config_t {
                    handle: Box::into_raw(Box::new(cfg)) as *mut c_void,
                    _pad: [core::ptr::null_mut(); 3],
                },
            };
            let drops = AtomicUsize::new(0);
            let mut closure = z_moved_closure_hello_t {
                _this: z_owned_closure_hello_t {
                    context: &drops as *const AtomicUsize as *mut c_void,
                    call: None,
                    drop: Some(count_drop),
                },
            };
            // SAFETY: both values are live locals, and `z_scout` consumes them.
            let rc = unsafe { z_scout(&mut config, &mut closure, core::ptr::null()) };
            (rc, drops.load(Ordering::SeqCst))
        }

        let first = std::thread::spawn(scout);
        let second = std::thread::spawn(scout);
        for scouted in [first, second] {
            assert_eq!(
                scouted.join().expect("the thread"),
                (crate::result::Z_OK, 1),
                "the scout completed and its drop ran once"
            );
        }
    }

    /// The loaned form of the hello `state`.
    fn loaned_of(state: &HelloState) -> z_loaned_hello_t {
        z_loaned_hello_t {
            handle: (state as *const HelloState).cast_mut().cast::<c_void>(),
            _pad: [core::ptr::null_mut(); 6],
        }
    }

    /// A clone and a take of one loaned hello go through the one body every kept element goes
    /// through: each reads the same id, role and locators, the take empties its source, and a
    /// null argument is `Z_ERR_NULL` with the destination left null, as a sample's clone answers.
    ///
    /// # Control
    ///
    /// A clone that answers a null destination or hello with a code of its own (`Z_EINVAL`), or
    /// leaves a destination it was handed unwritten, reds the null arm; a take that leaves its
    /// source named reds the source's check.
    #[test]
    fn a_hello_cloned_and_taken_from_its_loan_reads_alike() {
        let locators = vec![String::from("tcp/10.0.0.9:7447")];
        let source = OwnedHello::new(
            z_id_t::from_wire(&[0x6B; 16]),
            1,
            locators.len(),
            bytes_of(&locators),
        )
        .expect("the test's heap");
        let mut lent = loaned_of(&source);
        let mut cloned = z_owned_hello_t::null_value();
        let mut taken = z_owned_hello_t::null_value();
        // SAFETY: a live hello and writable destinations; each kept hello is dropped once.
        unsafe {
            assert_eq!(z_hello_clone(&mut cloned, &lent), crate::result::Z_OK);
            assert_eq!(
                z_hello_take_from_loaned(&mut taken, &mut lent),
                crate::result::Z_OK
            );
            assert!(lent.handle.is_null(), "a take empties its source");
            for kept in [&cloned, &taken] {
                let loaned = z_hello_loan(kept);
                assert_eq!(z_hello_zid(loaned).id, [0x6B; 16]);
                assert_eq!(z_hello_whatami(loaned), 1);
                let array = zp_hello_locators(loaned);
                assert_eq!(z_string_array_len(array), 1);
                let view = &*z_string_array_get(array, 0);
                let bytes = core::slice::from_raw_parts(view._start, view._len);
                assert_eq!(bytes, locators[0].as_bytes());
            }
            z_hello_drop(z_hello_move(&mut cloned));
            z_hello_drop(z_hello_move(&mut taken));

            let held = loaned_of(&source);
            assert_eq!(
                z_hello_clone(core::ptr::null_mut(), &held),
                crate::result::Z_ERR_NULL
            );
            let mut named = z_owned_hello_t::null_value();
            named.handle = core::ptr::NonNull::<u8>::dangling().as_ptr().cast();
            assert_eq!(
                z_hello_clone(&mut named, core::ptr::null()),
                crate::result::Z_ERR_NULL
            );
            assert!(named.handle.is_null(), "a refused clone leaves dst null");
            assert_eq!(
                z_hello_take_from_loaned(&mut named, core::ptr::null_mut()),
                crate::result::Z_ERR_NULL
            );
        }
    }

    /// A kept hello is a slot of the process pools, reads as the hello it was cloned from, and its
    /// locators are views of its own text, so it outlives the hello it copied.
    #[test]
    fn a_kept_hello_lies_in_the_pools_and_owns_its_locators() {
        let count = caps::SCOUT_HELLO_LOCATORS.min(2);
        let locators: Vec<String> = (0..count).map(|k| format!("udp/10.0.0.{k}:7447")).collect();
        let source = OwnedHello::new(
            z_id_t::from_wire(&[0x5A; 16]),
            2,
            count,
            bytes_of(&locators),
        )
        .expect("the test's heap");
        let mut kept = z_owned_hello_t::null_value();
        // SAFETY: a live hello and a writable destination; the clone is dropped once.
        unsafe {
            assert_eq!(
                z_hello_clone(&mut kept, &loaned_of(&source)),
                crate::result::Z_OK
            );
            drop(source);
            let place = core::ptr::NonNull::new(kept.handle.cast::<u8>()).expect("a kept hello");
            assert!(
                crate::process_pool::lies_in_pools(place),
                "a kept hello is a slot of the pools"
            );
            let span = kept.handle.cast::<u8>().cast_const()
                ..kept
                    .handle
                    .cast::<u8>()
                    .cast_const()
                    .wrapping_add(core::mem::size_of::<KeptHello>());
            let loaned = z_hello_loan(&kept);
            assert_eq!(z_hello_zid(loaned).id[0], 0x5A);
            assert_eq!(z_hello_whatami(loaned), 2);
            let array = zp_hello_locators(loaned);
            assert_eq!(z_string_array_len(array), count);
            for (k, locator) in locators.iter().enumerate() {
                let view = &*z_string_array_get(array, k);
                assert!(
                    span.contains(&view._start),
                    "locator {k} is the kept hello's"
                );
                let bytes = core::slice::from_raw_parts(view._start, view._len);
                assert_eq!(bytes, locator.as_bytes());
            }
            z_hello_drop(z_hello_move(&mut kept));
        }
        assert!(kept.handle.is_null());
    }

    /// A kept hello writes its own count of locators, each a view of its own text, and empties
    /// the rest: the views past the count and the text past the locators are zero, whatever the
    /// place held before.
    ///
    /// # Control
    ///
    /// Without the write of the views' tail, or of the text's, the place's `0xAA` stays there and
    /// reds the comparison.
    #[test]
    fn a_kept_hello_writes_its_count_and_empties_the_rest() {
        let count = caps::SCOUT_HELLO_LOCATORS.saturating_sub(1).clamp(1, 2);
        let locators: Vec<String> = (0..count).map(|k| format!("tcp/h{k}:1")).collect();
        let source = OwnedHello::new(
            z_id_t::from_wire(&[0x3C; 16]),
            4,
            count,
            bytes_of(&locators),
        )
        .expect("the test's heap");
        let mut place = core::mem::MaybeUninit::<KeptHello>::uninit();
        // SAFETY: the place is a `KeptHello`'s room, filled with a pattern and then written whole
        // by `write_at`, which the locators fit; it does not move while the kept hello is read.
        let kept = unsafe {
            place
                .as_mut_ptr()
                .cast::<u8>()
                .write_bytes(0xAA, core::mem::size_of::<KeptHello>());
            KeptHello::write_at(place.as_mut_ptr(), &source, count);
            place.assume_init_ref()
        };
        assert_eq!(kept.hello.zid.id, [0x3C; 16]);
        assert_eq!(kept.hello.locators().len(), count);
        let mut used = 0;
        for (k, locator) in locators.iter().enumerate() {
            let view = &kept.views[k];
            // SAFETY: the view is one `write_at` wrote, of the kept hello's own text.
            let bytes = unsafe { core::slice::from_raw_parts(view._start, view._len) };
            assert_eq!(bytes, locator.as_bytes());
            assert_eq!(
                view._start,
                kept.text[used..].as_ptr(),
                "in the kept text, in order"
            );
            used += locator.len();
        }
        for view in &kept.views[count..] {
            assert!(
                view._start.is_null() && view._len == 0,
                "a view past the count is empty"
            );
        }
        assert!(
            kept.text[used..].iter().all(|&b| b == 0),
            "the text past the locators is zero"
        );
    }

    /// A kept hello owns nothing a release must let go of, so its slot is given back with no drop
    /// to run. Turned red by a field of `KeptHello`, `HelloState` or `StringArrayState` of a
    /// type that owns (a boxed array, owned strings).
    #[test]
    fn a_kept_hello_holds_nothing_to_drop() {
        assert!(!core::mem::needs_drop::<KeptHello>());
    }

    /// A hello with more locators than a kept hello holds, or longer ones together, is refused
    /// as no memory, and the destination is left null.
    #[test]
    fn a_hello_a_kept_hello_cannot_hold_is_refused() {
        let many: Vec<String> = (0..=caps::SCOUT_HELLO_LOCATORS)
            .map(|k| format!("tcp/10.0.0.{k}:7447"))
            .collect();
        let long = vec![String::from_utf8(vec![b'x'; KEPT_HELLO_TEXT + 1]).expect("ASCII")];
        for locators in [many, long] {
            let source = OwnedHello::new(
                z_id_t::from_wire(&[1; 16]),
                1,
                locators.len(),
                bytes_of(&locators),
            )
            .expect("the test's heap");
            let mut kept = z_owned_hello_t::null_value();
            // SAFETY: a live hello and a writable destination.
            let code = unsafe { z_hello_clone(&mut kept, &loaned_of(&source)) };
            assert_eq!(code, crate::result::Z_ERR_SYSTEM_OUT_OF_MEMORY);
            assert!(kept.handle.is_null(), "the destination is left null");
        }
    }
}
