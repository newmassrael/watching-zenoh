// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

use super::*;
use wz_session_core::named_key::{KeyShape, NamedKey};

/// A change with its texts borrowed, as an engine sends it.
type Sent<'t> = Change<&'t str, NamedKey<'t>>;

/// Where a text copied into a [`Store`] lies.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct At {
    from: usize,
    len: usize,
}

/// A holder's text, of a fixed room; `copies` counts the texts copied into it.
struct Store {
    bytes: [u8; 64],
    len: usize,
    copies: usize,
}

impl Store {
    fn new() -> Self {
        Self {
            bytes: [0; 64],
            len: 0,
            copies: 0,
        }
    }

    fn copy(&mut self, text: &str) -> Option<At> {
        let from = self.len;
        let end = from.checked_add(text.len())?;
        self.bytes
            .get_mut(from..end)?
            .copy_from_slice(text.as_bytes());
        self.len = end;
        self.copies = self.copies.saturating_add(1);
        Some(At {
            from,
            len: text.len(),
        })
    }

    fn text(&self, at: At) -> &str {
        self.bytes
            .get(at.from..at.from.saturating_add(at.len))
            .and_then(|bytes| core::str::from_utf8(bytes).ok())
            .unwrap_or("")
    }
}

/// Copies a change's texts into the store, as an engine's plan keeps them.
struct Copying<'s>(&'s mut Store);

impl<'t> Texts<&'t str, NamedKey<'t>> for Copying<'_> {
    type Out = At;
    type OutKey = (At, KeyShape);

    fn text(&mut self, text: &'t str) -> Option<At> {
        self.0.copy(text)
    }

    fn rest(&mut self, kept: At, whole: &'t str, rest: &'t str) -> Option<At> {
        if whole.ends_with(rest) {
            Some(At {
                from: kept.from.checked_add(kept.len)?.checked_sub(rest.len())?,
                len: rest.len(),
            })
        } else {
            self.0.copy(rest)
        }
    }

    fn key(&mut self, key: NamedKey<'t>) -> Option<(At, KeyShape)> {
        Some((self.0.copy(key.text())?, key.shape()))
    }
}

/// Reads a change's texts back off the store.
struct Reading<'s>(&'s Store);

impl<'s> Texts<At, (At, KeyShape)> for Reading<'s> {
    type Out = &'s str;
    type OutKey = NamedKey<'s>;

    fn text(&mut self, at: At) -> Option<&'s str> {
        let store = self.0;
        Some(store.text(at))
    }

    fn rest(&mut self, _: &'s str, _: At, rest: At) -> Option<&'s str> {
        let store = self.0;
        Some(store.text(rest))
    }

    fn key(&mut self, (at, shape): (At, KeyShape)) -> Option<NamedKey<'s>> {
        let store = self.0;
        shape.name(store.text(at))
    }
}

/// A key expression declaration and an entity's declaration copied into a holder read back as
/// they were made, the entity's key named on the wire as the tables named it. The CONTROL is the
/// key expression. Turned red by `Change::in_form` carrying a text other than the one it reads, or
/// an entity's key without the shape it was named by.
#[test]
fn a_declaration_copied_reads_back_as_it_was_made() {
    let mut store = Store::new();
    let keyexpr = Sent::Keyexpr(3, "demo/k")
        .in_form(&mut Copying(&mut store))
        .expect("CONTROL: room for the key expression");
    let key = NamedKey::literal("demo/k/x").expect("a key");
    let entity = Sent::Entity {
        kind: DeclaredKind::Subscriber,
        id: 5,
        key,
        complete: false,
        #[cfg(feature = "group")]
        origin: Locality::Remote,
    }
    .in_form(&mut Copying(&mut store))
    .expect("room for the entity");
    match keyexpr.in_form(&mut Reading(&store)) {
        Some(Change::Keyexpr(3, text)) => assert_eq!(text, "demo/k", "CONTROL"),
        _ => panic!("CONTROL: a key expression reads back as one"),
    }
    match entity.in_form(&mut Reading(&store)) {
        Some(Change::Entity {
            kind,
            id,
            key: read,
            ..
        }) => {
            assert_eq!((kind, id), (DeclaredKind::Subscriber, 5));
            assert_eq!(read, key, "the key and the form the wire names it by");
        }
        _ => panic!("an entity reads back as one"),
    }
}

