// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `zenoh`, a key's text not in canon form handed to every door that takes a key: upstream's crate
//! (`up_zenoh`) and wz's (`wz_zenoh`) given the same texts on a session of their own, the answers
//! equal as text. Each text that is not in canon form stands beside the canon text of the same set,
//! the control, so a refusal is the text's and not the door's.
//!
//! Upstream refuses such a text wherever a key is made of one: its judgement walks the text and
//! answers a `**` followed by a wildcard chunk with an error
//! (`commons/zenoh-keyexpr/src/key_expr/borrowed.rs` @
//! `(Some(&b'*'), None | Some(&b'/')) => DoubleStarAfterDoubleStar,`).

/// Texts not in canon form, each beside the canon text of the same set, and one that is no key.
const KEYS: [&str; 7] = [
    "nc/a/**/**/b",
    "nc/a/**/b",
    "nc/a/**/*",
    "nc/a/*/**",
    "nc/a/$*",
    "nc/a/*",
    "nc/a//b",
];

/// An error as text without the places of the crates that made it.
fn plain(s: &str) -> String {
    let mut out = String::new();
    let mut rest = s;
    while let Some(j) = rest.find(".rs:") {
        match rest[..j].rfind(" at ") {
            Some(i) => {
                out.push_str(&rest[..i]);
                let after = &rest[j + 4..];
                let digits = after.chars().take_while(char::is_ascii_digit).count();
                rest = &after[digits..];
            }
            None => {
                out.push_str(&rest[..j + 4]);
                rest = &rest[j + 4..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// A result as text: the key a door made, or the error it answered.
fn text<T: std::fmt::Display, E: std::fmt::Display>(r: Result<T, E>) -> String {
    match r {
        Ok(v) => format!("Ok({v})"),
        Err(e) => format!("Err({})", plain(&e.to_string())),
    }
}

macro_rules! answers {
    ($name:ident, $z:ident) => {
        mod $name {
            use $z::{key_expr::KeyExpr, Config, Wait};

            use super::{text, KEYS};

            /// What each door of a session that dials nobody answers for each of [`KEYS`].
            pub fn answers() -> Vec<String> {
                let config = Config::from_json5(
                    r#"{ mode: "peer", listen: { endpoints: [] }, connect: { endpoints: [] },
                         scouting: { multicast: { enabled: false } } }"#,
                )
                .expect("a configuration zenoh reads");
                let session = $z::open(config)
                    .wait()
                    .expect("a session that dials nobody");
                let mut out = Vec::new();
                for key in KEYS {
                    let made = |r: Result<KeyExpr<'_>, _>| text(r.map(|k| k.to_string()));
                    let mut line = format!("{key}:");
                    line += &format!(" try_from={}", made(KeyExpr::try_from(key)));
                    line += &format!(
                        " autocanonize={}",
                        made(KeyExpr::autocanonize(key.to_string()))
                    );
                    line += &format!(
                        " declare_keyexpr={}",
                        made(session.declare_keyexpr(key).wait())
                    );
                    line += &format!(
                        " declare_subscriber={}",
                        text(
                            session
                                .declare_subscriber(key)
                                .callback(|_| {})
                                .wait()
                                .map(|s| s.key_expr().to_string())
                        )
                    );
                    line += &format!(
                        " declare_publisher={}",
                        text(
                            session
                                .declare_publisher(key)
                                .wait()
                                .map(|p| p.key_expr().to_string())
                        )
                    );
                    line += &format!(
                        " put={}",
                        text(session.put(key, "x").wait().map(|()| "sent"))
                    );
                    out.push(line);
                }
                session.close().wait().expect("a close");
                out
            }
        }
    };
}

answers!(up, up_zenoh);
answers!(wz, wz_zenoh);

/// Every door of both crates answers each text alike: upstream's answers are printed, one line a
/// text, as the record of what upstream takes and refuses. Turned red by a door of wz's crate that
/// takes a text upstream refuses, or refuses one it takes.
#[test]
fn every_door_answers_a_text_not_in_canon_form_as_upstream_does() {
    let up = up::answers();
    let wz = wz::answers();
    for line in &up {
        println!("upstream {line}");
    }
    for (u, w) in up.iter().zip(&wz) {
        assert_eq!(u, w, "upstream and wz answer this text apart");
    }
    assert_eq!(up.len(), wz.len());
}
