// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What the end-to-end protection doors share with the other doors of the additional features:
//! the argument readers, the refusal slot and the handle word, and what the replay doors read of
//! the core. The doors are each capability's own module, as every wz door of this ABI is:
//! `crate::e2e_sender` (`e2e-sender`) and `crate::e2e_receiver` (`e2e-receiver`, with its
//! sender slots under `e2e-sender-demux`).
//!
//! The mechanism is `wz-app-frame`'s ([`wz_app_frame::e2e_stream_sender`],
//! [`wz_app_frame::e2e_receiver`]); the two door modules are the pico ABI's names, result codes and
//! ownership around it. The profile, the header values and the expected identifier are runtime data
//! the program hands over as JSON text: the library holds no deployment's constants.
//!
//! These doors are a layer over the core: what they need of it they take through the pico ABI's
//! public functions and the extension interface (`crate::ext_interface`), never through the core's
//! own helpers, so the refusal text a door writes is a string the core's `z_string_*` made.
//!
//! # Ownership and threads
//!
//! `*_new` makes an owned handle, every door that uses it takes the loan, and `*_drop` releases it
//! through the moved form and leaves the gravestone, so a second drop does nothing. One handle may
//! be called from several threads: each call holds the handle's lock for its whole work.

use alloc::boxed::Box;
use core::ffi::{c_char, c_void, CStr};
// The doors' lock: the host's (`wz-host-sync`, the leaf both libraries that compile the doors
// link), with `std` or without, which takes no memory when it is first taken on any host.
pub(crate) use wz_host_sync::Mutex;
use wz_host_sync::MutexGuard;

pub(crate) use crate::refusal_slot::{clear_refusal, write_refusal};

/// A NUL-terminated UTF-8 argument; `None` when it is not UTF-8.
///
/// # Safety
/// `text` is a valid C string.
pub(crate) unsafe fn utf8_arg<'a>(text: *const c_char) -> Option<&'a str> {
    CStr::from_ptr(text).to_str().ok()
}

/// A byte argument as a slice.
///
/// # Safety
/// `bytes` is readable for `len` bytes when `len` is not 0, and non-null then.
pub(crate) unsafe fn bytes_arg<'a>(bytes: *const u8, len: usize) -> &'a [u8] {
    if len == 0 {
        &[]
    } else {
        core::slice::from_raw_parts(bytes, len)
    }
}

/// The lock, taken as a panic left it: a panic inside a call was caught at the door, and the state
/// behind the lock moves only once a call has succeeded.
pub(crate) fn locked<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value.lock()
}

/// The value a lock held, the lock gone, as [`locked`] reads it.
#[cfg(any(
    feature = "replay-cache",
    feature = "transfer-receiver",
    feature = "transfer-sender"
))]
pub(crate) fn unlocked<T>(value: Mutex<T>) -> T {
    value.into_inner()
}

/// The value behind a loaned handle; `None` for a null pointer or the gravestone.
///
/// # Safety
/// `handle` is null or points at a handle word these modules wrote, whose value is null or a live
/// `Mutex<T>` they boxed.
pub(crate) unsafe fn behind<'a, T>(handle: *const *mut c_void) -> Option<&'a Mutex<T>> {
    if handle.is_null() {
        return None;
    }
    let value = *handle;
    if value.is_null() {
        return None;
    }
    Some(&*value.cast::<Mutex<T>>())
}

/// The parts of the profile's message cell one frame states for itself, read from a struct the
/// program sized (`crate::sized_in`): each value is taken when its `states_*` flag is set, and the
/// value the handle was made with is kept when it is not. A sender's frame carries them
/// (`zext_e2e_sender_protect_cell`); a receiver expects them of the frame it judges
/// (`zext_e2e_receiver_judge_cell`).
#[cfg(any(feature = "e2e-sender", feature = "e2e-receiver"))]
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct zext_e2e_cell_t {
    /// The bytes of the struct the program was compiled with (`crate::sized_in`).
    pub struct_size: usize,
    /// Zero: `struct_size` takes 8 bytes on every target, so the fields after it lie at one offset
    /// on every target.
    pub reserved_size: [u8; 8 - core::mem::size_of::<usize>()],
    /// The value of the cell's kind part.
    pub kind: u64,
    /// The value of the cell's result part.
    pub result: u64,
    /// The value of the cell's sender identity part.
    pub sender: u64,
    /// Whether the frame states `kind`.
    pub states_kind: bool,
    /// Whether the frame states `result`.
    pub states_result: bool,
    /// Whether the frame states `sender`.
    pub states_sender: bool,
    /// Zero.
    pub reserved: [u8; 5],
}

