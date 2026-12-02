// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The declaration of an entity whole (`SessionTables::insert`) and its taking back by its
//! undeclaration (`SessionTables::undeclare_row`), and the one table of entities counted and
//! walked by kind.

use super::*;

/// An insert of `key` with its own declaration had as `own`, announced on that declaration,
/// retracted by its id alone, on every link.
fn ask(key: &str, own: OwnKey) -> InsertAsk<'_> {
    InsertAsk {
        key,
        own,
        announced_on: None,
        retraction: RetractionAsk::ById,
        links: RowLinks::ANY,
    }
}

/// A subscriber calling `callback`.
fn subscriber(callback: u32) -> EntityAsk<'static, Calls> {
    EntityAsk::Subscriber {
        origin: Locality::Any,
        callback,
    }
}

/// Every key expression id is free.
fn every_id(_: ExprId) -> bool {
    true
}

/// An insert's result read as admitted: a refusal fails the test with `why` and its step.
trait Admitted {
    fn admitted(self, why: &str) -> Inserted;
}

impl<C> Admitted for Result<Inserted, InsertRefused<C>> {
    fn admitted(self, why: &str) -> Inserted {
        self.unwrap_or_else(|refused| panic!("{why}: refused at {:?}", refused.at))
    }
}

/// The holders of the declaration `handle` names, `None` once it went.
fn holds(tables: &Tables, handle: KeyexprHandle) -> Option<KeyexprHolds> {
    tables.keyexprs().get(handle).map(|row| row.holds())
}

/// The undeclaration of an inserted entity takes it back with the declaration its insert made,
/// which the entity alone held, and names that declaration's id as gone; it gives back the hold
/// of a declaration another holds, which stays and is named as nothing. An insert whose own key
/// the session declared already made nothing.
///
/// Turned red by `SessionTables::undeclare_row` leaving the made declaration (the `went` line)
/// or not naming it, by one that lets go of a declaration another holds (`given back`), or by an
/// insert that reads a declaration found as made (`declared already`).
#[test]
fn an_undo_takes_back_the_row_and_the_declaration_it_made() {
    let mut tables = Tables::new();
    let inserted = tables
        .insert(
            ask("demo/u/**", OwnKey::Declare { len: 6 }),
            subscriber(1),
            &every_id,
        )
        .admitted("room for both");
    let made = inserted.made.expect("the own key's declaration is new");
    assert_eq!(
        tables.keyexprs().get(made.handle).map(|row| row.key()),
        Some("demo/u")
    );
    assert_eq!(
        holds(&tables, made.handle),
        Some(1),
        "held by the row alone"
    );
    assert_eq!(inserted.entity.key.held, Some(made.handle));
    assert_eq!(
        tables.subscribers().held_of(ListenerKind::Samples.index()),
        1
    );

    let undone = tables
        .undeclare_row(inserted.entity.row)
        .expect("the row stands");
    assert!(matches!(
        undone.taken,
        Some(TakenRow::Listener(Listener::Samples(1)))
    ));
    assert_eq!(
        (undone.keyexpr, undone.named),
        (Some(made.id), None),
        "the key is named by the made declaration alone"
    );
    assert_eq!(holds(&tables, made.handle), None, "went");
    assert!(tables.entity_of(inserted.entity.row).is_none());
    assert_eq!(
        tables.subscribers().held_of(ListenerKind::Samples.index()),
        0
    );

    let held = tables.declare_keyexpr("demo").expect("a declaration");
    let on = InsertAsk {
        announced_on: Some(KeyexprRef {
            id: held.id,
            row: Some(held.handle),
        }),
        ..ask("demo/v/**", OwnKey::Declare { len: 6 })
    };
    let inserted = tables.insert(on, subscriber(2), &every_id).admitted("room");
    let own = inserted.made.expect("its own key's declaration is new");
    assert_eq!(
        holds(&tables, held.handle),
        Some(2),
        "the key it is announced on"
    );
    let undone = tables
        .undeclare_row(inserted.entity.row)
        .expect("the row stands");
    assert_eq!(
        (undone.keyexpr, undone.named),
        (None, Some(own.id)),
        "the announced declaration stays, its own goes"
    );
    assert_eq!(holds(&tables, held.handle), Some(1), "given back");
    assert_eq!(holds(&tables, own.handle), None, "its own went");

    let found = tables
        .insert(
            ask("demo/x", OwnKey::Declare { len: 4 }),
            subscriber(3),
            &every_id,
        )
        .admitted("room");
    assert_eq!(found.made, None, "declared already");
    assert_eq!(holds(&tables, held.handle), Some(2), "held once more");
}

