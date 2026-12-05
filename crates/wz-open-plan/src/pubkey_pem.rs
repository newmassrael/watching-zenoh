// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The four upstream `transport/auth/pubkey` keys that name an RSA identity, as the
//! configuration's reader hands them to the runtime's loader
//! (`wz_runtime_tokio::extauth_pubkey_store::keypair_from_config`), which reads the files and
//! decodes the keys.

/// The four upstream `transport/auth/pubkey` config keys that name an RSA
/// identity, borrowed rather than owned so a caller can pass a parsed config
/// without cloning it.
///
/// A struct rather than four positional arguments deliberately: the four are two
/// interchangeable-looking pairs, and a transposed `public`/`private` would build
/// a node that advertises its private key.
#[derive(Debug, Default, Clone, Copy)]
pub struct PubKeyPemConfig<'a> {
    /// `transport/auth/pubkey/public_key_pem` — the PEM text itself.
    pub public_key_pem: Option<&'a str>,
    /// `transport/auth/pubkey/private_key_pem` — the PEM text itself.
    pub private_key_pem: Option<&'a str>,
    /// `transport/auth/pubkey/public_key_file` — a path to a PEM file.
    pub public_key_file: Option<&'a str>,
    /// `transport/auth/pubkey/private_key_file` — a path to a PEM file.
    pub private_key_file: Option<&'a str>,
}