// The C header's layout, with no padding, on every target.
#[cfg(any(feature = "e2e-sender", feature = "e2e-receiver"))]
const _: () = {
    use core::mem::{offset_of, size_of};
    assert!(offset_of!(zext_e2e_cell_t, kind) == 8);
    assert!(offset_of!(zext_e2e_cell_t, result) == 16);
    assert!(offset_of!(zext_e2e_cell_t, sender) == 24);
    assert!(offset_of!(zext_e2e_cell_t, states_kind) == 32);
    assert!(offset_of!(zext_e2e_cell_t, states_result) == 33);
    assert!(offset_of!(zext_e2e_cell_t, states_sender) == 34);
    assert!(offset_of!(zext_e2e_cell_t, reserved) == 35);
    assert!(size_of::<zext_e2e_cell_t>() == 40);
};

#[cfg(any(feature = "e2e-sender", feature = "e2e-receiver"))]
impl Default for zext_e2e_cell_t {
    /// A cell that states no part, in a struct of this build's size.
    fn default() -> Self {
        Self {
            struct_size: core::mem::size_of::<Self>(),
            reserved_size: [0; 8 - core::mem::size_of::<usize>()],
            kind: 0,
            result: 0,
            sender: 0,
            states_kind: false,
            states_result: false,
            states_sender: false,
            reserved: [0; 5],
        }
    }
}

// SAFETY: `#[repr(C)]`, `struct_size` first, and all-zero bytes are a valid struct: a cell that
// states no part.
#[cfg(any(feature = "e2e-sender", feature = "e2e-receiver"))]
unsafe impl crate::sized_in::SizedIn for zext_e2e_cell_t {
    const BASE: usize = core::mem::size_of::<Self>();
}

/// The cell values the program's struct at `cell` states, none for no struct: the sender's and
/// the receiver's doors read a frame's cell through this one body. Refused as
/// [`crate::sized_in::read_in`] refuses a struct, and `ZEXT_ERR_UNSUPPORTED` for a reserved byte
/// set.
///
/// # Safety
/// `cell`, when given, is null or points at a struct the program laid out, its first word the
/// size it declared.
#[cfg(any(feature = "e2e-sender", feature = "e2e-cell-expect"))]
#[inline(never)]
pub(crate) unsafe fn read_cell(
    cell: Option<*const zext_e2e_cell_t>,
) -> Result<wz_app_frame::e2e_stream_sender::CellValues, crate::result::ZResult> {
    match cell {
        None => Ok(wz_app_frame::e2e_stream_sender::CellValues::default()),
        // SAFETY: `at` is the caller's.
        Some(at) => unsafe { crate::sized_in::read_in(at) }.and_then(|cell| cell_values(&cell)),
    }
}

/// The cell values a program's struct states; `ZEXT_ERR_UNSUPPORTED` for a reserved byte set.
#[cfg(any(feature = "e2e-sender", feature = "e2e-cell-expect"))]
fn cell_values(
    cell: &zext_e2e_cell_t,
) -> Result<wz_app_frame::e2e_stream_sender::CellValues, crate::result::ZResult> {
    if cell
        .reserved_size
        .iter()
        .chain(&cell.reserved)
        .any(|byte| *byte != 0)
    {
        return Err(crate::result::ZEXT_ERR_UNSUPPORTED);
    }
    Ok(wz_app_frame::e2e_stream_sender::CellValues {
        kind: cell.states_kind.then_some(cell.kind),
        result: cell.states_result.then_some(cell.result),
        sender: cell.states_sender.then_some(cell.sender),
    })
}

/// Box `value` behind a handle word.
#[cfg(any(
    feature = "e2e-sender",
    feature = "e2e-receiver",
    feature = "instance-key",
    feature = "message-payload"
))]
pub(crate) fn adopt<T>(value: T) -> *mut c_void {
    Box::into_raw(Box::new(Mutex::new(value))).cast::<c_void>()
}

/// Box a value behind a handle word, made where it stays: `make` writes it in the place it is
/// handed, part by part, so a value of many parts is never whole in a frame on its way into the
/// box. The handle is the one [`release`] frees, as an adopted value's is.
///
/// # Safety
/// `make` writes a whole `T` at the place it is handed before it returns.
#[cfg(feature = "transfer-endpoint")]
pub(crate) unsafe fn adopt_in<T>(make: impl FnOnce(*mut T)) -> *mut c_void {
    let at = core::ptr::NonNull::from(Box::leak(Box::<Mutex<T>>::new_uninit())).cast::<Mutex<T>>();
    // SAFETY: `at` is a box of its own, valid for writes of a `Mutex<T>` and aligned for it, and
    // nothing else reaches it; its value is written by `make` (the caller's contract) before the
    // handle is handed out.
    unsafe { make(Mutex::init_lock_at(at).as_ptr()) };
    at.as_ptr().cast::<c_void>()
}

