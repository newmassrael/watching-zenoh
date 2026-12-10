// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The liveliness plane on the cooperative engine: the tokens the session holds, and the
//! subscribers that hear the ones its peer holds.
//!
//! A token is announced to the peer the session's link reaches, and again over each link that
//! comes up after; it is also registered with the observer's local tokens, so a peer that asks
//! for the tokens alive later is answered with it, as zenoh-pico keeps every token it declares
//! (`vendor/zenoh-pico/src/net/liveliness.c` @
//! `_z_declared_keyexpr_intmap_insert(&_Z_RC_IN_VAL(zn)->_local_tokens, id, ke_on_heap) == NULL) {`).
//!
//! A liveliness subscriber is a row of the session's tables ([`LivelinessRow`]), its id the one its
//! Interest carries, and its Interest is sent again over each new link where the session's dialect
//! asks a new link again (`WireDialect::asks_each_new_link`): always in zenoh's, and in zenoh-pico's
//! only from a client. What reaches its row
//! does so under the session's lock, and a C callback never runs there (decision D8), so the read
//! hands each token it reaches to the subscribers' rows itself, one row at a time with the session
//! let go of (`TakenAhead::tokens`): a token declared, retracted or gone with a lost link. The
//! tokens alive when the subscriber asked for its history are handed on the declaring thread.

use super::DynSink;
use super::LinkActions;
use wz_capi_port::{PortLiveliness, SubId, WireKey};
use wz_runtime_coop::ClockSource;
use wz_session_core::declare::liveliness_sample::LivelinessSample;
use wz_session_core::session_tables::WireForm;

#[allow(unused_imports)]
use crate::prelude::*;

/// One of the session's own liveliness subscribers, as a row of the session's tables holds it: the
/// row keeps the key it hears, the declaration its Interest names the key by, which it holds, and
/// whether it asked for the tokens alive at its declaration, and this the rest the session knows
/// of it, its callback. The subscriber is that one row (`docs/c-abi-architecture.md`, P1), and so
/// is its callback's life (P11): a call is begun on the row's latch with the session held and made
/// after it, and an undeclared row is let go of by whoever sees its last call end.
pub(crate) type LivelinessRow<Abi> = super::LatchedRow<
    <Abi as wz_session_core::callbacks::AbiCallbacks>::Liveliness,
    super::LivelinessShown,
>;

impl<V: PortLiveliness> super::LatchedRow<V, super::LivelinessShown> {
    /// Hand `sample` to the callback, unless the subscriber was undeclared since the call was
    /// begun: the one place a token's change is handed to a liveliness subscriber's callback.
    fn hand(&self, sample: LivelinessSample<'_>) {
        if !self.latch.retired() {
            self.sink.hand(sample);
        }
    }

    /// [`Self::hand`] of a token that reached the session through the leg `leg` names
    /// (`PortLiveliness::hand_through`): a face's place, or the session's own tokens'.
    fn hand_through(&self, leg: u64, sample: LivelinessSample<'_>) {
        if !self.latch.retired() {
            self.sink.hand_through(leg, sample);
        }
    }
}

/// Send the Interest of liveliness subscriber `id` on `keyexpr` over `actions`: the tokens to
/// come, and with `history` the ones alive now, its key named as the session's tables name it
/// (`form`) or as the link's key-wire form says: whether the link took it.
pub(super) fn ask<C: ClockSource + 'static, D: ?Sized + DynSink>(
    actions: &LinkActions<C, D>,
    id: SubId,
    keyexpr: &str,
    form: WireForm<'_>,
    history: bool,
) -> bool {
    let named = WireKey::aliased_tail(form.mapping, form.suffix.len());
    let wire = super::on_link(actions, keyexpr, &named);
    let (mapping_id, suffix) = wire.names_in(keyexpr);
    actions
        .send_interest_liveliness_subscriber(u64::from(id), history, mapping_id, suffix)
        .is_ok()
}

/// A call of a liveliness subscriber's callback the session began under its lock and a delivery
/// makes after it, as a subscriber's ([`super::SubscriberCall`]): where its row lies, and nothing
/// else. Each is ended once ([`Self::end`]), or its row would keep its slot for good.
#[must_use = "a call is ended, or its row is never let go of"]
pub(crate) struct LivelinessCall<V> {
    call: super::RowCall<V, super::LivelinessShown>,
}

impl<V: PortLiveliness> LivelinessCall<V> {
    /// `call`, begun on a liveliness subscriber's row.
    pub(crate) fn new(call: super::RowCall<V, super::LivelinessShown>) -> Self {
        Self { call }
    }

    /// The subscriber row whose column walks the row's changes, for a side row the engine hands by
    /// its route; none for a callback's.
    #[cfg(feature = "advanced")]
    pub(crate) fn route(&self) -> Option<wz_capi_port::EntityRow> {
        // SAFETY: as `Self::hand`'s.
        unsafe { self.call.0.as_ref() }.sink.column_route()
    }

    /// Whether the subscriber was undeclared since the call was begun.
    #[cfg(feature = "advanced")]
    pub(crate) fn retired(&self) -> bool {
        // SAFETY: as `Self::hand`'s.
        unsafe { self.call.0.as_ref() }.latch.retired()
    }

    /// Hand `sample` to the row's callback.
    pub(crate) fn hand(&self, sample: LivelinessSample<'_>) {
        // SAFETY: the row lies where the call began until its last call ended, and this one has
        // not; nothing writes a row's sink after it is declared.
        unsafe { self.call.0.as_ref() }.hand(sample);
    }

    /// Hand `sample`, a token that reached the session through the leg `leg` names, to the
    /// row's callback.
    pub(crate) fn hand_through(&self, leg: u64, sample: LivelinessSample<'_>) {
        // SAFETY: as `Self::hand`'s.
        unsafe { self.call.0.as_ref() }.hand_through(leg, sample);
    }

    /// End the call: what its ender does of the row, the last call of an undeclared subscriber
    /// letting it go (`SessionTables::release_entity_over`) or waking its undeclaration.
    pub(crate) fn end(self) -> super::CallEnd {
        // SAFETY: the row lies where the call began (the tables never move a row) and keeps its
        // slot until its last call ended, which this one is not yet; a call ends with no lock held
        // (`Latch::ENDS_HELD` is asserted false where the rows are chosen).
        unsafe { self.call.finish() }
    }
}
