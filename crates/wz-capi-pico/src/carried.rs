// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What carries out the behaviours an open states: a pointer a behaviour, written into the config
//! by the door that opens it and read off it by the stage of the open that runs the behaviour. A
//! body reached through such a pointer alone is linked only into a program whose door states it.
//!
//! The one statement of a behaviour is the function that writes its pointer ([`Carry`]). A
//! behaviour a program names (`zext/behaviours.h`) holds that function, so naming it is what
//! links it; every other open states all of them ([`Carried::every`]). A config no door has
//! stated carries none.

/// The bodies the open of a config may run, each none where its door did not state it.
#[derive(Clone, Copy, Default)]
pub(crate) struct Carried {
    /// What makes a `tls/` link's channel of a pre-shared key (`pre-shared-keys`); a build with
    /// no key exchange hands none whatever states it.
    #[cfg(any(feature = "tls-mbedtls", feature = "transport-link-tls"))]
    pub(crate) pre_shared_keys: wz_capi_coop::tls::PreSharedKeys<wz_capi_coop::tls::DefaultChannel>,
    /// What makes a `dtls/` link's sessions and ports (`dial-dtls`, `listen-dtls`).
    #[cfg(feature = "link-dtls")]
    pub(crate) dtls: crate::coop_host::DtlsCalls<crate::session::SessionClockOf>,
}

/// State the dial of a `dtls/` endpoint.
pub(crate) fn dial_dtls(carried: &mut Carried) {
    #[cfg(feature = "link-dtls")]
    carried.dtls.state_dial();
    #[cfg(not(feature = "link-dtls"))]
    let _ = carried;
}

/// State the listener of a `dtls/` endpoint.
pub(crate) fn listen_dtls(carried: &mut Carried) {
    #[cfg(feature = "link-dtls")]
    carried.dtls.state_listen();
    #[cfg(not(feature = "link-dtls"))]
    let _ = carried;
}

/// The statement of one behaviour: its pointer written into a [`Carried`].
#[cfg(feature = "open-named")]
pub(crate) type Carry = fn(&mut Carried);

/// A behaviour with no body of its own behind a pointer: it is judged by name alone.
#[cfg(feature = "open-named")]
pub(crate) fn nothing(_carried: &mut Carried) {}

/// State the pre-shared keys.
pub(crate) fn pre_shared_keys(carried: &mut Carried) {
    #[cfg(any(feature = "tls-mbedtls", feature = "transport-link-tls"))]
    {
        carried.pre_shared_keys =
            wz_capi_coop::tls::own_keys::<wz_capi_coop::tls::DefaultChannel>();
    }
    #[cfg(not(any(feature = "tls-mbedtls", feature = "transport-link-tls")))]
    let _ = carried;
}

impl Carried {
    /// Every behaviour, as an open that does not name them states.
    pub(crate) fn every() -> Self {
        let mut carried = Self::default();
        pre_shared_keys(&mut carried);
        dial_dtls(&mut carried);
        listen_dtls(&mut carried);
        carried
    }
}
