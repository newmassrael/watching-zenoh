// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a handshake's cookie costs the heap on the heap profile, in one place for the tests that
//! count a handshake's window.

use wz_session_core::policy::{HandshakeCookie, SessionPolicy};

/// Whether a handshake of a session of the build's own policy puts a cookie of any bytes on the
/// wire, `held` saying that its accept is held and mints no stateless one (`fixed_cookie`). A
/// cookie of any bytes is on the heap profile's heap: the one a stateless acceptor builds, and the
/// InitAck's and the OpenSyn's, which each end keeps for the handshake (`SessionBytes`). A held
/// accept that answers with the session's configured cookie, empty in these tests, puts none on the
/// wire, and its handshake costs the heap nothing on either profile.
pub fn cookie_has_bytes(held: bool) -> bool {
    !held
        || matches!(
            SessionPolicy::defaults().handshake_cookie(),
            HandshakeCookie::Drawn
        )
}
