// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a node's document states that holds a secret, in types no print of the document shows it
//! by: a credential, and the endpoints, whose config can state a private key or a pre-shared one.

use wz_session_core::bounded::wipe_text;
use wz_session_core::endpoint::ShownEndpoint;
use wz_session_core::json5::Json5Value;

/// The members of a document that hold a credential, by path. The five of
/// `transport/link/tls` are the ones upstream's configuration never serializes
/// (`commons/zenoh-config/src/lib.rs` @
/// `// Skip serializing field because they contain secrets`); it does serialize the other two,
/// and answers no query with them: its admin space subscribes `config/**` and has no handler for
/// a read of it (`zenoh/src/net/runtime/adminspace.rs` @ `add_handler!("metrics", metrics);`).
/// wz's does, to whoever may ask, so it leaves them out as well.
const SECRET_MEMBERS: [&str; 7] = [
    "transport/link/tls/root_ca_certificate_base64",
    "transport/link/tls/listen_private_key_base64",
    "transport/link/tls/listen_certificate_base64",
    "transport/link/tls/connect_private_key_base64",
    "transport/link/tls/connect_certificate_base64",
    "transport/auth/usrpwd/password",
    "transport/auth/pubkey/private_key_pem",
];

/// `document` as a node reports its configuration to a query: without the members that hold a
/// credential, without any member named `private`, which upstream's own rendering leaves out at
/// every depth (`commons/zenoh-config/src/lib.rs` @ `o.remove("private");`), and with each secret
/// an endpoint states shown by its length ([`ShownEndpoint`]).
pub fn shown_document(document: &Json5Value) -> Json5Value {
    shown_at("", document)
}

/// The value at `path` as [`shown_document`] shows it. A member is known by its joined path, so
/// one whose own name holds the `/` of a flat spelling is known too.
fn shown_at(path: &str, value: &Json5Value) -> Json5Value {
    match value {
        Json5Value::Object(members) => Json5Value::Object(
            members
                .iter()
                .filter(|(name, _)| name != "private")
                .filter_map(|(name, value)| {
                    let at = match path {
                        "" => name.clone(),
                        path => format!("{path}/{name}"),
                    };
                    (!SECRET_MEMBERS.contains(&at.as_str()))
                        .then(|| (name.clone(), shown_at(&at, value)))
                })
                .collect(),
        ),
        Json5Value::Array(items) => {
            Json5Value::Array(items.iter().map(|item| shown_at(path, item)).collect())
        }
        Json5Value::String(text) => Json5Value::String(ShownEndpoint(text).to_string()),
        Json5Value::Null | Json5Value::Bool(_) | Json5Value::Number(_) => value.clone(),
    }
}

/// A document read, its values overwritten before their memory is given back: what the reader
/// takes of it is held in types of their own.
pub struct WipedDocument(pub Json5Value);

impl Drop for WipedDocument {
    fn drop(&mut self) {
        self.0.wipe();
    }
}

impl core::ops::Deref for WipedDocument {
    type Target = Json5Value;

    fn deref(&self) -> &Json5Value {
        &self.0
    }
}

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

    /// The text `shown` writes, in one block made its size first: a text that grew leaves a part
    /// of it in each block it grew out of. `shown` writes the same text each time it is asked.
    pub fn of(shown: &impl core::fmt::Display) -> Self {
        use core::fmt::Write as _;

        struct Size(usize);
        impl core::fmt::Write for Size {
            fn write_str(&mut self, s: &str) -> core::fmt::Result {
                self.0 = self.0.saturating_add(s.len());
                Ok(())
            }
        }
        let mut size = Size(0);
        let _ = write!(size, "{shown}");
        let mut text = Self(String::with_capacity(size.0));
        let _ = write!(text.0, "{shown}");
        text
    }

    /// The text. Called where the credential is presented, and nowhere else.
    pub fn expose(&self) -> &str {
        &self.0
    }
}

/// The text is overwritten before its memory is given back.
impl Drop for SecretText {
    fn drop(&mut self) {
        wipe_text(&mut self.0);
    }
}

impl core::fmt::Debug for SecretText {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str("SecretText(<redacted>)")
    }
}

/// The endpoints of one list, each as the document states it: a `Vec<String>` in all but its
/// `Debug`, which shows each as [`ShownEndpoint`] does, and its drop, which overwrites each before
/// its memory is given back. A text taken out of the list is its taker's to overwrite.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct SecretEndpoints(Vec<String>);

impl Drop for SecretEndpoints {
    fn drop(&mut self) {
        self.0.iter_mut().for_each(wipe_text);
    }
}

impl core::fmt::Debug for SecretEndpoints {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_list()
            .entries(self.0.iter().map(|text| ShownEndpoint(text)))
            .finish()
    }
}

impl core::ops::Deref for SecretEndpoints {
    type Target = Vec<String>;

    fn deref(&self) -> &Vec<String> {
        &self.0
    }
}

impl core::ops::DerefMut for SecretEndpoints {
    fn deref_mut(&mut self) -> &mut Vec<String> {
        &mut self.0
    }
}

