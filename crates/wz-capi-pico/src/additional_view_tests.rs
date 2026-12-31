// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The additional library's view of this core, held to the core's own declarations.
//!
//! `wz-capi-pico-ext` compiles the doors of the additional features over
//! `crates/wz-capi-pico-ext/src/core_view.rs`: the C ABI of this core as the doors name it,
//! declared as a C program declares it and imported from the core library. Nothing there is
//! derived from the core, so this module compiles the same file into the core's tests and holds
//! every declaration to the core's: each type the doors allocate or read has the core's size,
//! alignment and field offsets, each constant the core's value, and each imported function the
//! core's signature, type for type through [`InCore`]. A function declared with another argument
//! or result does not compile here, and a type of another layout fails here, in the core's build,
//! and not as a corrupted stack in a program that loads the two libraries.

use core::mem::{align_of, offset_of, size_of};

// The view's blocks of imports name no library here: the core's own exports in the test executable
// are what they resolve to.
macro_rules! core_imports {
    (extern "C" { $($items:tt)* }) => {
        extern "C" { $($items)* }
    };
}

// The view compiled into the core's tests, where only what this module names of it is used.
#[allow(dead_code)]
#[path = "../../wz-capi-pico-ext/src/core_view.rs"]
mod view;

// The doors' library's own boundary helpers, over the core of this build.
#[cfg(feature = "call-cause")]
#[path = "../../wz-capi-pico-ext/src/ffi/told.rs"]
mod doors_ffi;

/// The doors built apart count an export of the core with the door that calls it, as the one
/// library's do: a refused step is told of the door that answers its code, one refused aside of
/// none, and a door's own refusal is the program's. Turned red by boundary helpers that tell the
/// core's record nothing.
#[cfg(feature = "call-cause")]
#[test]
fn a_door_built_apart_counts_an_export_with_its_call() {
    crate::call_cause::tests::an_export_is_counted_with_its_call(
        |body| doors_ffi::guarded(body),
        |call| doors_ffi::step(call),
        |call| doors_ffi::aside(call),
    );
}

/// What a type of the view is in the core: the type it stands for, and a compound type (a pointer,
/// an `Option`, a function pointer) made of the core's types where the view's are.
trait InCore {
    type Core;
}

/// The one relation of a type to itself, which a view's signature has with the core's when the
/// two are one.
trait Is<T> {}
impl<T> Is<T> for T {}

macro_rules! itself {
    ($($t:ty),* $(,)?) => {
        $(impl InCore for $t {
            type Core = $t;
        })*
    };
}

itself!(
    (),
    bool,
    u8,
    u16,
    u32,
    u64,
    i8,
    i32,
    usize,
    core::ffi::c_void
);

impl<T: InCore> InCore for *const T {
    type Core = *const T::Core;
}

impl<T: InCore> InCore for *mut T {
    type Core = *mut T::Core;
}

impl<T: InCore> InCore for Option<T> {
    type Core = Option<T::Core>;
}

macro_rules! fn_pointer {
    ($($arg:ident),*) => {
        impl<R: InCore $(, $arg: InCore)*> InCore for unsafe extern "C" fn($($arg),*) -> R {
            type Core = unsafe extern "C" fn($($arg::Core),*) -> R::Core;
        }
    };
}

fn_pointer!();
fn_pointer!(A);
fn_pointer!(A, B);
fn_pointer!(A, B, C);
fn_pointer!(A, B, C, D);
fn_pointer!(A, B, C, D, E);
fn_pointer!(A, B, C, D, E, F);

macro_rules! stands_for {
    ($($view:ty => $core:ty),* $(,)?) => {
        $(impl InCore for $view {
            type Core = $core;
        })*
    };
}

stands_for!(
    view::abi::z_owned_string_t => crate::abi::z_owned_string_t,
    view::abi::z_loaned_string_t => crate::abi::z_loaned_string_t,
    view::abi::z_view_string_t => crate::abi::z_view_string_t,
    view::abi::z_loaned_keyexpr_t => crate::abi::z_loaned_keyexpr_t,
    view::abi::z_view_keyexpr_t => crate::abi::z_view_keyexpr_t,
    view::abi::z_owned_bytes_t => crate::abi::z_owned_bytes_t,
    view::abi::z_loaned_bytes_t => crate::abi::z_loaned_bytes_t,
    view::abi::z_moved_bytes_t => crate::abi::z_moved_bytes_t,
    view::abi::z_moved_string_t => crate::abi::z_moved_string_t,
    view::session::z_loaned_session_t => crate::session::z_loaned_session_t,
    view::session::z_subscriber_options_t => crate::session::z_subscriber_options_t,
    view::ext_interface::zext_interface_version_t => crate::ext_interface::zext_interface_version_t,
    view::ext_interface::zext_session_facts_t => crate::ext_interface::zext_session_facts_t,
    view::ext_interface::zext_runtime_facts_t => crate::ext_interface::zext_runtime_facts_t,
);

// The types only the replay doors read, behind one gated private module: a gated macro call at
// the top level reads to `scripts/lib/feature_public_surface_census.py` as a possible public
// item.
#[cfg(feature = "replay-cache")]
mod replay_types {
    use super::{view, InCore};

