// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! zenoh-pico's TLS keys read into the material a session's links are made of ([`SessionTls`]):
//! the session's twelve keys, and the same twelve a `tls/` endpoint states after its `#`, laid
//! over the session's for that endpoint's link, dialled or listened on. pico makes every `tls/`
//! link of a config merged this way, a key the locator states standing and the session's filling
//! each it leaves out (`vendor/zenoh-pico/src/link/unicast/tls.c` @
//! `static _z_config_t _z_tls_merge_config(`), and its listen reads the merged config as its dial
//! does (`vendor/zenoh-pico/src/link/unicast/tls.c` @
//! `ret = _z_listen_tls(&self->_socket._tls, &rep, &self->_endpoint._config);`).
//!
//! The key numbers and spellings are this ABI's knowledge, so the material is resolved here, path
//! or inline base64 to PEM bytes, once for the session and once for each endpoint that states keys
//! of its own; an engine only asks which of them a link is made of.
//!
//! [`SessionTls`]: wz_platform::tls_material::SessionTls

#[cfg(any(
    feature = "transport-link-tls",
    feature = "transport-link-quic",
    feature = "tls-mbedtls",
    feature = "device-requires"
))]
use crate::prelude::*;

#[cfg(any(
    feature = "transport-link-tls",
    feature = "transport-link-quic",
    feature = "tls-mbedtls"
))]
use crate::config::{
    Z_CONFIG_TLS_CONNECT_CERTIFICATE_BASE64_KEY, Z_CONFIG_TLS_CONNECT_CERTIFICATE_KEY,
    Z_CONFIG_TLS_CONNECT_PRIVATE_KEY_BASE64_KEY, Z_CONFIG_TLS_CONNECT_PRIVATE_KEY_KEY,
    Z_CONFIG_TLS_ENABLE_MTLS_KEY, Z_CONFIG_TLS_LISTEN_CERTIFICATE_BASE64_KEY,
    Z_CONFIG_TLS_LISTEN_CERTIFICATE_KEY, Z_CONFIG_TLS_LISTEN_PRIVATE_KEY_BASE64_KEY,
    Z_CONFIG_TLS_LISTEN_PRIVATE_KEY_KEY, Z_CONFIG_TLS_ROOT_CA_CERTIFICATE_BASE64_KEY,
    Z_CONFIG_TLS_ROOT_CA_CERTIFICATE_KEY, Z_CONFIG_TLS_VERIFY_NAME_ON_CONNECT_KEY,
};
#[cfg(any(feature = "transport-link-tls", feature = "tls-mbedtls"))]
use core::{mem::MaybeUninit, ptr::addr_of_mut};
#[cfg(any(
    feature = "transport-link-tls",
    feature = "transport-link-quic",
    feature = "tls-mbedtls"
))]
use wz_platform::secret_bytes::SecretBytes;
#[cfg(any(feature = "transport-link-tls", feature = "tls-mbedtls"))]
use wz_platform::tls_material::EndpointTls;
#[cfg(any(
    feature = "transport-link-tls",
    feature = "transport-link-quic",
    feature = "tls-mbedtls"
))]
use wz_platform::tls_material::TlsRole;
#[cfg(feature = "link-tls-psk")]
use wz_session_core::bounded::heap_copy;
#[cfg(any(feature = "transport-link-tls", feature = "tls-mbedtls"))]
use wz_session_core::bounded::heap_text_copy;
#[cfg(any(
    feature = "transport-link-tls",
    feature = "transport-link-quic",
    feature = "tls-mbedtls"
))]
use wz_session_core::endpoint::read_endpoint;
#[cfg(any(feature = "transport-link-tls", feature = "tls-mbedtls"))]
use wz_session_core::endpoint::EndpointView;
#[cfg(feature = "link-dtls")]
use wz_session_core::endpoint::Scheme;
#[cfg(any(feature = "transport-link-tls", feature = "tls-mbedtls"))]
use wz_session_core::locator_directory::LocatorText;
#[cfg(any(
    feature = "transport-link-tls",
    feature = "transport-link-quic",
    feature = "tls-mbedtls"
))]
use wz_session_core::locator_grammar::TLS_MATERIAL;
#[cfg(any(feature = "transport-link-tls", feature = "tls-mbedtls"))]
use wz_session_core::locator_grammar::{read_link_config_in, LinkConfigRead, PairRule};
#[cfg(feature = "link-tls-psk")]
use wz_session_core::locator_grammar::{LinkKey, TLS_PSK};

/// The session's key of each of zenoh-pico's `tls/` link's keys
/// ([`wz_session_core::locator_grammar::TLS_MATERIAL`]), in their order: the key of the session's config
/// the locator's key stands over where the link is made
/// (`vendor/zenoh-pico/src/link/unicast/tls.c` @ `static _z_config_t _z_tls_merge_config(`).
#[cfg(any(
    feature = "transport-link-tls",
    feature = "transport-link-quic",
    feature = "tls-mbedtls"
))]
const KEY_IDS: [u8; TLS_MATERIAL.len()] = [
    Z_CONFIG_TLS_ROOT_CA_CERTIFICATE_KEY,
    Z_CONFIG_TLS_ROOT_CA_CERTIFICATE_BASE64_KEY,
    Z_CONFIG_TLS_LISTEN_PRIVATE_KEY_KEY,
    Z_CONFIG_TLS_LISTEN_PRIVATE_KEY_BASE64_KEY,
    Z_CONFIG_TLS_LISTEN_CERTIFICATE_KEY,
    Z_CONFIG_TLS_LISTEN_CERTIFICATE_BASE64_KEY,
    Z_CONFIG_TLS_ENABLE_MTLS_KEY,
    Z_CONFIG_TLS_CONNECT_PRIVATE_KEY_KEY,
    Z_CONFIG_TLS_CONNECT_PRIVATE_KEY_BASE64_KEY,
    Z_CONFIG_TLS_CONNECT_CERTIFICATE_KEY,
    Z_CONFIG_TLS_CONNECT_CERTIFICATE_BASE64_KEY,
    Z_CONFIG_TLS_VERIFY_NAME_ON_CONNECT_KEY,
];

/// Whether `endpoint` is of a link whose config is TLS material: pico's `tls/` link, and with
/// `link-dtls` wz's `dtls/` link, whose material is a pre-shared key alone. Told by the bytes it
/// opens with, so the endpoints of no such link are cut no second time.
#[cfg(any(feature = "transport-link-tls", feature = "tls-mbedtls"))]
pub(crate) fn reads_tls_keys(endpoint: &str) -> bool {
    #[cfg(feature = "link-dtls")]
    if endpoint.starts_with("dtls/") {
        return true;
    }
    endpoint.starts_with("tls/")
}

/// Whether the `tls/` or `dtls/` endpoint `locator` runs the `dtls/` link, written so or stating
/// that transport.
#[cfg(all(
    feature = "open-named",
    any(feature = "transport-link-tls", feature = "tls-mbedtls")
))]
pub(crate) fn runs_dtls(locator: &str) -> bool {
    let view = read_endpoint(locator);
    let mut place = MaybeUninit::uninit();
    LocatorTls::read_in(locator, &view, &mut place).is_dtls()
}

/// Whether the `tls/` or `dtls/` endpoint `locator` states a key that only a link of a pre-shared
/// key has.
#[cfg(all(
    feature = "open-named",
    any(feature = "transport-link-tls", feature = "tls-mbedtls")
))]
pub(crate) fn names_psk(locator: &str) -> bool {
    #[cfg(feature = "link-tls-psk")]
    {
        let view = read_endpoint(locator);
        let mut place = MaybeUninit::uninit();
        LocatorTls::read_in(locator, &view, &mut place).states_psk()
    }
    #[cfg(not(feature = "link-tls-psk"))]
    {
        let _ = locator;
        false
    }
}

/// What a `tls/` endpoint's `#` config states of pico's twelve keys, read by the one reading of a
/// span (`wz_session_core::locator_grammar::read_link_config_in`) by the build's rule, with every key
/// a `tls/` text is read for (`wz_capi_coop::locator_text::tls_text_keys`), a value the rule takes
/// of a key given twice standing, and a config pico refuses told apart. The open refuses an endpoint
/// that states any other key, before a link is made of the material read here.
#[cfg(any(feature = "transport-link-tls", feature = "tls-mbedtls"))]
pub(crate) struct LocatorTls<'a> {
    /// The endpoint as it was written.
    endpoint: &'a str,
    /// The reading, whose words are the ones taken.
    read: LinkConfigRead<'a>,
    /// The locator is written `dtls/`, a link whose material is its pre-shared key or nothing.
    #[cfg(feature = "link-dtls")]
    dtls: bool,
}

#[cfg(any(feature = "transport-link-tls", feature = "tls-mbedtls"))]
impl<'a> LocatorTls<'a> {
    /// Read the config of `endpoint`, of which `view` is the reading, written at `place`, where the
    /// caller keeps it: the reading writes its words where they are kept, so no frame holds a copy
    /// of them to hand back. A place read into before is written whole again.
    pub(crate) fn read_in<'p>(
        endpoint: &'a str,
        view: &EndpointView<'a>,
        place: &'p mut MaybeUninit<Self>,
    ) -> &'p Self {
        let keys = wz_capi_coop::locator_text::tls_text_keys();
        let at = place.as_mut_ptr();
        // SAFETY: `at` is the place's own and every field is written once below before the value
        // is read; `MaybeUninit` has its value's layout, so the field is a place of its reading.
        unsafe {
            addr_of_mut!((*at).endpoint).write(endpoint);
            #[cfg(feature = "link-dtls")]
            addr_of_mut!((*at).dtls).write(view.scheme == Scheme::Dtls);
            read_link_config_in(
                view.config,
                keys,
                PairRule::OF_THE_BUILD,
                &mut *addr_of_mut!((*at).read).cast::<MaybeUninit<LinkConfigRead<'a>>>(),
            );
            place.assume_init_ref()
        }
    }

    /// Whether the locator states any of the keys, so that its link is made of material of its
    /// own.
    fn states_any(&self) -> bool {
        #[cfg(feature = "link-tls-psk")]
        if self.states_psk() {
            return true;
        }
        TLS_MATERIAL
            .iter()
            .any(|key| self.read.words.get(*key).is_some())
    }

    /// Whether the link is made of material of its own: its locator states some, or it is a
    /// `dtls/` one, which nothing of the session's makes.
    fn has_own(&self) -> bool {
        self.states_any() || self.is_dtls()
    }

    /// Whether the locator names a `dtls/` link, which is made of a pre-shared key or not at all:
    /// one written `dtls/`, or a `tls/` one whose transport is `dtls`.
    pub(crate) fn is_dtls(&self) -> bool {
        #[cfg(feature = "link-dtls")]
        {
            self.dtls || self.transport() == Some("dtls")
        }
        #[cfg(not(feature = "link-dtls"))]
        {
            false
        }
    }

    /// The value the locator states of the transport its link runs on
    /// (`wz_session_core::locator_grammar::TRANSPORT_KEY`).
    #[cfg(feature = "link-tls-psk")]
    fn transport(&self) -> Option<&'a str> {
        self.read.words.get(LinkKey::Transport)
    }

    /// The locator of the link the endpoint names, as the engine keeps it in the endpoint's row and
    /// the link's material is found by (`wz_capi_coop::open_source::row_text_into`), one past a row's
    /// room refused as pico's config refuses one it has no memory for
    /// ([`crate::result::Z_ERR_SYSTEM_OUT_OF_MEMORY`]). A transport other than
    /// `tls` and `dtls`, or `tls` on a `dtls/` locator, is a value pico's config refuses
    /// ([`crate::result::Z_ERR_CONFIG_INVALID_VALUE`]); `dtls` in a build without the `dtls/`
    /// link names a link the build has none of
    /// ([`crate::result::Z_ERR_CONFIG_LOCATOR_SCHEMA_UNKNOWN`]), as a `dtls/` locator does.
    /// The locator is written into `made`, handed empty.
    pub(crate) fn link_locator<'r>(
        &self,
        made: &'r mut LocatorText,
    ) -> Result<&'r str, crate::result::ZResult>
    where
        'a: 'r,
    {
        #[cfg(feature = "link-tls-psk")]
        match self.transport() {
            None => {}
            Some("tls") if !self.is_written_dtls() => {}
            Some("dtls") => {
                #[cfg(not(feature = "link-dtls"))]
                return Err(crate::result::Z_ERR_CONFIG_LOCATOR_SCHEMA_UNKNOWN);
            }
            Some(_) => return Err(crate::result::Z_ERR_CONFIG_INVALID_VALUE),
        }
        if !wz_capi_coop::open_source::row_text_into(self.endpoint, made) {
            return Err(crate::result::Z_ERR_SYSTEM_OUT_OF_MEMORY);
        }
        let made: &'r LocatorText = made;
        Ok(made.as_str())
    }

    /// Whether the session's keys fill those the locator leaves out: not of a link of a pre-shared
    /// key, whose locator's keys make the whole of it, nor of a `dtls/` one, which is of one or
    /// refused.
    fn merges(&self) -> bool {
        #[cfg(feature = "link-tls-psk")]
        if self.states_psk() {
            return false;
        }
        !self.is_dtls()
    }

    /// Whether the locator is written `dtls/`.
    #[cfg(feature = "link-tls-psk")]
    fn is_written_dtls(&self) -> bool {
        #[cfg(feature = "link-dtls")]
        {
            self.dtls
        }
        #[cfg(not(feature = "link-dtls"))]
        {
            false
        }
    }

    /// Whether the locator states a key that only a link of a pre-shared key has, either of
    /// [`TLS_PSK`] or the least version of TLS it takes, so that its link is made of one or its
    /// open is refused.
    #[cfg(feature = "link-tls-psk")]
    fn states_psk(&self) -> bool {
        TLS_PSK
            .iter()
            .chain(&[LinkKey::MinTlsVersion])
            .any(|key| self.read.words.get(*key).is_some())
    }

    /// Whether the link takes TLS 1.2 with a peer that speaks no TLS 1.3, by the least version the
    /// locator states (`wz_session_core::locator_grammar::MIN_TLS_VERSION_KEY`): `1.3`, as with
    /// none stated, or `1.2`. Any other value, `1.2` in a build with no exchange of a key on it,
    /// and either of a `dtls/` link, whose version is not TLS's, is one pico's config refuses.
    #[cfg(feature = "link-tls-psk")]
    fn takes_tls12(&self) -> Result<bool, LinkKey> {
        match self.read.words.get(LinkKey::MinTlsVersion) {
            None => Ok(false),
            Some("1.3") if !self.is_dtls() => Ok(false),
            #[cfg(feature = "link-tls-psk-legacy-suite")]
            Some("1.2") if !self.is_dtls() => Ok(true),
            Some(_) => Err(LinkKey::MinTlsVersion),
        }
    }

    /// The pre-shared key the locator states, `None` when it states no key of one
    /// ([`Self::states_psk`]).
    ///
    /// The two are read from the locator alone, never from the session's keys, and they make the
    /// whole of the link's material: no certificate is presented or verified. So a locator that
    /// states one without the other, a least version of TLS and neither or one no link takes
    /// ([`Self::takes_tls12`]), a key that is not hex of [`TlsPsk::KEY_MIN`] to
    /// [`TlsPsk::KEY_MAX`] bytes (an even count of digits), an identity of no bytes or more than
    /// [`TlsPsk::IDENTITY_MAX`], or either beside mutual TLS or any certificate or private key the
    /// locator states itself, is refused over the key this answers: a link asked for a key and a
    /// certificate at once would be made of neither as asked. The heap with no room for the two is
    /// answered as that.
    ///
    /// [`TlsPsk::KEY_MIN`]: wz_platform::tls_material::TlsPsk::KEY_MIN
    /// [`TlsPsk::KEY_MAX`]: wz_platform::tls_material::TlsPsk::KEY_MAX
    /// [`TlsPsk::IDENTITY_MAX`]: wz_platform::tls_material::TlsPsk::IDENTITY_MAX
    #[cfg(feature = "link-tls-psk")]
    fn psk(&self) -> Result<Option<wz_platform::tls_material::TlsPsk>, PskRefused> {
        use wz_platform::tls_material::TlsPsk;

        if !self.states_psk() {
            return Ok(None);
        }
        let word = |key| self.read.words.get(key).ok_or(key);
        let (key, identity) = (word(LinkKey::Psk)?, word(LinkKey::PskIdentity)?);
        for (id, own) in KEY_IDS.iter().zip(TLS_MATERIAL) {
            let beside = self.read.words.get(own).is_some_and(|value| {
                CERTIFICATE_KEYS.contains(id)
                    || *id == Z_CONFIG_TLS_ENABLE_MTLS_KEY && opt_is_true(value)
            });
            if beside {
                return Err(PskRefused::Over(own));
            }
        }
        let key = hex_bytes(key)?;
        if !(TlsPsk::KEY_MIN..=TlsPsk::KEY_MAX).contains(&key.len()) {
            return Err(PskRefused::Over(LinkKey::Psk));
        }
        if identity.is_empty() || identity.len() > TlsPsk::IDENTITY_MAX {
            return Err(PskRefused::Over(LinkKey::PskIdentity));
        }
        Ok(Some(TlsPsk {
            key: key.into(),
            identity: heap_copy(identity.as_bytes()).ok_or(PskRefused::NoMemory)?,
            takes_tls12: self.takes_tls12()?,
        }))
    }

    /// Which of the session's keys the locator states itself ([`key_bit`]).
    #[cfg(feature = "log-sink")]
    fn stated_keys(&self) -> u16 {
        let mut stated = 0u16;
        for (key, own) in KEY_IDS.into_iter().zip(TLS_MATERIAL) {
            if self.read.words.get(own).is_some() {
                stated |= key_bit(key);
            }
        }
        stated
    }

    /// The value the locator states of the session's `key`.
    fn get(&self, key: u8) -> Option<&'a str> {
        let slot = KEY_IDS.iter().position(|own| *own == key)?;
        self.read.words.get(*TLS_MATERIAL.get(slot)?)
    }
}

