// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a door states of an entity it declares past its key: the ask of an entity whose row
//! keeps a callback ([`ListenerAsk`], of the callbacks [`OrderCallback`] names), the write filter of a publisher or a querier
//! ([`FilterOrder`]), and what a declaration refused answers ([`DeclareRefusal`]). The key step
//! both are declared with is the session's tables' own
//! (`wz_session_core::session_tables::own_key`).

use wz_session_core::callbacks::AbiCallbacks;
use wz_session_core::declare_form::InterestAsk;
use wz_session_core::locality::Locality;
use wz_session_core::row_callback::EntityCallback;

use crate::{EngineCallbacks, FilterPlane, PortCallbacks, Refusal, WireKey};

pub use wz_session_core::session_tables::own_key::{non_wild_prefix, HeldDeclaration, OwnPrefix};
pub use wz_session_core::session_tables::ListenerAsk;

/// The callbacks an ask of an engine's callback set holds, a kind's only where the port states
/// that kind (`queryable`, `liveliness`): elsewhere the kind's type is
/// [`core::convert::Infallible`], so an order of it cannot be made and every arm that reads it is
/// left out of the build.
pub trait OrderCallbacks {
    /// A queryable's.
    type Queryable;
    /// A liveliness subscriber's.
    type Liveliness;
    /// What stands for a liveliness token, which calls nothing.
    type Token;
}

impl<A: EngineCallbacks> OrderCallbacks for A {
    #[cfg(feature = "queryable")]
    type Queryable = <A as AbiCallbacks>::Queryable;
    #[cfg(not(feature = "queryable"))]
    type Queryable = core::convert::Infallible;
    #[cfg(feature = "liveliness")]
    type Liveliness = <A as AbiCallbacks>::Liveliness;
    #[cfg(not(feature = "liveliness"))]
    type Liveliness = core::convert::Infallible;
    #[cfg(feature = "liveliness")]
    type Token = ();
    #[cfg(not(feature = "liveliness"))]
    type Token = core::convert::Infallible;
}

/// The callback an entity's ask hands its row, of the callback set `A` of the engine the ask is
/// handed to ([`crate::SessionApi::Callbacks`]): the port's own unless the engine names another.
///
/// A kind beside the subscriber is stated only in a build with its capability (`queryable`,
/// `liveliness`), so an ask no engine of the build serves cannot be made. An engine that keeps a
/// body per kind matches it whole ([`ListenerAsk::into_callback`]), and refuses a kind it does
/// not serve, which another crate of the same build may have turned on.
pub type OrderCallback<A = PortCallbacks> = EntityCallback<
    <A as AbiCallbacks>::Sample,
    <A as OrderCallbacks>::Liveliness,
    <A as OrderCallbacks>::Token,
    <A as OrderCallbacks>::Queryable,
>;

/// Why an entity's declaration on its own key declared nothing, by the step that refused: an ABI
/// answers a refused declaration of the key at the key's own door, and a refused entity at the
/// entity's. Either way nothing is held and nothing stays declared.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeclareRefusal {
    /// The declaration of the entity's own key: a key longer than a row of the session holds
    /// ([`Refusal::KeyTooLong`]), or one the session refused to declare.
    Key(Refusal),
    /// The entity itself, its key's declaration given back.
    Entity(Refusal),
    /// The entity's own id, which an entity numbered apart from its row takes between its key
    /// and its write filter: the session has handed out every one. Its key's declaration given
    /// back.
    Id,
    /// The session's links, before anything is declared: they were lost and the session refuses a
    /// write to them, and the declaration is one its ABI fails with its first send
    /// (`KeyStated::needs_link`).
    Unlinked,
}

/// The write filter [`crate::SessionApi::declare_write_filter_on_link_set`] declares, as
/// [`crate::SessionApi::declare_write_filter`]'s arguments name it: what it counts, its key, the
/// declaration the key is named by, its Interest, whose declarations count, and the schema its
/// record keeps.
#[derive(Clone, Copy)]
pub struct FilterOrder<'a> {
    /// What the filter counts.
    pub plane: FilterPlane,
    /// The entity's key.
    pub keyexpr: &'a str,
    /// The key as the wire names it, with the declaration the record holds.
    pub wire: &'a WireKey,
    /// The Interest the filter asks, `None` for one it does not ask.
    pub ask: Option<InterestAsk<'a>>,
    /// Where the filter's entity sends, which says whose declarations count
    /// ([`crate::SessionApi::declare_write_filter`]).
    pub destination: Locality,
    /// The schema of the encoding the entity is declared with.
    pub schema: Option<&'a [u8]>,
}

#[cfg(test)]
mod tests {
    use super::{non_wild_prefix, OwnPrefix};

