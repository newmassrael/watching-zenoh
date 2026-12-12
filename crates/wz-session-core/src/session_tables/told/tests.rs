// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

use super::*;
use crate::built_tables::{of_build, Built};
use crate::locality::Locality;
use crate::session_tables::{
    kind, Declared, KeyForm, KeyexprDeclared, Plane, Present, TableRows, Unpublished, Watching,
};
#[cfg(feature = "entity-change")]
use crate::session_tables::{ChangeRefused, EntityChange, ToldChange};

/// Callbacks of tables that keep what each face was told: one word of faces.
enum Kept {}

impl RowCallbacks for Kept {
    type Subscriber = u32;
    type Queryable = u32;
    type LivelinessSubscriber = u32;
    type Matching = u32;
    type Reply = u32;
    type Latch = crate::row_callback::NoCalls;
    type QueryablePresence = Present;
    type LivelinessPresence = Present;
    type FilterPresence = Present;
    type GetPresence = Present;
    type Told<K> = ToldRows<K, 1>;
    type GetLegs = crate::get_legs::OwedLegs<1, 2>;
    type Published<Row> = Unpublished;
}

/// The same callbacks, of tables that keep nothing of it.
enum NotKept {}

impl RowCallbacks for NotKept {
    type Subscriber = u32;
    type Queryable = u32;
    type LivelinessSubscriber = u32;
    type Matching = u32;
    type Reply = u32;
    type Latch = crate::row_callback::NoCalls;
    type QueryablePresence = Present;
    type LivelinessPresence = Present;
    type FilterPresence = Present;
    type GetPresence = Present;
    type Told<K> = Untold<K>;
    type GetLegs = crate::get_legs::OwedLegs<1, 2>;
    type Published<Row> = Unpublished;
}

type Tables = SessionTables<Kept, Built>;

const LINK: FaceLink = FaceLink::UNNAMED;

/// The faces the tests tell: the places below this one.
const FACES: usize = 4;

/// Tables whose faces at the places below [`FACES`] came up, each forgotten as the engine
/// forgets a face as its link comes up.
fn faces_up() -> Tables {
    let mut tables: Tables = of_build();
    for at in 0..FACES {
        tables.forget_told(at);
    }
    tables
}

/// Mark the declaration `row` names owed to every face that came up, as the engine marks each
/// declaration it makes.
fn owe(tables: &mut Tables, row: DeclaredRow) {
    tables.owe_declared(row);
}

fn subscribe(tables: &mut Tables, key: &str) -> Declared<kind::Subscriber> {
    let declared = tables
        .declare_subscriber(key, Locality::Any, KeyForm::default(), 0)
        .expect("a row");
    owe(tables, sub_row(&declared));
    declared
}

/// Declare the key expression `key`, owed to every face.
fn declare_key(tables: &mut Tables, key: &str) -> KeyexprDeclared {
    let declared = tables.declare_keyexpr(key).expect("a key");
    owe(tables, DeclaredRow::of(declared.handle));
    declared
}

/// Declare a write filter of `key` on the subscribers' plane, owed to every face.
fn declare_filter(tables: &mut Tables, key: &str) -> Watching<kind::WriteFilter> {
    let declared = tables
        .declare_write_filter(Plane::Subscribers, key, false)
        .expect("a filter");
    owe(tables, DeclaredRow::of(declared.handle));
    declared
}

/// Undeclare the subscriber `declared`, naming its retraction by what its row handed: what the
/// faces told it are owed.
fn retract(tables: &mut Tables, declared: &Declared<kind::Subscriber>) -> Owed {
    let gone = tables
        .undeclare_subscriber(declared.handle)
        .expect("a declared row");
    let row = sub_row(declared);
    tables.name_retraction(row, gone.retraction);
    Owed::Retraction(row)
}

/// The row of the subscriber `declared`, as the tables name it.
fn sub_row(declared: &Declared<kind::Subscriber>) -> DeclaredRow {
    DeclaredRow {
        table: DeclaredTable::Subscribers,
        row: declared.handle.to_bits(),
    }
}

/// What a face is told, as these tests read it: the parts of the kinds the rows are told as.
#[derive(Debug, PartialEq, Eq)]
enum Said<'t> {
    Keyexpr(ExprId, &'t str),
    #[cfg(any(
        feature = "declare-subscriber",
        feature = "declare-queryable",
        feature = "declare-token"
    ))]
    Entity(DeclaredKind, EntityId, Option<&'t str>, bool),
    Ask(EntityId, &'t str),
    Interest(EntityId, &'t str),
    KeyexprGone(ExprId),
    #[cfg(any(
        feature = "declare-subscriber",
        feature = "declare-queryable",
        feature = "declare-token"
    ))]
    EntityGone(DeclaredKind, EntityId),
    InterestEnds(EntityId),
}

impl<'t> OwedAs<'t> for Said<'t> {
    fn keyexpr(id: ExprId, key: &'t str) -> Self {
        Self::Keyexpr(id, key)
    }

    #[cfg(any(
        feature = "declare-subscriber",
        feature = "declare-queryable",
        feature = "declare-token"
    ))]
    fn entity(
        kind: DeclaredKind,
        id: EntityId,
        key: Option<NamedKey<'t>>,
        complete: bool,
        _: Locality,
    ) -> Self {
        Self::Entity(kind, id, key.map(|key| key.text()), complete)
    }

    fn ask(id: EntityId, key: &'t str, _: WireForm<'t>, _: bool) -> Self {
        Self::Ask(id, key)
    }

    fn interest(interest: FilterInterest<'t>) -> Self {
        Self::Interest(interest.id, interest.key)
    }

    fn keyexpr_gone(id: ExprId) -> Self {
        Self::KeyexprGone(id)
    }

    #[cfg(any(
        feature = "declare-subscriber",
        feature = "declare-queryable",
        feature = "declare-token"
    ))]
    fn entity_gone(
        kind: DeclaredKind,
        id: EntityId,
        _: Option<(ExprId, &'t str)>,
        _: Option<&'t str>,
    ) -> Self {
        Self::EntityGone(kind, id)
    }

    fn interest_ends(id: EntityId) -> Self {
        Self::InterestEnds(id)
    }
}

/// What the face at `at` is owed next.
fn owed_to<F: RowCallbacks, P: Storage>(tables: &SessionTables<F, P>, at: usize) -> Option<Owed> {
    tables
        .next_owed::<Said<'_>>(at, LINK, &mut 0)
        .map(|(owed, _)| owed)
}

/// What the face at `at` is told of what it is owed next.
fn said_to(tables: &Tables, at: usize) -> Option<Said<'_>> {
    tables
        .next_owed(at, LINK, &mut 0)
        .and_then(|(_, said)| said)
}

/// Tell the face at `at` everything it is owed, in order: what it was told.
fn tell_all(tables: &mut Tables, at: usize) -> std::vec::Vec<Owed> {
    let mut told = std::vec::Vec::new();
    while let Some(owed) = owed_to(tables, at) {
        tables.settle_owed(at, owed);
        told.push(owed);
        assert!(told.len() < 64, "a walk that does not end");
    }
    tables.owes_nothing(at);
    told
}