/// A change with no message is carried into no form: an entity the tables name no more, and a
/// holder that has no room for a text. The CONTROL is a retraction, which takes no text. Turned
/// red by `in_form` carrying `Unnamed`, or by one that hands back a change missing a text it
/// could not have.
#[test]
fn a_change_with_no_message_or_no_room_is_carried_into_no_form() {
    let mut store = Store::new();
    assert!(
        Sent::KeyexprGone(2)
            .in_form(&mut Copying(&mut store))
            .is_some(),
        "CONTROL: a retraction takes no text"
    );
    assert!(Sent::Unnamed.in_form(&mut Copying(&mut store)).is_none());
    let long = "demo/this/key/is/longer/than/the/sixty/four/bytes/the/store/holds";
    assert!(Sent::Keyexpr(1, long)
        .in_form(&mut Copying(&mut store))
        .is_none());
    assert_eq!(store.copies, 0, "no text was copied");
}

/// A retraction's key whole is carried into another form, which a link that names keys in a
/// form of its own names the retraction by, and the rest the retraction names is read off its
/// copy, taking none of its own. The CONTROL is a retraction by its id alone, whose key whole is
/// carried as well. Turned red by `in_form` dropping the key whole, or copying the
/// rest apart from it.
#[cfg(all(feature = "key-wire-forms", not(feature = "group")))]
#[test]
fn a_retractions_key_whole_is_carried_and_its_rest_read_off_it() {
    let gone = |names| Sent::EntityGone {
        kind: DeclaredKind::Subscriber,
        id: 7,
        names,
        #[cfg(feature = "interest-answer")]
        key: None,
        whole: Some("demo/w/x"),
    };
    for (names, copies) in [(Some((3, "/x")), 1), (None, 1)] {
        let mut store = Store::new();
        let kept = gone(names)
            .in_form(&mut Copying(&mut store))
            .expect("room for the retraction");
        assert_eq!(
            store.copies, copies,
            "{names:?}: the key whole alone is copied"
        );
        match kept.in_form(&mut Reading(&store)) {
            Some(Change::EntityGone {
                names: read, whole, ..
            }) => {
                assert_eq!(whole, Some("demo/w/x"), "{names:?}: the key whole");
                assert_eq!(read, names, "the rest the links are told");
            }
            _ => panic!("a retraction reads back as one"),
        }
    }
}

/// A retraction's rest of the key, the end of the key a group is told it by, is read off that
/// key's copy and takes none of its own; a rest that does not end that key takes its own; its key
/// whole is not carried. The CONTROL is the key the group is told. Turned red by `in_form`
/// copying the rest again or reading it off the wrong copy, and by one that carries the key whole.
#[cfg(feature = "group")]
#[test]
fn a_retractions_rest_is_read_off_the_key_beside_it() {
    let gone = |rest| Sent::EntityGone {
        kind: DeclaredKind::Subscriber,
        id: 7,
        names: Some((3, rest)),
        groups: Some(GroupGone {
            origin: Locality::Remote,
            key: "demo/g/x",
            wire: Wire {
                mapping: 3,
                suffix: "/x",
            },
            complete: true,
        }),
        #[cfg(feature = "interest-answer")]
        key: Some("demo/g/x"),
        #[cfg(feature = "key-wire-forms")]
        whole: None,
    };
    let mut store = Store::new();
    let kept = gone("/x")
        .in_form(&mut Copying(&mut store))
        .expect("room for the retraction");
    assert_eq!(store.copies, 1, "the key whole alone is copied");
    match kept.in_form(&mut Reading(&store)) {
        Some(Change::EntityGone {
            names,
            groups: Some(group),
            ..
        }) => {
            assert_eq!(group.key, "demo/g/x", "CONTROL: the key the group is told");
            assert_eq!(
                (group.wire.mapping, group.wire.suffix),
                (3, "/x"),
                "the form the peers were told it by"
            );
            assert!(group.complete, "what its declaration said of it");
            assert_eq!(names, Some((3, "/x")), "the rest the links are told");
        }
        _ => panic!("a retraction reads back as one"),
    }
    #[cfg(feature = "interest-answer")]
    assert!(
        matches!(kept, Change::EntityGone { key: None, .. }),
        "the key whole is not carried"
    );
    let mut store = Store::new();
    let apart = gone("/y")
        .in_form(&mut Copying(&mut store))
        .expect("room for the retraction");
    assert_eq!(
        store.copies, 2,
        "a rest that does not end the key is its own copy"
    );
    match apart.in_form(&mut Reading(&store)) {
        Some(Change::EntityGone { names, .. }) => assert_eq!(names, Some((3, "/y"))),
        _ => panic!("a retraction reads back as one"),
    }
}