/// The ten keys of a certificate or a private key, each as a path or as base64: none of them is
/// stated beside a pre-shared key.
#[cfg(feature = "link-tls-psk")]
const CERTIFICATE_KEYS: [u8; 10] = [
    Z_CONFIG_TLS_ROOT_CA_CERTIFICATE_KEY,
    Z_CONFIG_TLS_ROOT_CA_CERTIFICATE_BASE64_KEY,
    Z_CONFIG_TLS_LISTEN_PRIVATE_KEY_KEY,
    Z_CONFIG_TLS_LISTEN_PRIVATE_KEY_BASE64_KEY,
    Z_CONFIG_TLS_LISTEN_CERTIFICATE_KEY,
    Z_CONFIG_TLS_LISTEN_CERTIFICATE_BASE64_KEY,
    Z_CONFIG_TLS_CONNECT_PRIVATE_KEY_KEY,
    Z_CONFIG_TLS_CONNECT_PRIVATE_KEY_BASE64_KEY,
    Z_CONFIG_TLS_CONNECT_CERTIFICATE_KEY,
    Z_CONFIG_TLS_CONNECT_CERTIFICATE_BASE64_KEY,
];

/// Why a locator's pre-shared key is not read ([`LocatorTls::psk`]).
#[cfg(feature = "link-tls-psk")]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PskRefused {
    /// The locator asks for no link a key makes, over this key of its.
    Over(LinkKey),
    /// The heap has no room for what it states.
    NoMemory,
}

#[cfg(feature = "link-tls-psk")]
impl From<LinkKey> for PskRefused {
    fn from(key: LinkKey) -> Self {
        Self::Over(key)
    }
}

/// The bytes the hex digits of `text` write, either case, two digits a byte; a text of an odd count
/// of digits, or one with any other character, is refused over the key.
#[cfg(feature = "link-tls-psk")]
fn hex_bytes(text: &str) -> Result<wz_platform::secret_bytes::WipedBytes, PskRefused> {
    let digit = |c: u8| {
        char::from(c)
            .to_digit(16)
            .and_then(|d| u8::try_from(d).ok())
    };
    let text = text.as_bytes();
    if !text.len().is_multiple_of(2) {
        return Err(PskRefused::Over(LinkKey::Psk));
    }
    let (pairs, _) = text.as_chunks::<2>();
    // Its room is made once, so no block a growing one left behind holds part of the key.
    let mut bytes = wz_platform::secret_bytes::WipedBytes::default();
    bytes
        .try_reserve_exact(pairs.len())
        .map_err(|_| PskRefused::NoMemory)?;
    for &[high, low] in pairs {
        let (high, low) = digit(high).zip(digit(low)).ok_or(LinkKey::Psk)?;
        bytes.push((high << 4) | low);
    }
    Ok(bytes)
}

/// pico's reading of a TLS key's yes or no (`vendor/zenoh-pico/src/link/transport/upper/tls_stream.c`
/// @ `static bool _z_opt_is_true(const char *val) {`): an empty value is yes, and a value is no
/// when it opens with `0`, `n`, `N`, `f` or `F`, whatever follows. So `"1"` and `"yes"` turn a
/// key on, and `"off"` does too.
#[cfg(any(
    feature = "transport-link-tls",
    feature = "transport-link-quic",
    feature = "tls-mbedtls"
))]
fn opt_is_true(value: &str) -> bool {
    !matches!(
        value.as_bytes().first(),
        Some(b'0' | b'n' | b'N' | b'f' | b'F')
    )
}

/// The twelve keys of one link as pico reads them after its merge: the locator's value of a key
/// when it states one, the session's otherwise.
#[cfg(any(
    feature = "transport-link-tls",
    feature = "transport-link-quic",
    feature = "tls-mbedtls"
))]
struct Keys<'a> {
    /// The session's config, none where it states no key of the twelve.
    cfg: Option<&'a crate::config::ConfigState>,
    /// The keys the link's locator states; none for the session's own material.
    #[cfg(any(feature = "transport-link-tls", feature = "tls-mbedtls"))]
    locator: Option<&'a LocatorTls<'a>>,
}

#[cfg(any(
    feature = "transport-link-tls",
    feature = "transport-link-quic",
    feature = "tls-mbedtls"
))]
impl<'a> Keys<'a> {
    /// `cfg` where it may state a key of the twelve, whose numbers follow one another, asked once:
    /// most sessions state none.
    fn stating(cfg: &'a crate::config::ConfigState) -> Option<&'a crate::config::ConfigState> {
        const FIRST: u8 = Z_CONFIG_TLS_ROOT_CA_CERTIFICATE_KEY;
        const LAST: u8 = Z_CONFIG_TLS_VERIFY_NAME_ON_CONNECT_KEY;
        cfg.entries.holds_any::<FIRST, LAST>().then_some(cfg)
    }

    /// The session's keys alone.
    fn of_session(cfg: &'a crate::config::ConfigState) -> Self {
        Self {
            cfg: Self::stating(cfg),
            #[cfg(any(feature = "transport-link-tls", feature = "tls-mbedtls"))]
            locator: None,
        }
    }

    /// The keys of a link of the endpoint `locator` was read from.
    #[cfg(any(feature = "transport-link-tls", feature = "tls-mbedtls"))]
    fn of_endpoint(cfg: &'a crate::config::ConfigState, locator: &'a LocatorTls<'a>) -> Self {
        Self {
            cfg: Self::stating(cfg),
            locator: Some(locator),
        }
    }

    /// The value of `key`: the locator's, else the session's.
    // Out of line: the material of one link asks some ten keys, and each inlined the search of the
    // locator's words. It is read once, as the session opens.
    #[inline(never)]
    fn get(&self, key: u8) -> Option<&'a str> {
        #[cfg(any(feature = "transport-link-tls", feature = "tls-mbedtls"))]
        if let Some(value) = self.locator.and_then(|own| own.get(key)) {
            return Some(value);
        }
        self.cfg?.get(key)
    }

    /// Whether the link is mutual TLS: off unless the key turns it on
    /// (`vendor/zenoh-pico/src/link/transport/upper/tls_stream.c` @
    /// `if (mtls_opt != NULL && _z_opt_is_true(mtls_opt)) {`).
    fn mutual(&self) -> bool {
        self.get(Z_CONFIG_TLS_ENABLE_MTLS_KEY)
            .is_some_and(opt_is_true)
    }

    /// The keys whose values a link that stands at `ends` is made of ([`key_bit`]), as [`resolve`]
    /// reads them: a listener's pair where one listens, a client's where one dials under mutual TLS,
    /// the roots where one dials or asks a client for a certificate, and a path only where its
    /// base64 form is not given.
    #[cfg(feature = "log-sink")]
    fn read_at(&self, ends: Ends) -> u16 {
        let mut read = 0;
        if ends.any() {
            read |= MUTUAL;
        }
        if ends.dial || ends.listen && self.mutual() {
            read |= key_bit(Z_CONFIG_TLS_ROOT_CA_CERTIFICATE_KEY)
                | key_bit(Z_CONFIG_TLS_ROOT_CA_CERTIFICATE_BASE64_KEY);
        }
        if ends.dial {
            read |= key_bit(Z_CONFIG_TLS_VERIFY_NAME_ON_CONNECT_KEY);
        }
        for (used, pair) in [
            (ends.listen, &LISTENER),
            (ends.dial && self.mutual(), &CLIENT),
        ] {
            for &(path, base64) in pair {
                if used {
                    let given = self.get(base64).is_some();
                    read |= key_bit(base64) | if given { 0 } else { key_bit(path) };
                }
            }
        }
        read
    }
}

/// The bit of `key`, one of the twelve of a TLS link's material, in a set of them: in their order,
/// which is that of [`TLS_MATERIAL`].
#[cfg(all(
    feature = "log-sink",
    any(
        feature = "transport-link-tls",
        feature = "transport-link-quic",
        feature = "tls-mbedtls"
    )
))]
const fn key_bit(key: u8) -> u16 {
    1u16.rotate_left(key.wrapping_sub(Z_CONFIG_TLS_ROOT_CA_CERTIFICATE_KEY) as u32)
}

/// The bit of `enable_mtls` ([`key_bit`]).
#[cfg(all(
    feature = "log-sink",
    any(
        feature = "transport-link-tls",
        feature = "transport-link-quic",
        feature = "tls-mbedtls"
    )
))]
const MUTUAL: u16 = key_bit(Z_CONFIG_TLS_ENABLE_MTLS_KEY);

/// Where one certificate value is read from.
#[cfg(any(
    feature = "transport-link-tls",
    feature = "transport-link-quic",
    feature = "tls-mbedtls"
))]
enum Source<'a> {
    /// A path the host reads the PEM from.
    File(&'a str),
    /// The PEM, base64-wrapped into the value.
    Base64(&'a str),
}

/// The source of a certificate chain or a key, given by `path_key` or by `base64_key`. The base64
/// form wins when both are given, as pico's loaders take it first and read the path only without
/// it (`vendor/zenoh-pico/src/link/transport/upper/tls_stream.c` @
/// `if (listen_key_base64 != NULL) {`, and the same for the client's chain and key), so a session
/// that states one form and a locator the other is read by the base64 one, whichever stated it.
#[cfg(any(
    feature = "transport-link-tls",
    feature = "transport-link-quic",
    feature = "tls-mbedtls"
))]
fn source<'a>(keys: &Keys<'a>, path_key: u8, base64_key: u8) -> (u8, Option<Source<'a>>) {
    match keys.get(base64_key) {
        Some(wrapped) => (base64_key, Some(Source::Base64(wrapped))),
        None => (path_key, keys.get(path_key).map(Source::File)),
    }
}

/// The PEM bytes of `source`: the file its path names to the C library's `fopen`, which is how
/// Mbed TLS opens it for zenoh-pico (`mbedtls_pk_load_file`, `mbedtls_x509_crt_parse_file`),
/// through `wz-tls-pem`, or the value base64-decoded ([`base64_pem`]). `key` is the one it was given
/// by, which a refusal tells the log ([`material_refused`]). A value that is given but cannot be
/// read or decoded is an error, never `None`: `None` means the config gave no such material, and a
/// corrupt one taken for that would open a session with less protection than was asked for.
#[cfg(any(
    feature = "transport-link-tls",
    feature = "transport-link-quic",
    feature = "tls-mbedtls"
))]
fn pem_of(
    (key, source): (u8, Option<Source<'_>>),
) -> Result<Option<Vec<u8>>, crate::result::ZResult> {
    use crate::result::Z_EINVAL;
    use wz_platform::file::{read_as_fopen, ReadRefused};
    use wz_session_core::link::LinkCauseKind;
    match source {
        None => Ok(None),
        Some(Source::File(path)) => {
            let bytes = read_as_fopen(path, usize::MAX).map_err(|refused| {
                let (native, why) = match refused {
                    ReadRefused::NoMemory => {
                        return material_unheld(key, "names a file the heap has no room for", path)
                    }
                    ReadRefused::Unreadable(native) => (native, "names a file that cannot be read"),
                    ReadRefused::PastBound => (0, "names a file that is too long"),
                };
                material_refused(Z_EINVAL, (LinkCauseKind::File, native), key, &why, path)
            })?;
            wz_tls_pem::pem_of_file(bytes).map(Some).map_err(|_| {
                let why = "names a file that is empty";
                material_refused(Z_EINVAL, (LinkCauseKind::File, 0), key, &why, path)
            })
        }
        Some(Source::Base64(b64)) => match base64_pem(b64) {
            Ok(Some(pem)) => Ok(Some(pem)),
            Ok(None) => {
                let cause = (LinkCauseKind::Config, 0);
                let why = "holds no base64 text";
                Err(material_refused(Z_EINVAL, cause, key, &why, ""))
            }
            Err(_) => Err(material_unheld(
                key,
                "holds a text the heap has no room for",
                "",
            )),
        },
    }
}

/// The name of `key`, one of the twelve, as a locator's config writes it.
#[cfg(any(
    feature = "transport-link-tls",
    feature = "transport-link-quic",
    feature = "tls-mbedtls"
))]
fn key_name(key: u8) -> &'static str {
    let mut named = KEY_IDS.iter().zip(TLS_MATERIAL);
    let found = named.find(|(id, _)| **id == key);
    found.map_or("", |(_, own)| own.name())
}

/// `code`, the answer of an open whose material `key` was given is not read, as it `why`: the log is
/// told so, and the call's cause is `cause`, as the code is one for every fault of the twelve keys.
/// `path` is shown but of a private key, where a program may have written the key itself.
#[cfg(any(
    feature = "transport-link-tls",
    feature = "transport-link-quic",
    feature = "tls-mbedtls"
))]
#[cold]
#[inline(never)]
fn material_refused(
    code: crate::result::ZResult,
    cause: (wz_session_core::link::LinkCauseKind, i32),
    key: u8,
    why: &dyn core::fmt::Display,
    path: &str,
) -> crate::result::ZResult {
    if wz_session_core::diag::Doublings::TELLS {
        let name = key_name(key);
        let private = [LISTENER, CLIENT]
            .iter()
            .any(|[_, (named, wrapped)]| [*named, *wrapped].contains(&key));
        if private || path.is_empty() {
            wz_session_core::diag_warn!("the key {name} {why}");
        } else {
            wz_session_core::diag_warn!("the key {name} {why}: {path}");
        }
    }
    #[cfg(feature = "call-cause")]
    {
        use crate::call_cause::{because, Why};
        because(code, Why::with_native(cause.0, cause.1))
    }
    #[cfg(not(feature = "call-cause"))]
    {
        let _ = cause;
        code
    }
}

/// The answer of an open the heap has no room for the material of, which `key` was given and `why`
/// says, as [`material_refused`] says it.
#[cfg(any(
    feature = "transport-link-tls",
    feature = "transport-link-quic",
    feature = "tls-mbedtls"
))]
#[cold]
#[inline(never)]
fn material_unheld(key: u8, why: &str, path: &str) -> crate::result::ZResult {
    let cause = (wz_session_core::link::LinkCauseKind::NoMemory, 0);
    let code = crate::result::Z_ERR_SYSTEM_OUT_OF_MEMORY;
    material_refused(code, cause, key, &why, path)
}

/// The PEM a base64 value wraps, decoded by the Mbed TLS the build's `tls/` link runs, as
/// zenoh-pico's link decodes it (`vendor/zenoh-pico/src/link/transport/upper/tls_stream.c` @
/// `static z_result_t _z_tls_decode_base64(`), so the library carries that one decoder; `None`
/// for a value that is not base64, and an error where the heap has no room for the PEM.
#[cfg(feature = "tls-mbedtls")]
fn base64_pem(b64: &str) -> Result<Option<Vec<u8>>, alloc::collections::TryReserveError> {
    wz_capi_coop::tls::decode_base64(b64.as_bytes())
}

/// The PEM a base64 value wraps, where the channel is rustls, whose library decodes no base64:
/// by `wz-tls-pem`, its surrounding whitespace trimmed.
#[cfg(all(
    any(feature = "transport-link-tls", feature = "transport-link-quic"),
    not(feature = "tls-mbedtls")
))]
fn base64_pem(b64: &str) -> Result<Option<Vec<u8>>, core::convert::Infallible> {
    let mut pem = wz_platform::secret_bytes::WipedBytes::default();
    let read = wz_tls_pem::pem_of_base64_into(b64, &mut pem);
    Ok(read.is_ok().then(|| core::mem::take(&mut *pem)))
}

/// The roots a link verifies its peer against: pico loads the file the path names and then the
/// base64 value into the one chain, so a link given both trusts the certificates of both
/// (`vendor/zenoh-pico/src/link/transport/upper/tls_stream.c` @
/// `static z_result_t _z_tls_load_ca_certificate(`), one bundle of the two here.
#[cfg(any(
    feature = "transport-link-tls",
    feature = "transport-link-quic",
    feature = "tls-mbedtls"
))]
fn roots_pem(keys: &Keys<'_>) -> Result<Option<Vec<u8>>, crate::result::ZResult> {
    const FILE: u8 = Z_CONFIG_TLS_ROOT_CA_CERTIFICATE_KEY;
    const WRAPPED: u8 = Z_CONFIG_TLS_ROOT_CA_CERTIFICATE_BASE64_KEY;
    let file = pem_of((FILE, keys.get(FILE).map(Source::File)))?;
    let inline = pem_of((WRAPPED, keys.get(WRAPPED).map(Source::Base64)))?;
    Ok(match (file, inline) {
        (Some(mut bundle), Some(inline)) => {
            let more = inline.len().saturating_add(1);
            if bundle.try_reserve_exact(more).is_err() {
                return Err(material_unheld(
                    WRAPPED,
                    "holds a text the heap has no room for",
                    "",
                ));
            }
            bundle.push(b'\n');
            bundle.extend_from_slice(&inline);
            Some(bundle)
        }
        (file, inline) => file.or(inline),
    })
}