/// The walk of the rows that stand gives each from the place asked, in the order a face is told
/// them, and moves past it; a row is told at the place just before the one the walk moves to. The
/// CONTROL is the whole walk. Turned red by a place of a row the walk does not give there
/// (`told_place`), by a walk that does not move past what it gave, or by one that gives a row it
/// was not to (`wanted`).
#[test]
fn the_rows_that_stand_are_walked_by_their_places() {
    let mut tables = faces_up();
    let key = tables.declare_keyexpr("demo/k").expect("a key");
    let sub = subscribe(&mut tables, "demo/k/a");
    let filter = tables
        .declare_write_filter(Plane::Subscribers, "demo/k/b", false)
        .expect("a filter");
    let rows = [
        DeclaredRow::of(key.handle),
        sub_row(&sub),
        DeclaredRow::of(filter.handle),
    ];
    let next = |from: &mut usize, wanted: &dyn Fn(ToldTable) -> bool| {
        tables
            .next_declared::<Said<'_>>(from, LINK, |table, _| wanted(table))
            .map(|(row, _)| row)
    };
    let mut from = 0;
    let mut walked = std::vec::Vec::new();
    while let Some(row) = next(&mut from, &|_| true) {
        let place = Tables::told_place(row).expect("a told row's place");
        assert_eq!(from, place + 1, "the walk moved past {row:?}");
        let mut again = place;
        assert_eq!(next(&mut again, &|_| true), Some(row), "the row at {place}");
        walked.push(row);
        assert!(walked.len() < 64, "a walk that does not end");
    }
    assert_eq!(walked, rows, "CONTROL");
    assert_eq!(
        next(&mut 0, &|table| table == ToldTable::Filters),
        Some(rows[2]),
        "a row not wanted is passed over"
    );
    let past = Tables::told_place(rows[0]).expect("a place") + 1;
    let mut past = past;
    assert_eq!(next(&mut past, &|_| true), Some(rows[1]), "from a place on");
}

/// A face is owed every standing declaration in the replay's order, the key expressions first,
/// then the entities, then the write filters' Interests, each once; a face told everything is
/// owed nothing while another face is still owed all of it. The CONTROL is the first declaration
/// owed. Turned red by a walk out of that order, by `settle_owed` not telling the row, or by a
/// face's bit told on another's.
#[test]
fn a_face_is_owed_the_standing_declarations_in_order_and_each_once() {
    let mut tables = faces_up();
    let key = declare_key(&mut tables, "demo/k");
    let sub = subscribe(&mut tables, "demo/k/a");
    let filter = declare_filter(&mut tables, "demo/k/b");
    assert_eq!(
        owed_to(&tables, 0),
        Some(Owed::Declared(DeclaredRow::of(key.handle))),
        "CONTROL"
    );
    let told = tell_all(&mut tables, 0);
    assert_eq!(
        told,
        [
            Owed::Declared(DeclaredRow::of(key.handle)),
            Owed::Declared(DeclaredRow {
                table: DeclaredTable::Subscribers,
                row: sub.handle.to_bits(),
            }),
            Owed::Declared(DeclaredRow::of(filter.handle)),
        ]
    );
    assert_eq!(owed_to(&tables, 0), None);
    assert_eq!(
        owed_to(&tables, 1),
        Some(Owed::Declared(DeclaredRow::of(key.handle))),
        "another face is still owed all of it"
    );
}

/// An entity that takes the session's own traffic alone is told to no face, and its undeclaration
/// owes none a retraction. The CONTROL is the one beside it that takes a peer's, which the face is
/// told. Turned red by `told_entity` reading no origin.
#[test]
fn an_entity_of_the_sessions_own_traffic_is_told_to_no_face() {
    let mut tables = faces_up();
    let own = tables
        .declare_subscriber("demo/own", Locality::SessionLocal, KeyForm::default(), 0)
        .expect("a row");
    owe(&mut tables, sub_row(&own));
    let peers = tables
        .declare_subscriber("demo/peers", Locality::Remote, KeyForm::default(), 0)
        .expect("a row");
    owe(&mut tables, sub_row(&peers));
    assert_eq!(
        tell_all(&mut tables, 0),
        [Owed::Declared(sub_row(&peers))],
        "CONTROL: the one that takes a peer's alone is told"
    );
    assert!(tables.tells(sub_row(&peers), LINK), "CONTROL");
    assert!(!tables.tells(sub_row(&own), LINK));
    retract(&mut tables, &own);
    assert_eq!(owed_to(&tables, 0), None, "nothing it was told went");
}

/// An entity's retraction is owed to the faces told its declaration alone, and goes once each
/// of them took it; a declaration retracted before any face was told it is owed to none. The
/// CONTROL is the debt owed to the told face. Turned red by a retraction owed to a face never
/// told the declaration, by a debt kept after its last face took it, or by `owe_retraction`
/// recording a debt no face is owed.
#[test]
fn a_retraction_is_owed_only_to_the_faces_told_its_declaration() {
    let mut tables = faces_up();
    let told = subscribe(&mut tables, "demo/told");
    tell_all(&mut tables, 0);
    let untold = subscribe(&mut tables, "demo/untold");
    let owed = retract(&mut tables, &told);
    assert_eq!(owed_to(&tables, 0), Some(owed), "CONTROL");
    assert_eq!(
        tables.owed_retraction(sub_row(&told)).map(|debt| debt.id),
        Some(told.id)
    );
    assert_eq!(
        owed_to(&tables, 1),
        Some(Owed::Declared(DeclaredRow {
            table: DeclaredTable::Subscribers,
            row: untold.handle.to_bits(),
        })),
        "face 1 was never told the retracted one"
    );
    retract(&mut tables, &untold);
    assert!(
        tables.owed_retraction(sub_row(&untold)).is_none(),
        "told to no face, it owes nothing"
    );
    assert_eq!(owed_to(&tables, 1), None, "nothing it was told went");
    tables.settle_owed(0, owed);
    assert!(
        tables.owed_retraction(sub_row(&told)).is_none(),
        "paid by its last face"
    );
    assert_eq!(owed_to(&tables, 0), None);
}

/// Where a face has no room, a declaration, its retraction and a declaration of the same key
/// again are owed as what stands: the first declaration's retraction under its own id, then the
/// new declaration under a new id, never the new id's retraction or the old id's declaration.
/// The CONTROL is the old id told before the room went. Turned red by a retraction owed after a
/// declaration, or by a declaration again under the retracted id.
#[test]
fn a_declaration_again_after_its_retraction_is_owed_after_it_under_a_new_id() {
    let mut tables = faces_up();
    let first = subscribe(&mut tables, "demo/again");
    tell_all(&mut tables, 0);
    assert_eq!(owed_to(&tables, 0), None, "CONTROL: told");
    let owed = retract(&mut tables, &first);
    let again = subscribe(&mut tables, "demo/again");
    assert_ne!(again.id, first.id, "a new id");
    assert_ne!(
        again.handle.erase().place(),
        first.handle.erase().place(),
        "the retracted row's slot is kept"
    );
    assert_eq!(owed_to(&tables, 0), Some(owed));
    assert_eq!(
        tables.owed_retraction(sub_row(&first)).map(|debt| debt.id),
        Some(first.id)
    );
    tables.settle_owed(0, owed);
    assert_eq!(
        owed_to(&tables, 0),
        Some(Owed::Declared(DeclaredRow {
            table: DeclaredTable::Subscribers,
            row: again.handle.to_bits(),
        }))
    );
}