    stands_for!(
        view::ext_interface::zext_after_answer_t => crate::ext_interface::zext_after_answer_t,
        view::ext_interface::zext_after_answer_link_t => crate::ext_interface::zext_after_answer_link_t,
        view::zid::z_id_t => crate::zid::z_id_t,
        view::pubsub::z_loaned_publisher_t => crate::pubsub::z_loaned_publisher_t,
        view::pubsub::z_publisher_put_options_t => crate::pubsub::z_publisher_put_options_t,
        view::pubsub::z_loaned_sample_t => crate::pubsub::z_loaned_sample_t,
        view::pubsub::z_owned_closure_sample_t => crate::pubsub::z_owned_closure_sample_t,
        view::pubsub::z_moved_closure_sample_t => crate::pubsub::z_moved_closure_sample_t,
        view::pubsub::z_owned_subscriber_t => crate::pubsub::z_owned_subscriber_t,
        view::pubsub::z_loaned_subscriber_t => crate::pubsub::z_loaned_subscriber_t,
        view::pubsub::z_moved_subscriber_t => crate::pubsub::z_moved_subscriber_t,
        view::query::z_loaned_query_t => crate::query::z_loaned_query_t,
        view::query::z_owned_closure_query_t => crate::query::z_owned_closure_query_t,
        view::query::z_moved_closure_query_t => crate::query::z_moved_closure_query_t,
        view::query::z_owned_queryable_t => crate::query::z_owned_queryable_t,
        view::query::z_moved_queryable_t => crate::query::z_moved_queryable_t,
        view::query::z_queryable_options_t => crate::query::z_queryable_options_t,
        view::query::z_query_reply_options_t => crate::query::z_query_reply_options_t,
        view::query::z_owned_query_t => crate::query::z_owned_query_t,
        view::query::z_moved_query_t => crate::query::z_moved_query_t,
        view::cancellation::z_owned_cancellation_token_t => crate::cancellation::z_owned_cancellation_token_t,
        view::cancellation::z_loaned_cancellation_token_t => crate::cancellation::z_loaned_cancellation_token_t,
        view::cancellation::z_moved_cancellation_token_t => crate::cancellation::z_moved_cancellation_token_t,
        view::get::z_loaned_reply_t => crate::get::z_loaned_reply_t,
        view::get::z_owned_closure_reply_t => crate::get::z_owned_closure_reply_t,
        view::get::z_moved_closure_reply_t => crate::get::z_moved_closure_reply_t,
        view::get::z_moved_encoding_t => crate::encoding::z_moved_encoding_t,
        view::get::z_query_consolidation_t => crate::get::z_query_consolidation_t,
        view::get::z_get_options_t => crate::get::z_get_options_t,
        view::get_end::zext_link_set_t => crate::link_slots::zext_link_set_t,
        view::get_end::zext_get_options_t => crate::get_end::zext_get_options_t,
        // The event as the core's closure doors name it; its layout is `crate::decl_watch`'s,
        // held field by field below.
        view::decl_watch::zext_declaration_event_t => crate::closures::zext_declaration_event_t,
        view::decl_watch::zext_owned_closure_declaration_event_t => crate::decl_watch::zext_owned_closure_declaration_event_t,
        view::decl_watch::zext_owned_declaration_listener_t => crate::decl_watch::zext_owned_declaration_listener_t,
        view::decl_watch::zext_moved_declaration_listener_t => crate::decl_watch::zext_moved_declaration_listener_t,
        view::decl_watch::zext_moved_closure_declaration_event_t => crate::decl_watch::zext_moved_closure_declaration_event_t,
        view::decl_watch::zext_declaration_listener_options_t => crate::decl_watch::zext_declaration_listener_options_t,
    );

    #[cfg(feature = "unstable-api")]
    stands_for!(
        view::get::z_source_info_t => crate::pubsub::z_source_info_t,
    );
}

// The closures the replay and transfer doors take, the supervisor the message catalog adds to, and
// the time base they hold, behind gated private modules as the replay types are.
#[cfg(all(feature = "e2e-supervision", feature = "message-catalog"))]
mod supervisor_types {
    use super::{view, InCore};

    stands_for!(
        view::stream_supervision::zext_loaned_stream_supervisor_t => crate::stream_supervision::zext_loaned_stream_supervisor_t,
    );
}

#[cfg(feature = "replay-cache")]
mod replay_sample_types {
    use super::{view, InCore};

    stands_for!(
        view::closures::zext_replay_sample_t => crate::closures::zext_replay_sample_t,
        view::closures::zext_owned_closure_replay_sample_t => crate::closures::zext_owned_closure_replay_sample_t,
        view::closures::zext_loaned_closure_replay_sample_t => crate::closures::zext_loaned_closure_replay_sample_t,
        view::closures::zext_moved_closure_replay_sample_t => crate::closures::zext_moved_closure_replay_sample_t,
    );

    // The view holds a sample as storage of the size the core states, which the door that builds
    // the sample holds its struct to; the core's own closure type, only pointed at, states none.
    const _: () = {
        use core::mem::{align_of, size_of};
        assert!(view::closures::REPLAY_SAMPLE_BYTES == crate::closures::REPLAY_SAMPLE_BYTES);
        assert!(view::closures::REPLAY_SAMPLE_ALIGN == crate::closures::REPLAY_SAMPLE_ALIGN);
        assert!(
            size_of::<view::closures::zext_replay_sample_t>()
                == crate::closures::REPLAY_SAMPLE_BYTES
        );
        assert!(
            align_of::<view::closures::zext_replay_sample_t>()
                == crate::closures::REPLAY_SAMPLE_ALIGN
        );
    };
}

// The put of a message's pieces, and the report both it and the binding's put write.
#[cfg(any(
    feature = "replay-cache",
    feature = "transfer-sender",
    all(
        feature = "transfer-endpoint",
        feature = "publication-fallback",
        feature = "face-send-places",
        feature = "link-peer",
        feature = "connectivity"
    )
))]
mod send_report_types {
    use super::{view, InCore};

    stands_for!(view::publication::zext_send_report_t => crate::publication::zext_send_report_t);
}
#[cfg(any(feature = "replay-cache", feature = "transfer-sender"))]
mod piece_put_types {
    use super::{view, InCore};

    stands_for!(
        view::publication::zext_publisher_put_options_t => crate::publication::zext_publisher_put_options_t,
    );
}

// The publisher the transfer sender puts on, when the replay doors do not already name it.
#[cfg(all(feature = "transfer-sender", not(feature = "replay-cache")))]
mod transfer_publisher_types {
    use super::{view, InCore};

    stands_for!(
        view::pubsub::z_loaned_publisher_t => crate::pubsub::z_loaned_publisher_t,
        view::pubsub::z_publisher_put_options_t => crate::pubsub::z_publisher_put_options_t,
    );
}

