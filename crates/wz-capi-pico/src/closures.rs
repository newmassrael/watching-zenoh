// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The closures the wz doors take (`zext/handles.h`): `zext_owned_closure_<event>_t` with its
//! loaned and moved forms, built by `zext_closure_<event>(&c, call, drop, context)`, for each
//! event a wz door tells a program of again and again.
//!
//! Each closure is the three words every pico closure is, `{ context, call, drop }`, so the
//! constructor, the call, null, check, loan and move are the shared bodies of [`crate::abi`]
//! (`impl_closure_doors!`), and drop is [`crate::abi::closure_drop`]: the block is left null
//! before the program's drop runs, so it runs once. The call takes the event first and the
//! context last, as zenoh-pico's closures do
//! (`vendor/zenoh-pico/include/zenoh-pico/api/primitives.h` @
//! `z_result_t z_closure_sample(z_owned_closure_sample_t *closure, z_closure_sample_callback_t call,`).
//!
//! The events are named here as opaque types of the C names: the door that tells of an event
//! defines it and hands this module a pointer to it, so the library's core names no door's
//! module. A closure's doors are in a build with the capability of the door that takes it.

use core::ffi::c_void;

/// One closure family: the event's opaque type, the callback, the owned, loaned and moved
/// closures, and the doors around them; `$tests` names the module of its tests.
macro_rules! zext_closure_family {
    (
        event: $Event:ident,
        callback: $Callback:ident,
        owned: $Owned:ident, loaned: $Loaned:ident, moved: $Moved:ident,
        new: $new:ident, call: $call:ident, loan: $loan:ident, mv: $mv:ident,
        drop: $drop:ident, null: $null:ident, check: $check:ident,
        tests: $tests:ident $(,)?
    ) => {
        /// The event the closure is told of, lent for the call only; its door defines it.
        #[repr(C)]
        pub struct $Event {
            _opaque: [u8; 0],
        }

        /// The program's call: the event, then its context.
        pub type $Callback =
            Option<unsafe extern "C" fn(event: *const $Event, context: *mut c_void)>;

        /// Owned closure: `{ context, call, drop }`, the layout of every pico closure.
        #[repr(C)]
        pub struct $Owned {
            pub context: *mut c_void,
            pub call: $Callback,
            pub drop: crate::pubsub::z_closure_drop_callback_t,
        }

        /// Loaned closure, the same three words.
        #[repr(C)]
        pub struct $Loaned {
            pub context: *mut c_void,
            pub call: $Callback,
            pub drop: crate::pubsub::z_closure_drop_callback_t,
        }

        /// Moved closure.
        #[repr(C)]
        pub struct $Moved {
            pub _this: $Owned,
        }

        crate::abi::impl_closure_doors!(
            $Owned,
            $Loaned,
            $Moved,
            $Callback,
            *const $Event,
            $new,
            $call,
            $null,
            $check,
            $loan,
            $mv
        );

        /// End a closure: its drop runs once with its context, and the closure is left null.
        #[no_mangle]
        pub unsafe extern "C" fn $drop(closure: *mut $Moved) {
            let _ = crate::abi::closure_drop(closure.cast());
        }

        #[cfg(test)]
        mod $tests {
            use super::*;
            use core::cell::Cell;
            use core::ptr::{null, null_mut};

            #[derive(Default)]
            struct Tally {
                calls: Cell<usize>,
                last: Cell<usize>,
                drops: Cell<usize>,
            }

            unsafe extern "C" fn on_event(event: *const $Event, context: *mut c_void) {
                let tally = &*context.cast::<Tally>();
                tally.calls.set(tally.calls.get() + 1);
                tally.last.set(event as usize);
            }

            unsafe extern "C" fn on_drop(context: *mut c_void) {
                let tally = &*context.cast::<Tally>();
                tally.drops.set(tally.drops.get() + 1);
            }

            fn blank() -> $Owned {
                $Owned {
                    context: null_mut(),
                    call: None,
                    drop: None,
                }
            }

            /// Built, it is called with the event and its context as often as the door calls
            /// it, and its drop runs once, on the first drop, which leaves it null.
            #[test]
            fn calls_with_the_event_and_drops_once() {
                let tally = Tally::default();
                let context = &tally as *const Tally as *mut c_void;
                let mut closure = blank();
                let event = 0x40usize as *const $Event;
                unsafe {
                    assert_eq!(
                        $new(&mut closure, Some(on_event), Some(on_drop), context),
                        crate::result::Z_OK
                    );
                    assert!($check(&closure));
                    $call($loan(&closure), event);
                    $call($loan(&closure), event);
                    assert_eq!(tally.calls.get(), 2);
                    assert_eq!(tally.last.get(), 0x40);
                    assert_eq!(tally.drops.get(), 0);
                    $drop($mv(&mut closure));
                    assert_eq!(tally.drops.get(), 1);
                    assert!(!$check(&closure));
                    $drop($mv(&mut closure));
                    $call($loan(&closure), event);
                }
                assert_eq!(tally.drops.get(), 1);
                assert_eq!(tally.calls.get(), 2);
            }

            /// A NULL closure is refused; a null closure calls and drops nothing; one without a
            /// call is not called and still drops; NULL pointers to the call and the drop are
            /// no-ops.
            #[test]
            fn refuses_null_and_leaves_an_empty_closure_inert() {
                let tally = Tally::default();
                let context = &tally as *const Tally as *mut c_void;
                let mut closure = blank();
                unsafe {
                    assert_eq!(
                        $new(null_mut(), Some(on_event), Some(on_drop), context),
                        crate::result::Z_ERR_NULL
                    );
                    assert_eq!(tally.drops.get(), 0);
                    $new(&mut closure, Some(on_event), Some(on_drop), context);
                    $null(&mut closure);
                    assert!(!$check(&closure));
                    $call($loan(&closure), null());
                    $drop($mv(&mut closure));
                    assert_eq!((tally.calls.get(), tally.drops.get()), (0, 0));
                    assert_eq!(
                        $new(&mut closure, None, Some(on_drop), context),
                        crate::result::Z_OK
                    );
                    assert!(!$check(&closure));
                    $call($loan(&closure), null());
                    assert_eq!(tally.calls.get(), 0);
                    $drop($mv(&mut closure));
                    assert_eq!(tally.drops.get(), 1);
                    $call(null(), null());
                    $drop(null_mut());
                    assert!(!$check(null()));
                }
                assert_eq!((tally.calls.get(), tally.drops.get()), (0, 1));
            }

            /// The closure is three words in the order the C header states, and loan and move
            /// hand back the closure itself.
            #[test]
            fn is_three_words_in_the_headers_order() {
                let word = core::mem::size_of::<*mut c_void>();
                assert_eq!(core::mem::size_of::<$Owned>(), 3 * word);
                assert_eq!(core::mem::size_of::<$Loaned>(), 3 * word);
                assert_eq!(core::mem::size_of::<$Moved>(), 3 * word);
                assert_eq!(core::mem::offset_of!($Loaned, context), 0);
                assert_eq!(core::mem::offset_of!($Loaned, call), word);
                assert_eq!(core::mem::offset_of!($Loaned, drop), 2 * word);
                let mut closure = blank();
                let at = &mut closure as *mut $Owned as usize;
                unsafe {
                    assert_eq!($loan(&closure) as usize, at);
                    assert_eq!($mv(&mut closure) as usize, at);
                }
            }
        }
    };
}