/// Let go of the `Mutex<T>` a live handle of these modules holds: the release their owned types'
/// facts name, which the rule's one drop body runs.
///
/// # Safety
/// `handle` is a live `Mutex<T>` these modules boxed, let go of once.
pub(crate) unsafe fn free_held<T>(handle: *mut c_void) {
    drop(Box::from_raw(handle.cast::<Mutex<T>>()));
}

/// The text of a loaned key expression, read through the pico ABI; `None` for the gravestone and
/// for text that is not UTF-8.
///
/// # Safety
/// `keyexpr` is null or a loaned key expression of this library, which outlives the text.
#[cfg(feature = "replay-cache")]
pub(crate) unsafe fn keyexpr_text<'a>(
    keyexpr: *const crate::abi::z_loaned_keyexpr_t,
) -> Option<&'a str> {
    use crate::bytes::{z_string_data, z_string_len};
    use crate::keyexpr::{z_keyexpr_as_view_string, z_view_string_loan};

    let mut view: crate::abi::z_view_string_t = core::mem::zeroed();
    if z_keyexpr_as_view_string(keyexpr, &mut view) != crate::result::Z_OK {
        return None;
    }
    let text = z_view_string_loan(&view);
    let data = z_string_data(text);
    if data.is_null() {
        return None;
    }
    core::str::from_utf8(bytes_arg(data.cast::<u8>(), z_string_len(text))).ok()
}

/// What the core says of `session`, through the extension interface; `Err` with the interface's
/// code for a null session or the gravestone.
///
/// # Safety
/// `session` is null or a loaned session of this library.
#[cfg(any(
    feature = "replay-cache",
    all(
        feature = "transfer-endpoint",
        feature = "publication-options",
        feature = "link-peer",
        feature = "connectivity"
    )
))]
pub(crate) unsafe fn session_facts(
    session: *const crate::session::z_loaned_session_t,
) -> Result<crate::ext_interface::zext_session_facts_t, crate::result::ZResult> {
    use crate::ext_interface::{zext_interface_session_facts, zext_session_facts_t};

    let mut facts: zext_session_facts_t = core::mem::zeroed();
    facts.struct_size = core::mem::size_of::<zext_session_facts_t>();
    match zext_interface_session_facts(session, &mut facts) {
        crate::result::Z_OK => Ok(facts),
        code => Err(code),
    }
}

/// Whether the session `facts` describe holds its keys to the outbound key gate: their
/// `outbound_key_canon`, read only where the core wrote it. A core of a minor version before the
/// fact writes a struct that ends ahead of it, and its `struct_size` says so: its sessions hold no
/// key to the gate a door could read, so the doors read the gate as off.
#[cfg(feature = "replay-cache")]
pub(crate) fn holds_keys_to_the_gate(facts: &crate::ext_interface::zext_session_facts_t) -> bool {
    // The fact is one byte, so a struct written past its offset holds it.
    let at = core::mem::offset_of!(
        crate::ext_interface::zext_session_facts_t,
        outbound_key_canon
    );
    facts.struct_size > at && facts.outbound_key_canon
}

/// Whether the outbound key gate of a session refuses `key`, a key a door names before it reaches
/// the session: `canon` is the session's fact ([`holds_keys_to_the_gate`]), and
/// only a session that holds its keys to the gate refuses one, with the judgement its own session
/// makes per face. A door refuses such a key up front, with the code it would answer whichever
/// layer met it first.
#[cfg(feature = "replay-cache")]
pub(crate) fn refused_by_the_key_gate(canon: bool, key: &str) -> bool {
    canon && !wz_session_core::keyexpr_canon::is_outbound_pico_safe(key)
}

/// The replay policies of a session, as the core reports them.
#[cfg(feature = "replay-cache")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ReplayPolicies {
    pub(crate) reply_shape: wz_session_core::policy::ReplayReplyShape,
    pub(crate) serve_holds_sends: bool,
    pub(crate) live_before_answer: wz_session_core::policy::ReplayLiveBeforeAnswer,
}