#[cfg(feature = "transfer-receiver")]
mod transfer_event_types {
    use super::{view, InCore};

    stands_for!(
        view::closures::zext_transfer_event_t => crate::closures::zext_transfer_event_t,
        view::closures::zext_owned_closure_transfer_t => crate::closures::zext_owned_closure_transfer_t,
        view::closures::zext_loaned_closure_transfer_t => crate::closures::zext_loaned_closure_transfer_t,
        view::closures::zext_moved_closure_transfer_t => crate::closures::zext_moved_closure_transfer_t,
    );

    // The view holds an event as storage of the size the core states, which the door that builds
    // the event holds its struct to; the core's own closure type, only pointed at, states none.
    const _: () = {
        use core::mem::{align_of, size_of};
        assert!(view::closures::TRANSFER_EVENT_BYTES == crate::closures::TRANSFER_EVENT_BYTES);
        assert!(view::closures::TRANSFER_EVENT_ALIGN == crate::closures::TRANSFER_EVENT_ALIGN);
        assert!(
            size_of::<view::closures::zext_transfer_event_t>()
                == crate::closures::TRANSFER_EVENT_BYTES
        );
        assert!(
            align_of::<view::closures::zext_transfer_event_t>()
                == crate::closures::TRANSFER_EVENT_ALIGN
        );
    };
}

// The core's doors a transfer endpoint's binding to a session calls, behind a gated private module
// as the replay types are; the sample's and the id's where the replay doors do not already name them.
#[cfg(all(
    feature = "transfer-endpoint",
    feature = "publication-fallback",
    feature = "face-send-places",
    feature = "link-peer",
    feature = "connectivity"
))]
mod transfer_binding_types {
    use super::{view, InCore};

    stands_for!(
        view::pubsub::z_put_options_t => crate::pubsub::z_put_options_t,
        view::connectivity::z_loaned_transport_t => crate::connectivity::z_loaned_transport_t,
        view::connectivity::z_loaned_transport_event_t => crate::connectivity::z_loaned_transport_event_t,
        view::connectivity::z_owned_closure_transport_event_t => crate::connectivity::z_owned_closure_transport_event_t,
        view::connectivity::z_moved_closure_transport_event_t => crate::connectivity::z_moved_closure_transport_event_t,
        view::connectivity::z_owned_transport_events_listener_t => crate::connectivity::z_owned_transport_events_listener_t,
        view::connectivity::z_moved_transport_events_listener_t => crate::connectivity::z_moved_transport_events_listener_t,
        view::connectivity::z_transport_events_listener_options_t => crate::connectivity::z_transport_events_listener_options_t,
        view::publication::zext_put_options_t => crate::publication::zext_put_options_t,
    );

    #[cfg(not(feature = "replay-cache"))]
    stands_for!(
        view::zid::z_id_t => crate::zid::z_id_t,
        view::pubsub::z_loaned_sample_t => crate::pubsub::z_loaned_sample_t,
        view::pubsub::z_owned_closure_sample_t => crate::pubsub::z_owned_closure_sample_t,
        view::pubsub::z_moved_closure_sample_t => crate::pubsub::z_moved_closure_sample_t,
        view::pubsub::z_owned_subscriber_t => crate::pubsub::z_owned_subscriber_t,
        view::pubsub::z_moved_subscriber_t => crate::pubsub::z_moved_subscriber_t,
    );
}

#[cfg(feature = "time-base")]
mod time_base_types {
    use super::{view, InCore};

    stands_for!(
        view::time_base::zext_time_base_t => crate::time_base::zext_time_base_t,
        view::time_base::zext_time_base_storage_t => crate::time_base::zext_time_base_storage_t,
        view::time_base::zext_owned_time_base_t => crate::time_base::zext_owned_time_base_t,
        view::time_base::zext_loaned_time_base_t => crate::time_base::zext_loaned_time_base_t,
        view::time_base::zext_moved_time_base_t => crate::time_base::zext_moved_time_base_t,
    );
}

/// Compiles only when `view`'s type, read in the core's types, is `core`'s.
fn same<V: InCore, C>(_view: V, _core: C)
where
    V::Core: Is<C>,
{
}

/// [`same`], for a function whose last argument is options the doors never give: the view names no
/// type for them.
#[cfg(feature = "replay-cache")]
fn same_but_options<A: InCore, B: InCore, Options, R: InCore>(
    _view: unsafe extern "C" fn(A, B, *const core::ffi::c_void) -> R,
    _core: unsafe extern "C" fn(A::Core, B::Core, *const Options) -> R::Core,
) {
}

/// The view's import of `$module::$name` and the core's export of it, as function pointers of the
/// arity the underscores give, held to one signature.
macro_rules! same_fn {
    ($module:ident :: $name:ident ($($arg:tt),*)) => {
        same(
            view::$module::$name as unsafe extern "C" fn($($arg),*) -> _,
            crate::$module::$name as unsafe extern "C" fn($($arg),*) -> _,
        )
    };
}

/// The view's type and the core's have one size and one alignment.
macro_rules! same_size {
    ($view:ty, $core:ty) => {
        assert_eq!(
            size_of::<$view>(),
            size_of::<$core>(),
            "the size of {}",
            stringify!($view)
        );
        assert_eq!(
            align_of::<$view>(),
            align_of::<$core>(),
            "the alignment of {}",
            stringify!($view)
        );
    };
}

/// Each named field is at the core's offset.
macro_rules! same_fields {
    ($view:ty, $core:ty; $($field:ident),* $(,)?) => {
        $(assert_eq!(
            offset_of!($view, $field),
            offset_of!($core, $field),
            "the offset of {}.{}",
            stringify!($view),
            stringify!($field)
        );)*
    };
}