/// The ends a link made of a material may stand at: what of its keys is read for it. A dial reads no
/// key of a listener's and a listener none of a client's, as each of pico's two opens loads its own
/// (`vendor/zenoh-pico/src/link/transport/upper/tls_stream.c` @
/// `static z_result_t _z_tls_load_listen_cert(`).
#[cfg(any(
    feature = "transport-link-tls",
    feature = "transport-link-quic",
    feature = "tls-mbedtls"
))]
#[derive(Clone, Copy)]
struct Ends {
    /// A link that dials is made of it.
    dial: bool,
    /// A link that listens is made of it.
    listen: bool,
    /// A link that dials is made of it, and trusts no roots but those the keys name: Mbed TLS's,
    /// as rustls holds the public authorities beside them.
    rooted: bool,
}

#[cfg(any(
    feature = "transport-link-tls",
    feature = "transport-link-quic",
    feature = "tls-mbedtls"
))]
impl Ends {
    /// The end of a link of an endpoint in `role`.
    #[cfg(any(feature = "transport-link-tls", feature = "tls-mbedtls"))]
    fn of(role: TlsRole) -> Self {
        let dial = role == TlsRole::Dial;
        Self {
            dial,
            listen: !dial,
            rooted: dial && cfg!(feature = "tls-mbedtls"),
        }
    }

    /// Whether any link is made of the material.
    fn any(self) -> bool {
        self.dial || self.listen
    }
}

/// The keys a chain or a private key is stated by: its path's, and its base64 form's.
#[cfg(any(
    feature = "transport-link-tls",
    feature = "transport-link-quic",
    feature = "tls-mbedtls"
))]
type Stated = (u8, u8);

/// The chain and the private key of a listener, and those a client presents under mutual TLS.
#[cfg(any(
    feature = "transport-link-tls",
    feature = "transport-link-quic",
    feature = "tls-mbedtls"
))]
const LISTENER: [Stated; 2] = [
    (
        Z_CONFIG_TLS_LISTEN_CERTIFICATE_KEY,
        Z_CONFIG_TLS_LISTEN_CERTIFICATE_BASE64_KEY,
    ),
    (
        Z_CONFIG_TLS_LISTEN_PRIVATE_KEY_KEY,
        Z_CONFIG_TLS_LISTEN_PRIVATE_KEY_BASE64_KEY,
    ),
];
#[cfg(any(
    feature = "transport-link-tls",
    feature = "transport-link-quic",
    feature = "tls-mbedtls"
))]
const CLIENT: [Stated; 2] = [
    (
        Z_CONFIG_TLS_CONNECT_CERTIFICATE_KEY,
        Z_CONFIG_TLS_CONNECT_CERTIFICATE_BASE64_KEY,
    ),
    (
        Z_CONFIG_TLS_CONNECT_PRIVATE_KEY_KEY,
        Z_CONFIG_TLS_CONNECT_PRIVATE_KEY_BASE64_KEY,
    ),
];

/// The chain and the private key `pair` states, where a link's end is made of them (`used`): none
/// is read otherwise.
#[cfg(any(
    feature = "transport-link-tls",
    feature = "transport-link-quic",
    feature = "tls-mbedtls"
))]
fn pair_pem(
    keys: &Keys<'_>,
    used: bool,
    pair: &[Stated; 2],
) -> Result<(Option<Vec<u8>>, Option<SecretBytes>), crate::result::ZResult> {
    if !used {
        return Ok((None, None));
    }
    let [chain, key] = *pair;
    let chain = pem_of(source(keys, chain.0, chain.1))?;
    Ok((
        chain,
        pem_of(source(keys, key.0, key.1))?.map(SecretBytes::from),
    ))
}

/// The material of the links that stand at `ends`, read from their twelve keys.
///
/// A listener's chain and key are read for a listener alone, and the client's for a dial under
/// mutual TLS, as pico loads them only then
/// (`vendor/zenoh-pico/src/link/transport/upper/tls_stream.c` @
/// `z_result_t ret_client = _z_tls_load_client_cert(sock->_tls_ctx, config);`), so a link without
/// it presents no client certificate whatever the keys name. The roots are read for both ends, as
/// both of pico's opens load them. The dial checks the server's name
/// unless the key says not to: pico's default is to check
/// (`vendor/zenoh-pico/src/link/transport/upper/tls_stream.c` @ `bool verify_name = true;`), and
/// the key turns it off only when its value reads as no ([`opt_is_true`]).
#[cfg(any(
    feature = "transport-link-tls",
    feature = "transport-link-quic",
    feature = "tls-mbedtls"
))]
fn resolve(
    keys: &Keys<'_>,
    ends: Ends,
) -> Result<wz_platform::tls_material::CapiTlsConfig, crate::result::ZResult> {
    let mut made = wz_platform::tls_material::CapiTlsConfig {
        verify_name_on_connect: keys
            .get(Z_CONFIG_TLS_VERIFY_NAME_ON_CONNECT_KEY)
            .is_none_or(opt_is_true),
        require_client_auth: keys.mutual(),
        // The session's policy, not the keys' material: the open states it over this
        // (`SessionTls::refuse_empty_roots`).
        refuse_empty_roots: false,
        // zenoh-pico states no key for it: its links close at no date.
        close_link_on_expiration: false,
        // A pre-shared key is read from an endpoint alone, never from these keys
        // (`LocatorTls::psk`); what these keys name is read next.
        ..Default::default()
    };
    read_named(keys, ends, &mut made)?;
    Ok(made)
}

/// Reads what the keys of `made`, the material of the links that stand at `ends`, name into it. A
/// refusal leaves there what was read before it.
// Each is read where it stays, so a refusal lets go of what was read in one place, the caller's.
#[cfg(any(
    feature = "transport-link-tls",
    feature = "transport-link-quic",
    feature = "tls-mbedtls"
))]
#[inline(never)]
fn read_named(
    keys: &Keys<'_>,
    ends: Ends,
    made: &mut wz_platform::tls_material::CapiTlsConfig,
) -> Result<(), crate::result::ZResult> {
    let client = (&mut made.connect_cert_pem, &mut made.connect_key_pem);
    let listener = (&mut made.listen_cert_pem, &mut made.listen_key_pem);
    for (used, pair, (chain, key)) in [
        (made.require_client_auth && ends.dial, &CLIENT, client),
        (ends.listen, &LISTENER, listener),
    ] {
        (*chain, *key) = pair_pem(keys, used, pair)?;
    }
    made.root_ca_pem = roots_pem(keys)?;
    Ok(())
}

/// The endpoints of `open`, each with its role and its row among the endpoints of that role the
/// engine is handed. The dials are those the open's one reading took (`read`), as their rows are
/// written; the listen locator is one whatever that reading made of it, and of a listen list each
/// address it took is one.
#[cfg(any(
    feature = "transport-link-tls",
    feature = "transport-link-quic",
    feature = "tls-mbedtls"
))]
fn endpoints<'r, 'a>(
    open: &'r crate::session::OpenConfig<'a>,
    read: &'r crate::session::ReadEndpoints<'a>,
) -> impl Iterator<Item = (TlsRole, usize, &'a str)> + 'r {
    let dials = read.dials.iter().enumerate();
    let dials = dials.map(|(row, dial)| (TlsRole::Dial, row, dial.written()));
    #[cfg(not(feature = "listen-set"))]
    let listens = open.listen.map(|endpoint| (TlsRole::Listen, 0, endpoint));
    // Each address the open binds, in the row the engine binds it in.
    #[cfg(feature = "listen-set")]
    let _ = open;
    #[cfg(feature = "listen-set")]
    let listens = read.listens.iter().enumerate();
    #[cfg(feature = "listen-set")]
    let listens = listens.map(|(row, listen)| (TlsRole::Listen, row, listen.written()));
    dials.chain(listens)
}

/// Whether `endpoint` is of a sealed link of the build: one that reads TLS material of its own
/// ([`reads_tls_keys`]), or a `quic/` one, made of the session's.
#[cfg(any(
    feature = "transport-link-tls",
    feature = "transport-link-quic",
    feature = "tls-mbedtls"
))]
fn is_sealed(endpoint: &str) -> bool {
    #[cfg(feature = "transport-link-quic")]
    let of_quic = endpoint.starts_with("quic");
    #[cfg(not(feature = "transport-link-quic"))]
    let of_quic = false;
    #[cfg(any(feature = "transport-link-tls", feature = "tls-mbedtls"))]
    let of_tls = reads_tls_keys(endpoint);
    #[cfg(not(any(feature = "transport-link-tls", feature = "tls-mbedtls")))]
    let of_tls = false;
    of_quic || of_tls
}

/// Those of [`endpoints`] whose links read TLS material ([`reads_tls_keys`]).
#[cfg(any(feature = "transport-link-tls", feature = "tls-mbedtls"))]
fn tls_endpoints<'r, 'a>(
    open: &'r crate::session::OpenConfig<'a>,
    read: &'r crate::session::ReadEndpoints<'a>,
) -> impl Iterator<Item = (TlsRole, usize, &'a str)> + 'r {
    endpoints(open, read).filter(|(_, _, endpoint)| reads_tls_keys(endpoint))
}

/// The ends at which a link of an endpoint `cfg` states is made of the session's own material, that
/// of an endpoint that states none of its own and of a `quic/` one, whose locator's keys are not
/// read; and whether a node no endpoint names may be dialled with it, which a session of no
/// endpoint finds by scouting and a gossiping peer is told of. Where there is none, that material
/// is not read, and a file of it that is not there refuses nothing: pico reads the keys of a link
/// as it makes it
/// (`vendor/zenoh-pico/src/link/unicast/tls.c` @ `static _z_config_t _z_tls_merge_config(`). An
/// endpoint that leaves a key out reads the session's of it with its own ([`endpoint_material`]),
/// which refuses as it does here.
#[cfg(any(feature = "transport-link-tls", feature = "tls-mbedtls"))]
// Out of line: the locator each endpoint is read into is let go before the caller reads on.
#[inline(never)]
fn session_ends<'a>(
    cfg: &crate::config::ConfigState,
    open: &crate::session::OpenConfig<'a>,
    read: &crate::session::ReadEndpoints<'a>,
) -> (Ends, bool) {
    let mut ends = Ends {
        dial: false,
        listen: false,
        rooted: false,
    };
    let finds = crate::session::names_no_link(cfg, open);
    #[cfg(feature = "gossip")]
    let finds = finds
        || !matches!(
            crate::gossip::policy_at_open(&cfg.policies.document_gossip(), open.dial_whatami),
            Ok(None)
        );
    let mut place = MaybeUninit::uninit();
    for (role, _, endpoint) in endpoints(open, read) {
        #[cfg(feature = "transport-link-quic")]
        let quic = endpoint.starts_with("quic");
        #[cfg(not(feature = "transport-link-quic"))]
        let quic = false;
        if quic
            || reads_tls_keys(endpoint)
                && !LocatorTls::read_in(endpoint, &read_endpoint(endpoint), &mut place).has_own()
        {
            let own = Ends::of(role);
            ends.dial |= own.dial;
            ends.listen |= own.listen;
            ends.rooted |= own.rooted && !quic;
        }
    }
    (ends, finds)
}

/// A build with no `tls/` link has no endpoint of material of its own: its `quic/` links are made
/// of the session's.
#[cfg(all(
    feature = "transport-link-quic",
    not(any(feature = "transport-link-tls", feature = "tls-mbedtls"))
))]
fn session_ends(
    _cfg: &crate::config::ConfigState,
    _open: &crate::session::OpenConfig<'_>,
    _read: &crate::session::ReadEndpoints<'_>,
) -> (Ends, bool) {
    let ends = Ends {
        dial: true,
        listen: true,
        rooted: false,
    };
    (ends, false)
}

/// Read the session's material in `keys` into `tls` for the `stated` ends, and for the dial of a
/// node it `finds`: one that cannot be read refuses the session where a stated end is made of it,
/// and the found node's dial alone where only that is, as pico reads the keys of that dial as it
/// makes it; want of memory, which says nothing of the keys, refuses the session either way. The
/// session is told of it here, in the library's log, before any node is found.
#[cfg(any(
    feature = "transport-link-tls",
    feature = "transport-link-quic",
    feature = "tls-mbedtls"
))]
fn read_session_material(
    keys: &Keys<'_>,
    (stated, finds): (Ends, bool),
    tls: &mut wz_platform::tls_material::SessionTls,
) -> Result<(), crate::result::ZResult> {
    use wz_platform::tls_material::SessionDial;
    let only_found = finds && !stated.dial;
    let ends = Ends {
        dial: stated.dial || finds,
        ..stated
    };
    if ends.any() {
        match resolve(keys, ends) {
            Ok(session) => {
                tls.session = session;
                if only_found {
                    tls.dial = SessionDial::Found;
                }
            }
            Err(refused) if only_found && refused != crate::result::Z_ERR_SYSTEM_OUT_OF_MEMORY => {
                if stated.listen {
                    tls.session = resolve(keys, stated)?;
                }
                tls.dial = SessionDial::Unread;
                wz_session_core::diag_warn!(
                    "a TLS key's material cannot be read ({refused}): the session dials no node \
                     it finds over tls/"
                );
            }
            Err(refused) => return Err(refused),
        }
        tell_left_out(&tls.session, stated);
    }
    Ok(())
}

/// Tell the log each key a link that stands at `ends` is not made without and `tls`, the material
/// read of its keys, has none of, by the name of the key's path: the link is refused as one the build
/// has no link for, or its open as one of any other fault of its material.
#[cfg(any(
    feature = "transport-link-tls",
    feature = "transport-link-quic",
    feature = "tls-mbedtls"
))]
#[inline(never)]
fn tell_left_out(tls: &wz_platform::tls_material::CapiTlsConfig, ends: Ends) {
    if !wz_session_core::diag::Doublings::TELLS {
        return;
    }
    let mutual = tls.require_client_auth;
    let roots = (
        Z_CONFIG_TLS_ROOT_CA_CERTIFICATE_KEY,
        tls.root_ca_pem.is_none(),
    );
    let [own, client] = [&LISTENER, &CLIENT].map(|[(chain, _), (key, _)]| (*chain, *key));
    for (needed, (key, absent), end) in [
        (ends.rooted, roots, "dials"),
        (ends.listen && mutual && !ends.rooted, roots, "listens"),
        (
            ends.listen,
            (own.0, tls.listen_cert_pem.is_none()),
            "listens",
        ),
        (
            ends.listen,
            (own.1, tls.listen_key_pem.is_none()),
            "listens",
        ),
        (
            ends.dial && mutual,
            (client.0, tls.connect_cert_pem.is_none()),
            "dials",
        ),
        (
            ends.dial && mutual,
            (client.1, tls.connect_key_pem.is_none()),
            "dials",
        ),
    ] {
        if needed && absent {
            wz_session_core::diag_warn!(
                "the key {} is not given: a secure link that {end} is not made without it",
                key_name(key)
            );
        }
    }
}

/// Where a config names the keys of its session's TLS material. It reaches the log of a channel that
/// refused the material, and nothing else: no setting is read of it.
#[cfg(any(
    feature = "transport-link-tls",
    feature = "transport-link-quic",
    feature = "tls-mbedtls"
))]
#[derive(Clone, Copy)]
pub(crate) struct MaterialKeys<'t>(&'t crate::config::ConfigState);

#[cfg(any(
    feature = "transport-link-tls",
    feature = "transport-link-quic",
    feature = "tls-mbedtls"
))]
impl<'t> MaterialKeys<'t> {
    pub(crate) fn of(cfg: &'t crate::config::ConfigState) -> Self {
        Self(cfg)
    }
}

/// Tell the log which keys the material the channel `H` refused an open over was given by, and what
/// each does not hold: of the session's own keys, where a link of an endpoint of `open` is made of them,
/// and otherwise, where `endpoints` have material of their own in that channel, of the first of those
/// at fault. Each key's material is read anew, and kept nowhere, as the channel takes the roots of two
/// keys as one and answers a chain and its key alike.
#[cfg(any(
    feature = "transport-link-tls",
    feature = "transport-link-quic",
    feature = "tls-mbedtls"
))]
#[cold]
#[inline(never)]
pub(crate) fn tell_refused_material<'a, H: wz_capi_coop::tls::HostChannel>(
    MaterialKeys(cfg): MaterialKeys<'_>,
    open: &crate::session::OpenConfig<'a>,
    read: &crate::session::ReadEndpoints<'a>,
    refuses_empty: bool,
    endpoints: bool,
) {
    if !wz_session_core::diag::Doublings::TELLS {
        return;
    }
    let (stated, _) = session_ends(cfg, open, read);
    let told = tell_faults::<H>(&Keys::of_session(cfg), stated, refuses_empty);
    #[cfg(any(feature = "transport-link-tls", feature = "tls-mbedtls"))]
    if !told && endpoints {
        // The first at fault is told, and the walk ends there.
        let _ = each_own_endpoint(open, read, &mut |role, _, own| {
            let told = own.merges() && {
                let keys = Keys::of_endpoint(cfg, own);
                tell_faults::<H>(&keys, Ends::of(role), refuses_empty)
            };
            if told {
                Err(crate::result::Z_EINVAL)
            } else {
                Ok(())
            }
        });
    }
    #[cfg(not(any(feature = "transport-link-tls", feature = "tls-mbedtls")))]
    let _ = (told, endpoints);
}

