// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The reply-keyexpr policy a query carries, which both ends of a query read: the requester
//! (`get`, `querier`) writes it, the responder (`queryable`) reads it.
//!
//! It is here and not in either half so that a build with only one of the two planes still
//! has it, and so does a build with neither: zenoh-pico's readers of a loaned query and its
//! constructor of the default policy name it in every build (`crate::lent_query`,
//! `crate::query_values`).

/// pico `z_reply_keyexpr_t` (`api/constants.h:288-290`): the reply-keyexpr
/// policy a query accepts, as wide as the target's C ABI makes it (`crate::c_enum`).
pub type z_reply_keyexpr_t = crate::c_enum::PicoEnum;
/// pico `Z_REPLY_KEYEXPR_ANY` — accept replies on any key (`constants.h:289`).
pub const Z_REPLY_KEYEXPR_ANY: z_reply_keyexpr_t = 0;
/// pico `Z_REPLY_KEYEXPR_MATCHING_QUERY` — accept only replies whose key
/// intersects the query's (`constants.h:290`).
pub const Z_REPLY_KEYEXPR_MATCHING_QUERY: z_reply_keyexpr_t = 1;

/// Whether a query's selector parameters carry the bare `_anyke` flag, pico's
/// `_z_parameters_has_anyke` (`vendor/zenoh-pico/src/utils/query_params.c` @
/// `bool _z_parameters_has_anyke(`): the one reader of the session core
/// ([`wz_session_core::selector_params::has_bare_flag`]), which the pico ABI's sessions read
/// their queries' acceptance by too (`ReplyKeyDialect::Pico`), so what this ABI writes and what
/// its sessions read cannot part.
///
/// A get reads it for the flag it appends (pico appends `_anyke` only where the caller wrote
/// none), and a query for the acceptance `z_query_accepts_replies` answers.
#[cfg(any(feature = "query", feature = "queryable"))]
pub(crate) fn parameters_has_anyke(parameters: &[u8]) -> bool {
    wz_session_core::selector_params::has_bare_flag(
        parameters,
        wz_session_core::selector_params::ANYKE_PARAM,
    )
}
