// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a node's document states that holds a secret, in types no print of the document shows it
//! by: a credential, and the endpoints, whose config can state a private key or a pre-shared one.

use wz_session_core::endpoint::ShownEndpoint;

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

/// The endpoints of one list, each as the document states it: a `Vec<String>` in all but its
/// `Debug`, which shows each as [`ShownEndpoint`] does.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct EndpointTexts(Vec<String>);

impl core::fmt::Debug for EndpointTexts {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_list()
            .entries(self.0.iter().map(|text| ShownEndpoint(text)))
            .finish()
    }
}

impl core::ops::Deref for EndpointTexts {
    type Target = Vec<String>;

    fn deref(&self) -> &Vec<String> {
        &self.0
    }
}

impl core::ops::DerefMut for EndpointTexts {
    fn deref_mut(&mut self) -> &mut Vec<String> {
        &mut self.0
    }
}

impl From<Vec<String>> for EndpointTexts {
    fn from(texts: Vec<String>) -> Self {
        Self(texts)
    }
}

impl From<EndpointTexts> for Vec<String> {
    fn from(texts: EndpointTexts) -> Self {
        texts.0
    }
}

impl FromIterator<String> for EndpointTexts {
    fn from_iter<I: IntoIterator<Item = String>>(texts: I) -> Self {
        Self(texts.into_iter().collect())
    }
}

impl IntoIterator for EndpointTexts {
    type Item = String;
    type IntoIter = std::vec::IntoIter<String>;

    fn into_iter(self) -> Self::IntoIter {
        self.0.into_iter()
    }
}

impl<'a> IntoIterator for &'a EndpointTexts {
    type Item = &'a String;
    type IntoIter = core::slice::Iter<'a, String>;

    fn into_iter(self) -> Self::IntoIter {
        self.0.iter()
    }
}

impl<T> PartialEq<Vec<T>> for EndpointTexts
where
    String: PartialEq<T>,
{
    fn eq(&self, other: &Vec<T>) -> bool {
        self.0 == *other
    }
}

impl<T, const N: usize> PartialEq<[T; N]> for EndpointTexts
where
    String: PartialEq<T>,
{
    fn eq(&self, other: &[T; N]) -> bool {
        self.0 == *other
    }
}

#[cfg(test)]
mod tests {
    use super::EndpointTexts;

    /// A list prints as the `Vec` it holds does, but for the values of an endpoint's secret keys.
    /// Turned red by a `Debug` derived for the type.
    #[test]
    fn a_list_of_endpoints_prints_no_secret() {
        let plain = vec![String::from("tcp/h:1"), String::from("udp/h:2#iface=lo")];
        assert_eq!(
            format!("{:?}", EndpointTexts::from(plain.clone())),
            format!("{plain:?}")
        );
        let keyed: EndpointTexts = ["tls/h:1#psk=0badc0de;psk_identity=n", "tcp/h:2"]
            .into_iter()
            .map(String::from)
            .collect();
        assert_eq!(
            format!("{keyed:?}"),
            r#"["tls/h:1#psk=<8 bytes>;psk_identity=n", "tcp/h:2"]"#
        );
        assert_eq!(keyed[0], "tls/h:1#psk=0badc0de;psk_identity=n");
        assert_eq!(EndpointTexts::default(), Vec::<String>::new());
    }
}
