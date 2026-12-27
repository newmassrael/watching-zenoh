// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A door that refuses its call has taken every value the program moved into it: a closure's
//! `drop(context)` has run once when the call returns, and the slot of each moved value reads as
//! its gravestone. The refusals here are the ones a door answers before it reaches a session: no
//! place to write its handle to, no session, no closure. Each is turned red by a door that refuses
//! before it takes what it was handed ([`crate::abi::take`]). The one refusal that leaves the
//! program its value, as zenoh-c's does, is a scout's of a `what` that names no roles
//! ([`crate::scout::z_scout`]).

use std::ffi::c_void;
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};

use crate::result::{Z_ENULL, Z_OK};

/// A closure's `drop(context)` that counts itself in the test's counter.
unsafe extern "C" fn count_drop(context: *mut c_void) {
    // SAFETY: the context is the counter of the test, which outlives its closures.
    unsafe { &*(context as *const AtomicUsize) }.fetch_add(1, SeqCst);
}

/// Asserts that `$call`, handed `$moved`, a moved closure of `$Owned`, is refused with `Z_ENULL`,
/// has let go of the closure once when it returns, and leaves its slot the gravestone.
macro_rules! lets_its_closure_go {
    ($Owned:ident, |$moved:ident| $call:expr) => {{
        let dropped = AtomicUsize::new(0);
        let mut closure = $Owned {
            context: (&dropped as *const AtomicUsize).cast_mut().cast(),
            call: None,
            drop: Some(count_drop),
        };
        let $moved = (&mut closure as *mut $Owned).cast();
        // SAFETY: the closure is a live local moved in; every other argument is null, which the
        // door reads as one that is not there.
        let answered = unsafe { $call };
        let call = stringify!($call);
        assert_eq!(answered, Z_ENULL, "{call}");
        assert_eq!(dropped.load(SeqCst), 1, "{call}");
        assert!(
            closure.drop.is_none() && closure.context.is_null(),
            "{call}"
        );
    }};
}

/// A payload of the test's, whose slot tells whether a door took it.
#[cfg(feature = "query")]
fn payload() -> crate::abi::z_owned_bytes_t {
    let mut payload = crate::abi::z_owned_bytes_t::null_value();
    // SAFETY: a writable local and a live buffer.
    let made = unsafe { crate::bytes::z_bytes_copy_from_buf(&mut payload, b"moved".as_ptr(), 5) };
    assert_eq!(made, Z_OK);
    payload
}

/// A subscriber declared with nowhere to write its handle, plain, of tokens, advanced and
/// querying.
#[test]
fn a_subscriber_with_no_place_for_its_handle_lets_its_closure_go() {
    use crate::abi::z_owned_closure_sample_t;
    lets_its_closure_go!(z_owned_closure_sample_t, |moved| {
        crate::sub::z_declare_subscriber(null(), null_mut(), null(), moved, null_mut())
    });
    #[cfg(feature = "liveliness")]
    lets_its_closure_go!(z_owned_closure_sample_t, |moved| {
        crate::liveliness::z_liveliness_declare_subscriber(
            null(),
            null_mut(),
            null(),
            moved,
            null_mut(),
        )
    });
    #[cfg(all(feature = "advanced", not(feature = "zenoh-c-no-unstable-api")))]
    lets_its_closure_go!(z_owned_closure_sample_t, |moved| {
        crate::advanced::ze_declare_advanced_subscriber(
            null(),
            null_mut(),
            null(),
            moved,
            null_mut(),
        )
    });
    #[cfg(all(
        feature = "query",
        feature = "queryable",
        not(feature = "zenoh-c-no-unstable-api")
    ))]
    lets_its_closure_go!(z_owned_closure_sample_t, |moved| {
        crate::zenoh_ext::ze_declare_querying_subscriber(
            null(),
            null_mut(),
            null(),
            moved,
            null_mut(),
        )
    });
}

/// A queryable declared with nowhere to write its handle.
#[cfg(feature = "queryable")]
#[test]
fn a_queryable_with_no_place_for_its_handle_lets_its_closure_go() {
    use crate::abi::z_owned_closure_query_t;
    lets_its_closure_go!(z_owned_closure_query_t, |moved| {
        crate::query::z_declare_queryable(null(), null_mut(), null(), moved, null_mut())
    });
}