#[cfg(any(
    feature = "remote-declaration-watch",
    feature = "declarations-synced-event"
))]
zext_closure_family! {
    event: zext_declaration_event_t,
    callback: zext_closure_declaration_event_callback_t,
    owned: zext_owned_closure_declaration_event_t,
    loaned: zext_loaned_closure_declaration_event_t,
    moved: zext_moved_closure_declaration_event_t,
    new: zext_closure_declaration_event, call: zext_closure_declaration_event_call,
    loan: zext_closure_declaration_event_loan, mv: zext_closure_declaration_event_move,
    drop: zext_closure_declaration_event_drop,
    null: zext_internal_closure_declaration_event_null,
    check: zext_internal_closure_declaration_event_check,
    tests: declaration_event_tests,
}

#[cfg(feature = "link-event-cause")]
zext_closure_family! {
    event: zext_loaned_link_event_with_cause_t,
    callback: zext_closure_link_event_with_cause_callback_t,
    owned: zext_owned_closure_link_event_with_cause_t,
    loaned: zext_loaned_closure_link_event_with_cause_t,
    moved: zext_moved_closure_link_event_with_cause_t,
    new: zext_closure_link_event_with_cause, call: zext_closure_link_event_with_cause_call,
    loan: zext_closure_link_event_with_cause_loan, mv: zext_closure_link_event_with_cause_move,
    drop: zext_closure_link_event_with_cause_drop,
    null: zext_internal_closure_link_event_with_cause_null,
    check: zext_internal_closure_link_event_with_cause_check,
    tests: link_event_with_cause_tests,
}