#[test]
fn every_function_the_view_imports_has_the_core_s_signature() {
    same_fn!(bytes::z_bytes_copy_from_buf(_, _, _));
    same_fn!(bytes::z_bytes_move(_));
    same_fn!(bytes::z_internal_string_null(_));
    same_fn!(bytes::z_internal_string_check(_));
    same_fn!(bytes::z_string_loan(_));
    same_fn!(bytes::z_string_move(_));
    same_fn!(bytes::z_string_drop(_));
    same_fn!(bytes::z_string_copy_from_substr(_, _, _));
    same_fn!(bytes::z_string_from_str(_, _, _, _));
    same_fn!(bytes::z_string_data(_));
    same_fn!(bytes::z_string_len(_));
    same_fn!(keyexpr::z_keyexpr_as_view_string(_, _));
    same_fn!(keyexpr::z_view_keyexpr_empty(_));
    same_fn!(keyexpr::z_view_keyexpr_from_str(_, _));
    same_fn!(keyexpr::z_view_keyexpr_from_substr(_, _, _));
    same_fn!(keyexpr::z_view_keyexpr_loan(_));
    same_fn!(keyexpr::z_view_string_loan(_));
    same_fn!(ext_interface::zext_interface_version(_));
    same_fn!(ext_interface::zext_interface_major_2());
    same_fn!(ext_interface::zext_interface_bytes_view(_, _, _));
    same_fn!(ext_interface::zext_interface_runtime_facts(_));
    same_fn!(ext_interface::zext_interface_run_in_callback(_, _));
    #[cfg(feature = "call-cause")]
    same_fn!(ext_interface::zext_interface_call(_, _, _));
    #[cfg(wz_session_facts)]
    same_fn!(ext_interface::zext_interface_session_facts(_, _));
    // A block, so the census named above reads a statement and not a possible public item.
    #[cfg(feature = "event-ring")]
    {
        same_fn!(event_log::zext_event_emit(_, _, _, _));
    }
}

#[cfg(feature = "replay-cache")]
#[test]
fn every_function_the_replay_doors_import_has_the_core_s_signature() {
    same_fn!(pubsub::z_closure_sample(_, _, _, _));
    same_fn!(pubsub::z_closure_sample_move(_));
    same_fn!(pubsub::z_declare_subscriber(_, _, _, _, _));
    same_fn!(pubsub::z_sample_payload(_));
    same_fn!(pubsub::z_subscriber_loan(_));
    same_fn!(pubsub::z_subscriber_move(_));
    same_fn!(pubsub::z_undeclare_subscriber(_));
    same_fn!(query::z_closure_query(_, _, _, _));
    same_fn!(query::z_closure_query_move(_));
    same_fn!(query::z_declare_queryable(_, _, _, _, _));
    same_fn!(query::z_query_keyexpr(_));
    same_fn!(query::z_query_reply(_, _, _, _));
    same_but_options(
        view::query::z_query_reply_err,
        crate::query::z_query_reply_err,
    );
    same_fn!(query::z_query_clone(_, _));
    same_fn!(query::z_query_loan(_));
    same_fn!(query::z_query_move(_));
    same_fn!(query::z_query_drop(_));
    same_fn!(query::z_queryable_move(_));
    same_fn!(query::z_undeclare_queryable(_));
    same_fn!(ext_interface::zext_interface_declare_history_queryable(
        _,
        _,
        _,
        _,
        _
    ));
    same_fn!(ext_interface::zext_interface_after_answer(_, _));
    same_fn!(ext_interface::zext_interface_cancellation_token_new(_));
    same_fn!(cancellation::z_cancellation_token_clone(_, _));
    same_fn!(cancellation::z_cancellation_token_cancel(_));
    same_fn!(cancellation::z_cancellation_token_loan(_));
    same_fn!(cancellation::z_cancellation_token_move(_));
    same_fn!(cancellation::z_cancellation_token_drop(_));
    same_fn!(ext_interface::zext_interface_tell_subscriber_first(_));
    same_fn!(get::z_closure_reply(_, _, _, _));
    same_fn!(get::z_closure_reply_move(_));
    same_fn!(get::z_get_options_default(_));
    same_fn!(get::z_reply_is_ok(_));
    same_fn!(get::z_reply_ok(_));
    same_fn!(get_end::zext_get(_, _, _, _, _, _));
    same_fn!(get_end::zext_get_options_default(_));
    same_fn!(decl_watch::zext_declare_declaration_listener(_, _, _, _, _));
    same_fn!(decl_watch::zext_undeclare_declaration_listener(_));
    same_fn!(decl_watch::zext_closure_declaration_event(_, _, _, _));
    same_fn!(decl_watch::zext_closure_declaration_event_move(_));
}

#[cfg(all(feature = "e2e-supervision", feature = "message-catalog"))]
#[test]
fn every_function_the_message_catalog_adds_supervision_rows_by_is_the_core_s() {
    same_fn!(stream_supervision::zext_stream_supervisor_add(
        _,
        _,
        _,
        _,
        _,
        _
    ));
}

#[cfg(feature = "replay-cache")]
#[test]
fn every_function_and_value_of_the_sample_closure_is_the_core_s() {
    same_fn!(closures::zext_closure_replay_sample(_, _, _, _));
    same_fn!(closures::zext_closure_replay_sample_call(_, _));
    same_fn!(closures::zext_closure_replay_sample_loan(_));
    same_fn!(closures::zext_closure_replay_sample_move(_));
    same_fn!(closures::zext_closure_replay_sample_drop(_));
    same_fn!(closures::zext_internal_closure_replay_sample_null(_));
    same_fn!(closures::zext_internal_closure_replay_sample_check(_));
    same_size!(
        view::closures::zext_owned_closure_replay_sample_t,
        crate::closures::zext_owned_closure_replay_sample_t
    );
    same_fields!(
        view::closures::zext_owned_closure_replay_sample_t,
        crate::closures::zext_owned_closure_replay_sample_t;
        context,
        call,
        drop
    );
    same_size!(
        view::closures::zext_moved_closure_replay_sample_t,
        crate::closures::zext_moved_closure_replay_sample_t
    );
    same_fields!(
        view::closures::zext_moved_closure_replay_sample_t,
        crate::closures::zext_moved_closure_replay_sample_t;
        _this
    );
}