/// A told key expression its last holder lets go of goes from every lookup at once, its retraction
/// owed to the faces told it and to no other, and its slot goes once they took it; the key
/// declared again meanwhile takes a new id, owed after the old one's retraction to a face that
/// still holds the old one. The CONTROL is the retraction owed to the told face. Turned red by a
/// key's retraction owed to a face that never held it, by a declaration again owed before the
/// retraction, or by a debt kept after its last face took it.
#[test]
fn a_told_keys_retraction_is_owed_to_its_faces_and_it_goes_once_they_took_it() {
    let mut tables = faces_up();
    let key = declare_key(&mut tables, "demo/key");
    tell_all(&mut tables, 0);
    tell_all(&mut tables, 1);
    let gone = tables.let_go_of_keyexpr(key.handle).expect("the last hold");
    assert_eq!(
        (gone.handle, gone.id, gone.told),
        (key.handle, key.id, true)
    );
    let owed = Owed::Retraction(DeclaredRow::of(key.handle));
    assert!(tables.keyexpr(key.handle).is_none(), "the row went");
    assert_eq!(owed_to(&tables, 0), Some(owed), "CONTROL");
    assert_eq!(said_to(&tables, 0), Some(Said::KeyexprGone(key.id)));
    assert_eq!(owed_to(&tables, 2), None, "face 2 never held it");
    tables.settle_owed(0, owed);
    let again = declare_key(&mut tables, "demo/key");
    assert!(again.new);
    assert_ne!(again.id, key.id, "a new id");
    assert_eq!(
        owed_to(&tables, 0),
        Some(Owed::Declared(DeclaredRow::of(again.handle))),
        "face 0 took the retraction"
    );
    assert_eq!(
        tell_all(&mut tables, 1),
        [owed, Owed::Declared(DeclaredRow::of(again.handle))],
        "face 1 is told the old id went before the new one"
    );
    assert!(
        tables
            .owed_retraction(DeclaredRow::of(key.handle))
            .is_none(),
        "every face took it"
    );
}

/// A face whose link came up again holds nothing: it is owed every declaration that stands and
/// no retraction, and a retraction owed to it alone goes, with the slot that held it. The CONTROL
/// is the face owed nothing before. Turned red by `forget_told` leaving a bit of the face, or a
/// retraction no face is owed, or its slot kept.
#[test]
fn a_face_that_comes_up_again_is_owed_what_stands_and_no_retraction() {
    let mut tables = faces_up();
    let gone = subscribe(&mut tables, "demo/gone");
    let stays = subscribe(&mut tables, "demo/stays");
    tell_all(&mut tables, 0);
    assert_eq!(owed_to(&tables, 0), None, "CONTROL");
    retract(&mut tables, &gone);
    assert!(tables.owed_retraction(sub_row(&gone)).is_some());
    assert_eq!(
        tables.slots_of(DeclaredTable::Subscribers).len(),
        2,
        "the slot is kept"
    );
    tables.forget_told(0);
    assert!(tables.owes_face(0));
    assert!(
        tables.owed_retraction(sub_row(&gone)).is_none(),
        "the retraction was its alone"
    );
    assert_eq!(
        tables.slots_of(DeclaredTable::Subscribers).len(),
        1,
        "the slot is let go of"
    );
    assert_eq!(
        tell_all(&mut tables, 0),
        [Owed::Declared(DeclaredRow {
            table: DeclaredTable::Subscribers,
            row: stays.handle.to_bits(),
        })]
    );
}

/// A face forgotten lets go of the slots of the rows it alone was told, and of no other: a row
/// that went while told to two faces keeps its slot, and its retraction owed to the other face,
/// until that face is forgotten too. The CONTROL is the slot kept once the row went. Turned red by a
/// forget that lets go of a slot another face still holds, or that leaves one no face holds.
#[test]
fn a_forgotten_face_lets_go_of_only_the_slots_no_other_face_holds() {
    let mut tables = faces_up();
    let gone = subscribe(&mut tables, "demo/gone");
    subscribe(&mut tables, "demo/stays");
    tell_all(&mut tables, 0);
    tell_all(&mut tables, 1);
    retract(&mut tables, &gone);
    assert_eq!(
        tables.slots_of(DeclaredTable::Subscribers).len(),
        2,
        "CONTROL: the slot is kept"
    );
    tables.forget_told(0);
    assert!(
        tables.owed_retraction(sub_row(&gone)).is_some(),
        "face 1 is owed the retraction still"
    );
    assert_eq!(
        tables.slots_of(DeclaredTable::Subscribers).len(),
        2,
        "face 1 holds the slot"
    );
    tables.forget_told(1);
    assert!(tables.owed_retraction(sub_row(&gone)).is_none());
    assert_eq!(
        tables.slots_of(DeclaredTable::Subscribers).len(),
        1,
        "no face holds the slot"
    );
}

/// A row told again after a forget is a row a later forget finds: each write of its told set marks
/// it as named or not, so a forget, which walks the rows told to some face, lets go of its slot.
/// The CONTROL is the slot kept once the row went. Turned red by a tell that leaves its row
/// unmarked after a forget took it out: the slot would stay kept.
#[test]
fn a_row_told_again_after_a_forget_is_let_go_by_the_next_forget() {
    let mut tables = faces_up();
    let sub = subscribe(&mut tables, "demo/again");
    tell_all(&mut tables, 0);
    tables.forget_told(0);
    tables.tell_again(sub_row(&sub));
    tell_all(&mut tables, 0);
    retract(&mut tables, &sub);
    assert_eq!(
        tables.slots_of(DeclaredTable::Subscribers).len(),
        1,
        "CONTROL: the slot is kept"
    );
    tables.forget_told(0);
    assert!(tables.owed_retraction(sub_row(&sub)).is_none());
    assert_eq!(
        tables.slots_of(DeclaredTable::Subscribers).len(),
        0,
        "the slot is let go of"
    );
}

