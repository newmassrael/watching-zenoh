// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The node's RSA identity from the configuration's four pubkey keys, decoded into the key the
//! pubkey method (`wz_auth::pubkey`) is built with.
//!
//! The document's reader (`wz-open-plan`) reads and checks the keys and holds no cryptography,
//! and the method's crate holds no document reader; this is where the two meet in this runtime.

use wz_auth::pubkey::rsa::pkcs1::DecodeRsaPrivateKey;
use wz_auth::pubkey::rsa::RsaPrivateKey;

// The four keys as the configuration's reader states them (`wz-open-plan`); the loader below
// turns them into a key pair.
pub use wz_open_plan::pubkey_pem::PubKeyPemConfig;

// Why the identity could not be read, as the configuration's reader says.
pub use wz_open_plan::pubkey_identity::PubKeyLoadError;

/// The node's RSA identity from the four config keys, as the configuration's reader reads and
/// checks it (`wz_open_plan::pubkey_identity::identity_from_config`, where its precedence, its
/// refusals and its one stated divergence from upstream are argued), as this runtime's key.
pub fn keypair_from_config(
    config: PubKeyPemConfig<'_>,
) -> Result<Option<RsaPrivateKey>, PubKeyLoadError> {
    let Some(identity) = wz_open_plan::pubkey_identity::identity_from_config(config)? else {
        return Ok(None);
    };
    // The reader checked the key as `rsa` does, so this decodes; were the two ever to part, the
    // key is refused here and not held half-read.
    RsaPrivateKey::from_pkcs1_der(identity.private_key_pkcs1_der())
        .map(Some)
        .map_err(PubKeyLoadError::PrivateKey)
}

#[cfg(test)]
mod tests {
    use super::*;
    use wz_auth::pubkey::generate_keypair;
    use wz_auth::pubkey::rsa::pkcs1::{EncodeRsaPrivateKey, EncodeRsaPublicKey, LineEnding};
    use wz_auth::pubkey::rsa::RsaPublicKey;

    /// A fresh 512-bit RSA keypair — small for test speed. The PEM format is
    /// key-size-agnostic; production keys are 2048+.
    fn keypair() -> RsaPrivateKey {
        generate_keypair(512).expect("512-bit test RSA key")
    }

    fn pem_pair(private: &RsaPrivateKey) -> (String, String) {
        let public = RsaPublicKey::from(private)
            .to_pkcs1_pem(LineEnding::LF)
            .expect("public PEM");
        let secret = private
            .to_pkcs1_pem(LineEnding::LF)
            .expect("private PEM")
            .to_string();
        (public, secret)
    }

    #[test]
    fn nothing_configured_is_not_an_error() {
        let loaded =
            keypair_from_config(PubKeyPemConfig::default()).expect("no keys is not a fault");
        assert!(loaded.is_none());
    }

    #[test]
    fn an_inline_pem_pair_round_trips_to_the_same_key() {
        let private = keypair();
        let (public_pem, private_pem) = pem_pair(&private);
        let loaded = keypair_from_config(PubKeyPemConfig {
            public_key_pem: Some(&public_pem),
            private_key_pem: Some(&private_pem),
            ..Default::default()
        })
        .expect("a matched inline pair loads")
        .expect("and is configured");
        assert_eq!(loaded, private);
    }