#[cfg(feature = "replay-cache")]
impl ReplayPolicies {
    /// The policies `facts` reports; `None` for a value these doors do not know, which only a core
    /// of a later interface than theirs can report.
    pub(crate) fn of(facts: &crate::ext_interface::zext_session_facts_t) -> Option<Self> {
        use crate::ext_interface::{
            ZEXT_REPLAY_LIVE_DELIVER, ZEXT_REPLAY_LIVE_HOLD_BACK,
            ZEXT_REPLAY_SHAPE_FRAME_PER_SAMPLE, ZEXT_REPLAY_SHAPE_SEGMENTED,
        };
        use wz_session_core::policy::{ReplayLiveBeforeAnswer, ReplayReplyShape};

        let reply_shape = match facts.replay_reply_shape {
            ZEXT_REPLAY_SHAPE_FRAME_PER_SAMPLE => ReplayReplyShape::FramePerSample,
            ZEXT_REPLAY_SHAPE_SEGMENTED => ReplayReplyShape::Segmented,
            _ => return None,
        };
        let serve_holds_sends = facts.replay_serve_holds_sends;
        let live_before_answer = match facts.replay_live_before_answer {
            ZEXT_REPLAY_LIVE_DELIVER => ReplayLiveBeforeAnswer::Deliver,
            ZEXT_REPLAY_LIVE_HOLD_BACK => ReplayLiveBeforeAnswer::HoldBack,
            _ => return None,
        };
        Some(Self {
            reply_shape,
            serve_holds_sends,
            live_before_answer,
        })
    }
}

#[cfg(all(test, feature = "replay-cache"))]
mod tests {
    use super::*;

    /// A door refuses a key up front only for a session that holds its keys to the gate, and then
    /// as the gate judges it: a key a zenoh-pico peer's canonizer aborts on and one not in canon
    /// form refused, one in canon form taken; a session that holds its keys to none takes every
    /// key. Turned red by a door that judges by the build and not by the session's fact.
    #[cfg(feature = "replay-cache")]
    #[test]
    fn a_door_refuses_a_key_only_for_a_session_that_holds_keys_to_the_gate() {
        for key in ["**/a/*", "home//temp"] {
            assert!(super::refused_by_the_key_gate(true, key), "{key}");
            assert!(!super::refused_by_the_key_gate(false, key), "{key}");
        }
        assert!(!super::refused_by_the_key_gate(true, "home/temp"));
        assert!(!super::refused_by_the_key_gate(false, "home/temp"));
    }

    /// The gate's fact is read only where the core's `struct_size` covers it: a core of minor
    /// version 5 wrote a struct that ends at `replay_depth_max`, and the bytes past it are the
    /// caller's own, whatever they hold. Turned red by a door that reads `outbound_key_canon`
    /// without asking the size written.
    #[cfg(feature = "replay-cache")]
    #[test]
    fn the_gate_is_read_only_where_the_core_wrote_it() {
        let mut facts = facts(0, false, 0);
        facts.outbound_key_canon = true;
        assert!(super::holds_keys_to_the_gate(&facts));
        facts.struct_size = 8 + 3 * core::mem::size_of::<usize>();
        assert!(
            !super::holds_keys_to_the_gate(&facts),
            "a core of minor version 5 wrote no gate"
        );
        facts.struct_size = core::mem::size_of::<crate::ext_interface::zext_session_facts_t>();
        facts.outbound_key_canon = false;
        assert!(!super::holds_keys_to_the_gate(&facts));
    }

    #[cfg(feature = "replay-cache")]
    fn facts(
        shape: crate::ext_interface::zext_replay_shape_kind_t,
        holds: bool,
        live: crate::ext_interface::zext_replay_live_t,
    ) -> crate::ext_interface::zext_session_facts_t {
        crate::ext_interface::zext_session_facts_t {
            struct_size: core::mem::size_of::<crate::ext_interface::zext_session_facts_t>(),
            closed: false,
            replay_reply_shape: shape,
            replay_serve_holds_sends: holds,
            replay_live_before_answer: live,
            targeted_query: false,
            reserved: [0; 3],
            querier_max_pending_queries: 0,
            replay_depth_max: 0,
            outbound_key_canon: false,
            targeted_publication: false,
            link_peer_carried: false,
            reserved_tail: [0; 5],
        }
    }