/// Every retraction owed is held, however many, and owed in the order the rows went: each held by
/// the slot of its row, which no row takes while a face is owed it, so a table whose slots wait on
/// retractions refuses the next row as a full table does, and takes it once the retractions were
/// told. The CONTROL is the first row's retraction owed first. Turned red by a retraction dropped
/// or owed out of the order made, by a slot taken again before its retraction was told (the
/// declaration made, the retraction lost), or by a slot kept after it was.
#[test]
fn every_retraction_is_held_by_its_rows_slot_in_the_order_made() {
    let mut tables = faces_up();
    tables.limit_to(&TableRows {
        subscribers: 3,
        ..TableRows::default()
    });
    let rows: std::vec::Vec<_> = ["a", "b", "c"]
        .iter()
        .map(|key| subscribe(&mut tables, key))
        .collect();
    tell_all(&mut tables, 3);
    let made: std::vec::Vec<Owed> = [2, 0, 1]
        .iter()
        .map(|&at| retract(&mut tables, &rows[at]))
        .collect();
    assert_eq!(owed_to(&tables, 3), made.first().copied(), "CONTROL");
    assert!(
        tables
            .declare_subscriber("d", Locality::Any, KeyForm::default(), 0)
            .is_err(),
        "the slots wait on the retractions"
    );
    assert_eq!(tell_all(&mut tables, 3), made, "in the order made");
    assert_eq!(
        tables.slots_of(DeclaredTable::Subscribers).len(),
        0,
        "every slot is let go of"
    );
    assert!(
        tables
            .declare_subscriber("d", Locality::Any, KeyForm::default(), 0)
            .is_ok(),
        "a slot is free again"
    );
}

/// The slots a kind's rows that went keep while their retractions are owed count under that kind's
/// own bound, and a row they leave no room for is refused as one waiting on retractions, not as a
/// full table: so they take no row another kind's bound gives it, and the refusal names the cause
/// the caller waits out. The CONTROL is a subscriber past its bound of standing rows, refused as a
/// full table. Turned red by kept slots counted under the table's rows alone (the subscriber takes
/// the queryable's row), by the refusal named a full table, or by a slot still counted once its
/// retraction was told.
#[test]
fn a_kinds_slots_kept_for_its_retractions_count_under_its_own_bound() {
    let mut tables = faces_up();
    tables.limit_to(&TableRows {
        subscribers: 2,
        queryables: 1,
        ..TableRows::default()
    });
    let rows: std::vec::Vec<_> = ["a", "b"]
        .iter()
        .map(|key| subscribe(&mut tables, key))
        .collect();
    let past = tables
        .declare_subscriber("c", Locality::Any, KeyForm::default(), 0)
        .expect_err("the subscribers' bound is met");
    assert_eq!(past.why, RegisterError::TableFull, "CONTROL");
    tell_all(&mut tables, 3);
    for row in &rows {
        retract(&mut tables, row);
    }
    let waiting = tables
        .declare_subscriber("c", Locality::Any, KeyForm::default(), 0)
        .expect_err("the subscribers' slots wait on their retractions");
    assert_eq!(waiting.why, RegisterError::RetractionsOwed);
    assert!(
        tables
            .declare_queryable("q", Locality::Any, false, KeyForm::default(), 0)
            .is_ok(),
        "the queryables' row is the queryables'"
    );
    tell_all(&mut tables, 3);
    assert!(
        tables
            .declare_subscriber("c", Locality::Any, KeyForm::default(), 0)
            .is_ok(),
        "the retractions told give the room back"
    );
}

/// A write filter's slot kept for its Interest's end counts under the bound of its owner and plane:
/// a publisher's filter it leaves no room for is refused as one waiting on retractions, and a
/// querier's still finds its own. The CONTROL is a publisher's filter past its bound of standing
/// filters, refused as a full table. Turned red by a kept filter slot counted under the table's
/// rows alone, or by the refusal named a full table.
#[test]
fn a_filters_slot_kept_for_its_interests_end_counts_under_its_owners_bound() {
    let mut tables = faces_up();
    tables.limit_to(&TableRows {
        publishers: 1,
        queriers: 1,
        ..TableRows::default()
    });
    let filter = declare_filter(&mut tables, "demo/p");
    assert_eq!(
        tables
            .declare_write_filter(Plane::Subscribers, "demo/p2", false)
            .err(),
        Some(RegisterError::TableFull),
        "CONTROL"
    );
    tell_all(&mut tables, 3);
    tables
        .undeclare_write_filter_quietly(filter.handle)
        .expect("a declared filter");
    assert_eq!(
        tables
            .declare_write_filter(Plane::Subscribers, "demo/p2", false)
            .err(),
        Some(RegisterError::RetractionsOwed)
    );
    assert!(
        tables
            .declare_write_filter(
                Plane::Queryables {
                    complete_required: false
                },
                "demo/q",
                false
            )
            .is_ok(),
        "the queriers' row is the queriers'"
    );
    tell_all(&mut tables, 3);
    assert!(
        tables
            .declare_write_filter(Plane::Subscribers, "demo/p2", false)
            .is_ok(),
        "the Interest's end told gives the room back"
    );
}

/// A key expression declaration's slot kept for its retraction fills the declarations' table as a
/// standing one does, and the next declaration is refused as one waiting on retractions. The
/// CONTROL is a declaration past the table's rows of standing ones, refused as a full table.
/// Turned red by the refusal named a full table, or by a slot still held once the retraction was
/// told.
#[test]
fn a_key_declarations_slot_kept_for_its_retraction_is_refused_as_owed() {
    let mut tables = faces_up();
    tables.limit_to(&TableRows {
        keyexprs: 1,
        ..TableRows::default()
    });
    let key = declare_key(&mut tables, "demo/k");
    assert_eq!(
        tables.declare_keyexpr("demo/j").err(),
        Some(RegisterError::TableFull),
        "CONTROL"
    );
    tell_all(&mut tables, 3);
    tables.undeclare_keyexpr(key.handle);
    assert_eq!(
        tables.declare_keyexpr("demo/j").err(),
        Some(RegisterError::RetractionsOwed)
    );
    tell_all(&mut tables, 3);
    assert!(
        tables.declare_keyexpr("demo/j").is_ok(),
        "the retraction told gives the room back"
    );
}

/// The places marked gone in each column, read off the column itself, against the set of gone
/// places the tables keep beside it: the two are the same after every change.
fn assert_gone_index(tables: &Tables, when: &str) {
    for table in [ToldTable::Keyexprs, ToldTable::Entities, ToldTable::Filters] {
        let marked: std::vec::Vec<usize> = tables
            .told
            .column(table)
            .iter()
            .enumerate()
            .filter(|(_, told)| told.went != 0)
            .map(|(place, _)| place)
            .collect();
        let indexed: std::vec::Vec<usize> = tables.told.gone.places_of(table).collect();
        assert_eq!(indexed, marked, "{when}: {table:?}");
    }
}