/// A refused insert gives back every hold it took: a declaration it held once more is held as
/// before, one it made is gone, and one the caller handed stays the caller's. A last hold of a
/// declaration the links were told is not let go of where it lies: it is named for the caller.
///
/// Turned red by `SessionTables::give_back_own` keeping the hold (`as before`), leaving a made
/// declaration (`made`), giving back a handed hold (`the caller's`), or letting go of a last
/// hold itself (`the last`).
#[test]
fn a_refused_insert_gives_back_every_hold_it_took() {
    let mut tables = Tables::new();
    tables.limit_to(&TableRows {
        subscribers: 1,
        ..rows()
    });
    tables
        .insert(ask("demo/a", OwnKey::None), subscriber(1), &every_id)
        .admitted("CONTROL: under the subscribers' bound");
    let held = tables.declare_keyexpr("demo").expect("a declaration");

    let refused = tables
        .insert(
            ask("demo/b", OwnKey::Declare { len: 4 }),
            subscriber(2),
            &every_id,
        )
        .unwrap_err();
    assert_eq!(refused.at, InsertStep::Entity);
    assert_eq!(refused.refused.why, RegisterError::TableFull);
    assert!(matches!(
        refused.refused.callback,
        TakenRow::Listener(Listener::Samples(2))
    ));
    assert_eq!(refused.refused.kept, (None, None));
    assert_eq!(holds(&tables, held.handle), Some(1), "as before");

    let declared = tables.keyexprs().len();
    let refused = tables
        .insert(
            ask("other/b", OwnKey::Declare { len: 5 }),
            subscriber(3),
            &every_id,
        )
        .unwrap_err();
    assert_eq!(refused.at, InsertStep::Entity);
    assert_eq!(tables.keyexprs().len(), declared, "made");

    assert!(tables.retain_keyexpr(held.handle), "the caller's own hold");
    let handed = OwnKey::Held {
        declaration: KeyexprRef {
            id: held.id,
            row: Some(held.handle),
        },
        len: 4,
        handed: true,
    };
    let refused = tables
        .insert(ask("demo/c", handed), subscriber(4), &every_id)
        .unwrap_err();
    assert_eq!(refused.refused.kept, (None, None));
    assert_eq!(holds(&tables, held.handle), Some(2), "the caller's");

    assert_eq!(tables.give_back_own(held.handle, false), None);
    assert_eq!(
        tables.give_back_own(held.handle, false),
        Some(held.handle),
        "the last"
    );
    assert_eq!(holds(&tables, held.handle), Some(1));
}

