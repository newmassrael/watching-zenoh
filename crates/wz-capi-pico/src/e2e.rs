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

#[cfg(any(
    feature = "e2e-sender",
    feature = "e2e-receiver",
    feature = "instance-key",
    feature = "message-payload"
))]
use alloc::boxed::Box;
#[cfg(any(
    feature = "e2e-sender",
    feature = "e2e-receiver",
    feature = "instance-key",
    feature = "message-payload"
))]
use core::ffi::c_void;

// The path is named because `wz-capi-pico-ext` takes this file in by `#[path]`, as the transfer
// endpoint's modules are.
#[path = "e2e/handle_word.rs"]
mod handle_word;

// The doors over sessions of the simulated world: the tests of each turn it by what they need of it.
#[cfg(all(
    test,
    not(wz_additional_apart),
    feature = "app-transport",
    feature = "peer",
    feature = "session-step",
    feature = "config-drive",
    feature = "connectivity",
    feature = "time-base",
    feature = "config-policy",
    any(
        feature = "replay-cache",
        all(
            feature = "multi-thread",
            feature = "transfer-endpoint",
            feature = "publication-fallback",
            feature = "face-send-places",
            feature = "link-peer"
        )
    )
))]
#[allow(dead_code)]
#[path = "e2e/door_world.rs"]
pub(crate) mod door_world;

// Of the one library, whose tests run on the heap that refuses.
#[cfg(all(
    test,
    not(wz_additional_library),
    any(
        feature = "e2e-sender",
        feature = "e2e-receiver",
        feature = "message-payload",
        feature = "instance-key"
    )
))]
#[path = "e2e/heap_refusal_tests.rs"]
mod heap_refusal_tests;

#[cfg(feature = "transfer-endpoint")]
pub(crate) use handle_word::adopt_in;
pub(crate) use handle_word::{behind, bytes_arg, free_held, locked, utf8_arg};
// The doors' lock: the host's of threads (`wz-host-sync`, the leaf both libraries that compile the
// doors link), with `std` or without, which takes no memory when it is first taken on any host. The
// transfer endpoint, whose body both C ABIs compile, takes it from `wz-host-sync` itself.
#[cfg(any(
    feature = "e2e-sender",
    feature = "e2e-receiver",
    feature = "instance-key",
    feature = "message-payload"
))]
pub(crate) use wz_host_sync::ThreadsMutex;

pub(crate) use crate::refusal_slot::clear_refusal;

/// The value a lock held, the lock gone, as [`locked`] reads it.
#[cfg(any(
    feature = "replay-cache",
    feature = "transfer-receiver",
    feature = "transfer-sender"
))]
pub(crate) fn unlocked<T>(value: ThreadsMutex<T>) -> T {
    value.into_inner()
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
crate::sized_in::sized_in!(unsafe zext_e2e_cell_t, reserved: [reserved_size, reserved]);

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

/// Box `value` behind the handle word `word`: the code the door that makes the handle answers with,
/// the word left as it was where the heap has no room for the box.
#[cfg(any(
    feature = "e2e-sender",
    feature = "e2e-receiver",
    feature = "instance-key",
    feature = "message-payload"
))]
pub(crate) fn adopt<T>(word: &mut *mut c_void, value: T) -> crate::result::ZResult {
    match wz_heap::heap_box(|| ThreadsMutex::for_threads(value)) {
        Ok(held) => {
            *word = Box::into_raw(held).cast::<c_void>();
            crate::result::Z_OK
        }
        Err(_) => crate::result::Z_ERR_SYSTEM_OUT_OF_MEMORY,
    }
}

/// A share of a state, as the context a callback of the core is handed: [`share_of`] takes it back,
/// once.
#[cfg(feature = "replay-cache")]
pub(crate) fn share_out<T>(share: wz_heap::kept::Shared<T>) -> *mut c_void {
    wz_heap::kept::Shared::into_raw(share)
        .as_ptr()
        .cast::<c_void>()
}

/// The share [`share_out`] made a context of.
///
/// # Safety
/// `context` is what `share_out` answered for a share of a `T`, taken back here once.
#[cfg(feature = "replay-cache")]
pub(crate) unsafe fn share_of<T>(context: *mut c_void) -> wz_heap::kept::Shared<T> {
    let state = core::ptr::NonNull::new_unchecked(context.cast::<T>());
    wz_heap::kept::Shared::from_raw(state)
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
    if crate::ffi::aside(|| z_keyexpr_as_view_string(keyexpr, &mut view)) != crate::result::Z_OK {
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
        feature = "publication-fallback",
        feature = "face-send-places",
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
    match crate::ffi::step(|| zext_interface_session_facts(session, &mut facts)) {
        crate::result::Z_OK => Ok(facts),
        code => Err(code),
    }
}

/// What a replay door is made under, as the core reports it of an open session.
#[cfg(feature = "replay-cache")]
pub(crate) struct ReplayFacts {
    pub(crate) policy: ReplayPolicies,
    /// The deepest ring a cache may have, `0` for no bound.
    pub(crate) depth_max: usize,
    /// The most queries of the session's gets in flight, `0` for no bound.
    pub(crate) pending_max: usize,
}

/// What a replay door is made under on `session`, or the code it is refused with.
// Out of line: the facts of a session are many, and the door that asks reads three.
///
/// # Safety
/// `session` is null or a loaned session of the core.
#[cfg(feature = "replay-cache")]
#[inline(never)]
pub(crate) unsafe fn replay_facts(
    session: *const crate::session::z_loaned_session_t,
) -> Result<ReplayFacts, crate::result::ZResult> {
    let facts = session_facts(session)?;
    if facts.closed {
        return Err(crate::result::Z_ERR_SESSION_CLOSED);
    }
    let admitted =
        crate::ffi::step(|| crate::ext_interface::zext_interface_admits_histories(session));
    if admitted != crate::result::Z_OK {
        return Err(admitted);
    }
    Ok(ReplayFacts {
        policy: ReplayPolicies::of(&facts).ok_or(crate::result::ZEXT_ERR_UNSUPPORTED)?,
        depth_max: facts.replay_depth_max,
        pending_max: facts.querier_max_pending_queries,
    })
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

    #[cfg(feature = "replay-cache")]
    fn facts(
        shape: crate::ext_interface::zext_replay_shape_kind_t,
        holds: bool,
        live: crate::ext_interface::zext_replay_live_t,
    ) -> crate::ext_interface::zext_session_facts_t {
        crate::ext_interface::zext_session_facts_t {
            struct_size: core::mem::size_of::<crate::ext_interface::zext_session_facts_t>(),
            querier_max_pending_queries: 0,
            replay_depth_max: 0,
            closed: false,
            replay_reply_shape: shape,
            replay_serve_holds_sends: holds,
            replay_live_before_answer: live,
            targeted_query: false,
            targeted_publication: false,
            entity_link_restriction: false,
            publisher_admission_retry: false,
            link_peer_carried: false,
            reserved: [0; core::mem::size_of::<usize>() - 1],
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
        crate::sized_in::the_size_rule_holds::<zext_e2e_cell_t>(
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