/// The put of a message's pieces: the function's signature, and the structs it is handed where the
/// core reads and writes them.
#[cfg(any(feature = "replay-cache", feature = "transfer-sender"))]
#[test]
fn the_put_of_a_piece_has_the_core_s_signature_and_layout() {
    same_fn!(publication::zext_publisher_put(_, _, _, _));
    assert_eq!(
        view::publication::ZEXT_SEND_SENT,
        crate::publication::ZEXT_SEND_SENT
    );
    assert_eq!(
        view::publication::ZEXT_SEND_PARTIAL,
        crate::publication::ZEXT_SEND_PARTIAL
    );
    same_size!(
        view::publication::zext_send_report_t,
        crate::publication::zext_send_report_t
    );
    same_fields!(
        view::publication::zext_send_report_t,
        crate::publication::zext_send_report_t;
        struct_size,
        outcome,
        reserved
    );
    same_fields!(
        view::publication::zext_publisher_put_options_t,
        crate::publication::zext_publisher_put_options_t;
        struct_size,
        report
    );
    assert_eq!(
        offset_of!(
            view::publication::zext_publisher_put_options_t,
            how_unstated
        ),
        offset_of!(crate::publication::zext_publisher_put_options_t, qos)
    );
    assert_eq!(
        offset_of!(
            view::publication::zext_publisher_put_options_t,
            whom_unstated
        ),
        offset_of!(
            crate::publication::zext_publisher_put_options_t,
            destination
        )
    );
    // The struct the core takes from a program ends no earlier than its base.
    let base = <crate::publication::zext_publisher_put_options_t as crate::sized_in::SizedIn>::BASE;
    assert!(size_of::<view::publication::zext_publisher_put_options_t>() >= base);
    assert_eq!(
        view::publication::zext_publisher_put_options_t::default().struct_size,
        size_of::<view::publication::zext_publisher_put_options_t>()
    );
}

#[cfg(feature = "transfer-receiver")]
#[test]
fn every_function_and_value_of_the_transfer_closure_is_the_core_s() {
    same_fn!(closures::zext_closure_transfer(_, _, _, _));
    same_fn!(closures::zext_closure_transfer_call(_, _));
    same_fn!(closures::zext_closure_transfer_loan(_));
    same_fn!(closures::zext_closure_transfer_move(_));
    same_fn!(closures::zext_closure_transfer_drop(_));
    same_fn!(closures::zext_internal_closure_transfer_null(_));
    same_fn!(closures::zext_internal_closure_transfer_check(_));
    same_size!(
        view::closures::zext_owned_closure_transfer_t,
        crate::closures::zext_owned_closure_transfer_t
    );
    same_fields!(
        view::closures::zext_owned_closure_transfer_t,
        crate::closures::zext_owned_closure_transfer_t;
        context,
        call,
        drop
    );
    same_size!(
        view::closures::zext_moved_closure_transfer_t,
        crate::closures::zext_moved_closure_transfer_t
    );
    same_fields!(
        view::closures::zext_moved_closure_transfer_t,
        crate::closures::zext_moved_closure_transfer_t;
        _this
    );
}

#[cfg(feature = "time-base")]
#[test]
fn every_function_and_value_of_the_time_base_is_the_core_s() {
    same_fn!(ext_interface::zext_interface_time_base_hold(_, _));
    same_fn!(ext_interface::zext_interface_time_base_now_ms32(_, _));
    #[cfg(feature = "transfer-endpoint")]
    same_fn!(ext_interface::zext_interface_time_base_now_ms64(_, _));
    same_fn!(time_base::zext_time_base_new(_, _, _));
    same_fn!(time_base::zext_time_base_loan(_));
    same_fn!(time_base::zext_time_base_move(_));
    same_fn!(time_base::zext_time_base_drop(_));
    same_size!(
        view::time_base::zext_owned_time_base_t,
        crate::time_base::zext_owned_time_base_t
    );
    same_size!(
        view::time_base::zext_time_base_storage_t,
        crate::time_base::zext_time_base_storage_t
    );
    assert_eq!(
        view::time_base::ZEXT_TIME_BASE_STORAGE_SIZE,
        crate::time_base::ZEXT_TIME_BASE_STORAGE_SIZE
    );
    same_size!(
        view::time_base::zext_time_base_t,
        crate::time_base::zext_time_base_t
    );
    same_fields!(
        view::time_base::zext_time_base_t,
        crate::time_base::zext_time_base_t;
        struct_size,
        context,
        now_ns,
        drop
    );
}