    /// A build with neither `queryable` nor `liveliness` orders a subscriber alone, and hands it back
    /// whole: its origin, and its callback, let go of once with what holds it. Turned red by an order
    /// that loses its origin or drops its callback on the way.
    #[cfg(not(any(feature = "queryable", feature = "liveliness")))]
    #[test]
    fn a_build_without_the_other_kinds_orders_a_subscriber_alone() {
        use core::sync::atomic::{AtomicUsize, Ordering};
        use wz_session_core::locality::Locality;
        use wz_session_core::row_callback::EntityCallback;
        use wz_session_core::sink::SampleRef;

        use super::{ListenerAsk, OrderCallback};
        use crate::SubscriberSink;

        static DROPPED: AtomicUsize = AtomicUsize::new(0);
        unsafe fn ignore(_context: *mut core::ffi::c_void, _sample: &SampleRef<'_>) {}
        unsafe fn count_drop(_context: *mut core::ffi::c_void) {
            DROPPED.fetch_add(1, Ordering::SeqCst);
        }
        // SAFETY: `ignore` reads nothing and `count_drop` only counts, from any thread.
        let sink = unsafe { SubscriberSink::raw(ignore, core::ptr::null_mut(), Some(count_drop)) };
        let order: ListenerAsk<OrderCallback> = ListenerAsk::subscriber(Locality::Remote, sink);
        assert_eq!(order.origin(), Locality::Remote);
        // Irrefutable only while the build states no other kind, so one that could fails here.
        let EntityCallback::Samples(sink) = order.into_callback();
        assert_eq!(
            DROPPED.load(Ordering::SeqCst),
            0,
            "the callback is handed on"
        );
        drop(sink);
        assert_eq!(DROPPED.load(Ordering::SeqCst), 1, "and let go of once");
    }

    /// An order states its kind as the row reads it, and is taken apart by that kind
    /// with its facts and its callback, which is let go of once. Turned red by an order that states
    /// another kind, or loses its origin or its callback on the way.
    #[test]
    fn an_order_states_its_kind_and_is_taken_apart_by_it() {
        use core::sync::atomic::{AtomicUsize, Ordering};
        use wz_session_core::locality::Locality;
        use wz_session_core::row_callback::{EntityCallback, ListenerKind};
        use wz_session_core::sink::SampleRef;

        use super::{ListenerAsk, OrderCallback};
        use crate::SubscriberSink;

        static DROPPED: AtomicUsize = AtomicUsize::new(0);
        unsafe fn ignore(_context: *mut core::ffi::c_void, _sample: &SampleRef<'_>) {}
        unsafe fn count_drop(_context: *mut core::ffi::c_void) {
            DROPPED.fetch_add(1, Ordering::SeqCst);
        }
        // SAFETY: `ignore` reads nothing and `count_drop` only counts, from any thread.
        let sink = unsafe { SubscriberSink::raw(ignore, core::ptr::null_mut(), Some(count_drop)) };
        let order: ListenerAsk<OrderCallback> = ListenerAsk::subscriber(Locality::Remote, sink);
        assert_eq!(order.kind(), ListenerKind::Samples);
        assert_eq!(order.origin(), Locality::Remote);
        #[allow(irrefutable_let_patterns)]
        let EntityCallback::Samples(sink) = order.into_callback() else {
            panic!("a subscriber's order taken apart as another kind");
        };
        assert_eq!(
            DROPPED.load(Ordering::SeqCst),
            0,
            "the callback is handed on"
        );
        drop(sink);
        assert_eq!(DROPPED.load(Ordering::SeqCst), 1, "and let go of once");
        #[cfg(feature = "liveliness")]
        {
            let token: ListenerAsk<OrderCallback> = ListenerAsk::token(());
            assert!(matches!(token.into_callback(), EntityCallback::Token(())));
        }
    }

    /// zenoh-pico's `_z_keyexpr_non_wild_prefix_len`, case by case: up to the `/` before the
    /// first `*`, the whole key without one, nothing when the key opens wild.
    #[test]
    fn the_non_wild_prefix_stops_at_the_chunk_before_the_first_star() {
        assert_eq!(non_wild_prefix("demo/kd/sub/**"), "demo/kd/sub");
        assert_eq!(non_wild_prefix("demo/kd/qbl/*/x"), "demo/kd/qbl");
        assert_eq!(non_wild_prefix("demo/kd/pub"), "demo/kd/pub");
        assert_eq!(non_wild_prefix("**"), "");
        assert_eq!(non_wild_prefix("a/b$*/c"), "a");
    }

    /// The non-wild prefix is cut at the `/` before the first `*` whatever the chunks before
    /// it hold, multi-byte characters included, and is the whole key or nothing at the two ends.
    #[test]
    fn the_non_wild_prefix_is_cut_at_a_boundary_of_the_text() {
        assert_eq!(
            non_wild_prefix("d\u{e9}mo/\u{d55c}/sub/**"),
            "d\u{e9}mo/\u{d55c}/sub"
        );
        assert_eq!(non_wild_prefix("\u{d55c}/*"), "\u{d55c}");
        assert_eq!(non_wild_prefix("\u{d55c}\u{ae00}"), "\u{d55c}\u{ae00}");
        assert_eq!(non_wild_prefix("*/a"), "");
        assert_eq!(non_wild_prefix("a*/b"), "");
        assert_eq!(non_wild_prefix(""), "");
    }

    /// The whole key's declaration covers the whole key, wild chunks and all; the non-wild one
    /// stops before them, and the rest is what it leaves, so the two parts make the key. Turned
    /// red by a `split` that reads the two the same, or a rest that is not the key's end.
    #[test]
    fn a_whole_declaration_covers_the_wild_chunks_and_a_non_wild_one_stops_before_them() {
        assert_eq!(OwnPrefix::Whole.split("demo/a/**"), ("demo/a/**", ""));
        assert_eq!(OwnPrefix::NonWild.split("demo/a/**"), ("demo/a", "/**"));
        assert_eq!(OwnPrefix::NonWild.split("demo/a"), ("demo/a", ""));
        assert_eq!(OwnPrefix::NonWild.split("**"), ("", "**"));
        assert_eq!(
            OwnPrefix::NonWild.split("d\u{e9}mo/\u{d55c}/*"),
            ("d\u{e9}mo/\u{d55c}", "/*")
        );
    }
}