/// The retractions owed are read off the set of gone places, which names exactly the rows marked
/// gone through every change that marks or pays one: a retraction made, taken by one of its faces,
/// taken by the last, dropped by a forget and paid by the close; and they are owed in the order the
/// rows went across the tables, not in the tables' order. The CONTROL is the filter's Interest end
/// owed first, the first made. Turned red by `went` not marking the gone set (no retraction is
/// owed), by `take_gone` or `drop_entity_gone` leaving a paid place in it, or by `first_gone`
/// reading the set in the tables' order (the key's retraction first).
#[test]
fn the_retractions_owed_are_read_off_the_gone_places_in_the_order_made() {
    let mut tables = faces_up();
    let key = declare_key(&mut tables, "demo/g");
    let sub = subscribe(&mut tables, "demo/g/s");
    let stays = subscribe(&mut tables, "demo/g/t");
    let filter = declare_filter(&mut tables, "demo/g/f");
    tell_all(&mut tables, 0);
    tell_all(&mut tables, 1);
    assert_gone_index(&tables, "told");
    tables
        .undeclare_write_filter_quietly(filter.handle)
        .expect("a declared filter");
    let sub_gone = retract(&mut tables, &sub);
    let key_gone = tables.let_go_of_keyexpr(key.handle).expect("the last hold");
    assert!(key_gone.told);
    assert_gone_index(&tables, "three retractions made");
    let filter_gone = Owed::Retraction(DeclaredRow::of(filter.handle));
    let key_gone = Owed::Retraction(DeclaredRow::of(key.handle));
    assert_eq!(owed_to(&tables, 0), Some(filter_gone), "CONTROL");
    assert_eq!(
        tell_all(&mut tables, 0),
        [filter_gone, sub_gone, key_gone],
        "in the order the rows went"
    );
    assert_gone_index(&tables, "face 1 owed all three still");
    assert_eq!(owed_to(&tables, 1), Some(filter_gone));
    tables.settle_owed(1, filter_gone);
    assert_gone_index(&tables, "the filter's end paid");
    tables.forget_told(1);
    assert_gone_index(&tables, "face 1 forgotten");
    assert_eq!(
        owed_to(&tables, 1).map(|owed| matches!(owed, Owed::Declared(_))),
        Some(true)
    );
    let again = retract(&mut tables, &stays);
    assert_eq!(again, Owed::Retraction(sub_row(&stays)));
    assert_gone_index(&tables, "one more made");
    tables.end_debts();
    assert_gone_index(&tables, "the close");
    assert_eq!(
        tables.slots_of(DeclaredTable::Subscribers).len(),
        0,
        "the close lets go of the slot its debt kept"
    );
    assert_eq!(owed_to(&tables, 0), None, "nothing is owed past the close");
}

/// A set of rows names each table's places apart though its words follow one another: the last
/// place of a table and the first of the next read back as their own table's, in the tables'
/// order, and a place taken out is gone from both walks. The CONTROL is the key expressions' first
/// place. Turned red by a table's first word or its count of words off by one (a place read as
/// the next table's), or by `of_word` splitting the words at the wrong table.
#[test]
fn a_row_set_reads_each_tables_places_apart_across_their_words() {
    let last_key = caps::MAX_DECLARED_KEYEXPRS - 1;
    let last_entity = SUBSCRIBER_ROWS - 1;
    let last_filter = FILTER_ROWS - 1;
    let mut set = RowPlaces::default();
    for (table, place) in [
        (ToldTable::Filters, 0),
        (ToldTable::Keyexprs, 0),
        (ToldTable::Keyexprs, last_key),
        (ToldTable::Entities, 0),
        (ToldTable::Entities, last_entity),
        (ToldTable::Filters, last_filter),
    ] {
        set.mark(table, place, true);
    }
    assert_eq!(
        set.places().next(),
        Some((ToldTable::Keyexprs, 0)),
        "CONTROL"
    );
    assert_eq!(
        set.places().collect::<std::vec::Vec<_>>(),
        [
            (ToldTable::Keyexprs, 0),
            (ToldTable::Keyexprs, last_key),
            (ToldTable::Entities, 0),
            (ToldTable::Entities, last_entity),
            (ToldTable::Filters, 0),
            (ToldTable::Filters, last_filter),
        ]
    );
    assert_eq!(
        set.places_of(ToldTable::Entities)
            .collect::<std::vec::Vec<_>>(),
        [0, last_entity]
    );
    set.mark(ToldTable::Entities, last_entity, false);
    assert_eq!(
        set.places_of(ToldTable::Entities)
            .collect::<std::vec::Vec<_>>(),
        [0]
    );
    assert!(set
        .places()
        .all(|named| named != (ToldTable::Entities, last_entity)));
}

/// A row that takes the slot of one that went is told to no face, whatever its slot's last row
/// was told. The CONTROL is the first row told. Turned red by a told set read without its row's
/// generation.
#[test]
fn a_row_in_a_slot_taken_again_is_told_to_no_face() {
    let mut tables = faces_up();
    let first = subscribe(&mut tables, "demo/slot");
    tell_all(&mut tables, 0);
    assert_eq!(owed_to(&tables, 0), None, "CONTROL");
    let owed = retract(&mut tables, &first);
    tables.settle_owed(0, owed);
    let next = subscribe(&mut tables, "demo/slot");
    assert_eq!(next.handle.erase().place(), first.handle.erase().place());
    assert!(owed_to(&tables, 0).is_some(), "the new row is owed");
}

/// A face held to hold every liveliness subscriber's ask is owed none of them and still owed every
/// other declaration; a face not so held is owed the ask. The CONTROL is the ask owed to face 1.
/// Turned red by `tell_asks` telling a row of another kind, or leaving an ask owed.
#[test]
fn a_face_held_to_hold_the_asks_is_owed_none_of_them() {
    let mut tables = faces_up();
    let asks = tables
        .declare_liveliness_subscriber("demo/alive/**", false, KeyForm::default(), 0)
        .expect("a liveliness subscriber");
    let sub = subscribe(&mut tables, "demo/plain");
    let ask = DeclaredRow {
        table: DeclaredTable::LivelinessSubscribers,
        row: asks.handle.to_bits(),
    };
    owe(&mut tables, ask);
    tables.tell_asks(0);
    assert_eq!(
        tell_all(&mut tables, 0),
        [Owed::Declared(DeclaredRow {
            table: DeclaredTable::Subscribers,
            row: sub.handle.to_bits(),
        })]
    );
    assert!(
        tell_all(&mut tables, 1).contains(&Owed::Declared(ask)),
        "CONTROL"
    );
}

/// Tables that keep nothing of what the faces were told owe nothing and hold no debt. The
/// CONTROL is the row declared. Turned red by a state of no bytes that answers a face owed.
#[test]
fn tables_that_keep_nothing_owe_nothing() {
    let mut tables: SessionTables<NotKept, Built> = of_build();
    let declared = tables
        .declare_subscriber("demo/none", Locality::Any, KeyForm::default(), 0)
        .expect("CONTROL");
    assert_eq!(owed_to(&tables, 0), None);
    let gone = tables
        .undeclare_subscriber(declared.handle)
        .expect("declared");
    let row = DeclaredRow::of(declared.handle);
    tables.name_retraction(row, gone.retraction);
    assert!(tables.owed_retraction(row).is_none());
    assert_eq!(
        tables.slots_of(DeclaredTable::Subscribers).len(),
        0,
        "its slot is free"
    );
    assert_eq!(core::mem::size_of::<Untold<()>>(), 0);
}

/// A row's told set costs eight bytes beside its faces' words, whatever their count: the cost a
/// row docs/design/kept-room-and-owed-retractions.md section 5 states. Turned red by a field
/// added to `Told`, or one widened past what the words' alignment pads.
#[test]
fn a_told_set_costs_a_row_eight_bytes_beside_its_faces() {
    assert_eq!(core::mem::size_of::<Told<0>>(), 8);
    assert_eq!(core::mem::size_of::<Told<1>>(), 8 + 8);
    assert_eq!(core::mem::size_of::<Told<16>>(), 8 + 16 * 8);
}