/// The binding's imports and the values it allocates or reads are the core's: each function's
/// signature, each type the binding keeps or lays out, and the put's options up to the report of
/// its links, whatever optional members its build lays after it.
#[cfg(all(
    feature = "transfer-endpoint",
    feature = "publication-fallback",
    feature = "face-send-places",
    feature = "link-peer",
    feature = "connectivity"
))]
#[test]
fn every_function_and_value_the_transfer_binding_imports_is_the_core_s() {
    same_fn!(pubsub::z_closure_sample(_, _, _, _));
    same_fn!(pubsub::z_closure_sample_move(_));
    same_fn!(pubsub::z_declare_subscriber(_, _, _, _, _));
    same_fn!(pubsub::z_sample_payload(_));
    same_fn!(pubsub::z_subscriber_move(_));
    same_fn!(pubsub::z_undeclare_subscriber(_));
    same_fn!(connectivity::z_closure_transport_event(_, _, _, _));
    same_fn!(connectivity::z_closure_transport_event_move(_));
    same_fn!(connectivity::z_declare_transport_events_listener(
        _,
        _,
        _,
        _
    ));
    same_fn!(connectivity::z_transport_event_kind(_));
    same_fn!(connectivity::z_transport_event_transport(_));
    same_fn!(connectivity::z_transport_events_listener_move(_));
    same_fn!(connectivity::z_transport_zid(_));
    same_fn!(connectivity::z_undeclare_transport_events_listener(_));
    same_fn!(link_peer::zext_sample_get_link_peer(_, _));
    same_fn!(publication::zext_put(_, _, _, _, _));
    same_size!(
        view::pubsub::z_put_options_t,
        crate::pubsub::z_put_options_t
    );
    same_fields!(
        view::pubsub::z_put_options_t,
        crate::pubsub::z_put_options_t;
        encoding,
        congestion_control,
        priority,
        timestamp,
        is_express,
        attachment
    );
    #[cfg(feature = "unstable-api")]
    same_fields!(
        view::pubsub::z_put_options_t,
        crate::pubsub::z_put_options_t;
        reliability,
        source_info
    );
    // The arm whose options state a destination, which the binding states of its puts.
    #[cfg(feature = "locality-options-sub")]
    {
        same_fn!(pubsub::z_put_options_default(_));
        same_size!(
            view::session::z_subscriber_options_t,
            crate::session::z_subscriber_options_t
        );
        same_fields!(
            view::session::z_subscriber_options_t,
            crate::session::z_subscriber_options_t;
            allowed_origin
        );
        same_fields!(
            view::pubsub::z_put_options_t,
            crate::pubsub::z_put_options_t;
            allowed_destination
        );
        assert_eq!(
            view::locality::Z_LOCALITY_REMOTE as crate::locality::z_locality_t,
            crate::locality::Z_LOCALITY_REMOTE
        );
    }
    assert_eq!(
        view::pubsub::Z_SAMPLE_KIND_DELETE,
        crate::pubsub::Z_SAMPLE_KIND_DELETE
    );
    assert_eq!(
        view::publication::ZEXT_SEND_NO_ROUTE,
        crate::publication::ZEXT_SEND_NO_ROUTE
    );
    assert_eq!(
        view::publication::ZEXT_SEND_DROPPED,
        crate::publication::ZEXT_SEND_DROPPED
    );
    assert_eq!(
        view::publication::ZEXT_SEND_SENT,
        crate::publication::ZEXT_SEND_SENT
    );
    assert_eq!(
        view::publication::ZEXT_SEND_HELD_BACK,
        crate::publication::ZEXT_SEND_HELD_BACK
    );
    assert_eq!(
        view::publication::ZEXT_DESTINATION_BY_LIBRARY,
        crate::publication::ZEXT_DESTINATION_BY_LIBRARY
    );
    assert_eq!(
        view::publication::ZEXT_SEND_PARTIAL,
        crate::publication::ZEXT_SEND_PARTIAL
    );
    same_size!(view::zid::z_id_t, crate::zid::z_id_t);
    same_size!(
        view::pubsub::z_owned_closure_sample_t,
        crate::pubsub::z_owned_closure_sample_t
    );
    same_size!(
        view::pubsub::z_owned_subscriber_t,
        crate::pubsub::z_owned_subscriber_t
    );
    same_size!(
        view::connectivity::z_owned_closure_transport_event_t,
        crate::connectivity::z_owned_closure_transport_event_t
    );
    same_size!(
        view::connectivity::z_owned_transport_events_listener_t,
        crate::connectivity::z_owned_transport_events_listener_t
    );
    same_size!(
        view::publication::zext_send_report_t,
        crate::publication::zext_send_report_t
    );
    same_fields!(
        view::publication::zext_send_report_t,
        crate::publication::zext_send_report_t;
        struct_size,
        outcome,
        reserved
    );
    same_fields!(
        view::publication::zext_put_options_t,
        crate::publication::zext_put_options_t;
        struct_size,
        reserved_size,
        destination,
        attachment,
        report,
        reserved_tail,
        destination_by,
        reserved_fallback,
        link_report,
        reserved_link_report
    );
    let ends = core::mem::offset_of!(crate::publication::zext_put_options_t, link_report) + 8;
    assert_eq!(
        size_of::<view::publication::zext_put_options_t>(),
        ends,
        "the view's options end past the report of the links"
    );
    assert_eq!(
        view::publication::zext_put_options_t::default().struct_size,
        ends,
        "the view's defaults state that struct's size"
    );
    // The members between the named ones, which the view leaves at zero.
    for (unstated, first) in [
        (
            core::mem::offset_of!(view::publication::zext_put_options_t, how_unstated),
            core::mem::offset_of!(crate::publication::zext_put_options_t, qos),
        ),
        (
            core::mem::offset_of!(view::publication::zext_put_options_t, set_unstated),
            core::mem::offset_of!(crate::publication::zext_put_options_t, targets),
        ),
        (
            core::mem::offset_of!(view::publication::zext_put_options_t, fallback_unstated),
            core::mem::offset_of!(crate::publication::zext_put_options_t, fallback),
        ),
    ] {
        assert_eq!(unstated, first);
    }
    assert_eq!(
        align_of::<view::publication::zext_put_options_t>(),
        align_of::<crate::publication::zext_put_options_t>()
    );
}