/// A write filter's ask of the groups reads its key off the copy of its Interest's key, and keeps
/// the rest after its declaration; a filter that asks neither the links nor the groups has no
/// message; an ask of the groups alone tells the links nothing. The CONTROL is the Interest's key.
/// Turned red by `in_form` copying the ask's key again, dropping the ask beside the Interest, or
/// carrying a filter of no ask.
#[cfg(feature = "group")]
#[test]
fn a_filters_ask_of_the_groups_is_read_off_its_interests_key() {
    let interest = Interest {
        id: 9,
        kind: InterestKind::Subscribers,
        key: "demo/f/x",
        mapping_id: 3,
        aggregate: false,
        suffix: Some("/x"),
    };
    let ask = FilterAsk {
        id: 9,
        plane: Plane::Subscribers,
        keyexpr: "demo/f/x",
        names: (3, Some("/x")),
    };
    let mut store = Store::new();
    let both = Sent::Filter {
        links: Some(interest),
        groups: Some(ask),
    }
    .in_form(&mut Copying(&mut store))
    .expect("room for the filter");
    assert_eq!(store.copies, 1, "one copy of the key serves both asks");
    match both.in_form(&mut Reading(&store)) {
        Some(Change::Filter {
            links: Some(links),
            groups: Some(groups),
        }) => {
            assert_eq!(
                (links.key, links.suffix),
                ("demo/f/x", Some("/x")),
                "CONTROL"
            );
            assert_eq!(
                (groups.id, groups.plane, groups.keyexpr, groups.names),
                (9, Plane::Subscribers, "demo/f/x", (3, Some("/x")))
            );
        }
        _ => panic!("a filter reads back with both its asks"),
    }
    let alone = Sent::Filter {
        links: None,
        groups: Some(ask),
    };
    assert!(!alone.tells_links() && alone.tells_groups());
    assert!(Sent::Filter {
        links: None,
        groups: None
    }
    .in_form(&mut Copying(&mut store))
    .is_none());
}

/// A retraction is told as it is made, and an entity the tables name no more is the links' alone.
/// The CONTROL is a declaration, which is no retraction. Turned red by `is_retraction` missing a
/// kind of retraction or naming a declaration, and by `tells_groups` telling a group a change that
/// has no message.
#[test]
fn a_retraction_is_named_and_an_unnamed_entity_is_the_links_alone() {
    assert!(!Sent::Keyexpr(1, "demo").is_retraction(), "CONTROL");
    assert!(Sent::KeyexprGone(1).is_retraction());
    assert!(Sent::InterestEnds {
        id: 1,
        #[cfg(feature = "group")]
        links: true,
        #[cfg(feature = "group")]
        groups: false,
    }
    .is_retraction());
    assert!(!Sent::Unnamed.is_retraction());
    #[cfg(feature = "group")]
    assert!(!Sent::Unnamed.tells_groups());
}