/// Tell the log each of `keys` whose material a link that stands at `ends` is made of and the channel
/// `H` makes nothing of, and answer whether any is one.
#[cfg(any(
    feature = "transport-link-tls",
    feature = "transport-link-quic",
    feature = "tls-mbedtls"
))]
fn tell_faults<H: wz_capi_coop::tls::HostChannel>(
    keys: &Keys<'_>,
    ends: Ends,
    refuses_empty: bool,
) -> bool {
    use wz_capi_coop::tls::PemFault;
    let mutual = keys.mutual();
    let mut told = tell_root_faults::<H>(keys, ends, refuses_empty);
    for (used, pair) in [(ends.listen, &LISTENER), (ends.dial && mutual, &CLIENT)] {
        let Ok((Some(chain), Some(key))) = pair_pem(keys, used, pair) else {
            continue;
        };
        if let Some((fault, refused)) = H::pair_fault(&chain, &key) {
            let [chain, key] = pair.map(|(path, base64)| source(keys, path, base64).0);
            let at_fault = match fault {
                PemFault::NoKey | PemFault::NotAPair => key,
                PemFault::NoCertificate | PemFault::Unpresentable => chain,
            };
            tell_fault(keys, (at_fault, chain), fault, &refused);
            told = true;
        }
    }
    told
}

/// [`tell_faults`] of the roots alone, each of the two keys that give them read by itself, where a link
/// that stands at `ends` verifies its peer by them.
#[cfg(any(
    feature = "transport-link-tls",
    feature = "transport-link-quic",
    feature = "tls-mbedtls"
))]
fn tell_root_faults<H: wz_capi_coop::tls::HostChannel>(
    keys: &Keys<'_>,
    ends: Ends,
    refuses_empty: bool,
) -> bool {
    const FILE: u8 = Z_CONFIG_TLS_ROOT_CA_CERTIFICATE_KEY;
    const WRAPPED: u8 = Z_CONFIG_TLS_ROOT_CA_CERTIFICATE_BASE64_KEY;
    let asks_client = ends.listen && keys.mutual();
    let mut told = false;
    if ends.dial || asks_client {
        for (key, source) in [
            (FILE, keys.get(FILE).map(Source::File)),
            (WRAPPED, keys.get(WRAPPED).map(Source::Base64)),
        ] {
            let Ok(Some(roots)) = pem_of((key, source)) else {
                continue;
            };
            if let Some((fault, refused)) = H::roots_fault(&roots, refuses_empty || asks_client) {
                tell_fault(keys, (key, key), fault, &refused);
                told = true;
            }
        }
    }
    told
}

/// Judge what of `tls`, the material the open reads, the channel `H` made of it would leave unsaid.
///
/// The roots the two keys give are one bundle to it, of which a library passes over what holds no
/// certificate while the rest holds one: each key is judged by itself, as zenoh-pico loads each
/// (`vendor/zenoh-pico/src/link/transport/upper/tls_stream.c` @
/// `static z_result_t _z_tls_load_ca_certificate(`), and one the library makes nothing of refuses the
/// open, or its peers would be verified by fewer authorities than were asked for. A dial only a node
/// the session finds takes is refused as it is made, by the library's word alone: its material is
/// judged here, where its keys have names, and the dial left out.
#[cfg(any(
    feature = "transport-link-tls",
    feature = "transport-link-quic",
    feature = "tls-mbedtls"
))]
// Out of line: what each endpoint's locator is read into is let go before the open goes on.
#[inline(never)]
pub(crate) fn judge_unsaid<'a, H: wz_capi_coop::tls::HostChannel>(
    cfg: &crate::config::ConfigState,
    open: &crate::session::OpenConfig<'a>,
    read: &crate::session::ReadEndpoints<'a>,
    tls: &mut wz_platform::tls_material::SessionTls,
) -> Result<(), crate::result::ZResult> {
    use wz_platform::tls_material::SessionDial;
    let refuses_empty = tls.session.refuse_empty_roots;
    // A library that cannot start refuses the open where its channel is made.
    let faulty = |keys: &Keys<'_>, ends| {
        keys.get(Z_CONFIG_TLS_ROOT_CA_CERTIFICATE_KEY).is_some()
            && keys
                .get(Z_CONFIG_TLS_ROOT_CA_CERTIFICATE_BASE64_KEY)
                .is_some()
            && H::start().is_ok()
            && tell_root_faults::<H>(keys, ends, refuses_empty)
    };
    let session = Keys::of_session(cfg);
    if tls.session.root_ca_pem.is_some() {
        let (stated, _) = session_ends(cfg, open, read);
        if faulty(&session, stated) {
            return Err(crate::result::Z_EINVAL);
        }
        let found = Ends {
            dial: true,
            listen: false,
            rooted: false,
        };
        if tls.dial == SessionDial::Found
            && H::start().is_ok()
            && tell_faults::<H>(&session, found, refuses_empty)
        {
            tls.dial = SessionDial::Unread;
            wz_session_core::diag_warn!("the session dials no node it finds over tls/");
        }
    }
    #[cfg(any(feature = "transport-link-tls", feature = "tls-mbedtls"))]
    if tls
        .endpoints
        .iter()
        .any(|own| own.tls.root_ca_pem.is_some())
    {
        each_own_endpoint(open, read, &mut |role, _, own| {
            if own.merges() && faulty(&Keys::of_endpoint(cfg, own), Ends::of(role)) {
                return Err(crate::result::Z_EINVAL);
            }
            Ok(())
        })?;
    }
    Ok(())
}

/// Tell the log that the material `key` was given by has the `fault` the library `refused` it over,
/// a key that is none of its chain's told beside the key that `chain` was given by.
#[cfg(any(
    feature = "transport-link-tls",
    feature = "transport-link-quic",
    feature = "tls-mbedtls"
))]
#[cold]
fn tell_fault(
    keys: &Keys<'_>,
    (key, chain): (u8, u8),
    fault: wz_capi_coop::tls::PemFault,
    refused: &dyn core::fmt::Display,
) {
    use wz_capi_coop::tls::PemFault;
    let wrapped = [LISTENER, CLIENT]
        .iter()
        .flatten()
        .any(|(_, base64)| *base64 == key)
        || key == Z_CONFIG_TLS_ROOT_CA_CERTIFICATE_BASE64_KEY;
    let path = if wrapped { None } else { keys.get(key) };
    let from = if wrapped { "" } else { "names a file that " };
    let (what, of) = match fault {
        PemFault::NoCertificate => ("holds no certificate the library reads", ""),
        PemFault::NoKey => ("holds no private key the library reads", ""),
        PemFault::NotAPair => (
            "holds a private key that is not the certificate's of ",
            key_name(chain),
        ),
        PemFault::Unpresentable => ("holds a certificate chain the library cannot present", ""),
    };
    let cause = (wz_session_core::link::LinkCauseKind::Config, 0);
    let why = format_args!("{from}{what}{of} ({refused})");
    material_refused(
        crate::result::Z_EINVAL,
        cause,
        key,
        &why,
        path.unwrap_or(""),
    );
}

/// Hand `each` every `tls/` endpoint of `open` whose locator states keys of its own, and every
/// `dtls/` one, with its role, its row ([`tls_endpoints`]) and what its locator states: the
/// endpoints whose links are made of material of their own. The first refusal `each` answers ends
/// the walk. One place holds the locator each endpoint is read into, once, and `each` reads it
/// there: no frame holds a copy of its words.
#[cfg(any(feature = "transport-link-tls", feature = "tls-mbedtls"))]
// One body for every walk: each kind of `each` compiled the reading of a locator over again.
#[inline(never)]
fn each_own_endpoint<'a>(
    open: &crate::session::OpenConfig<'a>,
    read: &crate::session::ReadEndpoints<'a>,
    each: &mut dyn FnMut(TlsRole, usize, &LocatorTls<'a>) -> Result<(), crate::result::ZResult>,
) -> Result<(), crate::result::ZResult> {
    const { assert!(!core::mem::needs_drop::<LocatorTls<'static>>()) };
    // Read over again for each endpoint: a locator lets go of nothing (the assertion above).
    let mut place = MaybeUninit::uninit();
    for (role, row, endpoint) in tls_endpoints(open, read) {
        let own = LocatorTls::read_in(endpoint, &read_endpoint(endpoint), &mut place);
        if own.has_own() {
            each(role, row, own)?;
        }
    }
    Ok(())
}

/// The keys whose values, of those the session states, a link of the session `cfg` opens is made of
/// ([`key_bit`]): one that stands at an end the key is read for, of an endpoint that leaves the key
/// out. A key none is made of protects nothing: a certificate where no listener is sealed, a
/// client's pair with no mutual TLS, `enable_mtls` where every link is of a pre-shared key. A
/// session that states none of the twelve is asked of no endpoint.
#[cfg(all(
    feature = "log-sink",
    any(
        feature = "transport-link-tls",
        feature = "transport-link-quic",
        feature = "tls-mbedtls"
    )
))]
pub(crate) fn session_keys_read<'a>(
    cfg: &crate::config::ConfigState,
    open: &crate::session::OpenConfig<'a>,
    read: &crate::session::ReadEndpoints<'a>,
) -> u16 {
    if Keys::stating(cfg).is_none() {
        return 0;
    }
    let (mut ends, finds) = session_ends(cfg, open, read);
    ends.dial |= finds;
    let session = Keys::of_session(cfg).read_at(ends);
    #[cfg(any(feature = "transport-link-tls", feature = "tls-mbedtls"))]
    let session = session | endpoints_keys_read(cfg, open, read, false);
    session
}

/// Tell the log each key an endpoint of `open` states and its link is not made of, by its name,
/// and the session's `enable_mtls` at each endpoint of a pre-shared key, whose link asks its peer
/// for that key and for no certificate.
#[cfg(all(
    feature = "log-sink",
    any(
        feature = "transport-link-tls",
        feature = "transport-link-quic",
        feature = "tls-mbedtls"
    )
))]
pub(crate) fn tell_keys_passed_over<'a>(
    cfg: &crate::config::ConfigState,
    open: &crate::session::OpenConfig<'a>,
    read: &crate::session::ReadEndpoints<'a>,
) {
    // No locator but a `tls/` link's states such a key.
    #[cfg(any(feature = "transport-link-tls", feature = "tls-mbedtls"))]
    if tls_endpoints(open, read).next().is_some() {
        endpoints_keys_read(cfg, open, read, true);
    }
    #[cfg(not(any(feature = "transport-link-tls", feature = "tls-mbedtls")))]
    let _ = (cfg, open, read);
}

/// The keys [`session_keys_read`] answers of the endpoints of material of their own, which fill the
/// keys they leave out from the session's. Where it `tells`, the log is told what
/// [`tell_keys_passed_over`] says.
#[cfg(all(
    feature = "log-sink",
    any(feature = "transport-link-tls", feature = "tls-mbedtls")
))]
// Out of line: the locator each endpoint is read into is on no frame of an open that states no key
// of such a link. One body for the two walks.
#[inline(never)]
fn endpoints_keys_read<'a>(
    cfg: &crate::config::ConfigState,
    open: &crate::session::OpenConfig<'a>,
    read: &crate::session::ReadEndpoints<'a>,
    tells: bool,
) -> u16 {
    let mut session = 0;
    // The walk refuses nothing.
    let _ = each_own_endpoint(open, read, &mut |role, _, own| {
        let keys = Keys::of_endpoint(cfg, own);
        let of_link = keys.read_at(Ends::of(role));
        let stated = own.stated_keys();
        let unread = if own.merges() {
            session |= of_link & !stated;
            stated & !of_link
        } else {
            // One the locator states on is refused beside the pre-shared key.
            let mutual = if keys.mutual() { MUTUAL & !stated } else { 0 };
            (stated & !MUTUAL) | mutual
        };
        if tells && unread != 0 {
            let view = read_endpoint(own.endpoint);
            for (slot, key) in TLS_MATERIAL.iter().enumerate() {
                if unread.rotate_right(slot as u32) & 1 != 0 {
                    view.tell_passed_over(key.name());
                }
            }
        }
        Ok(())
    });
    session
}

/// Whether `cfg` states a key of a TLS link's material.
#[cfg(all(
    feature = "app-transport",
    any(
        feature = "transport-link-tls",
        feature = "transport-link-quic",
        feature = "tls-mbedtls"
    )
))]
#[inline(always)]
pub(crate) fn states_material(cfg: &crate::config::ConfigState) -> bool {
    Keys::stating(cfg).is_some()
}

/// The material of a session whose links state no key: what [`resolve`] reads of a session and of
/// locators that state none of the twelve, under the session's policy for a file of no root. The
/// dial checks the server's name, as pico's does unless told not to.
#[cfg(any(
    feature = "transport-link-tls",
    feature = "transport-link-quic",
    feature = "tls-mbedtls"
))]
#[inline(always)]
pub(crate) fn unstated(refuse_empty_roots: bool) -> wz_platform::tls_material::SessionTls {
    wz_platform::tls_material::SessionTls {
        session: wz_platform::tls_material::CapiTlsConfig {
            verify_name_on_connect: true,
            refuse_empty_roots,
            ..Default::default()
        },
        ..Default::default()
    }
}

/// The material of the session `cfg` opens, where a link may be made of it (`session_ends`), and
/// of each `tls/` endpoint `open` states whose locator states keys of its own, that endpoint's
/// merged over the session's as pico merges them. A value read of either that this cannot read
/// refuses the open, but one only a node the session finds is dialled with
/// ([`read_session_material`]): a caller that asked for TLS and silently got something else is
/// worse off than one whose open failed.
///
/// It is written over `tls`, which holds that of a session that states none ([`unstated`]): one that
/// states no key and no endpoint of a sealed link leaves it so, and its open's stack never
/// holds the reading's frame.
#[cfg(any(
    feature = "transport-link-tls",
    feature = "transport-link-quic",
    feature = "tls-mbedtls"
))]
pub(crate) fn resolve_session_tls<'a>(
    cfg: &crate::config::ConfigState,
    open: &crate::session::OpenConfig<'a>,
    read: &crate::session::ReadEndpoints<'a>,
    tls: &mut wz_platform::tls_material::SessionTls,
) -> Result<(), crate::result::ZResult> {
    let states_sealed = endpoints(open, read).any(|(_, _, endpoint)| is_sealed(endpoint));
    if !states_sealed && Keys::stating(cfg).is_none() {
        return Ok(());
    }
    read_session_tls(cfg, open, read, tls)
}

/// [`resolve_session_tls`] of a session that states a key or an endpoint of a sealed link.
///
/// An endpoint that states a key its link does not read is refused before any material is read or
/// made: a key misspelled leaves its material out, and what is missing is no news to a caller who
/// wrote it under another name.
#[cfg(any(
    feature = "transport-link-tls",
    feature = "transport-link-quic",
    feature = "tls-mbedtls"
))]
// Out of line: what an endpoint's material is made in is let go before the open reads on, and the
// open's frame, which stands under every later step of the reading, holds none of it.
#[inline(never)]
fn read_session_tls<'a>(
    cfg: &crate::config::ConfigState,
    open: &crate::session::OpenConfig<'a>,
    read: &crate::session::ReadEndpoints<'a>,
    tls: &mut wz_platform::tls_material::SessionTls,
) -> Result<(), crate::result::ZResult> {
    let misspelled = endpoints(open, read).any(|(_, _, endpoint)| {
        is_sealed(endpoint)
            && !wz_capi_coop::locator_text::has_sealed_keys_alone(&read_endpoint(endpoint))
    });
    if misspelled {
        return Err(crate::result::Z_ERR_CONFIG_LOCATOR_INVALID);
    }
    // Unread, it stays that of a session that states none: no certificate, and the name checked.
    read_session_material(&Keys::of_session(cfg), session_ends(cfg, open, read), tls)?;
    #[cfg(any(feature = "transport-link-tls", feature = "tls-mbedtls"))]
    {
        use crate::result::Z_ERR_SYSTEM_OUT_OF_MEMORY;
        let mut endpoints = Vec::new();
        each_own_endpoint(open, read, &mut |role, row, own| {
            let mut text = LocatorText::new();
            let endpoint = heap_text_copy(own.link_locator(&mut text)?)
                .filter(|_| endpoints.try_reserve(1).is_ok())
                .ok_or(Z_ERR_SYSTEM_OUT_OF_MEMORY)?;
            endpoints.push(EndpointTls {
                endpoint,
                row,
                role,
                tls: endpoint_material(cfg, own, role)?,
                // pico reads its files at the open and has no handshake key of its own.
                dials: true,
                handshake_timeout_ms: None,
            });
            Ok(())
        })?;
        tls.endpoints = endpoints;
    }
    Ok(())
}

/// The material of the `tls/` endpoint `own` was read from: its pre-shared key alone when it
/// states one, which takes nothing of the session's ([`LocatorTls::psk`]), else its keys merged
/// over the session's as pico merges them. A locator that states half of a pre-shared key's link, or
/// what stands beside none, is a value pico's config refuses, and the log is told over which key.
#[cfg(any(feature = "transport-link-tls", feature = "tls-mbedtls"))]
fn endpoint_material(
    cfg: &crate::config::ConfigState,
    own: &LocatorTls<'_>,
    role: TlsRole,
) -> Result<wz_platform::tls_material::CapiTlsConfig, crate::result::ZResult> {
    #[cfg(feature = "link-tls-psk")]
    match own.psk() {
        Ok(Some(psk)) => {
            return Ok(wz_platform::tls_material::CapiTlsConfig {
                psk: wz_platform::tls_material::PskMaterial::of(psk),
                ..Default::default()
            });
        }
        // A `dtls/` link has no certificate to be made of: one that states no key is refused as
        // one that states half of one is.
        Ok(None) if own.is_dtls() => return Err(refused_over(own, LinkKey::Psk)),
        Ok(None) => {}
        Err(PskRefused::Over(key)) => return Err(refused_over(own, key)),
        Err(PskRefused::NoMemory) => return Err(crate::result::Z_ERR_SYSTEM_OUT_OF_MEMORY),
    }
    let read = resolve(&Keys::of_endpoint(cfg, own), Ends::of(role))?;
    tell_left_out(&read, Ends::of(role));
    Ok(read)
}