#[test]
fn every_value_the_doors_allocate_has_the_core_s_layout() {
    same_size!(view::abi::z_owned_string_t, crate::abi::z_owned_string_t);
    // A loan the replay doors keep a copy of: a copy of fewer words than the core's would hand the
    // core a pointer into the door's own memory to read as its session.
    same_size!(
        view::session::z_loaned_session_t,
        crate::session::z_loaned_session_t
    );
    same_size!(view::abi::z_view_string_t, crate::abi::z_view_string_t);
    same_size!(view::abi::z_view_keyexpr_t, crate::abi::z_view_keyexpr_t);
    same_size!(view::abi::z_owned_bytes_t, crate::abi::z_owned_bytes_t);
    same_size!(
        view::ext_interface::zext_interface_version_t,
        crate::ext_interface::zext_interface_version_t
    );
    same_fields!(
        view::ext_interface::zext_interface_version_t,
        crate::ext_interface::zext_interface_version_t;
        struct_size, major, minor, reserved
    );
    same_size!(
        view::ext_interface::zext_session_facts_t,
        crate::ext_interface::zext_session_facts_t
    );
    same_fields!(
        view::ext_interface::zext_session_facts_t,
        crate::ext_interface::zext_session_facts_t;
        struct_size,
        querier_max_pending_queries,
        replay_depth_max,
        closed,
        replay_reply_shape,
        replay_serve_holds_sends,
        replay_live_before_answer,
        targeted_query,
        targeted_publication,
        entity_link_restriction,
        publisher_admission_retry,
        link_peer_carried,
        reserved_tail,
    );
    same_size!(
        view::ext_interface::zext_runtime_facts_t,
        crate::ext_interface::zext_runtime_facts_t
    );
    same_fields!(
        view::ext_interface::zext_runtime_facts_t,
        crate::ext_interface::zext_runtime_facts_t;
        struct_size,
        message_catalog_entries,
        e2e_supervised_streams,
        e2e_sender_slots,
        instance_key_fields,
        instances_per_message,
        catalog_replay_depth_max,
    );
}

#[cfg(feature = "replay-cache")]
#[test]
fn every_value_the_replay_doors_allocate_has_the_core_s_layout() {
    same_size!(view::zid::z_id_t, crate::zid::z_id_t);
    // The loans the replay publisher and subscriber keep a copy of, as the session's above.
    same_size!(
        view::pubsub::z_loaned_publisher_t,
        crate::pubsub::z_loaned_publisher_t
    );
    same_size!(
        view::pubsub::z_loaned_subscriber_t,
        crate::pubsub::z_loaned_subscriber_t
    );
    same_fields!(view::zid::z_id_t, crate::zid::z_id_t; id);
    same_size!(
        view::ext_interface::zext_after_answer_t,
        crate::ext_interface::zext_after_answer_t
    );
    same_fields!(
        view::ext_interface::zext_after_answer_t,
        crate::ext_interface::zext_after_answer_t;
        run, context, reserved_next, reserved_waits, awaits
    );
    same_size!(
        view::ext_interface::zext_after_answer_link_t,
        crate::ext_interface::zext_after_answer_link_t
    );
    same_fields!(
        view::ext_interface::zext_after_answer_link_t,
        crate::ext_interface::zext_after_answer_link_t;
        after, publisher, link, reserved_words, reserved, passes_from, gives_up
    );
    same_size!(view::query::z_owned_query_t, crate::query::z_owned_query_t);
    same_size!(
        view::pubsub::z_owned_closure_sample_t,
        crate::pubsub::z_owned_closure_sample_t
    );
    same_size!(
        view::pubsub::z_owned_subscriber_t,
        crate::pubsub::z_owned_subscriber_t
    );
    same_size!(
        view::query::z_owned_closure_query_t,
        crate::query::z_owned_closure_query_t
    );
    same_size!(
        view::query::z_owned_queryable_t,
        crate::query::z_owned_queryable_t
    );
    same_size!(
        view::cancellation::z_owned_cancellation_token_t,
        crate::cancellation::z_owned_cancellation_token_t
    );
    same_size!(
        view::get::z_owned_closure_reply_t,
        crate::get::z_owned_closure_reply_t
    );
    same_size!(
        view::get::z_query_consolidation_t,
        crate::get::z_query_consolidation_t
    );
    same_fields!(view::get::z_query_consolidation_t, crate::get::z_query_consolidation_t; mode);
    same_size!(view::get::z_get_options_t, crate::get::z_get_options_t);
    same_fields!(
        view::get::z_get_options_t,
        crate::get::z_get_options_t;
        payload,
        encoding,
        consolidation,
        congestion_control,
        priority,
        is_express,
        target,
        timeout_ms,
        attachment,
        accept_replies,
    );
    // A block, as above.
    #[cfg(feature = "locality-options-query")]
    {
        same_fields!(view::get::z_get_options_t, crate::get::z_get_options_t; allowed_destination);
    }
    #[cfg(feature = "unstable-api")]
    same_fields!(
        view::get::z_get_options_t,
        crate::get::z_get_options_t;
        source_info,
        cancellation_token
    );
    same_size!(
        view::get_end::zext_get_options_t,
        crate::get_end::zext_get_options_t
    );
    same_fields!(
        view::get_end::zext_get_options_t,
        crate::get_end::zext_get_options_t;
        reserved_size,
        links,
        ended,
        destination,
        fallback,
        reserved,
        report,
        reserved_report,
    );
    same_size!(
        view::decl_watch::zext_declaration_event_t,
        crate::decl_watch::zext_declaration_event_t
    );
    same_fields!(
        view::decl_watch::zext_declaration_event_t,
        crate::decl_watch::zext_declaration_event_t;
        reserved_size,
        kind,
        entity,
        zid_len,
        reserved,
        struct_size,
        id,
        keyexpr,
        keyexpr_len,
        zid,
        phase,
        reserved_tail,
    );
    same_size!(
        view::decl_watch::zext_owned_declaration_listener_t,
        crate::decl_watch::zext_owned_declaration_listener_t
    );
    same_fields!(
        view::decl_watch::zext_owned_declaration_listener_t,
        crate::decl_watch::zext_owned_declaration_listener_t;
        _handle,
        _pad
    );
    same_size!(
        view::decl_watch::zext_owned_closure_declaration_event_t,
        crate::decl_watch::zext_owned_closure_declaration_event_t
    );
    same_fields!(
        view::decl_watch::zext_owned_closure_declaration_event_t,
        crate::decl_watch::zext_owned_closure_declaration_event_t;
        context,
        call,
        drop
    );
}