/// A matching listener declared with nowhere to write its handle, on each entity that has one.
#[test]
fn a_matching_listener_with_no_place_for_its_handle_lets_its_closure_go() {
    use crate::matching::z_owned_closure_matching_status_t;
    lets_its_closure_go!(z_owned_closure_matching_status_t, |moved| {
        crate::matching::z_publisher_declare_matching_listener(null(), null_mut(), moved)
    });
    #[cfg(feature = "query")]
    lets_its_closure_go!(z_owned_closure_matching_status_t, |moved| {
        crate::matching::z_querier_declare_matching_listener(null(), null_mut(), moved)
    });
    #[cfg(all(feature = "advanced", not(feature = "zenoh-c-no-unstable-api")))]
    lets_its_closure_go!(z_owned_closure_matching_status_t, |moved| {
        crate::matching::ze_advanced_publisher_declare_matching_listener(null(), null_mut(), moved)
    });
}

/// A listener of a session's links or transports declared with nowhere to write its handle.
#[cfg(not(feature = "zenoh-c-no-unstable-api"))]
#[test]
fn an_events_listener_with_no_place_for_its_handle_lets_its_closure_go() {
    use crate::events::{
        z_declare_link_events_listener, z_declare_transport_events_listener,
        z_owned_closure_link_event_t, z_owned_closure_transport_event_t,
    };
    lets_its_closure_go!(z_owned_closure_link_event_t, |moved| {
        z_declare_link_events_listener(null(), null_mut(), moved, null_mut())
    });
    lets_its_closure_go!(z_owned_closure_transport_event_t, |moved| {
        z_declare_transport_events_listener(null(), null_mut(), moved, null())
    });
}

/// A session's get with no closure takes the payload its options move.
#[cfg(feature = "query")]
#[test]
fn a_get_with_no_closure_takes_the_payload_its_options_move() {
    use crate::get::{z_get, z_get_options_default, z_get_options_t};
    let mut value = payload();
    // SAFETY: the options and the payload are live locals; every null is an argument not there.
    unsafe {
        let mut options: z_get_options_t = std::mem::zeroed();
        z_get_options_default(&mut options);
        options.payload = (&mut value as *mut crate::abi::z_owned_bytes_t).cast();
        assert_eq!(
            z_get(null(), null(), null(), null_mut(), &mut options),
            Z_ENULL
        );
        assert!(!crate::bytes::z_internal_bytes_check(&value));
    }
}

/// A querier's get with no closure takes the payload its options move.
#[cfg(feature = "query")]
#[test]
fn a_queriers_get_with_no_closure_takes_the_payload_its_options_move() {
    use crate::querier::{z_querier_get, z_querier_get_options_default, z_querier_get_options_t};
    let mut value = payload();
    // SAFETY: as the session's get.
    unsafe {
        let mut options: z_querier_get_options_t = std::mem::zeroed();
        z_querier_get_options_default(&mut options);
        options.payload = (&mut value as *mut crate::abi::z_owned_bytes_t).cast();
        assert_eq!(
            z_querier_get(null(), null(), null_mut(), &mut options),
            Z_ENULL
        );
        assert!(!crate::bytes::z_internal_bytes_check(&value));
    }
}

/// A querying subscriber's get on no subscriber takes the payload its options move.
#[cfg(all(
    feature = "query",
    feature = "queryable",
    not(feature = "zenoh-c-no-unstable-api")
))]
#[test]
fn a_get_on_no_querying_subscriber_takes_the_payload_its_options_move() {
    use crate::get::{z_get_options_default, z_get_options_t};
    let mut value = payload();
    // SAFETY: as the session's get.
    unsafe {
        let mut options: z_get_options_t = std::mem::zeroed();
        z_get_options_default(&mut options);
        options.payload = (&mut value as *mut crate::abi::z_owned_bytes_t).cast();
        assert_eq!(
            crate::zenoh_ext::ze_querying_subscriber_get(null(), null(), &mut options),
            Z_ENULL
        );
        assert!(!crate::bytes::z_internal_bytes_check(&value));
    }
}

/// A liveliness get with no closure takes the cancellation token its options move.
#[cfg(all(feature = "liveliness-get", not(feature = "zenoh-c-no-unstable-api")))]
#[test]
fn a_liveliness_get_with_no_closure_takes_its_token() {
    use crate::cancellation::{z_cancellation_token_new, z_owned_cancellation_token_t};
    use crate::liveliness::{
        z_liveliness_get, z_liveliness_get_options_default, z_liveliness_get_options_t,
    };
    // SAFETY: the options and the token are live locals; every null is an argument not there.
    unsafe {
        let mut token: z_owned_cancellation_token_t = std::mem::zeroed();
        assert_eq!(z_cancellation_token_new(&mut token), Z_OK);
        let mut options: z_liveliness_get_options_t = std::mem::zeroed();
        z_liveliness_get_options_default(&mut options);
        options.cancellation_token = (&mut token as *mut z_owned_cancellation_token_t).cast();
        assert_eq!(
            z_liveliness_get(null(), null(), null_mut(), &mut options),
            Z_ENULL
        );
        assert!(token.handle.is_null());
    }
}