/// The refusal of the link of a pre-shared key `own` asks for, told of by the key it is refused
/// over and none of its values, which may be the secret.
#[cfg(feature = "link-tls-psk")]
#[cold]
fn refused_over(own: &LocatorTls<'_>, key: LinkKey) -> crate::result::ZResult {
    wz_session_core::diag_warn!(
        "the endpoint {} is refused over its `{}`: a link of a pre-shared key is made of psk and \
         psk_identity, whole, and of no certificate",
        read_endpoint(own.endpoint).locator,
        key.name()
    );
    crate::result::Z_ERR_CONFIG_INVALID_VALUE
}

/// The files [`resolve_session_tls`] reads, each once, in the order it reads them: of the
/// session's keys, where it reads them (`session_ends`), and then of each endpoint's merged ones,
/// the roots' path, a listener's chain's and key's when no base64 form wins over them, and a
/// client's two the same way for a dial under mutual TLS. Read by
/// `zext_config_get_device_requires` only.
#[cfg(all(
    feature = "device-requires",
    any(
        feature = "transport-link-tls",
        feature = "transport-link-quic",
        feature = "tls-mbedtls"
    )
))]
pub(crate) fn tls_files_named<'a>(
    cfg: &crate::config::ConfigState,
    open: &crate::session::OpenConfig<'a>,
    read: &crate::session::ReadEndpoints<'a>,
) -> Vec<String> {
    let mut files = Vec::new();
    let (mut ends, finds) = session_ends(cfg, open, read);
    ends.dial |= finds;
    if ends.any() {
        files_of(&Keys::of_session(cfg), ends, &mut files);
    }
    #[cfg(any(feature = "transport-link-tls", feature = "tls-mbedtls"))]
    // The walk refuses nothing.
    let _ = each_own_endpoint(open, read, &mut |role, _, own| {
        // A link of a pre-shared key reads no file, of its own or of the session's, and a
        // `dtls/` link is of one or refused.
        if !own.merges() {
            return Ok(());
        }
        files_of(&Keys::of_endpoint(cfg, own), Ends::of(role), &mut files);
        Ok(())
    });
    files
}

/// The files one link's material is read from, added to `files` when not named there yet.
#[cfg(all(
    feature = "device-requires",
    any(
        feature = "transport-link-tls",
        feature = "transport-link-quic",
        feature = "tls-mbedtls"
    )
))]
fn files_of(keys: &Keys<'_>, ends: Ends, files: &mut Vec<String>) {
    let mut name = |source: Option<Source<'_>>| {
        if let Some(Source::File(path)) = source {
            if !files.iter().any(|named| named == path) {
                files.push(String::from(path));
            }
        }
    };
    name(
        keys.get(Z_CONFIG_TLS_ROOT_CA_CERTIFICATE_KEY)
            .map(Source::File),
    );
    for (used, pair) in [
        (ends.listen, &LISTENER),
        (keys.mutual() && ends.dial, &CLIENT),
    ] {
        for &(path, base64) in pair.iter().filter(|_| used) {
            name(source(keys, path, base64).1);
        }
    }
}

/// The no-TLS-backend build reads no certificate file.
#[cfg(all(
    feature = "device-requires",
    not(any(
        feature = "transport-link-tls",
        feature = "transport-link-quic",
        feature = "tls-mbedtls"
    ))
))]
pub(crate) fn tls_files_named(
    _cfg: &crate::config::ConfigState,
    _open: &crate::session::OpenConfig<'_>,
    _read: &crate::session::ReadEndpoints<'_>,
) -> Vec<String> {
    Vec::new()
}

#[cfg(all(test, any(feature = "transport-link-tls", feature = "tls-mbedtls")))]
mod tests {
    use super::*;
    use crate::config::{ConfigState, Z_CONFIG_CONNECT_KEY, Z_CONFIG_LISTEN_KEY};
    use crate::result::{Z_EINVAL, Z_OK};
    use wz_platform::tls_material::SessionTls;

    /// `SESSION`, base64-wrapped, padded.
    const SESSION_B64: &str = "U0VTU0lPTg==";
    /// `OWN`, base64-wrapped.
    const OWN_B64: &str = "T1dO";
    /// A path no test writes.
    const NO_FILE: &str = "/nonexistent/wz-capi-pico-tls-config/none.pem";

    fn config(keys: &[(u8, &str)]) -> ConfigState {
        let mut cfg = ConfigState::default();
        for &(key, value) in keys {
            assert_eq!(cfg.insert(key, value), Z_OK, "{key:#x}={value}");
        }
        cfg
    }

    fn session_tls(cfg: &ConfigState) -> Result<SessionTls, crate::result::ZResult> {
        let open = crate::session::open_config(cfg).expect("a mode pico reads");
        let mut read = crate::session::ReadEndpoints::unread();
        read.fill(&open, None, false);
        let mut tls = unstated(false);
        resolve_session_tls(cfg, &open, &read, &mut tls).map(|()| tls)
    }