#[test]
fn every_constant_the_view_states_is_the_core_s() {
    use crate::ext_interface as core_ext;
    use view::ext_interface as view_ext;

    assert_eq!(
        (
            view_ext::ZEXT_INTERFACE_MAJOR,
            view_ext::ZEXT_INTERFACE_MINOR
        ),
        (
            core_ext::ZEXT_INTERFACE_MAJOR,
            core_ext::ZEXT_INTERFACE_MINOR
        )
    );
    assert_eq!(
        [
            view_ext::ZEXT_INTERFACE_CALL_PROGRAM,
            view_ext::ZEXT_INTERFACE_CALL_STEP,
            view_ext::ZEXT_INTERFACE_CALL_ASIDE
        ],
        [
            core_ext::ZEXT_INTERFACE_CALL_PROGRAM,
            core_ext::ZEXT_INTERFACE_CALL_STEP,
            core_ext::ZEXT_INTERFACE_CALL_ASIDE
        ]
    );
    assert_eq!(
        view_ext::ZEXT_REPLAY_SHAPE_FRAME_PER_SAMPLE,
        core_ext::ZEXT_REPLAY_SHAPE_FRAME_PER_SAMPLE
    );
    assert_eq!(
        view_ext::ZEXT_REPLAY_SHAPE_SEGMENTED,
        core_ext::ZEXT_REPLAY_SHAPE_SEGMENTED
    );
    assert_eq!(
        view_ext::ZEXT_REPLAY_LIVE_DELIVER,
        core_ext::ZEXT_REPLAY_LIVE_DELIVER
    );
    assert_eq!(
        view_ext::ZEXT_REPLAY_LIVE_HOLD_BACK,
        core_ext::ZEXT_REPLAY_LIVE_HOLD_BACK
    );
}

#[cfg(feature = "event-ring")]
#[test]
fn every_event_constant_the_view_states_is_the_core_s() {
    use crate::event_log as core_log;
    use view::event_log as view_log;

    assert_eq!(
        view_log::ZEXT_EVENT_LEVEL_LIBRARY,
        core_log::ZEXT_EVENT_LEVEL_LIBRARY
    );
    assert_eq!(
        view_log::ZEXT_EVENT_SOURCE_INSTANCE_KEY_DROPPED,
        core_log::ZEXT_EVENT_SOURCE_INSTANCE_KEY_DROPPED
    );
    assert_eq!(
        view_log::ZEXT_EVENT_INSTANCE_KEY_UNDECODABLE,
        core_log::ZEXT_EVENT_INSTANCE_KEY_UNDECODABLE
    );
    assert_eq!(
        view_log::ZEXT_EVENT_INSTANCE_KEY_ABSENT,
        core_log::ZEXT_EVENT_INSTANCE_KEY_ABSENT
    );
    assert_eq!(
        view_log::ZEXT_EVENT_INSTANCE_KEY_NOT_LISTED,
        core_log::ZEXT_EVENT_INSTANCE_KEY_NOT_LISTED
    );
}

#[cfg(feature = "replay-cache")]
#[test]
fn every_constant_the_replay_doors_read_is_the_core_s() {
    use crate::ext_interface as core_ext;
    use view::ext_interface as view_ext;

    assert_eq!(
        [
            view_ext::ZEXT_AFTER_ANSWER_OVER,
            view_ext::ZEXT_AFTER_ANSWER_ROOM,
            view_ext::ZEXT_AFTER_ANSWER_OVER_SHORT,
            view_ext::ZEXT_AFTER_ANSWER_PUTS,
            view_ext::ZEXT_AFTER_ANSWER_LEFT,
            view_ext::ZEXT_AFTER_ANSWER_AGAIN,
        ],
        [
            core_ext::ZEXT_AFTER_ANSWER_OVER,
            core_ext::ZEXT_AFTER_ANSWER_ROOM,
            core_ext::ZEXT_AFTER_ANSWER_OVER_SHORT,
            core_ext::ZEXT_AFTER_ANSWER_PUTS,
            core_ext::ZEXT_AFTER_ANSWER_LEFT,
            core_ext::ZEXT_AFTER_ANSWER_AGAIN,
        ]
    );
    assert_eq!(view::zid::Z_ID_SIZE, crate::zid::Z_ID_SIZE);
    assert_eq!(
        view::get::Z_CONSOLIDATION_MODE_NONE,
        crate::get::Z_CONSOLIDATION_MODE_NONE
    );
    assert_eq!(
        view::get::Z_QUERY_TARGET_ALL,
        crate::get::Z_QUERY_TARGET_ALL
    );
    assert_eq!(
        [
            view::get_end::ZEXT_GET_ANSWERED,
            view::get_end::ZEXT_GET_TIMED_OUT,
            view::get_end::ZEXT_GET_REFUSED,
        ],
        [
            crate::get_end::ZEXT_GET_ANSWERED,
            crate::get_end::ZEXT_GET_TIMED_OUT,
            crate::get_end::ZEXT_GET_REFUSED,
        ]
    );
    assert_eq!(
        view::decl_watch::ZEXT_DECLARATION_DECLARED,
        crate::decl_watch::ZEXT_DECLARATION_DECLARED
    );
    assert_eq!(
        view::decl_watch::ZEXT_DECLARATION_UNDECLARED,
        crate::decl_watch::ZEXT_DECLARATION_UNDECLARED
    );
    assert_eq!(
        view::decl_watch::ZEXT_DECLARATION_LOST,
        crate::decl_watch::ZEXT_DECLARATION_LOST
    );
    assert_eq!(
        view::decl_watch::ZEXT_DECLARATION_PHASE_INITIAL,
        crate::decl_watch::ZEXT_DECLARATION_PHASE_INITIAL
    );
    assert_eq!(
        view::decl_watch::ZEXT_ENTITY_QUERYABLE,
        crate::decl_watch::ZEXT_ENTITY_QUERYABLE
    );
}

/// The view answers through the core: the function named by the major version, imported by its
/// C name, is the core's own.
#[test]
fn the_view_s_import_of_the_major_version_reaches_the_core() {
    // SAFETY: an import of a function that takes nothing and reads a constant.
    let imported = unsafe { view::ext_interface::zext_interface_major_2() };
    assert_eq!(imported, crate::ext_interface::zext_interface_major_2());
}
