// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A credential read from a node's document, held so that no print of the document shows it.

/// A credential read from a config, which a `Debug` print of the config must not show.
///
/// The document's typed form (`ZenohNodeConfig`) derives `Debug`, and a node's config is printed: in assertion failures, in
/// logs a host writes of what it started with, in a bug report. A password held as a plain
/// `String` would be in every one of them. This type holds the text, hands it out only through
/// [`Self::expose`] (the one place a reader of the code has to look to see it used), and prints
/// as `SecretText(<redacted>)`. It compares by value so the config still compares.
#[derive(Clone, PartialEq, Eq)]
pub struct SecretText(String);

impl SecretText {
    /// Hold `text` as a secret.
    pub fn new(text: impl Into<String>) -> Self {
        Self(text.into())
    }

    /// The text. Called where the credential is presented, and nowhere else.
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl core::fmt::Debug for SecretText {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str("SecretText(<redacted>)")
    }
}