    /// The material of the link of the endpoint written `endpoint` in `role`, the first of its role
    /// the engine is handed.
    fn material_of<'a>(
        tls: &'a SessionTls,
        role: TlsRole,
        endpoint: &str,
    ) -> Option<&'a EndpointTls> {
        material_in_row(tls, role, 0, endpoint)
    }

    /// The material of the link of the endpoint written `endpoint` in `role`, in `row` of those of
    /// its role, named by the text the engine is handed of it.
    fn material_in_row<'a>(
        tls: &'a SessionTls,
        role: TlsRole,
        row: usize,
        endpoint: &str,
    ) -> Option<&'a EndpointTls> {
        let mut made = LocatorText::new();
        assert!(
            wz_capi_coop::open_source::row_text_into(endpoint, &mut made),
            "a row's text"
        );
        let handed = made.as_str();
        tls.endpoints
            .iter()
            .find(|own| own.role == role && own.row == row && own.endpoint == handed)
    }

    /// Each allocation of the reading of a session's material refused alone, at every form it is
    /// stated in: the material is read whole, or the open is refused for want of memory. The forms
    /// are certificates by file and by base64, of the session and of an endpoint, one only a found
    /// node's dial is made of, and a pre-shared key; the CONTROL is the reading whose every
    /// allocation is given, the last of each. Turned red by a block asked for by a door that ends
    /// the program, or by a found node's dial left out where memory is why.
    #[test]
    fn material_is_read_whole_or_refused_at_each_allocation_refused_alone() {
        use crate::result::Z_ERR_SYSTEM_OUT_OF_MEMORY;

        // Any file with a byte in it: a reading looks into none.
        const FILE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/Cargo.toml");
        let own = format!(
            "tls/127.0.0.1:7447#root_ca_certificate_base64={OWN_B64};enable_mtls=1;\
             connect_private_key_base64={OWN_B64};connect_certificate_base64={OWN_B64}"
        );
        let listener = [
            (Z_CONFIG_LISTEN_KEY, "tls/0.0.0.0:7447"),
            (Z_CONFIG_TLS_ENABLE_MTLS_KEY, "1"),
            (Z_CONFIG_TLS_ROOT_CA_CERTIFICATE_KEY, FILE),
            (Z_CONFIG_TLS_ROOT_CA_CERTIFICATE_BASE64_KEY, SESSION_B64),
            (Z_CONFIG_TLS_LISTEN_CERTIFICATE_KEY, FILE),
            (Z_CONFIG_TLS_LISTEN_PRIVATE_KEY_BASE64_KEY, SESSION_B64),
        ];
        let forms: &[(&str, &[(u8, &str)])] = &[
            ("a listener's", &listener),
            ("an endpoint's own", &[(Z_CONFIG_CONNECT_KEY, &own)]),
            (
                "a found node's",
                &[(Z_CONFIG_TLS_ROOT_CA_CERTIFICATE_BASE64_KEY, SESSION_B64)],
            ),
            #[cfg(feature = "link-tls-psk")]
            (
                "a pre-shared key",
                &[(
                    Z_CONFIG_CONNECT_KEY,
                    "tls/127.0.0.1:7447#psk=000102030405060708090a0b0c0d0e0f;psk_identity=node",
                )],
            ),
        ];
        for (name, keys) in forms {
            let cfg = config(keys);
            let open = crate::session::open_config(&cfg).expect("a mode pico reads");
            let mut read = crate::session::ReadEndpoints::unread();
            read.fill(&open, None, false);
            for given in 0.. {
                let mut tls = unstated(false);
                let (answer, reached) = crate::test_heap::refused_at(given, || {
                    resolve_session_tls(&cfg, &open, &read, &mut tls)
                });
                let expected = if reached {
                    Err(Z_ERR_SYSTEM_OUT_OF_MEMORY)
                } else {
                    Ok(())
                };
                assert_eq!(answer, expected, "{name}, allocation {given}");
                if !reached {
                    assert!(tls.states_material(), "CONTROL: {name}");
                    assert!(given > 0, "CONTROL: {name} asks for memory");
                    break;
                }
            }
        }
    }

    /// A session's config is read for the twelve keys where it states any one of them, and for none
    /// where it states none. Turned red by [`Keys::stating`] leaving out a key of its
    /// run, or answering the config whatever it states.
    #[test]
    fn a_config_is_read_for_the_keys_where_it_states_one() {
        let none = config(&[(Z_CONFIG_CONNECT_KEY, "tcp/127.0.0.1:7447")]);
        assert!(Keys::of_session(&none).cfg.is_none());
        for key in KEY_IDS {
            let cfg = config(&[(key, "1")]);
            assert_eq!(Keys::of_session(&cfg).get(key), Some("1"), "{key:#x}");
        }
    }

    /// A session that states no key and no endpoint of a `tls/` link is made of what the reading of
    /// no key gives, without that reading. Turned red by [`unstated`] leaving the server's name
    /// unchecked, or by a field [`resolve`] comes to answer otherwise where no key states it.
    #[test]
    fn a_session_that_states_nothing_is_made_of_what_no_key_gives() {
        let none = config(&[(Z_CONFIG_CONNECT_KEY, "tcp/127.0.0.1:7447")]);
        let ends = Ends {
            dial: true,
            listen: true,
            rooted: false,
        };
        let read = resolve(&Keys::of_session(&none), ends).expect("no key is refused");
        let tls = session_tls(&none).expect("nothing of TLS is refused");
        assert_eq!(format!("{:?}", tls.session), format!("{read:?}"));
        assert!(tls.session.verify_name_on_connect);
        assert!(tls.endpoints.is_empty());
    }

    /// The keys of an endpoint alone are read where the session states none, a dial's and a
    /// listen's. Turned red by [`resolve_session_tls`] asking the session's keys only, or the
    /// endpoints of one role.
    #[test]
    fn an_endpoints_keys_are_read_where_the_session_states_none() {
        for (key, role) in [
            (Z_CONFIG_CONNECT_KEY, TlsRole::Dial),
            (Z_CONFIG_LISTEN_KEY, TlsRole::Listen),
        ] {
            let endpoint = "tls/127.0.0.1:7447#root_ca_certificate_base64=T1dO";
            let tls = session_tls(&config(&[(key, endpoint)])).expect("a readable root");
            let own = material_of(&tls, role, endpoint).expect("the endpoint's own material");
            assert_eq!(own.tls.root_ca_pem.as_deref(), Some(b"OWN".as_slice()));
            assert_eq!(tls.session.root_ca_pem, None);
        }
    }

    /// pico's yes and no: a value is no when it opens with `0`, `n`, `N`, `f` or `F`, and every
    /// other value, the empty one too, is yes. Turned red by a reading that takes only `"true"`.
    #[test]
    fn a_value_is_no_when_it_opens_as_pico_reads_no() {
        for no in ["false", "False", "0", "no", "N", "nope", "f"] {
            assert!(!opt_is_true(no), "{no}");
        }
        for yes in ["true", "1", "yes", "on", "off", "", "TRUE"] {
            assert!(opt_is_true(yes), "{yes}");
        }
    }

    /// The dial checks the server's name when the key is absent and when it reads as yes, and
    /// not when it reads as no. Turned red by the `verify_name_on_connect` line of [`resolve`]
    /// reading an absent key as no.
    #[test]
    fn the_name_is_checked_unless_the_key_reads_as_no() {
        let verifies = |cfg: &ConfigState| session_tls(cfg).unwrap().session.verify_name_on_connect;
        assert!(verifies(&config(&[])), "pico checks the name by default");
        for yes in ["true", "1", "yes"] {
            assert!(verifies(&config(&[(
                Z_CONFIG_TLS_VERIFY_NAME_ON_CONNECT_KEY,
                yes
            )])));
        }
        for no in ["false", "0", "no"] {
            assert!(!verifies(&config(&[(
                Z_CONFIG_TLS_VERIFY_NAME_ON_CONNECT_KEY,
                no
            )])));
        }
    }

    /// Each of zenoh-pico's twelve keys, stated in a session's config before the endpoint and after
    /// it, leaves an open that takes that endpoint and no other, to dial and to listen on, over
    /// every sealed link of the build. A `dtls/` link reads none of them and opens as it does with
    /// none stated. The rest of the material is stated with it, so that no key is refused for the
    /// want of another. Turned red by a key's value read as an endpoint, or by a side whose reading
    /// refuses a key of the other.
    #[test]
    fn a_tls_key_of_the_session_opens_the_endpoint_whichever_is_stated_first() {
        /// A file every checkout holds, for the keys that name one.
        const FILE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/Cargo.toml");
        const MATERIAL: [u8; 5] = [
            Z_CONFIG_TLS_ROOT_CA_CERTIFICATE_BASE64_KEY,
            Z_CONFIG_TLS_LISTEN_PRIVATE_KEY_BASE64_KEY,
            Z_CONFIG_TLS_LISTEN_CERTIFICATE_BASE64_KEY,
            Z_CONFIG_TLS_CONNECT_PRIVATE_KEY_BASE64_KEY,
            Z_CONFIG_TLS_CONNECT_CERTIFICATE_BASE64_KEY,
        ];
        // The keys zenoh-pico defines, from the first to the last
        // (`vendor/zenoh-pico/include/zenoh-pico/config.h.in` @
        // `#define Z_CONFIG_TLS_VERIFY_NAME_ON_CONNECT_KEY 0x56`).
        let mut picos = KEY_IDS;
        picos.sort_unstable();
        assert!(picos.into_iter().eq(0x4B..=0x56), "a key left out");

        let endpoints = [
            "tls/127.0.0.1:7447",
            #[cfg(feature = "transport-link-quic")]
            "quic/127.0.0.1:7447",
            #[cfg(feature = "link-dtls")]
            "dtls/127.0.0.1:7447#psk=000102030405060708090a0b0c0d0e0f;psk_identity=n",
        ];
        let sides = [
            Z_CONFIG_CONNECT_KEY,
            #[cfg(feature = "peer")]
            Z_CONFIG_LISTEN_KEY,
        ];
        for (side, endpoint) in sides
            .into_iter()
            .flat_map(|side| endpoints.map(|endpoint| (side, endpoint)))
        {
            for key in KEY_IDS {
                let stated: &[&str] = match key {
                    Z_CONFIG_TLS_ENABLE_MTLS_KEY | Z_CONFIG_TLS_VERIFY_NAME_ON_CONNECT_KEY => {
                        &["true", "false"]
                    }
                    _ if MATERIAL.contains(&key) => &[SESSION_B64],
                    _ => &[FILE],
                };
                for &value in stated {
                    let own = [(key, value)];
                    let at = [(side, endpoint)];
                    let rest = MATERIAL.map(|key| (key, OWN_B64));
                    for order in [[&own[..], &at[..]], [&at[..], &own[..]]] {
                        let mut entries = rest.to_vec();
                        entries.retain(|(held, _)| *held != key);
                        entries.extend(order.concat());
                        let cfg = config(&entries);
                        let said = format!("{key:#x}={value} of {side:#x} {endpoint}: {order:?}");
                        let open = crate::session::open_config(&cfg);
                        let mut read = crate::session::ReadEndpoints::unread();
                        let mut limits = crate::config_limits::Stated::OPENING;
                        let refused =
                            crate::session::read_open(&cfg, &open, &mut read, limits.at()).err();
                        assert_eq!(refused, None, "{said}");
                        let dials = read.dials.iter().map(|dial| dial.written());
                        let listens = read.listens.iter().map(|listen| listen.written());
                        assert!(dials.chain(listens).eq([endpoint]), "{said}");
                    }
                }
            }
        }
    }

    /// Mutual TLS is on for a value pico reads as yes, `"1"` among them, and only then are the
    /// client's chain and key read. Turned red by [`Keys::mutual`] comparing with `"true"`.
    #[test]
    fn mutual_tls_is_on_for_a_value_pico_reads_as_yes() {
        let client = [
            (Z_CONFIG_TLS_CONNECT_CERTIFICATE_BASE64_KEY, OWN_B64),
            (Z_CONFIG_TLS_CONNECT_PRIVATE_KEY_BASE64_KEY, OWN_B64),
        ];
        let off = session_tls(&config(&client)).unwrap().session;
        assert!(!off.require_client_auth);
        assert_eq!(
            off.client_auth_pair(),
            None,
            "no client certificate without mTLS"
        );
        for yes in ["1", "true", "yes"] {
            let mut keys = client.to_vec();
            keys.push((Z_CONFIG_TLS_ENABLE_MTLS_KEY, yes));
            let on = session_tls(&config(&keys)).unwrap().session;
            assert!(on.require_client_auth, "{yes}");
            assert_eq!(
                on.client_auth_pair().map(|(cert, key)| (cert, &key[..])),
                Some((b"OWN".as_slice(), b"OWN".as_slice()))
            );
        }
        let mut keys = client.to_vec();
        keys.push((Z_CONFIG_TLS_ENABLE_MTLS_KEY, "0"));
        assert!(
            !session_tls(&config(&keys))
                .unwrap()
                .session
                .require_client_auth
        );
    }

    /// A chain or a key given both ways is read from its base64 form, as pico's loaders read it,
    /// so a path that names no file is not opened. Turned red by [`source`] taking the path
    /// first.
    #[test]
    fn the_base64_form_of_a_chain_or_a_key_wins_over_its_path() {
        let tls = session_tls(&config(&[
            (Z_CONFIG_TLS_LISTEN_CERTIFICATE_KEY, NO_FILE),
            (Z_CONFIG_TLS_LISTEN_CERTIFICATE_BASE64_KEY, OWN_B64),
            (Z_CONFIG_TLS_LISTEN_PRIVATE_KEY_KEY, NO_FILE),
            (Z_CONFIG_TLS_LISTEN_PRIVATE_KEY_BASE64_KEY, OWN_B64),
            (Z_CONFIG_LISTEN_KEY, "tls/127.0.0.1:7447"),
        ]))
        .expect("the base64 forms are read and the paths are not");
        assert_eq!(
            tls.session.listen_cert_pem.as_deref(),
            Some(b"OWN".as_slice())
        );
        assert_eq!(
            tls.session.listen_key_pem.as_deref(),
            Some(b"OWN".as_slice())
        );
        assert_eq!(
            session_tls(&config(&[
                (Z_CONFIG_TLS_LISTEN_CERTIFICATE_KEY, NO_FILE),
                (Z_CONFIG_LISTEN_KEY, "tls/127.0.0.1:7447"),
            ]))
            .err(),
            Some(Z_EINVAL),
            "a path alone is read, and one that names no file refuses"
        );
    }

    /// A base64 value is decoded as the build's channel decodes it: with Mbed TLS a line break
    /// inside the value is passed over, as zenoh-pico's link passes it over, and with rustls it
    /// refuses; a byte outside the alphabet refuses the open with either. Turned red by a
    /// [`base64_pem`] of the Mbed TLS build that decodes by any other decoder than the library's.
    #[test]
    fn a_base64_value_is_read_as_the_channels_library_reads_it() {
        let read = |value: &str| {
            session_tls(&config(&[
                (Z_CONFIG_TLS_LISTEN_CERTIFICATE_BASE64_KEY, value),
                (Z_CONFIG_LISTEN_KEY, "tls/127.0.0.1:7447"),
            ]))
            .map(|tls| tls.session.listen_cert_pem)
        };
        assert_eq!(read(SESSION_B64), Ok(Some(b"SESSION".to_vec())), "CONTROL");
        #[cfg(feature = "tls-mbedtls")]
        assert_eq!(read("U0VT\nU0lP\nTg=="), Ok(Some(b"SESSION".to_vec())));
        #[cfg(not(feature = "tls-mbedtls"))]
        assert_eq!(read("U0VT\nU0lP\nTg==").err(), Some(Z_EINVAL));
        assert_eq!(read("U0VT!0lPTg==").err(), Some(Z_EINVAL));
    }

    /// Roots given both ways are both trusted: the file's and then the base64 value's, in one
    /// bundle. Turned red by [`roots_pem`] keeping one of the two.
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test writes and reads files in the host's temporary directory, which \
                  the interpreter keeps from its run"
    )]
    fn roots_given_both_ways_are_one_bundle_of_both() {
        let path = std::env::temp_dir().join(format!(
            "wz-capi-pico-tls-config-roots-{}.pem",
            std::process::id()
        ));
        std::fs::write(&path, "FILE").expect("write the roots file");
        let read = session_tls(&config(&[
            (Z_CONFIG_TLS_ROOT_CA_CERTIFICATE_KEY, path.to_str().unwrap()),
            (Z_CONFIG_TLS_ROOT_CA_CERTIFICATE_BASE64_KEY, OWN_B64),
        ]));
        let _ = std::fs::remove_file(&path);
        assert_eq!(
            read.unwrap().session.root_ca_pem.as_deref(),
            Some(b"FILE\nOWN".as_slice())
        );
    }

    /// A `tls/` dial locator's keys stand over the session's, and each key it leaves out is the
    /// session's; the session's own material is untouched, and the endpoint is named by its
    /// locator. Turned red by an entry made of the locator's keys alone, or of the session's.
    #[test]
    fn a_dial_locators_keys_stand_over_the_sessions_and_the_session_fills_the_rest() {
        let tls = session_tls(&config(&[
            (Z_CONFIG_TLS_ROOT_CA_CERTIFICATE_BASE64_KEY, SESSION_B64),
            (Z_CONFIG_TLS_VERIFY_NAME_ON_CONNECT_KEY, "false"),
            // One that states none, whose link is made of the session's.
            (Z_CONFIG_CONNECT_KEY, "tls/127.0.0.1:7448"),
            (
                Z_CONFIG_CONNECT_KEY,
                "tls/127.0.0.1:7447?rel=1#root_ca_certificate_base64=T1dO",
            ),
        ]))
        .unwrap();
        assert_eq!(
            tls.session.root_ca_pem.as_deref(),
            Some(b"SESSION".as_slice())
        );
        let own = material_of(
            &tls,
            TlsRole::Dial,
            "tls/127.0.0.1:7447?rel=1#root_ca_certificate_base64=T1dO",
        )
        .expect("the locator's own");
        assert_eq!(own.tls.root_ca_pem.as_deref(), Some(b"OWN".as_slice()));
        assert!(
            !own.tls.verify_name_on_connect,
            "the session's key fills the rest"
        );
        assert_eq!(tls.endpoints.len(), 1);

        // A locator's value keeps every `=` after its key's, as a padded base64 value has.
        let written =
            "tls/127.0.0.1:7447#root_ca_certificate_base64=U0VTU0lPTg==;verify_name_on_connect=0";
        let padded = session_tls(&config(&[(Z_CONFIG_CONNECT_KEY, written)])).unwrap();
        let own = material_of(&padded, TlsRole::Dial, written).unwrap();
        assert_eq!(own.tls.root_ca_pem.as_deref(), Some(b"SESSION".as_slice()));
        assert!(!own.tls.verify_name_on_connect);
    }

    /// A `tls/` listen locator's chain and key make its listener's material, as pico's listen
    /// reads the merged keys. Turned red by an entry made for the dial role only.
    #[test]
    fn a_listen_locators_keys_make_its_listeners_material() {
        let written =
            "tls/0.0.0.0:7447#listen_certificate_base64=T1dO;listen_private_key_base64=T1dO";
        let tls = session_tls(&config(&[(Z_CONFIG_LISTEN_KEY, written)])).unwrap();
        assert_eq!(tls.session.listen_cert_pem, None);
        let own = material_of(&tls, TlsRole::Listen, written).expect("the listen locator's own");
        assert_eq!(own.tls.listen_cert_pem.as_deref(), Some(b"OWN".as_slice()));
        assert_eq!(own.tls.listen_key_pem.as_deref(), Some(b"OWN".as_slice()));
    }

    /// Each address of a listen list whose locator states keys makes the material of its own
    /// listener, in the row the engine binds it in. Turned red by every address of the list read in
    /// row 0, or the list read as its first address alone.
    #[cfg(feature = "listen-set")]
    #[test]
    fn each_listen_address_of_keys_makes_its_listener_in_its_row() {
        let first =
            "tls/0.0.0.0:7448#listen_certificate_base64=T1dO;listen_private_key_base64=T1dO";
        let second =
            "tls/0.0.0.0:7449#listen_certificate_base64=U0VTU0lPTg==;listen_private_key_base64=T1dO";
        let mut cfg = config(&[]);
        let listens = [first, second].map(|listen| (Z_CONFIG_LISTEN_KEY, listen));
        assert_eq!(cfg.entries.insert_each(&listens.into_iter()), Z_OK);
        let tls = session_tls(&cfg).expect("each address's own keys");
        let own = material_in_row(&tls, TlsRole::Listen, 0, first).expect("the first in row 0");
        assert_eq!(own.tls.listen_cert_pem.as_deref(), Some(b"OWN".as_slice()));
        let own = material_in_row(&tls, TlsRole::Listen, 1, second).expect("the second in row 1");
        assert_eq!(
            own.tls.listen_cert_pem.as_deref(),
            Some(b"SESSION".as_slice())
        );
        assert_eq!(tls.endpoints.len(), 2);
    }

    /// The locator is read by the build's rule, under pico's the last value of a key given twice
    /// standing; a locator that states none of the keys, and an endpoint of another link, has no
    /// material of its own. Turned red by a reader that under pico's rule keeps a key's first value,
    /// or by material made for another link's endpoint.
    #[test]
    fn a_locators_material_is_read_by_the_builds_rule() {
        let tls = session_tls(&config(&[
            (
                Z_CONFIG_CONNECT_KEY,
                "tcp/127.0.0.1:7447#root_ca_certificate_base64=T1dO",
            ),
            (
                Z_CONFIG_CONNECT_KEY,
                "tls/127.0.0.1:7448",
            ),
            (
                Z_CONFIG_CONNECT_KEY,
                "tls/127.0.0.1:7449#root_ca_certificate_base64=AAAA;root_ca_certificate_base64=T1dO",
            ),
        ]))
        .unwrap();
        // zenoh's rule keeps a key's first value.
        let pico = PairRule::OF_THE_BUILD.is_pico();
        assert_eq!(tls.endpoints.len(), 1, "{:?}", tls.endpoints);
        let own = material_of(
            &tls,
            TlsRole::Dial,
            "tls/127.0.0.1:7449#root_ca_certificate_base64=AAAA;root_ca_certificate_base64=T1dO",
        )
        .unwrap();
        let roots: &[u8] = if pico { b"OWN" } else { &[0, 0, 0] };
        assert_eq!(own.tls.root_ca_pem.as_deref(), Some(roots));

        // The endpoint's one reading refuses what pico's does, before its material is read.
        let refused = |written: &str| {
            wz_capi_coop::open_source::RowText::read(written, &read_endpoint(written)).is_none()
        };
        assert_eq!(refused("tls/127.0.0.1:7447#garbage"), pico);
        assert_eq!(refused("tls/127.0.0.1:7447#enable_mtls=1;garbage"), pico);
        assert_eq!(refused("tls/127.0.0.1:7447#iface=lo;garbage"), pico);
        assert!(!refused("tls/127.0.0.1:7447#iface=lo"));
        assert!(!refused("tls/127.0.0.1:7447"));
    }

    /// With `link-settings` the two buffers of a `tls/` link's socket and the batch of its links
    /// are read beside its material: a key of the material after them is still the locator's, and no
    /// pair is left unread. Turned red by those keys read as keys the link does not know, for which
    /// the open is refused.
    #[cfg(all(feature = "link-settings", feature = "link-tls"))]
    #[test]
    fn a_socket_buffer_of_a_tls_locator_is_read_beside_its_material() {
        let mut place = MaybeUninit::uninit();
        let written = "tls/127.0.0.1:7447#so_rcvbuf=65536;batch_size=1024;enable_mtls=1;so_sndbuf=8192;so_rcvbuf=1;batching=off";
        let read = LocatorTls::read_in(written, &read_endpoint(written), &mut place);
        assert_eq!(read.get(Z_CONFIG_TLS_ENABLE_MTLS_KEY), Some("1"));
        assert!(!read.read.left);
    }

    /// Two dial locators of one address that differ only in their config are each named by its
    /// row among the endpoints it dials, in the order the open dials them (the last inserted
    /// first), with material of its own. Turned red by material named by the address alone, where
    /// both rows would find the first's.
    #[test]
    fn two_dial_locators_of_one_address_are_named_by_their_rows() {
        let session = "tls/127.0.0.1:7447#root_ca_certificate_base64=U0VTU0lPTg==";
        let own = "tls/127.0.0.1:7447#root_ca_certificate_base64=T1dO";
        let tls = session_tls(&config(&[
            (Z_CONFIG_CONNECT_KEY, session),
            (Z_CONFIG_CONNECT_KEY, own),
        ]))
        .unwrap();
        let roots = |row, written| {
            material_in_row(&tls, TlsRole::Dial, row, written)
                .and_then(|own| own.tls.root_ca_pem.as_deref())
        };
        assert_eq!(roots(0, own), Some(b"OWN".as_slice()), "the last inserted");
        assert_eq!(roots(1, session), Some(b"SESSION".as_slice()));
        assert_eq!(roots(2, own), None, "no third row");
        assert_eq!(tls.endpoints.len(), 2);
        assert!(
            tls.endpoints
                .iter()
                .all(|own| own.endpoint == "tls/127.0.0.1:7447"),
            "one text, told apart by its rows alone: {:?}",
            tls.endpoints
        );
    }

    /// A locator read into the place another was read into keeps none of the other's words: of a
    /// dial locator of its own material and one of none after it, only the first has material of
    /// its own. Turned red by a reading that writes only the words it finds over the place
    /// (`LocatorTls::read_in`), where the second would state the first's root.
    #[test]
    fn a_locator_read_after_another_keeps_none_of_its_words() {
        let own = "tls/127.0.0.1:7447#root_ca_certificate_base64=T1dO";
        let plain = "tls/127.0.0.1:7448";
        // The last inserted is dialled, and read, first.
        let tls = session_tls(&config(&[
            (Z_CONFIG_CONNECT_KEY, plain),
            (Z_CONFIG_CONNECT_KEY, own),
        ]))
        .unwrap();
        assert_eq!(
            material_in_row(&tls, TlsRole::Dial, 0, own)
                .and_then(|own| own.tls.root_ca_pem.as_deref()),
            Some(b"OWN".as_slice()),
            "CONTROL: the first read has its own"
        );
        assert_eq!(tls.endpoints.len(), 1, "{:?}", tls.endpoints);
    }

    /// An endpoint whose locator names material that cannot be read refuses the open, as the
    /// session's does. Turned red by an endpoint whose unreadable material is passed over.
    #[test]
    fn a_locators_unreadable_material_refuses_the_open() {
        let endpoint = format!("tls/127.0.0.1:7447#root_ca_certificate={NO_FILE}");
        assert_eq!(
            session_tls(&config(&[(Z_CONFIG_CONNECT_KEY, endpoint.as_str())])).err(),
            Some(Z_EINVAL)
        );
    }

    /// An endpoint that states a key its link does not read is refused with a locator's code whatever
    /// of its material, or of the session's, cannot be read; without that key it is refused with the
    /// material's (CONTROL). Turned red by material read before the keys are judged.
    #[test]
    fn a_key_no_link_reads_is_refused_before_the_material() {
        let own = format!("root_ca_certificate={NO_FILE}");
        let by_session = (Z_CONFIG_TLS_ROOT_CA_CERTIFICATE_KEY, NO_FILE);
        for (key, stated, session) in [
            (Z_CONFIG_CONNECT_KEY, own.as_str(), None),
            (Z_CONFIG_LISTEN_KEY, own.as_str(), None),
            (
                Z_CONFIG_CONNECT_KEY,
                "verify_name_on_connect=1",
                Some(by_session),
            ),
        ] {
            let refused = |span: &str| {
                let endpoint = format!("tls/127.0.0.1:7447#{span}");
                let mut keys = vec![(key, endpoint.as_str())];
                keys.extend(session);
                session_tls(&config(&keys)).err()
            };
            assert_eq!(refused(stated), Some(Z_EINVAL), "CONTROL: {stated}");
            assert_eq!(
                refused(&format!("{stated};enable_mlts=true")),
                Some(crate::result::Z_ERR_CONFIG_LOCATOR_INVALID),
                "{stated}"
            );
        }
    }

    /// The files the open reads are the session's and each locator's, each once, and not a path
    /// whose base64 form wins, nor a chain's of a listener where nothing listens on it. Turned red
    /// by a list that leaves out a locator's file, or one that names a file of the other end.
    #[cfg(feature = "device-requires")]
    #[test]
    fn the_files_named_are_the_sessions_and_each_locators() {
        let endpoint =
            "tls/127.0.0.1:7447#root_ca_certificate=/b/ca.pem;listen_certificate=/a/c.pem";
        let cfg = config(&[
            (Z_CONFIG_TLS_ROOT_CA_CERTIFICATE_KEY, "/a/ca.pem"),
            (Z_CONFIG_TLS_LISTEN_CERTIFICATE_KEY, "/a/c.pem"),
            (Z_CONFIG_TLS_LISTEN_PRIVATE_KEY_KEY, "/a/k.pem"),
            (Z_CONFIG_TLS_LISTEN_PRIVATE_KEY_BASE64_KEY, OWN_B64),
            (Z_CONFIG_CONNECT_KEY, "tls/127.0.0.1:7448"),
            (Z_CONFIG_CONNECT_KEY, endpoint),
        ]);
        assert_eq!(files_named(&cfg), ["/a/ca.pem", "/b/ca.pem"]);
        let cfg = config(&[
            (Z_CONFIG_TLS_ROOT_CA_CERTIFICATE_KEY, "/a/ca.pem"),
            (Z_CONFIG_TLS_LISTEN_CERTIFICATE_KEY, "/a/c.pem"),
            (Z_CONFIG_TLS_LISTEN_PRIVATE_KEY_KEY, "/a/k.pem"),
            (Z_CONFIG_CONNECT_KEY, endpoint),
            (Z_CONFIG_LISTEN_KEY, "tls/127.0.0.1:7449"),
        ]);
        assert_eq!(
            files_named(&cfg),
            ["/a/ca.pem", "/a/c.pem", "/a/k.pem", "/b/ca.pem"]
        );
    }

    /// Where every `tls/` endpoint states keys of its own, the files named are those its own
    /// keys, laid over the session's, name: a file of the session's that one leans on among them,
    /// and one that each states over is not. Turned red by a list that names the session's files
    /// whichever endpoint reads them.
    #[cfg(feature = "device-requires")]
    #[test]
    fn a_session_file_every_endpoint_states_over_is_not_named() {
        for (key, files) in [
            (Z_CONFIG_CONNECT_KEY, &["/b/ca.pem"][..]),
            (Z_CONFIG_LISTEN_KEY, &["/b/ca.pem", "/a/c.pem"][..]),
        ] {
            // A listener is a peer, which reads the session's roots where the build gossips.
            if cfg!(feature = "gossip") && key == Z_CONFIG_LISTEN_KEY {
                continue;
            }
            let cfg = config(&[
                (Z_CONFIG_TLS_ROOT_CA_CERTIFICATE_KEY, "/a/ca.pem"),
                (Z_CONFIG_TLS_LISTEN_CERTIFICATE_KEY, "/a/c.pem"),
                (key, "tls/127.0.0.1:7447#root_ca_certificate=/b/ca.pem"),
            ]);
            assert_eq!(files_named(&cfg), files, "{key:#x}");
        }
    }

    #[cfg(feature = "device-requires")]
    fn files_named(cfg: &ConfigState) -> Vec<String> {
        let open = crate::session::open_config(cfg).unwrap();
        tls_files_named(
            cfg,
            &open,
            &crate::session::ReadEndpoints::of(&open, None, false),
        )
    }

    /// The session's keys of [`OWN_KEYS`], each naming what cannot be read: files that do not
    /// exist and a root that is no base64.
    const UNREADABLE: [(u8, &str); 3] = [
        (Z_CONFIG_TLS_ROOT_CA_CERTIFICATE_BASE64_KEY, "!"),
        (Z_CONFIG_TLS_LISTEN_CERTIFICATE_KEY, NO_FILE),
        (Z_CONFIG_TLS_LISTEN_PRIVATE_KEY_KEY, NO_FILE),
    ];

    /// An endpoint's own root, chain and key.
    const OWN_KEYS: &str = "root_ca_certificate_base64=T1dO;listen_certificate_base64=T1dO;\
                            listen_private_key_base64=T1dO";

    /// Material of the session's that every `tls/` endpoint states over is not read, so what
    /// cannot be read of it refuses no open, as zenoh-pico's open reads the keys of each link it
    /// makes and no others; a `tcp/` endpoint beside them reads none. The session's own material
    /// then holds no certificate and checks the name. Turned red by [`read_session_tls`] reading
    /// the session's keys whichever endpoint leans on them.
    #[test]
    fn a_session_file_every_endpoint_states_over_is_not_read() {
        for (key, role) in [
            (Z_CONFIG_CONNECT_KEY, TlsRole::Dial),
            (Z_CONFIG_LISTEN_KEY, TlsRole::Listen),
        ] {
            // A listener is a peer, which reads the session's where the build gossips.
            if cfg!(feature = "gossip") && role == TlsRole::Listen {
                continue;
            }
            let endpoint = format!("tls/127.0.0.1:7447#{OWN_KEYS}");
            let mut keys = UNREADABLE.to_vec();
            keys.push((Z_CONFIG_TLS_VERIFY_NAME_ON_CONNECT_KEY, "false"));
            keys.push((Z_CONFIG_CONNECT_KEY, "tcp/127.0.0.1:7448"));
            keys.push((key, endpoint.as_str()));
            let tls = session_tls(&config(&keys)).expect("no endpoint reads the session's");
            let own = material_of(&tls, role, &endpoint).expect("the endpoint's own");
            assert_eq!(own.tls.root_ca_pem.as_deref(), Some(b"OWN".as_slice()));
            let listened = (role == TlsRole::Listen).then_some(b"OWN".as_slice());
            assert_eq!(own.tls.listen_cert_pem.as_deref(), listened);
            assert!(
                !own.tls.verify_name_on_connect,
                "the session's key fills the rest"
            );
            assert_eq!(tls.session.root_ca_pem, None);
            assert_eq!(tls.session.listen_cert_pem, None);
            assert!(tls.session.verify_name_on_connect);
        }
    }

    /// One endpoint that leans on the session's unreadable material refuses the open, whatever
    /// the others state: one that states no key, and one that states all but the key that is
    /// unreadable. Turned red by [`session_ends`] asking whether some endpoint states its own, or
    /// by an endpoint's material made without the session's key it leaves out.
    #[test]
    fn an_endpoint_that_leans_on_an_unreadable_session_file_refuses_the_open() {
        let whole = format!("tls/127.0.0.1:7447#{OWN_KEYS}");
        let leaning = "tls/127.0.0.1:7448#listen_certificate_base64=T1dO;\
                       listen_private_key_base64=T1dO";
        for other in ["tls/127.0.0.1:7448", leaning] {
            for (first, last) in [(whole.as_str(), other), (other, whole.as_str())] {
                let mut keys = UNREADABLE.to_vec();
                keys.push((Z_CONFIG_CONNECT_KEY, first));
                keys.push((Z_CONFIG_CONNECT_KEY, last));
                assert_eq!(
                    session_tls(&config(&keys)).err(),
                    Some(Z_EINVAL),
                    "{first} {last}"
                );
            }
        }
        for unread in [
            "tls/127.0.0.1:7448",
            "tls/127.0.0.1:7448#root_ca_certificate_base64=T1dO;listen_private_key_base64=T1dO",
            "tls/127.0.0.1:7448#root_ca_certificate_base64=T1dO;listen_certificate_base64=T1dO",
        ] {
            let mut keys = UNREADABLE.to_vec();
            keys.push((Z_CONFIG_LISTEN_KEY, unread));
            assert_eq!(
                session_tls(&config(&keys)).err(),
                Some(Z_EINVAL),
                "{unread}"
            );
        }
    }

    /// What an end of a link reads of the session's keys is what that end is made of, as each of
    /// pico's two opens loads its own (`vendor/zenoh-pico/src/link/transport/upper/tls_stream.c` @
    /// `ret = _z_tls_load_listen_cert(sock->_tls_ctx, config);` of the listen,
    /// `z_result_t ret_client = _z_tls_load_client_cert(sock->_tls_ctx, config);` of the dial): a
    /// dial opens past a listener's chain and key that cannot be read, a listener under mutual TLS
    /// past a client's, whether the endpoint states a key of its own or none. The CONTROLs are the
    /// same files at the other end, which refuse. Turned red by [`resolve`] reading a pair whichever
    /// end the link is.
    #[test]
    fn an_end_reads_no_file_of_the_other_end() {
        let listeners = [
            (Z_CONFIG_TLS_LISTEN_CERTIFICATE_KEY, NO_FILE),
            (Z_CONFIG_TLS_LISTEN_PRIVATE_KEY_KEY, NO_FILE),
        ];
        let clients = [
            (Z_CONFIG_TLS_ENABLE_MTLS_KEY, "true"),
            (Z_CONFIG_TLS_CONNECT_CERTIFICATE_KEY, NO_FILE),
            (Z_CONFIG_TLS_CONNECT_PRIVATE_KEY_KEY, NO_FILE),
        ];
        let (dial, listen) = (Z_CONFIG_CONNECT_KEY, Z_CONFIG_LISTEN_KEY);
        for endpoint in [
            "tls/127.0.0.1:7447",
            "tls/127.0.0.1:7447#root_ca_certificate_base64=T1dO",
        ] {
            let opened = |unread: &[(u8, &str)], end| {
                let mut keys = vec![(Z_CONFIG_TLS_ROOT_CA_CERTIFICATE_BASE64_KEY, SESSION_B64)];
                keys.extend(unread);
                keys.push((end, endpoint));
                session_tls(&config(&keys))
            };
            for (unread, end, other) in
                [(&listeners[..], dial, listen), (&clients[..], listen, dial)]
            {
                // A listener is a peer, which may dial what it is told of where the build gossips.
                if !(cfg!(feature = "gossip") && end == listen) {
                    let tls = opened(unread, end).expect("a file of the other end");
                    let own = tls.endpoints.first().map_or(&tls.session, |own| &own.tls);
                    assert!(own.root_ca_pem.is_some(), "the end's own is read");
                    assert_eq!(own.require_client_auth, end == listen);
                    assert_eq!(
                        (&own.listen_cert_pem, &own.connect_cert_pem),
                        (&None, &None)
                    );
                }
                assert_eq!(opened(unread, other).err(), Some(Z_EINVAL), "CONTROL");
            }
        }
    }

    /// A session whose every endpoint is of a link that reads no TLS key opens past what cannot be
    /// read of the keys it states, which make no link of it. Turned red by [`session_ends`]
    /// reading the session's keys where no endpoint does.
    #[test]
    fn a_session_of_no_tls_endpoint_reads_no_tls_file() {
        for end in [Z_CONFIG_CONNECT_KEY, Z_CONFIG_LISTEN_KEY] {
            // A listener is a peer, which may dial what it is told of where the build gossips.
            if cfg!(feature = "gossip") && end == Z_CONFIG_LISTEN_KEY {
                continue;
            }
            let mut keys = UNREADABLE.to_vec();
            keys.push((end, "tcp/127.0.0.1:7447"));
            let tls = session_tls(&config(&keys)).expect("no link reads them");
            assert!(!tls.states_material(), "{end:#x}");
        }
    }

    /// A session of no endpoint dials the node its scouting finds, which may be of any link, so
    /// what cannot be read of its keys opens it all the same, as pico's open reads none of them
    /// before it dials: nothing of the material is made of the half that was read. Turned red by
    /// a found node's dial taken for one the config states.
    #[test]
    fn a_session_that_scouts_opens_past_an_unreadable_file() {
        use wz_platform::tls_material::SessionDial;

        let half = [
            (Z_CONFIG_TLS_ROOT_CA_CERTIFICATE_BASE64_KEY, SESSION_B64),
            (Z_CONFIG_TLS_ENABLE_MTLS_KEY, "true"),
            (Z_CONFIG_TLS_CONNECT_CERTIFICATE_KEY, NO_FILE),
        ];
        for keys in [&UNREADABLE, &half] {
            let tls = session_tls(&config(keys)).expect("no endpoint leans on the file");
            assert!(!tls.states_material());
            assert_eq!(tls.dial, SessionDial::Unread);
        }
        let read = session_tls(&config(&half[..1])).expect("readable keys");
        assert_eq!(
            read.session.root_ca_pem.as_deref(),
            Some(b"SESSION".as_slice())
        );
        assert_eq!(read.dial, SessionDial::Found, "CONTROL");
    }

    /// Roots only a node the session finds is dialled with, and which hold no certificate, leave that
    /// dial out where they are judged and refuse nothing; the CONTROL's are left to the channel.
    /// Turned red by [`judge_unsaid`] refusing the open over them, or passing them by.
    #[test]
    fn a_found_nodes_dial_is_left_out_over_roots_that_hold_nothing() {
        use base64::{engine::general_purpose::STANDARD, Engine};
        use wz_platform::tls_material::SessionDial;

        let judged = |roots: &str| {
            let roots = STANDARD.encode(roots);
            let cfg = config(&[(Z_CONFIG_TLS_ROOT_CA_CERTIFICATE_BASE64_KEY, &roots)]);
            let open = crate::session::open_config(&cfg).expect("a mode pico reads");
            let mut read = crate::session::ReadEndpoints::unread();
            read.fill(&open, None, false);
            let mut tls = unstated(true);
            resolve_session_tls(&cfg, &open, &read, &mut tls).expect("base64 text");
            assert_eq!(tls.dial, SessionDial::Found);
            judge_unsaid::<wz_capi_coop::tls::DefaultChannel>(&cfg, &open, &read, &mut tls)
                .map(|()| tls.dial)
        };
        let (cert, _) = wz_host_test_support::localhost_cert_key_pem();
        assert_eq!(judged(&cert), Ok(SessionDial::Found), "CONTROL");
        assert_eq!(judged("a note, and no PEM"), Ok(SessionDial::Unread));
    }

    /// A `quic/` link is made of the session's material whatever its locator states, so one
    /// beside an endpoint of its own keys reads the session's. Turned red by [`session_ends`]
    /// asking the `tls/` endpoints alone.
    #[cfg(feature = "transport-link-quic")]
    #[test]
    fn a_quic_endpoint_reads_the_sessions_material() {
        let whole = format!("tls/127.0.0.1:7447#{OWN_KEYS}");
        let mut keys = UNREADABLE.to_vec();
        keys.push((Z_CONFIG_CONNECT_KEY, whole.as_str()));
        keys.push((Z_CONFIG_CONNECT_KEY, "quic/127.0.0.1:7448"));
        assert_eq!(session_tls(&config(&keys)).err(), Some(Z_EINVAL));
    }

    /// The material of a session that gossips.
    #[cfg(feature = "gossip")]
    mod gossip {
        use super::*;
        use crate::config::Z_CONFIG_MODE_KEY;

        /// A peer that gossips dials nodes no endpoint of its config names, over the session's
        /// material, so it reads that whatever its endpoints state; a client, which does not
        /// gossip, does not. Turned red by [`session_ends`] asking the config's endpoints alone.
        #[test]
        fn a_session_that_gossips_reads_its_own_material() {
            let whole = format!("tls/127.0.0.1:7447#{OWN_KEYS}");
            let read = |mode| {
                let tls = session_tls(&config(&[
                    (Z_CONFIG_TLS_ROOT_CA_CERTIFICATE_BASE64_KEY, SESSION_B64),
                    (Z_CONFIG_MODE_KEY, mode),
                    (Z_CONFIG_CONNECT_KEY, whole.as_str()),
                ]));
                tls.expect("readable keys").session.root_ca_pem
            };
            assert_eq!(read("peer").as_deref(), Some(b"SESSION".as_slice()));
            assert_eq!(read("client"), None);
        }

        /// A peer told of a node opens past what of its keys cannot be read, as a session that
        /// scouts does, and one whose listener is made of them is refused still. Turned red by a
        /// told node's dial taken for one the config states, or by a listener's file passed over
        /// with it.
        #[test]
        fn a_session_that_gossips_opens_past_an_unreadable_file_its_listener_does_not_read() {
            let whole = format!("tls/127.0.0.1:7447#{OWN_KEYS}");
            let opened = |key, endpoint| {
                let mut keys = UNREADABLE.to_vec();
                keys.push((Z_CONFIG_MODE_KEY, "peer"));
                keys.push((key, endpoint));
                session_tls(&config(&keys)).map(|tls| tls.session.root_ca_pem)
            };
            assert_eq!(opened(Z_CONFIG_CONNECT_KEY, whole.as_str()), Ok(None));
            assert_eq!(opened(Z_CONFIG_LISTEN_KEY, whole.as_str()), Ok(None));
            assert_eq!(
                opened(Z_CONFIG_LISTEN_KEY, "tls/127.0.0.1:7447"),
                Err(Z_EINVAL)
            );
        }
    }

    /// A `tls/` endpoint's pre-shared key and identity, at the bounds and between them.
    #[cfg(feature = "link-tls-psk")]
    mod psk {
        use super::*;
        use crate::result::Z_ERR_CONFIG_INVALID_VALUE;

        /// 16 bytes as hex: the fewest a key holds.
        const KEY_16: &str = "000102030405060708090a0b0c0d0e0f";

        /// The session material of a dial of `tls/127.0.0.1:7447` whose config is `own`, beside the
        /// session's own `session` keys.
        fn dial(own: &str, session: &[(u8, &str)]) -> Result<SessionTls, crate::result::ZResult> {
            let endpoint = format!("tls/127.0.0.1:7447#{own}");
            let mut keys = session.to_vec();
            keys.push((Z_CONFIG_CONNECT_KEY, endpoint.as_str()));
            session_tls(&config(&keys))
        }

        /// A dial stating a key and its identity is made of that key alone: the session's roots
        /// and its name check are not laid under it. Upper-case and lower-case hex read alike.
        /// Turned red by [`endpoint_material`] merging the session's keys under a key, or a
        /// [`hex_bytes`] that reads digits two at a time the wrong way round.
        #[test]
        fn a_dials_key_and_identity_make_its_material_alone() {
            let tls = dial(
                "psk=000102030405060708090A0B0C0D0E0F;psk_identity=wz-node",
                &[
                    (Z_CONFIG_TLS_ROOT_CA_CERTIFICATE_BASE64_KEY, SESSION_B64),
                    // One that states none, whose link is made of the session's.
                    (Z_CONFIG_CONNECT_KEY, "tls/127.0.0.1:7448"),
                ],
            )
            .expect("a key and its identity");
            let written =
                "tls/127.0.0.1:7447#psk=000102030405060708090A0B0C0D0E0F;psk_identity=wz-node";
            let own = material_of(&tls, TlsRole::Dial, written).expect("its own");
            let psk = own.tls.psk.get().expect("a pre-shared key");
            assert_eq!(psk.key[..], (0u8..16).collect::<Vec<_>>()[..]);
            assert_eq!(psk.identity, b"wz-node");
            assert_eq!(own.tls.root_ca_pem, None, "nothing of the session's");
            assert_eq!(
                tls.session.root_ca_pem.as_deref(),
                Some(b"SESSION".as_slice()),
                "the session's own material is untouched"
            );
            assert_eq!(tls.session.psk.get(), None);
        }

        /// A listen stating a key and its identity is made of it, as a dial is. Turned red by a
        /// listen locator whose key is one nothing reads.
        #[test]
        fn a_listens_key_and_identity_make_its_listeners_material() {
            let tls = session_tls(&config(&[(
                Z_CONFIG_LISTEN_KEY,
                "tls/0.0.0.0:7447#psk_identity=wz-node;psk=000102030405060708090a0b0c0d0e0f",
            )]))
            .expect("a key and its identity");
            let written =
                "tls/0.0.0.0:7447#psk_identity=wz-node;psk=000102030405060708090a0b0c0d0e0f";
            let own = material_of(&tls, TlsRole::Listen, written).expect("its own");
            assert_eq!(own.tls.psk.get().map(|psk| psk.key.len()), Some(16));
        }

        /// A key at either bound of its length and an identity at its most bytes are read; mutual
        /// TLS turned off, and the name check, are no conflict, and the session's mutual TLS is
        /// not the endpoint's. Turned red by a bound off by one in [`LocatorTls::psk`], or a
        /// conflict judged on the session's keys.
        #[test]
        fn a_key_and_an_identity_at_their_bounds_are_read() {
            let key_32 = "ab".repeat(32);
            let identity_128 = "i".repeat(128);
            for own in [
                format!("psk={KEY_16};psk_identity=n"),
                format!("psk={key_32};psk_identity={identity_128}"),
                format!("psk={KEY_16};psk_identity=n;enable_mtls=0"),
                format!("psk={KEY_16};psk_identity=n;verify_name_on_connect=1"),
            ] {
                let tls = dial(&own, &[]).unwrap_or_else(|code| panic!("{own}: {code}"));
                assert!(tls.endpoints[0].tls.psk.get().is_some(), "{own}");
            }
            let tls = dial(
                &format!("psk={KEY_16};psk_identity=n"),
                &[(Z_CONFIG_TLS_ENABLE_MTLS_KEY, "1")],
            )
            .expect("the session's mutual TLS is not the endpoint's");
            assert!(tls.endpoints[0].tls.psk.get().is_some());
            assert!(!tls.endpoints[0].tls.require_client_auth);
        }

        /// Every locator that states a key or an identity it cannot make a link of is refused
        /// with pico's invalid-value code: one of the two alone, a key not of 16 to 32 bytes of
        /// hex, an identity empty or past 128 bytes, and either beside mutual TLS or any of the
        /// ten certificate and key keys. Turned red by any check of [`LocatorTls::psk`] left out.
        #[test]
        fn a_key_or_identity_no_link_is_made_of_refuses_the_open() {
            let key_15 = "ab".repeat(15);
            let key_33 = "ab".repeat(33);
            let identity_129 = "i".repeat(129);
            let mut refused = vec![
                format!("psk={KEY_16}"),
                String::from("psk_identity=wz-node"),
                String::from("psk=;psk_identity=n"),
                format!("psk={key_15};psk_identity=n"),
                format!("psk={key_33};psk_identity=n"),
                format!("psk={KEY_16}f;psk_identity=n"),
                format!("psk={}zz;psk_identity=n", &KEY_16[..30]),
                format!("psk={KEY_16};psk_identity="),
                format!("psk={KEY_16};psk_identity={identity_129}"),
                format!("psk={KEY_16};psk_identity=n;enable_mtls=1"),
                format!("enable_mtls=true;psk={KEY_16};psk_identity=n"),
            ];
            for name in KEY_IDS
                .iter()
                .zip(TLS_MATERIAL)
                .filter(|(own, _)| CERTIFICATE_KEYS.contains(own))
                .map(|(_, key)| key.name())
            {
                refused.push(format!("psk={KEY_16};psk_identity=n;{name}=T1dO"));
            }
            assert_eq!(refused.len(), 11 + 10, "each of the ten is stated");
            for own in &refused {
                assert_eq!(
                    dial(own, &[]).map(|_| ()),
                    Err(Z_ERR_CONFIG_INVALID_VALUE),
                    "{own}"
                );
            }
        }

        /// The least version of TLS an endpoint states is its link's alone: `1.3` and none take TLS
        /// 1.3 alone, and `1.2` takes TLS 1.2 too where the build has its exchange of a key and is
        /// refused where it has none. Turned red by a statement of one endpoint read for another,
        /// or by [`LocatorTls::takes_tls12`] passing `1.2` over in a build without it.
        #[test]
        fn the_least_version_of_tls_is_each_endpoints_own() {
            let of = |version: &str| dial(&format!("psk={KEY_16};psk_identity=n{version}"), &[]);
            let takes = |tls: &SessionTls, at: usize| {
                let own = tls.endpoints[at].tls.psk.get();
                own.expect("a pre-shared key").takes_tls12
            };
            for version in ["", ";min_tls_version=1.3"] {
                let tls = of(version).unwrap_or_else(|code| panic!("{version}: {code}"));
                assert!(!takes(&tls, 0), "{version}");
            }
            if cfg!(not(feature = "link-tls-psk-legacy-suite")) {
                assert_eq!(
                    of(";min_tls_version=1.2").map(|_| ()),
                    Err(Z_ERR_CONFIG_INVALID_VALUE)
                );
                return;
            }
            let wider =
                format!("tls/127.0.0.1:7447#psk={KEY_16};psk_identity=n;min_tls_version=1.2");
            let default = format!("tls/127.0.0.1:7448#psk={KEY_16};psk_identity=n");
            let listen =
                format!("tls/0.0.0.0:7449#min_tls_version=1.2;psk_identity=n;psk={KEY_16}");
            let tls = session_tls(&config(&[
                (Z_CONFIG_CONNECT_KEY, wider.as_str()),
                (Z_CONFIG_CONNECT_KEY, default.as_str()),
                (Z_CONFIG_LISTEN_KEY, listen.as_str()),
            ]))
            .expect("each endpoint's key");
            let mut found: Vec<(&str, bool)> = (0..tls.endpoints.len())
                .map(|at| (tls.endpoints[at].endpoint.as_str(), takes(&tls, at)))
                .collect();
            found.sort_unstable();
            assert_eq!(
                found,
                [
                    ("tls/0.0.0.0:7449", true),
                    ("tls/127.0.0.1:7447", true),
                    ("tls/127.0.0.1:7448", false),
                ]
            );
        }

        /// A least version that is neither `1.2` nor `1.3`, and one stated of a link of no
        /// pre-shared key, whose certificates' TLS is 1.3 alone, refuse the open. Turned red by a
        /// value [`LocatorTls::takes_tls12`] reads as another, or by [`LocatorTls::states_psk`]
        /// leaving the key out, which opens the link with it unread.
        #[test]
        fn a_least_version_no_link_takes_refuses_the_open() {
            let mut refused: Vec<String> = ["", "1", "1.1", "1.4", "1.20", "tls1.2", " 1.3"]
                .iter()
                .map(|version| format!("psk={KEY_16};psk_identity=n;min_tls_version={version}"))
                .collect();
            for version in ["1.2", "1.3"] {
                refused.push(format!("min_tls_version={version}"));
                refused.push(format!(
                    "min_tls_version={version};root_ca_certificate_base64=T1dO"
                ));
            }
            for own in &refused {
                assert_eq!(
                    dial(own, &[]).map(|_| ()),
                    Err(Z_ERR_CONFIG_INVALID_VALUE),
                    "{own}"
                );
            }
        }

        /// Hex of either case reads two digits a byte, the first the high one; an odd count or a
        /// character no hex digit is is none. Turned red by a reading that takes the low digit
        /// first, or one that drops a trailing digit.
        #[test]
        fn hex_reads_two_digits_a_byte_high_first() {
            let read = |text| hex_bytes(text).ok().map(|bytes| bytes.to_vec());
            assert_eq!(read("0aF1"), Some(vec![0x0a, 0xf1]));
            assert_eq!(read(""), Some(Vec::new()));
            assert_eq!(read("abc"), None);
            assert_eq!(read("0g"), None);
            assert_eq!(read("+1"), None);
        }
    }

    /// A `dtls/` endpoint's material: its pre-shared key, read as a `tls/` endpoint's is, or a
    /// refused open.
    #[cfg(feature = "link-dtls")]
    mod dtls {
        use super::*;
        use crate::result::Z_ERR_CONFIG_INVALID_VALUE;

        const KEY_16: &str = "000102030405060708090a0b0c0d0e0f";

        /// The session material of a dial of `dtls/127.0.0.1:7447` whose config is `own`, none
        /// when `own` is empty, beside the session's own `session` keys.
        fn dial(own: &str, session: &[(u8, &str)]) -> Result<SessionTls, crate::result::ZResult> {
            let endpoint = if own.is_empty() {
                String::from("dtls/127.0.0.1:7447")
            } else {
                format!("dtls/127.0.0.1:7447#{own}")
            };
            let mut keys = session.to_vec();
            keys.push((Z_CONFIG_CONNECT_KEY, endpoint.as_str()));
            session_tls(&config(&keys))
        }

        /// A dial and a listen stating a key and its identity are each made of that key alone,
        /// under their locators, and the session's roots are not laid under it. Turned red by
        /// `reads_tls_keys` leaving `dtls/` out, which leaves the link without its key.
        #[test]
        fn a_dtls_endpoints_key_makes_its_material_alone() {
            let tls = dial(
                &format!("psk={KEY_16};psk_identity=wz-node"),
                &[(Z_CONFIG_TLS_ROOT_CA_CERTIFICATE_BASE64_KEY, SESSION_B64)],
            )
            .expect("a key and its identity");
            let own =
                material_of(&tls, TlsRole::Dial, "dtls/127.0.0.1:7447").expect("its own material");
            let psk = own.tls.psk.get().expect("a pre-shared key");
            assert_eq!(psk.key[..], (0u8..16).collect::<Vec<_>>()[..]);
            assert_eq!(psk.identity, b"wz-node");
            assert_eq!(own.tls.root_ca_pem, None, "nothing of the session's");

            let tls = session_tls(&config(&[(
                Z_CONFIG_LISTEN_KEY,
                "dtls/0.0.0.0:7447#psk_identity=n;psk=000102030405060708090a0b0c0d0e0f",
            )]))
            .expect("a key and its identity");
            let own = material_of(&tls, TlsRole::Listen, "dtls/0.0.0.0:7447").expect("its own");
            assert_eq!(own.tls.psk.get().map(|psk| psk.key.len()), Some(16));
        }

        /// A `dtls/` endpoint that states the waits between its tries beside its key opens, its key
        /// found by the text its row holds, the waits in it. Turned red by the waits refused as a
        /// key no `dtls/` link has, or by a key kept under another text than the row's.
        #[cfg(feature = "link-times")]
        #[test]
        fn a_dtls_endpoint_states_its_waits_beside_its_key() {
            const WAIT: &str = "retry_period_init_ms=250";
            let written = format!("dtls/127.0.0.1:7447#psk={KEY_16};{WAIT};psk_identity=n");
            assert!(wz_capi_coop::locator_text::admits_keys(&written));
            let tls = dial(&format!("psk={KEY_16};{WAIT};psk_identity=n"), &[])
                .expect("a key and its identity");
            let held = &tls.endpoints[0];
            assert_eq!(held.endpoint, format!("dtls/127.0.0.1:7447#{WAIT}"));
            assert!(held.tls.psk.get().is_some());
        }

        /// A `dtls/` endpoint that states no key, a certificate in place of one, half of one, or
        /// one beside mutual TLS, a least version of TLS or any of the ten certificate and key keys refuses the open with
        /// pico's invalid-value code. Turned red by [`endpoint_material`] letting a `dtls/`
        /// endpoint of no key through, or by `each_own_endpoint` passing over one that states none.
        #[test]
        fn a_dtls_endpoint_of_no_key_refuses_the_open() {
            let mut refused = vec![
                String::new(),
                String::from("verify_name_on_connect=0"),
                String::from("root_ca_certificate_base64=T1dO"),
                format!("psk={KEY_16}"),
                String::from("psk_identity=n"),
                format!("psk={KEY_16};psk_identity=n;enable_mtls=1"),
                format!("psk={KEY_16};psk_identity=n;min_tls_version=1.2"),
                format!("psk={KEY_16};psk_identity=n;min_tls_version=1.3"),
            ];
            for name in KEY_IDS
                .iter()
                .zip(TLS_MATERIAL)
                .filter(|(own, _)| CERTIFICATE_KEYS.contains(own))
                .map(|(_, key)| key.name())
            {
                refused.push(format!("psk={KEY_16};psk_identity=n;{name}=T1dO"));
            }
            assert_eq!(refused.len(), 8 + 10, "each of the ten is stated");
            for own in &refused {
                assert_eq!(
                    dial(own, &[]).map(|_| ()),
                    Err(Z_ERR_CONFIG_INVALID_VALUE),
                    "{own:?}"
                );
            }
        }

        /// One session's `tls/` endpoints of a key each open the link their transport names: a
        /// dial whose transport is `tls` the stream of its locator, a dial and a listen whose
        /// transport is `dtls` the `dtls/` link of their address, each made of its own key.
        /// Turned red by [`LocatorTls::link_locator`] handing over the locator as written, so the
        /// key is found by no `dtls/` link, or by a transport read from the session's keys.
        #[test]
        fn each_tls_endpoint_of_a_session_opens_the_link_its_transport_names() {
            let stream = format!("tls/127.0.0.1:7447#psk={KEY_16};psk_identity=n;transport=tls");
            let datagrams =
                format!("tls/127.0.0.1:7448#psk={KEY_16};psk_identity=n;transport=dtls");
            let listen = format!("tls/0.0.0.0:7449#transport=dtls;psk_identity=n;psk={KEY_16}");
            let tls = session_tls(&config(&[
                (Z_CONFIG_CONNECT_KEY, stream.as_str()),
                (Z_CONFIG_CONNECT_KEY, datagrams.as_str()),
                (Z_CONFIG_LISTEN_KEY, listen.as_str()),
            ]))
            .expect("each endpoint's key");
            // The rows are the order the engine is handed the dials in, which is the config's
            // and not the order they were inserted in: each endpoint is found by its text.
            let mut found: Vec<(&str, TlsRole)> = tls
                .endpoints
                .iter()
                .map(|own| (own.endpoint.as_str(), own.role))
                .collect();
            found.sort_by_key(|(endpoint, _)| *endpoint);
            assert_eq!(
                found,
                [
                    ("dtls/0.0.0.0:7449", TlsRole::Listen),
                    ("dtls/127.0.0.1:7448", TlsRole::Dial),
                    ("tls/127.0.0.1:7447", TlsRole::Dial),
                ]
            );
            let mut dial_rows: Vec<usize> = tls
                .endpoints
                .iter()
                .filter(|own| own.role == TlsRole::Dial)
                .map(|own| own.row)
                .collect();
            dial_rows.sort_unstable();
            assert_eq!(dial_rows, [0, 1], "a row each");
            assert!(tls.endpoints.iter().all(|own| own.tls.psk.get().is_some()));
        }

        /// A `tls/` endpoint whose transport is `dtls` and that states no key, half of one, a
        /// certificate in place of one, or a least version of TLS refuses the open as a `dtls/` one does. Turned red by
        /// [`LocatorTls::is_dtls`] reading the scheme alone.
        #[test]
        fn a_tls_endpoint_of_the_dtls_transport_and_no_key_refuses_the_open() {
            for own in [
                String::from("transport=dtls"),
                format!("psk={KEY_16};transport=dtls"),
                String::from("psk_identity=n;transport=dtls"),
                String::from("transport=dtls;root_ca_certificate_base64=T1dO"),
                format!("psk={KEY_16};psk_identity=n;transport=dtls;min_tls_version=1.3"),
            ] {
                let endpoint = format!("tls/127.0.0.1:7447#{own}");
                assert_eq!(
                    session_tls(&config(&[(Z_CONFIG_CONNECT_KEY, endpoint.as_str())])).map(|_| ()),
                    Err(Z_ERR_CONFIG_INVALID_VALUE),
                    "{own}"
                );
            }
        }

        /// A `dtls/` endpoint names no file the open reads, whatever certificate path it states.
        /// Turned red by [`tls_files_named`] reading a `dtls/` endpoint's keys as a `tls/` one's.
        #[cfg(feature = "device-requires")]
        #[test]
        fn a_dtls_endpoint_names_no_file() {
            let cfg = config(&[(
                Z_CONFIG_CONNECT_KEY,
                "dtls/127.0.0.1:7447#root_ca_certificate=/a/ca.pem",
            )]);
            let open = crate::session::open_config(&cfg).unwrap();
            let read = crate::session::ReadEndpoints::of(&open, None, false);
            assert!(tls_files_named(&cfg, &open, &read).is_empty());
        }
    }

    /// Without `link-tls-psk` the two keys are keys the `tls/` link does not know, for which its open
    /// is refused rather than made of a certificate in the key's place. Turned red by a build that
    /// opens the link with the key unread.
    #[cfg(not(feature = "link-tls-psk"))]
    #[test]
    fn without_the_feature_a_pre_shared_key_refuses_the_locator() {
        let of = |config| wz_capi_coop::locator_text::admits_keys(config);
        assert!(!of(
            "tls/127.0.0.1:7447#psk=000102030405060708090a0b0c0d0e0f;psk_identity=n"
        ));
        assert!(
            of("tls/127.0.0.1:7447#root_ca_certificate_base64=T1dO"),
            "CONTROL"
        );
    }
}