/// What a face is told of each thing it is owed is read off the row it is owed for: a key's
/// declaration and its retraction by its id, an entity under its kind, id and key, its retraction
/// under its id, and a write filter's Interest and the end of it. The CONTROL is the face owed
/// nothing once it was told all three. Turned red by `next_owed` reading another row, or a retraction told as another
/// kind's.
#[test]
#[cfg(feature = "declare-subscriber")]
fn what_a_face_is_told_is_read_off_the_rows() {
    let mut tables = faces_up();
    let key = declare_key(&mut tables, "demo/told");
    let sub = subscribe(&mut tables, "demo/told/a");
    let filter = declare_filter(&mut tables, "demo/told/b");
    let interest = filter.interest.expect("an Interest").id;
    let pay = |tables: &mut Tables, said: Said<'_>| {
        assert_eq!(said_to(tables, 0), Some(said));
        let owed = owed_to(tables, 0).expect("owed");
        tables.settle_owed(0, owed);
    };
    pay(&mut tables, Said::Keyexpr(key.id, "demo/told"));
    pay(
        &mut tables,
        Said::Entity(DeclaredKind::Subscriber, sub.id, Some("demo/told/a"), false),
    );
    pay(&mut tables, Said::Interest(interest, "demo/told/b"));
    assert_eq!(owed_to(&tables, 0), None, "CONTROL: told everything");
    retract(&mut tables, &sub);
    pay(
        &mut tables,
        Said::EntityGone(DeclaredKind::Subscriber, sub.id),
    );
    let gone = tables
        .undeclare_write_filter_quietly(filter.handle)
        .expect("a filter");
    assert_eq!(gone.interest_final, Some(interest));
    pay(&mut tables, Said::InterestEnds(interest));
    assert_eq!(owed_to(&tables, 0), None);
}

/// A declaration held as told to some faces is owed to none of them until it is told again, and
/// then to every face: what a liveliness subscriber's Interest asked after its declaration marks.
/// The CONTROL is the face not in the set, owed it at once. Turned red by `tell_faces` leaving a
/// face of the set owed, or `tell_again` leaving one told.
#[test]
fn a_declaration_held_told_is_owed_once_it_is_told_again() {
    let mut tables = faces_up();
    let sub = subscribe(&mut tables, "demo/later");
    let row = DeclaredRow::of(sub.handle);
    let mut faces = FaceBits::<1>::NONE;
    faces.set(0);
    tables.tell_faces(row, faces);
    assert_eq!(owed_to(&tables, 0), None);
    assert!(owed_to(&tables, 1).is_some(), "CONTROL");
    tables.tell_again(row);
    assert!(tables.owes_face(0));
    assert!(owed_to(&tables, 0).is_some());
}

/// The faces marked owed are stepped through lowest first: a change of the declarations marks
/// every face that came up and no other, a face found owed nothing is passed over, and a face marked alone is found again.
/// Tables that keep nothing of it mark none. CONTROL: the mark of every face names face 0 first.
/// Turned red by a step that reads past a face it should name (`ToldRows::next_owing`), or by a
/// mark of one face that marks nothing (`ToldRows::owe`).
#[test]
fn the_faces_marked_owed_are_stepped_through_lowest_first() {
    let mut tables: Tables = of_build();
    let row = DeclaredRow::of(
        tables
            .declare_subscriber("demo/faces", Locality::Any, KeyForm::default(), 0)
            .expect("a row")
            .handle,
    );
    assert_eq!(tables.next_owing_face(0), None, "a new table marks no face");
    tables.owe_declared(row);
    assert_eq!(
        tables.next_owing_face(0),
        None,
        "nor a declaration while no face came up"
    );
    for at in 0..FACES {
        tables.forget_told(at);
        tables.owes_nothing(at);
    }
    assert_eq!(tables.next_owing_face(0), None);
    tables.owe_declared(row);
    assert_eq!(tables.next_owing_face(0), Some(0), "CONTROL");
    tables.owes_nothing(0);
    tables.owes_nothing(1);
    assert_eq!(tables.next_owing_face(0), Some(2));
    assert_eq!(tables.next_owing_face(3), Some(3));
    for at in 2..FACES {
        tables.owes_nothing(at);
    }
    assert_eq!(tables.next_owing_face(0), None);
    tables.owe_face(5);
    assert_eq!(tables.next_owing_face(0), Some(5));
    assert_eq!(tables.next_owing_face(6), None);
    let mut untold: SessionTables<NotKept, Built> = of_build();
    let row = DeclaredRow::of(
        untold
            .declare_subscriber("demo/faces", Locality::Any, KeyForm::default(), 0)
            .expect("a row")
            .handle,
    );
    untold.owe_declared(row);
    untold.owe_face(1);
    assert_eq!(
        untold.next_owing_face(0),
        None,
        "tables that keep nothing mark none"
    );
}

/// A write of what a face is owed steps to the places marked owed: a row declared with no mark
/// before the one marked is passed over until a forget of the face marks every place. The
/// CONTROL is the marked row owed. Turned red by `owe_row` marking nothing, by a walk that does
/// not start at the marked places (`owed_from` in `next_owed`), or by `forget` leaving the
/// places unmarked.
#[test]
fn a_face_is_owed_the_rows_marked_owed_alone() {
    let mut tables: Tables = of_build();
    let quiet = tables
        .declare_subscriber("demo/quiet", Locality::Any, KeyForm::default(), 0)
        .expect("a row");
    assert_eq!(
        owed_to(&tables, 0),
        None,
        "a row with no mark is owed to none"
    );
    let marked = subscribe(&mut tables, "demo/marked");
    assert_eq!(
        tell_all(&mut tables, 0),
        [Owed::Declared(sub_row(&marked))],
        "CONTROL"
    );
    tables.forget_told(1);
    assert_eq!(
        tell_all(&mut tables, 1),
        [
            Owed::Declared(sub_row(&quiet)),
            Owed::Declared(sub_row(&marked))
        ],
        "a forgotten face is owed every row that stands"
    );
}

/// The span of the rows marked owed is let go of at the first row marked while no face may be
/// owed anything, and not while one may be: the span of a forget stands until then, and a row
/// marked while a face may be owed widens it. The CONTROL is every place marked once each face
/// was told everything. Turned red by `end_quiet` letting go of the span while a face may be
/// owed, or keeping it once none may be, or by `owe_row` not widening it to the row.
#[test]
fn the_rows_marked_owed_are_let_go_once_no_face_may_be_owed() {
    let mut tables = faces_up();
    for at in 0..FACES {
        tell_all(&mut tables, at);
    }
    assert_eq!(tables.told.owed, 0..usize::MAX, "CONTROL");
    let first = subscribe(&mut tables, "demo/marks/a");
    let place = |row: &Declared<kind::Subscriber>| {
        let (table, place, _) = told_slot(sub_row(row)).expect("a told row");
        places_before(table).saturating_add(place)
    };
    let at = place(&first);
    assert_eq!(
        tables.told.owed,
        at..at.saturating_add(1),
        "no face may be owed"
    );
    tell_all(&mut tables, 0);
    let second = subscribe(&mut tables, "demo/marks/b");
    assert!(place(&second) > at, "a later slot");
    assert_eq!(
        tables.told.owed,
        at..place(&second).saturating_add(1),
        "faces 1 to 3 may be owed"
    );
}

