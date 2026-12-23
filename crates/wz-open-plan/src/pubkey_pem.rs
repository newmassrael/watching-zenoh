// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The four upstream `transport/auth/pubkey` keys that name an RSA identity, as the
//! configuration's reader hands them to the identity's loader
//! (`crate::pubkey_identity::identity_from_config`, with `access-extauth-pubkey`), which reads
//! the files and checks the keys.

/// The four upstream `transport/auth/pubkey` config keys that name an RSA
/// identity, borrowed rather than owned so a caller can pass a parsed config
/// without cloning it.
///
/// A struct rather than four positional arguments deliberately: the four are two
/// interchangeable-looking pairs, and a transposed `public`/`private` would build
/// a node that advertises its private key.
#[derive(Default, Clone, Copy)]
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

/// The private key's text is shown by its length.
impl core::fmt::Debug for PubKeyPemConfig<'_> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        let Self {
            public_key_pem,
            private_key_pem,
            public_key_file,
            private_key_file,
        } = self;
        f.debug_struct("PubKeyPemConfig")
            .field("public_key_pem", public_key_pem)
            .field(
                "private_key_pem",
                &private_key_pem.map(|pem| format!("<{} bytes>", pem.len())),
            )
            .field("public_key_file", public_key_file)
            .field("private_key_file", private_key_file)
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use super::PubKeyPemConfig;

    /// Turned red by a derived `Debug`.
    #[test]
    fn the_private_key_is_not_printed() {
        let printed = format!(
            "{:?}",
            PubKeyPemConfig {
                public_key_pem: Some("PUB-PEM"),
                private_key_pem: Some("PRI-PEM"),
                public_key_file: None,
                private_key_file: Some("/pri.pem"),
            }
        );
        assert!(!printed.contains("PRI-PEM"), "{printed}");
        for shown in ["PUB-PEM", "<7 bytes>", "/pri.pem"] {
            assert!(printed.contains(shown), "{printed}");
        }
    }
}