#[cfg(feature = "supervision")]
zext_closure_family! {
    event: zext_supervision_expiry_t,
    callback: zext_closure_supervision_callback_t,
    owned: zext_owned_closure_supervision_t,
    loaned: zext_loaned_closure_supervision_t,
    moved: zext_moved_closure_supervision_t,
    new: zext_closure_supervision, call: zext_closure_supervision_call,
    loan: zext_closure_supervision_loan, mv: zext_closure_supervision_move,
    drop: zext_closure_supervision_drop,
    null: zext_internal_closure_supervision_null,
    check: zext_internal_closure_supervision_check,
    tests: supervision_tests,
}

/// The bytes of a loss a stream supervisor tells, as its door builds it: the doors' library holds
/// a loss as storage of this size, and the door holds its struct to it in every build.
#[cfg(feature = "e2e-supervision")]
pub const STREAM_LOSS_BYTES: usize = 4 * core::mem::size_of::<usize>() + 8;
/// The alignment of a loss a stream supervisor tells, held as [`STREAM_LOSS_BYTES`] is.
#[cfg(feature = "e2e-supervision")]
pub const STREAM_LOSS_ALIGN: usize = core::mem::align_of::<usize>();

#[cfg(feature = "e2e-supervision")]
zext_closure_family! {
    event: zext_stream_loss_t,
    callback: zext_closure_stream_loss_callback_t,
    owned: zext_owned_closure_stream_loss_t,
    loaned: zext_loaned_closure_stream_loss_t,
    moved: zext_moved_closure_stream_loss_t,
    new: zext_closure_stream_loss, call: zext_closure_stream_loss_call,
    loan: zext_closure_stream_loss_loan, mv: zext_closure_stream_loss_move,
    drop: zext_closure_stream_loss_drop,
    null: zext_internal_closure_stream_loss_null,
    check: zext_internal_closure_stream_loss_check,
    tests: stream_loss_tests,
}

/// The bytes of a sample a replay subscriber hands on, as its door builds it: the doors' library
/// holds a sample as storage of this size, and the door holds its struct to it in every build.
#[cfg(feature = "replay-cache")]
pub const REPLAY_SAMPLE_BYTES: usize = 4 * core::mem::size_of::<usize>() + 104;
/// The alignment of a sample a replay subscriber hands on, its verdict's 64-bit counters among
/// its fields, held as [`REPLAY_SAMPLE_BYTES`] is.
#[cfg(feature = "replay-cache")]
pub const REPLAY_SAMPLE_ALIGN: usize = core::mem::align_of::<u64>();

#[cfg(feature = "replay-cache")]
zext_closure_family! {
    event: zext_replay_sample_t,
    callback: zext_closure_replay_sample_callback_t,
    owned: zext_owned_closure_replay_sample_t,
    loaned: zext_loaned_closure_replay_sample_t,
    moved: zext_moved_closure_replay_sample_t,
    new: zext_closure_replay_sample, call: zext_closure_replay_sample_call,
    loan: zext_closure_replay_sample_loan, mv: zext_closure_replay_sample_move,
    drop: zext_closure_replay_sample_drop,
    null: zext_internal_closure_replay_sample_null,
    check: zext_internal_closure_replay_sample_check,
    tests: replay_sample_tests,
}

/// The bytes of a transfer a transfer receiver tells, as its door builds it: the doors' library
/// holds an event as storage of this size, and the door holds its struct to it in every build.
#[cfg(feature = "transfer-receiver")]
pub const TRANSFER_EVENT_BYTES: usize = 4 * core::mem::size_of::<usize>() + 24;
/// The alignment of a transfer a transfer receiver tells, its 64-bit numbers among its fields,
/// held as [`TRANSFER_EVENT_BYTES`] is.
#[cfg(feature = "transfer-receiver")]
pub const TRANSFER_EVENT_ALIGN: usize = core::mem::align_of::<u64>();

#[cfg(feature = "transfer-receiver")]
zext_closure_family! {
    event: zext_transfer_event_t,
    callback: zext_closure_transfer_callback_t,
    owned: zext_owned_closure_transfer_t,
    loaned: zext_loaned_closure_transfer_t,
    moved: zext_moved_closure_transfer_t,
    new: zext_closure_transfer, call: zext_closure_transfer_call,
    loan: zext_closure_transfer_loan, mv: zext_closure_transfer_move,
    drop: zext_closure_transfer_drop,
    null: zext_internal_closure_transfer_null,
    check: zext_internal_closure_transfer_check,
    tests: transfer_tests,
}