/// A retraction names the declaration it ends: the entity of the same kind and id, the key
/// expression of the same mapping id, and the Interest of the same id, a write filter's whole or
/// of the groups alone; never another of those, nor a retraction. The CONTROL is a subscriber's
/// retraction naming its declaration. Turned red by `retracts` matching an id across kinds or
/// tables, or by a filter whose ask of the groups alone is not named by its end.
#[test]
fn a_retraction_names_the_declaration_it_ends() {
    let key = NamedKey::literal("demo/r").expect("a key");
    let entity = |id| Sent::Entity {
        kind: DeclaredKind::Subscriber,
        id,
        key,
        complete: false,
        #[cfg(feature = "group")]
        origin: Locality::Remote,
    };
    let gone = |id| Sent::EntityGone {
        kind: DeclaredKind::Subscriber,
        id,
        names: None,
        #[cfg(feature = "group")]
        groups: None,
        #[cfg(feature = "interest-answer")]
        key: None,
        #[cfg(feature = "key-wire-forms")]
        whole: None,
    };
    let ends = |id| Sent::InterestEnds {
        id,
        #[cfg(feature = "group")]
        links: true,
        #[cfg(feature = "group")]
        groups: false,
    };
    assert!(gone(5).retracts(&entity(5)), "CONTROL");
    assert!(!gone(6).retracts(&entity(5)), "another entity");
    assert!(
        !gone(5).retracts(&gone(5)),
        "a retraction ends no retraction"
    );
    assert!(Sent::KeyexprGone(5).retracts(&Sent::Keyexpr(5, "demo")));
    assert!(!Sent::KeyexprGone(5).retracts(&Sent::Keyexpr(4, "demo")));
    assert!(
        !Sent::KeyexprGone(5).retracts(&entity(5)),
        "a mapping id names no entity"
    );
    assert!(
        !ends(5).retracts(&entity(5)),
        "an entity's id names no Interest"
    );
    let interest = Interest {
        id: 9,
        kind: InterestKind::Subscribers,
        key: "demo/f",
        mapping_id: 0,
        aggregate: false,
        suffix: None,
    };
    #[cfg(not(feature = "group"))]
    let asked = Sent::Interest(interest);
    #[cfg(feature = "group")]
    let asked = Sent::Filter {
        links: Some(interest),
        groups: None,
    };
    assert!(ends(9).retracts(&asked));
    assert!(!ends(8).retracts(&asked), "another Interest");
    #[cfg(feature = "group")]
    assert!(
        ends(7).retracts(&Sent::Filter {
            links: None,
            groups: Some(FilterAsk {
                id: 7,
                plane: Plane::Subscribers,
                keyexpr: "demo/g",
                names: (0, None),
            }),
        }),
        "a filter that asks the groups alone ends by that ask's id"
    );
}

/// A write filter's Interest asked with its key whole names no declaration and keeps the rest of
/// what it asks; any other change stays as it was. Turned red by an Interest that keeps the id of
/// a declaration its link was not told.
#[test]
fn an_interest_asked_whole_names_no_declaration() {
    let named = Interest {
        id: 7,
        kind: InterestKind::Subscribers,
        key: "demo/k/a",
        mapping_id: 3,
        aggregate: true,
        suffix: Some("/a"),
    };
    let whole = Interest {
        mapping_id: 0,
        suffix: Some("demo/k/a"),
        ..named
    };
    #[cfg(not(feature = "group"))]
    let (mut change, asked): (Sent<'_>, Sent<'_>) =
        (Change::Interest(named), Change::Interest(whole));
    #[cfg(feature = "group")]
    let of = |interest| -> Sent<'_> {
        Change::Filter {
            links: Some(interest),
            groups: Some(FilterAsk {
                id: 7,
                plane: Plane::Subscribers,
                keyexpr: "demo/k/a",
                names: (3, Some("/a")),
            }),
        }
    };
    #[cfg(feature = "group")]
    let (mut change, asked) = (of(named), of(whole));
    change.ask_whole();
    assert_eq!(change, asked);
    let mut gone: Sent<'_> = Change::KeyexprGone(3);
    gone.ask_whole();
    assert_eq!(gone, Change::KeyexprGone(3));
}