/// A retraction made while no face may be owed anything lets go of the span of the rows marked:
/// a write of it walks no row after it. The CONTROL is the span of the declaration before it, kept
/// while a face may be owed. Turned red by `went` joining the faces of the retraction without
/// letting go of the span (`end_quiet`).
#[test]
fn a_retraction_in_a_quiet_spell_lets_go_of_the_rows_marked() {
    let mut tables = faces_up();
    for at in 0..FACES {
        tell_all(&mut tables, at);
    }
    let sub = subscribe(&mut tables, "demo/quiet/a");
    assert!(!tables.told.owed.is_empty(), "CONTROL");
    for at in 0..FACES {
        tell_all(&mut tables, at);
    }
    let gone = retract(&mut tables, &sub);
    assert!(tables.told.owed.is_empty(), "no row is owed");
    assert_eq!(tell_all(&mut tables, 0), [gone]);
}

/// Tables that owe no retraction answer none, and so do they again once the one owed was taken:
/// the set of rows gone is read empty, and a retraction owed to one face is not another's. The
/// CONTROL is the retraction owed to the face told its declaration. Turned red by `first_gone`
/// answering from a set it reads empty when it is not (`RowPlaces::is_empty`), or by a
/// retraction left in the set once taken.
#[test]
fn no_retraction_is_owed_by_tables_whose_rows_gone_were_all_taken() {
    let mut tables = faces_up();
    assert!(tables.told.gone.is_empty());
    assert_eq!(tables.told.first_gone(0), None);
    let sub = subscribe(&mut tables, "demo/gone/a");
    tell_all(&mut tables, 0);
    let gone = retract(&mut tables, &sub);
    assert!(!tables.told.gone.is_empty());
    assert!(tables.told.first_gone(0).is_some(), "CONTROL");
    assert_eq!(tables.told.first_gone(1), None, "face 1 was never told it");
    assert_eq!(tell_all(&mut tables, 0), [gone]);
    assert!(tables.told.gone.is_empty(), "the retraction was taken");
    assert_eq!(tables.told.first_gone(0), None);
}

/// Each write of a told set answers whether the row is told to a face as `told` then reads, and
/// marks its place named the same: a face told, one of two untold, the last untold, a set handed
/// over, and a write of a new generation, which keeps none of the old one's faces. The CONTROL is
/// the first tell. Turned red by a write that answers off the set as it was before it, or one
/// whose answer and named mark part.
#[test]
fn a_told_sets_write_answers_whether_the_row_is_told_to_a_face() {
    let mut tables = faces_up();
    let sub = subscribe(&mut tables, "demo/held");
    let handle = sub.handle.erase();
    let (table, place, generation) = (ToldTable::Entities, handle.place(), handle.generation());
    let told = &mut tables.told;
    let named = |rows: RowPlaces| rows.places().any(|at| at == (table, place));
    assert!(told.tell(table, place, generation, 0), "CONTROL");
    assert!(told.told(table, place, generation).has(0));
    assert!(named(told.named()));
    assert!(told.tell(table, place, generation, 1));
    assert!(
        told.untell(table, place, generation, 0),
        "face 1 holds it still"
    );
    assert!(named(told.named()));
    assert!(
        !told.untell(table, place, generation, 1),
        "no face holds it"
    );
    assert!(told.told(table, place, generation).is_empty());
    assert!(!named(told.named()));
    assert!(!told.tell_faces(table, place, generation, FaceBits::NONE));
    assert!(!named(told.named()));
    let mut faces = FaceBits::<1>::NONE;
    faces.set(2);
    assert!(told.tell_faces(table, place, generation, faces));
    assert!(named(told.named()));
    let next = generation.wrapping_add(1);
    assert!(told.tell(table, place, next, 3));
    let now = told.told(table, place, next);
    assert!(
        now.has(3) && !now.has(2),
        "the old generation's faces are gone"
    );
    assert!(told.told(table, place, generation).is_empty());
    told.untell_all(table, place, next);
    assert!(!named(told.named()));
}

/// A row whose retraction is owed already keeps that one and its slot when it is said to go
/// again, and a row told to no face hands its retraction back, its slot held by none. The CONTROL
/// is the retraction owed under the row's own id. Turned red by `went` writing the second
/// retraction over the first, or by `owe_retraction` letting go of a slot that holds one owed.
#[test]
fn a_row_that_owes_its_retraction_keeps_it_when_said_to_go_again() {
    let mut tables = faces_up();
    let sub = subscribe(&mut tables, "demo/twice");
    tell_all(&mut tables, 0);
    let owed = retract(&mut tables, &sub);
    let row = sub_row(&sub);
    let id = tables.owed_retraction(row).expect("CONTROL").id;
    assert_eq!(id, sub.id);
    tables.owe_retraction(row, id.wrapping_add(1), Quota::Subscribers);
    assert_eq!(tables.owed_retraction(row).map(|gone| gone.id), Some(id));
    assert_eq!(tables.slots_of(DeclaredTable::Subscribers).len(), 1);
    assert_eq!(tell_all(&mut tables, 0), [owed]);
    assert_eq!(
        tables.slots_of(DeclaredTable::Subscribers).len(),
        0,
        "its slot goes once the retraction is taken"
    );
    let quiet = subscribe(&mut tables, "demo/untold");
    let row = DeclaredRow::of(quiet.handle);
    tables
        .undeclare_subscriber(quiet.handle)
        .expect("a declared row");
    assert!(tables.owed_retraction(row).is_none(), "told to no face");
    assert_eq!(tables.slots_of(DeclaredTable::Subscribers).len(), 0);
}

/// One write's walk reads on from where it handed the last declaration, and hands each row once;
/// a retraction is handed to a walk that has handed no declaration. The CONTROL is the first
/// row handed from the start. Turned red by a walk that starts again from the first row
/// (`next_owed` not moving `from`), or that hands a retraction after a declaration.
#[test]
fn a_write_reads_on_from_the_last_declaration_it_was_handed() {
    let mut tables = faces_up();
    let first = subscribe(&mut tables, "demo/on/a");
    let second = subscribe(&mut tables, "demo/on/b");
    let mut from = 0;
    let next = |tables: &Tables, from: &mut usize| {
        tables
            .next_owed::<Said<'_>>(0, LINK, from)
            .map(|(owed, _)| owed)
    };
    assert_eq!(
        next(&tables, &mut from),
        Some(Owed::Declared(sub_row(&first))),
        "CONTROL"
    );
    assert_eq!(
        next(&tables, &mut from),
        Some(Owed::Declared(sub_row(&second)))
    );
    assert_eq!(next(&tables, &mut from), None, "each once");
    tell_all(&mut tables, 0);
    let gone = retract(&mut tables, &first);
    let third = subscribe(&mut tables, "demo/on/c");
    let mut from = 0;
    assert_eq!(next(&tables, &mut from), Some(gone));
    tables.settle_owed(0, gone);
    assert_eq!(
        next(&tables, &mut from),
        Some(Owed::Declared(sub_row(&third)))
    );
    assert_eq!(next(&tables, &mut from), None);
}