/// A declaration refused at its own key spends no entity id and keeps no declaration or row:
/// refused for want of a row of key expressions, and for want of an id the caller admits, the
/// next entity takes the first id.
///
/// Turned red by an insert that takes the entity's id or its row before its key's declaration
/// (`first id`), or that refuses a key at the entity (`at the key`).
#[test]
fn a_refused_declaration_spends_no_id_and_keeps_no_key() {
    let mut tables = Tables::new();
    tables.limit_to(&TableRows {
        keyexprs: 0,
        ..rows()
    });
    let refused = tables
        .insert(
            ask("demo/k", OwnKey::Declare { len: 4 }),
            EntityAsk::Token,
            &every_id,
        )
        .unwrap_err();
    assert_eq!(refused.at, InsertStep::Key, "at the key");
    assert_eq!(refused.refused.why, RegisterError::TableFull);
    assert!(matches!(
        refused.refused.callback,
        TakenRow::Listener(Listener::Token(_))
    ));

    tables.limit_to(&rows());
    let refused = tables
        .insert(
            ask("demo/k", OwnKey::Declare { len: 4 }),
            subscriber(1),
            &|_| false,
        )
        .unwrap_err();
    assert_eq!(
        (refused.at, refused.refused.why),
        (InsertStep::Key, RegisterError::IdsExhausted)
    );
    assert!(matches!(
        refused.refused.callback,
        TakenRow::Listener(Listener::Samples(1))
    ));
    assert_eq!(tables.keyexprs().len(), 0);
    assert_eq!(tables.subscribers().len(), 0);

    let next = tables
        .insert(ask("demo/k", OwnKey::None), subscriber(2), &every_id)
        .admitted("room");
    assert_eq!(next.entity.id, 1, "first id");
    assert_eq!(next.made, None);
}

/// The insert reads what an entity's retraction names by its kind's rule: a subscriber's names
/// its own key by its own declaration when asked, a token's names its key as its announcement
/// does, a liveliness subscriber's names nothing whatever is asked, and one asked nothing names
/// nothing.
///
/// Turned red by an arm of `EntityAsk::retraction` that reads another kind's rule.
#[test]
fn an_insert_reads_the_retraction_by_its_kinds_rule() {
    let mut tables = Tables::new();
    let retraction = |tables: &Tables, inserted: Inserted| {
        tables
            .entity_row(inserted.entity.row)
            .map(|found| found.key.retraction)
    };
    let naming = |key, len| InsertAsk {
        retraction: RetractionAsk::OwnKey,
        ..ask(key, OwnKey::Declare { len })
    };
    let sub = tables
        .insert(naming("demo/r/**", 6), subscriber(1), &every_id)
        .admitted("room");
    let own = sub.made.expect("new").id;
    assert_eq!(
        retraction(&tables, sub),
        Some(Retraction::Named(RetractionKey::declared(own, "/**")))
    );
    let token = tables
        .insert(naming("demo/r/t", 6), EntityAsk::Token, &every_id)
        .admitted("room");
    assert_eq!(retraction(&tables, token), Some(Retraction::AsAnnounced));
    let live = tables
        .insert(
            naming("demo/r/l", 6),
            EntityAsk::LivelinessSubscriber {
                history: false,
                callback: 2,
            },
            &every_id,
        )
        .admitted("room");
    assert_eq!(retraction(&tables, live), Some(Retraction::ById));
    let plain = tables
        .insert(
            ask("demo/r/p", OwnKey::Declare { len: 6 }),
            subscriber(3),
            &every_id,
        )
        .admitted("room");
    assert_eq!(retraction(&tables, plain), Some(Retraction::ById));
}