impl From<Vec<String>> for SecretEndpoints {
    fn from(texts: Vec<String>) -> Self {
        Self(texts)
    }
}

impl From<SecretEndpoints> for Vec<String> {
    fn from(mut texts: SecretEndpoints) -> Self {
        core::mem::take(&mut texts.0)
    }
}

impl FromIterator<String> for SecretEndpoints {
    fn from_iter<I: IntoIterator<Item = String>>(texts: I) -> Self {
        Self(texts.into_iter().collect())
    }
}

impl IntoIterator for SecretEndpoints {
    type Item = String;
    type IntoIter = std::vec::IntoIter<String>;

    fn into_iter(self) -> Self::IntoIter {
        Vec::from(self).into_iter()
    }
}

impl<'a> IntoIterator for &'a SecretEndpoints {
    type Item = &'a String;
    type IntoIter = core::slice::Iter<'a, String>;

    fn into_iter(self) -> Self::IntoIter {
        self.0.iter()
    }
}

impl<T> PartialEq<Vec<T>> for SecretEndpoints
where
    String: PartialEq<T>,
{
    fn eq(&self, other: &Vec<T>) -> bool {
        self.0 == *other
    }
}

impl<T, const N: usize> PartialEq<[T; N]> for SecretEndpoints
where
    String: PartialEq<T>,
{
    fn eq(&self, other: &[T; N]) -> bool {
        self.0 == *other
    }
}

#[cfg(test)]
mod tests {
    use super::{shown_document, SecretEndpoints, SECRET_MEMBERS};
    use wz_session_core::json5::parse;

    /// A document is reported without its credentials, nested or spelled flat, without what it
    /// marks private and with an endpoint's key by its length; the rest of it is as it was. Turned
    /// red by a member left out of `SECRET_MEMBERS`, by a `private` kept (`shown_at`), or by an
    /// endpoint copied as it is written.
    #[test]
    fn a_reported_document_holds_no_secret() {
        let document = parse(
            r#"{ mode: "peer",
                 connect: { endpoints: ["tls/h:1#connect_private_key_raw=0badc0de", "tcp/h:2"] },
                 transport: { link: { tls: { listen_private_key_base64: "0badc0de",
                                             listen_private_key: "/etc/key.pem" } },
                              auth: { usrpwd: { user: "u", password: "0badc0de" },
                                      pubkey: { private_key_pem: "0badc0de" } } },
                 plugins: { p: { private: { token: "0badc0de" }, rate: 1.5 } },
                 "transport/auth/usrpwd/password": "0badc0de" }"#,
        )
        .expect("json5");
        assert_eq!(
            shown_document(&document).to_json_text(),
            concat!(
                r#"{"mode":"peer","#,
                r#""connect":{"endpoints":["tls/h:1#connect_private_key_raw=<8 bytes>","tcp/h:2"]},"#,
                r#""transport":{"link":{"tls":{"listen_private_key":"/etc/key.pem"}},"#,
                r#""auth":{"usrpwd":{"user":"u"},"pubkey":{}}},"#,
                r#""plugins":{"p":{"rate":1.5}}}"#
            )
        );
        for path in SECRET_MEMBERS {
            let flat = parse(&format!(r#"{{ "{path}": "0badc0de" }}"#)).expect("json5");
            assert_eq!(shown_document(&flat).to_json_text(), "{}", "{path}");
        }
    }

    /// CONTROL: a document that states no secret is reported as it is, a scalar among them and a
    /// text that is no endpoint.
    #[test]
    fn a_document_with_no_secret_is_reported_as_it_is() {
        for text in [
            r#"{"a":[null,true,1.50,"x#iface=z","a/b=c"],"b":{}}"#,
            "null",
            "[]",
        ] {
            let document = parse(text).expect("json5");
            assert_eq!(shown_document(&document), document, "{text}");
        }
    }

    /// A list prints as the `Vec` it holds does, but for the values of an endpoint's secret keys.
    /// Turned red by a `Debug` derived for the type.
    #[test]
    fn a_list_of_endpoints_prints_no_secret() {
        let plain = vec![String::from("tcp/h:1"), String::from("udp/h:2#iface=lo")];
        assert_eq!(
            format!("{:?}", SecretEndpoints::from(plain.clone())),
            format!("{plain:?}")
        );
        let keyed: SecretEndpoints = ["tls/h:1#psk=0badc0de;iface=lo", "tcp/h:2"]
            .into_iter()
            .map(String::from)
            .collect();
        assert_eq!(
            format!("{keyed:?}"),
            r#"["tls/h:1#psk=<8 bytes>;iface=lo", "tcp/h:2"]"#
        );
        assert_eq!(keyed[0], "tls/h:1#psk=0badc0de;iface=lo");
        let bare = SecretEndpoints::from(vec![String::from("tls/h:1#0badc0de")]);
        assert_eq!(format!("{bare:?}"), r#"["tls/h:1#<no name, 8 bytes>"]"#);
        assert_eq!(SecretEndpoints::default(), Vec::<String>::new());
    }
}