/// The change of the origin of `row` to `origin`, whose answer must be what is owed of it.
#[cfg(feature = "entity-change")]
fn change_origin(
    tables: &mut Tables,
    row: DeclaredRow,
    origin: Locality,
) -> ToldChange<<Built as Storage>::Key> {
    tables
        .change_entity(row, EntityChange::NONE.with_origin(Some(origin)))
        .expect("a subscriber or a queryable stands")
        .told
}

/// A subscriber whose origin stops admitting a peer's traffic is owed as retracted to the face it
/// was told to, while its row stands and keeps its id; a face never told it is owed nothing; told
/// again, it is declared under the same id. The CONTROL is the declaration the face was told
/// first. Turned red by `next_owed` not asking `first_withdrawn`, by a withdrawal owed to a face
/// never told the entity, or by `change_entity` answering `Same` for a told entity it withdrew.
#[cfg(all(feature = "entity-change", feature = "declare-subscriber"))]
#[test]
fn a_subscriber_withdrawn_by_its_origin_is_owed_its_retraction_while_it_stands() {
    let mut tables = faces_up();
    let sub = subscribe(&mut tables, "demo/withdrawn");
    let row = sub_row(&sub);
    assert_eq!(tell_all(&mut tables, 0), [Owed::Declared(row)], "CONTROL");
    let told = change_origin(&mut tables, row, Locality::SessionLocal);
    let ToldChange::Withdrawn(gone) = told else {
        panic!("a told subscriber that hears its session alone is withdrawn: {told:?}");
    };
    assert_eq!(
        gone.origin(),
        Locality::Any,
        "named by the origin it was told by"
    );
    assert_eq!(gone.key(), "demo/withdrawn");
    drop(gone);
    tables.owe_withdrawals();
    assert_eq!(
        said_to(&tables, 0),
        Some(Said::EntityGone(DeclaredKind::Subscriber, sub.id))
    );
    assert_eq!(owed_to(&tables, 1), None, "face 1 was never told it");
    assert_eq!(tell_all(&mut tables, 0), [Owed::Retraction(row)]);
    assert_eq!(owed_to(&tables, 0), None, "taken once");
    let stands = tables.subscriber(sub.handle).expect("the row stands");
    assert_eq!(stands.id(), sub.id);
    assert_eq!(stands.origin(), Locality::SessionLocal);
    assert!(matches!(
        change_origin(&mut tables, row, Locality::Any),
        ToldChange::Again
    ));
    tables.tell_again(row);
    assert_eq!(
        said_to(&tables, 0),
        Some(Said::Entity(
            DeclaredKind::Subscriber,
            sub.id,
            Some("demo/withdrawn"),
            false
        )),
        "told again under the id it was declared with"
    );
}

/// A queryable told with another completeness is owed its declaration again, with the new one;
/// a change a peer reads nothing of (the same completeness, an origin that admits a peer's
/// traffic before and after) owes nothing. The CONTROL is the first declaration. Turned red by
/// `change_entity` answering `Same` for a moved completeness, or `Again` for a fact no peer
/// reads.
#[cfg(all(feature = "entity-change", feature = "declare-queryable"))]
#[test]
fn a_queryable_told_another_completeness_is_owed_its_declaration_again() {
    let mut tables = faces_up();
    let queryable = tables
        .declare_queryable("demo/q", Locality::Any, false, KeyForm::default(), 0)
        .expect("a row");
    let row = DeclaredRow {
        table: DeclaredTable::Queryables,
        row: queryable.handle.to_bits(),
    };
    owe(&mut tables, row);
    assert_eq!(tell_all(&mut tables, 0), [Owed::Declared(row)], "CONTROL");
    let complete = EntityChange::NONE.with_complete(Some(true));
    let changed = tables.change_entity(row, complete).expect("a queryable");
    assert!(matches!(changed.told, ToldChange::Again));
    assert_eq!(changed.id, queryable.id);
    tables.tell_again(row);
    assert_eq!(
        said_to(&tables, 0),
        Some(Said::Entity(
            DeclaredKind::Queryable,
            queryable.id,
            Some("demo/q"),
            true
        ))
    );
    tell_all(&mut tables, 0);
    let again = tables.change_entity(row, complete).expect("a queryable");
    assert!(
        matches!(again.told, ToldChange::Same),
        "the same completeness"
    );
    assert!(matches!(
        change_origin(&mut tables, row, Locality::Remote),
        ToldChange::Same
    ));
    assert_eq!(owed_to(&tables, 0), None);
}

/// A completeness is refused of a subscriber and any change of a row that went, nothing changed;
/// a change that is made moves the epochs the answers read off the rows are cached under. Turned
/// red by a completeness written into a subscriber's row, by a change of an undeclared row, or by
/// a change that leaves an epoch where it was.
#[cfg(feature = "entity-change")]
#[test]
fn a_change_of_a_fact_the_kind_lacks_or_of_a_row_that_went_is_refused() {
    let mut tables = faces_up();
    let sub = subscribe(&mut tables, "demo/refused");
    let row = sub_row(&sub);
    let (epoch, declared) = (tables.subscriber_epoch, tables.declared_epoch());
    let complete = EntityChange::NONE.with_complete(Some(true));
    assert_eq!(
        tables
            .change_entity(row, complete)
            .map(|changed| changed.id),
        Err(ChangeRefused::NotOfKind)
    );
    assert!(!tables.subscriber(sub.handle).expect("stands").complete());
    assert_eq!(tables.declared_epoch(), declared, "a refusal moves nothing");
    let _ = change_origin(&mut tables, row, Locality::Remote);
    assert_ne!(tables.subscriber_epoch, epoch);
    assert_ne!(tables.declared_epoch(), declared);
    retract(&mut tables, &sub);
    assert_eq!(
        tables
            .change_entity(row, EntityChange::NONE)
            .map(|changed| changed.id),
        Err(ChangeRefused::Undeclared)
    );
}

/// A subscriber withdrawn and then undeclared before the face took the withdrawal is owed one
/// retraction, the one of its going. Turned red by `first_withdrawn` reading a row that went, which
/// would owe the face a second retraction of the same id.
#[cfg(feature = "entity-change")]
#[test]
fn a_withdrawn_subscriber_that_goes_is_retracted_once() {
    let mut tables = faces_up();
    let sub = subscribe(&mut tables, "demo/goes");
    let row = sub_row(&sub);
    tell_all(&mut tables, 0);
    let _ = change_origin(&mut tables, row, Locality::SessionLocal);
    tables.owe_withdrawals();
    let owed = retract(&mut tables, &sub);
    assert_eq!(tell_all(&mut tables, 0), [owed]);
}