/// Each kind of the one table of entities is held to its own bound by its own count: at its
/// bound a kind is refused while the table has room and another kind is admitted, and each
/// kind's walk reads its own rows alone.
///
/// Turned red by `subscriber_kind_has_room` reading another kind's count, by `Core::take_free`
/// counting a row under another kind, or by a view's walk that reads every kind.
#[test]
fn a_kind_at_its_bound_is_refused_while_another_kind_admits() {
    let rows = small_rows();
    let mut arena = arena(SessionTables::<Calls, Lent>::arena_bytes(&rows).unwrap());
    let mut tables = SessionTables::<Calls, Lent>::lent(&mut arena, keys(256), &rows).unwrap();
    let count = |tables: &SessionTables<Calls, Lent>, kind: ListenerKind| {
        tables.subscribers().held_of(kind.index())
    };
    tables
        .declare_queryable("q/1", Locality::Any, false, KeyForm::default(), 1)
        .expect("CONTROL: under the queryables' bound");
    let refused = tables
        .declare_queryable("q/2", Locality::Any, false, KeyForm::default(), 2)
        .unwrap_err();
    assert_eq!(refused.why, RegisterError::TableFull);
    assert!(tables.subscribers().len() < tables.subscribers().capacity());
    tables
        .declare_token("t/1", KeyForm::default())
        .expect("another kind admits");
    assert!(tables.declare_token("t/2", KeyForm::default()).is_err());
    tables
        .declare_liveliness_subscriber("l/1", false, KeyForm::default(), 3)
        .expect("another kind admits");
    for (n, key) in [(4, "s/1"), (5, "s/2")] {
        tables
            .declare_subscriber(key, Locality::Any, KeyForm::default(), n)
            .expect("under the subscribers' bound");
    }
    assert_eq!(
        [
            ListenerKind::Samples,
            ListenerKind::Tokens,
            ListenerKind::Token,
            ListenerKind::Queries
        ]
        .map(|kind| count(&tables, kind)),
        [2, 1, 1, 1]
    );
    assert_eq!(tables.tokens().iter().count(), 1);
    assert_eq!(tables.queryables().iter().count(), 1);
    assert_eq!(tables.liveliness_subscribers().iter().count(), 1);
    assert_eq!(tables.subscribers_for("**", false).count(), 2);
}

/// A row of each kind with a callback removed while a call of it runs is counted among its kind
/// until its last unpin frees its slot, and the other kinds' counts do not move.
///
/// Turned red by `Core::retire_at` counting a pinned row out at its removal, or `Core::free`
/// counting the freed slot out of another kind.
#[test]
fn a_pinned_row_retired_is_freed_by_its_last_unpin() {
    let mut tables = latched_tables();
    let count =
        |tables: &LatchedTables, kind: ListenerKind| tables.subscribers().held_of(kind.index());
    let sub = tables
        .declare_subscriber("s", Locality::Any, KeyForm::default(), latched(1))
        .unwrap();
    let qbl = tables
        .declare_queryable("q", Locality::Any, false, KeyForm::default(), latched(2))
        .unwrap();
    let live = tables
        .declare_liveliness_subscriber("l", false, KeyForm::default(), latched(3))
        .unwrap();
    let calls = (
        tables.begin_subscriber(sub.handle).unwrap(),
        tables.begin_queryable(qbl.handle).unwrap(),
        tables.begin_liveliness_subscriber(live.handle).unwrap(),
    );
    assert!(tables
        .undeclare_subscriber(sub.handle)
        .unwrap()
        .taken
        .is_none());
    assert!(tables
        .undeclare_queryable(qbl.handle)
        .unwrap()
        .taken
        .is_none());
    assert!(tables
        .undeclare_liveliness_subscriber(live.handle)
        .unwrap()
        .taken
        .is_none());
    let kinds = [
        ListenerKind::Samples,
        ListenerKind::Queries,
        ListenerKind::Tokens,
    ];
    assert_eq!(kinds.map(|kind| count(&tables, kind)), [1, 1, 1]);

    assert!(ended::<CClosure<u32>>(calls.0));
    assert!(tables.release_subscriber(sub.handle).is_some());
    assert_eq!(kinds.map(|kind| count(&tables, kind)), [0, 1, 1]);
    assert!(ended::<CClosure<u32>>(calls.1));
    assert!(tables.release_queryable(qbl.handle).is_some());
    assert_eq!(kinds.map(|kind| count(&tables, kind)), [0, 0, 1]);
    assert!(ended::<CClosure<u32>>(calls.2));
    assert!(tables.release_liveliness_subscriber(live.handle).is_some());
    assert_eq!(kinds.map(|kind| count(&tables, kind)), [0, 0, 0]);
}
