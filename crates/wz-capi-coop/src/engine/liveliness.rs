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
use wz_capi_port::SubId;
use wz_runtime_coop::ClockSource;
use wz_session_core::session_tables::WireForm;

#[allow(unused_imports)]
use crate::prelude::*;

/// One of the session's own liveliness subscribers, as a row of the session's tables holds it: the
/// row keeps the key it hears, the declaration its Interest names the key by, which it holds, and
/// whether it asked for the tokens alive at its declaration, and this the rest the session knows
/// of it, its callback. The subscriber is that one row (`docs/c-abi-architecture.md`, P1), and so
/// is its callback's life (P11): a call is begun on the row's latch with the session held and made
/// after it, and an undeclared row is let go of by whoever sees its last call end.
pub(crate) type LivelinessRow<Abi> = super::RowRecord<
    <Abi as wz_session_core::callbacks::AbiCallbacks>::Liveliness,
    super::LivelinessShown,
>;

/// Send the Interest of liveliness subscriber `id` on `keyexpr` over `actions`: the tokens to
/// come, and with `history` the ones alive now, its key named as the session's tables name it
/// (`form`) or as the link's key-wire form says, `beside` in its frame where it has one: whether
/// the link took it.
pub(super) fn ask<C: ClockSource + 'static, D: ?Sized + DynSink>(
    actions: &LinkActions<C, D>,
    id: SubId,
    keyexpr: &str,
    form: WireForm<'_>,
    history: bool,
    beside: Option<&wz_session_core::session_tables::told::KeyBeside<'_>>,
) -> bool {
    let own = (
        form.mapping,
        Some(form.suffix).filter(|rest| !rest.is_empty()),
    );
    let (mapping_id, suffix) = super::names_on_link(actions, keyexpr, own);
    actions
        .send_interest(
            u64::from(id),
            wz_session_core::session_actions::InterestAsk::tokens(history, true),
            mapping_id,
            suffix,
            beside,
        )
        .is_ok()
}