    #[cfg(feature = "replay-cache")]
    #[test]
    fn the_replay_policies_are_the_codes_the_core_reports() {
        use crate::ext_interface::{
            ZEXT_REPLAY_LIVE_DELIVER, ZEXT_REPLAY_LIVE_HOLD_BACK,
            ZEXT_REPLAY_SHAPE_FRAME_PER_SAMPLE, ZEXT_REPLAY_SHAPE_SEGMENTED,
        };
        use wz_session_core::policy::{ReplayLiveBeforeAnswer, ReplayReplyShape};

        assert_eq!(
            ReplayPolicies::of(&facts(
                ZEXT_REPLAY_SHAPE_SEGMENTED,
                true,
                ZEXT_REPLAY_LIVE_HOLD_BACK
            )),
            Some(ReplayPolicies {
                reply_shape: ReplayReplyShape::Segmented,
                serve_holds_sends: true,
                live_before_answer: ReplayLiveBeforeAnswer::HoldBack,
            })
        );
        assert_eq!(
            ReplayPolicies::of(&facts(
                ZEXT_REPLAY_SHAPE_FRAME_PER_SAMPLE,
                false,
                ZEXT_REPLAY_LIVE_DELIVER
            )),
            Some(ReplayPolicies {
                reply_shape: ReplayReplyShape::FramePerSample,
                serve_holds_sends: false,
                live_before_answer: ReplayLiveBeforeAnswer::Deliver,
            })
        );
    }

    #[cfg(feature = "replay-cache")]
    #[test]
    fn a_code_these_doors_do_not_know_is_refused() {
        for unknown in [facts(2, false, 0), facts(0, false, 2)] {
            assert_eq!(ReplayPolicies::of(&unknown), None);
        }
    }

    #[cfg(feature = "replay-cache")]
    #[test]
    #[cfg_attr(
        all(miri, wz_additional_library),
        ignore = "the door reaches a C import of the core library here, which the \
                  interpreter does not call"
    )]
    fn a_key_expression_s_text_is_read_through_the_abi() {
        use crate::abi::z_view_keyexpr_t;
        use crate::keyexpr::{z_view_keyexpr_empty, z_view_keyexpr_from_str, z_view_keyexpr_loan};

        // SAFETY: a local view over a static text, its gravestone, and a null key.
        unsafe {
            let mut view: z_view_keyexpr_t = core::mem::zeroed();
            assert_eq!(
                z_view_keyexpr_from_str(&mut view, c"demo/replay".as_ptr()),
                crate::result::Z_OK
            );
            assert_eq!(
                keyexpr_text(z_view_keyexpr_loan(&view)),
                Some("demo/replay")
            );
            z_view_keyexpr_empty(&mut view);
            assert_eq!(keyexpr_text(z_view_keyexpr_loan(&view)), None);
            assert_eq!(keyexpr_text(core::ptr::null()), None);
        }
    }

    #[cfg(feature = "replay-cache")]
    #[test]
    #[cfg_attr(
        all(miri, wz_additional_library),
        ignore = "the door reaches a C import of the core library here, which the \
                  interpreter does not call"
    )]
    fn the_facts_of_no_session_are_the_interface_s_refusal() {
        // SAFETY: a null session.
        let read = unsafe { session_facts(core::ptr::null()) };
        assert_eq!(read.err(), Some(crate::result::Z_ERR_NULL));
    }
}

#[cfg(all(test, any(feature = "e2e-sender", feature = "e2e-cell-expect")))]
mod cell_tests {
    use super::*;

    /// A frame's cell is read as the options are: no further than its size, a reserved byte set
    /// refused, a flag that is clear stating nothing. Turned red by a door that reads the cell
    /// whole, leaves a reserved byte unread, or takes a value whose flag is clear.
    #[test]
    fn a_cell_is_read_no_further_than_its_size_and_only_where_it_states_a_part() {
        crate::sized_in::the_size_rule_holds(
            &zext_e2e_cell_t::default(),
            crate::result::Z_OK,
            |at| {
                // SAFETY: the rule's buffers hold their `struct_size` bytes.
                unsafe { read_cell(Some(at)) }.map_or_else(|code| code, |_| crate::result::Z_OK)
            },
        );
        // SAFETY: no struct is read.
        assert_eq!(
            unsafe { read_cell(None) },
            Ok(wz_app_frame::e2e_stream_sender::CellValues::default()),
            "no cell states no part"
        );
        let defaults = zext_e2e_cell_t::default();
        for at in 0..defaults.reserved_size.len() + defaults.reserved.len() {
            let mut set = defaults;
            if let Some(byte) = set.reserved_size.get_mut(at) {
                *byte = 1;
            } else {
                set.reserved[at - defaults.reserved_size.len()] = 1;
            }
            assert_eq!(
                cell_values(&set),
                Err(crate::result::ZEXT_ERR_UNSUPPORTED),
                "byte {at}"
            );
        }
        let cell = zext_e2e_cell_t {
            kind: 3,
            result: 9,
            sender: 0x77,
            states_kind: true,
            states_sender: true,
            ..defaults
        };
        assert_eq!(
            cell_values(&cell),
            Ok(wz_app_frame::e2e_stream_sender::CellValues {
                kind: Some(3),
                result: None,
                sender: Some(0x77),
            })
        );
    }
}