/// A publisher declared with nowhere to write its handle, and one declared on no session, takes
/// the encoding its options move.
#[test]
fn a_refused_publisher_takes_the_encoding_its_options_move() {
    use crate::abi::{z_owned_encoding_t, z_owned_publisher_t};
    use crate::encoding::{z_encoding_from_str, z_internal_encoding_check};
    use crate::publisher::{
        z_declare_publisher, z_publisher_options_default, z_publisher_options_t,
    };
    let mut nowhere = z_owned_publisher_t::null_value();
    for publisher in [null_mut(), &mut nowhere as *mut z_owned_publisher_t] {
        // SAFETY: the options and the encoding are live locals; every null is an argument not
        // there.
        unsafe {
            let mut encoding: z_owned_encoding_t = std::mem::zeroed();
            let made = z_encoding_from_str(&mut encoding, c"text/plain;of-the-test".as_ptr());
            assert_eq!(made, Z_OK);
            let mut options: z_publisher_options_t = std::mem::zeroed();
            z_publisher_options_default(&mut options);
            options.encoding = (&mut encoding as *mut z_owned_encoding_t).cast();
            assert_eq!(
                z_declare_publisher(null(), publisher, null(), &mut options),
                Z_ENULL
            );
            assert!(!z_internal_encoding_check(&encoding));
        }
    }
}

/// Asserts that `$call`, handed `$config`, a moved config, is refused with `Z_ENULL` and has
/// taken it.
macro_rules! takes_its_config {
    (|$config:ident| $call:expr) => {{
        let mut config = crate::abi::z_owned_config_t::null_value();
        // SAFETY: a writable local.
        assert_eq!(
            unsafe { crate::config::z_config_default(&mut config) },
            Z_OK
        );
        let $config = (&mut config as *mut crate::abi::z_owned_config_t).cast();
        let call = stringify!($call);
        // SAFETY: the config is live, and every null is an argument not there.
        assert_eq!(unsafe { $call }, Z_ENULL, "{call}");
        // SAFETY: the slot, as the door left it.
        let held = unsafe { crate::config::z_internal_config_check(&config) };
        assert!(!held, "{call}");
    }};
}

/// An open with nowhere to write its session takes its config.
#[test]
fn an_open_with_no_place_for_its_session_takes_its_config() {
    takes_its_config!(|config| crate::session::z_open(null_mut(), config, null()));
}

/// A scout with no closure takes its config.
#[cfg(feature = "scout")]
#[test]
fn a_scout_with_no_closure_takes_its_config() {
    takes_its_config!(|config| crate::scout::z_scout(config, null_mut(), null()));
}

/// An open over a client storage that is not there takes its config.
#[cfg(all(
    feature = "zenoh-c-shared-memory",
    not(feature = "zenoh-c-no-unstable-api")
))]
#[test]
fn an_open_over_no_client_storage_takes_its_config() {
    let mut session = crate::abi::z_owned_session_t::null_value();
    takes_its_config!(|config| {
        crate::shm::z_open_with_custom_shm_clients(&mut session, config, null())
    });
}

/// The buffers of a provider with room for one at a time, which is how a test reads that a buffer
/// went back to it.
#[cfg(all(
    feature = "zenoh-c-shared-memory",
    not(feature = "zenoh-c-no-unstable-api")
))]
mod buffers {
    use super::{null_mut, Z_ENULL, Z_OK};
    use crate::shm::*;

    /// A provider's segment, and a buffer of which it holds one: its allocator keeps a part of the
    /// segment for its own words, so a buffer of the whole segment never fits.
    const SEGMENT: usize = 4096;
    const BUFFER: usize = 2048;

    struct OneAtATime(z_owned_shm_provider_t);