    #[test]
    fn a_pem_file_pair_round_trips_to_the_same_key() {
        let dir = std::env::temp_dir().join(format!("wz-pubkey-pem-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("temp dir");
        let private = keypair();
        let (public_pem, private_pem) = pem_pair(&private);
        let public_path = dir.join("pub.pem");
        let private_path = dir.join("pri.pem");
        std::fs::write(&public_path, &public_pem).expect("write public");
        std::fs::write(&private_path, &private_pem).expect("write private");

        let loaded = keypair_from_config(PubKeyPemConfig {
            public_key_file: public_path.to_str(),
            private_key_file: private_path.to_str(),
            ..Default::default()
        })
        .expect("a matched file pair loads")
        .expect("and is configured");
        assert_eq!(loaded, private);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn half_a_pair_is_refused_rather_than_falling_through() {
        // Upstream bails on each half-pair. The fall-through this pins against is
        // the dangerous one: an operator who misspells `private_key_pem` would
        // otherwise get `Ok(None)` -- a node that starts, reports pubkey
        // configured, and authenticates with nothing.
        let private = keypair();
        let (public_pem, private_pem) = pem_pair(&private);

        assert!(matches!(
            keypair_from_config(PubKeyPemConfig {
                public_key_pem: Some(&public_pem),
                ..Default::default()
            }),
            Err(PubKeyLoadError::MissingPrivateKey { from_file: false })
        ));
        assert!(matches!(
            keypair_from_config(PubKeyPemConfig {
                private_key_pem: Some(&private_pem),
                ..Default::default()
            }),
            Err(PubKeyLoadError::MissingPublicKey { from_file: false })
        ));
        assert!(matches!(
            keypair_from_config(PubKeyPemConfig {
                public_key_file: Some("/nonexistent/pub.pem"),
                ..Default::default()
            }),
            Err(PubKeyLoadError::MissingPrivateKey { from_file: true })
        ));
        assert!(matches!(
            keypair_from_config(PubKeyPemConfig {
                private_key_file: Some("/nonexistent/pri.pem"),
                ..Default::default()
            }),
            Err(PubKeyLoadError::MissingPublicKey { from_file: true })
        ));
    }

    #[test]
    fn the_inline_pair_wins_over_the_file_pair() {
        // Upstream tries inline PEM first and returns before reaching the files.
        // The files here do not exist, so if the precedence were reversed this
        // would fail to READ rather than quietly pick the other key -- which is
        // what makes the assertion about precedence and not about equality.
        let private = keypair();
        let (public_pem, private_pem) = pem_pair(&private);
        let loaded = keypair_from_config(PubKeyPemConfig {
            public_key_pem: Some(&public_pem),
            private_key_pem: Some(&private_pem),
            public_key_file: Some("/nonexistent/pub.pem"),
            private_key_file: Some("/nonexistent/pri.pem"),
        })
        .expect("the inline pair is used and the files are never opened")
        .expect("and is configured");
        assert_eq!(loaded, private);
    }

    #[test]
    fn a_mismatched_pair_is_refused_at_load() {
        // wz's stated divergence: it derives its public key from its private one,
        // so without this check a mismatched config would be silently repaired
        // and wz would complete a handshake upstream refuses.
        let private = keypair();
        let (_, private_pem) = pem_pair(&private);
        let (other_public_pem, _) = pem_pair(&keypair());

        assert!(matches!(
            keypair_from_config(PubKeyPemConfig {
                public_key_pem: Some(&other_public_pem),
                private_key_pem: Some(&private_pem),
                ..Default::default()
            }),
            Err(PubKeyLoadError::Mismatched)
        ));
    }

    #[test]
    fn malformed_pem_names_which_half_was_malformed() {
        // `exit code is not a diagnosis` applies to error types too: a single
        // opaque `InvalidPem` would leave an operator re-checking both files.
        let private = keypair();
        let (public_pem, private_pem) = pem_pair(&private);

        assert!(matches!(
            keypair_from_config(PubKeyPemConfig {
                public_key_pem: Some("not a pem"),
                private_key_pem: Some(&private_pem),
                ..Default::default()
            }),
            Err(PubKeyLoadError::PublicKey(_))
        ));
        assert!(matches!(
            keypair_from_config(PubKeyPemConfig {
                public_key_pem: Some(&public_pem),
                private_key_pem: Some("not a pem"),
                ..Default::default()
            }),
            Err(PubKeyLoadError::PrivateKey(_))
        ));
    }
}