    impl OneAtATime {
        fn new() -> Self {
            let mut provider = z_owned_shm_provider_t::null_value();
            // SAFETY: a writable local.
            assert_eq!(
                unsafe { z_shm_provider_default_new(&mut provider, SEGMENT) },
                Z_OK
            );
            let made = Self(provider);
            let mut first = made.buffer();
            assert_eq!(
                made.asked().status,
                ZC_BUF_LAYOUT_ALLOC_STATUS_ALLOC_ERROR,
                "CONTROL: the provider has no second buffer while the first is out"
            );
            // SAFETY: this value's, dropped once.
            unsafe { z_shm_mut_drop((&mut first as *mut z_owned_shm_mut_t).cast()) };
            made
        }

        /// What the provider answers to a request for a buffer, those let go of collected first.
        fn asked(&self) -> z_buf_layout_alloc_result_t {
            // SAFETY: a zeroed result is one the door overwrites; the provider is live.
            unsafe {
                let mut got: z_buf_layout_alloc_result_t = std::mem::zeroed();
                z_shm_provider_alloc_gc(&mut got, z_shm_provider_loan(&self.0), BUFFER);
                got
            }
        }

        /// The provider's one buffer, which it has when none is out: one let go of comes back as the
        /// provider collects it, which this allocation asks of it.
        fn buffer(&self) -> z_owned_shm_mut_t {
            let got = self.asked();
            assert_eq!(got.status, ZC_BUF_LAYOUT_ALLOC_STATUS_OK, "none is out");
            got.buf
        }

        fn frozen(&self) -> z_owned_shm_t {
            let mut buffer = self.buffer();
            let mut frozen = z_owned_shm_t::null_value();
            // SAFETY: two live locals, the buffer moved.
            unsafe { z_shm_from_mut(&mut frozen, (&mut buffer as *mut z_owned_shm_mut_t).cast()) };
            assert!(!frozen.handle.is_null());
            frozen
        }

        /// Asserts that the buffer is back, and lets the provider go.
        fn has_its_buffer(mut self) {
            let mut last = self.buffer();
            // SAFETY: both are this value's, dropped once.
            unsafe {
                z_shm_mut_drop((&mut last as *mut z_owned_shm_mut_t).cast());
                z_shm_provider_drop((&mut self.0 as *mut z_owned_shm_provider_t).cast());
            }
        }
    }

    /// A buffer frozen to nowhere goes back to its provider.
    #[test]
    fn a_buffer_frozen_to_nowhere_is_given_back() {
        let provider = OneAtATime::new();
        let mut buffer = provider.buffer();
        // SAFETY: a live local moved in.
        unsafe { z_shm_from_mut(null_mut(), (&mut buffer as *mut z_owned_shm_mut_t).cast()) };
        assert!(buffer.handle.is_null());
        provider.has_its_buffer();
    }

    /// A buffer unfrozen to nowhere goes back to its provider, and is not handed back as one that
    /// could not be unfrozen.
    #[test]
    fn a_buffer_unfrozen_to_nowhere_is_given_back() {
        let provider = OneAtATime::new();
        let mut buffer = provider.frozen();
        let mut refused = z_owned_shm_t::null_value();
        let moved = (&mut buffer as *mut z_owned_shm_t).cast();
        // SAFETY: two live locals, the buffer moved in.
        let answered = unsafe { z_shm_mut_try_from_immut(null_mut(), moved, &mut refused) };
        assert_eq!(answered, Z_ENULL);
        assert!(buffer.handle.is_null() && refused.handle.is_null());
        provider.has_its_buffer();
    }

    /// A buffer made a payload nowhere goes back to its provider.
    #[test]
    fn a_buffer_made_a_payload_nowhere_is_given_back() {
        let provider = OneAtATime::new();
        let mut buffer = provider.frozen();
        let moved = (&mut buffer as *mut z_owned_shm_t).cast();
        // SAFETY: a live local moved in.
        assert_eq!(unsafe { z_bytes_from_shm(null_mut(), moved) }, Z_ENULL);
        assert!(buffer.handle.is_null());
        provider.has_its_buffer();
    }

    /// A client added to no list is taken.
    #[test]
    fn a_client_added_to_no_list_is_taken() {
        let mut client = z_owned_shm_client_t::null_value();
        // SAFETY: a writable local, then moved in.
        unsafe {
            z_posix_shm_client_new(&mut client);
            assert!(z_internal_shm_client_check(&client));
            let moved = (&mut client as *mut z_owned_shm_client_t).cast();
            assert_eq!(zc_shm_client_list_add_client(null_mut(), moved), Z_ENULL);
            assert!(!z_internal_shm_client_check(&client));
        }
    }
}
