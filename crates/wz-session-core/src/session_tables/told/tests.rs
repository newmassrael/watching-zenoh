// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

use super::*;
use crate::built_tables::{of_build, Built};
use crate::locality::Locality;
#[cfg(feature = "declare-queryable")]
use crate::session_tables::EntityAsk;
use crate::session_tables::{
    kind, Declared, KeyForm, KeyGoes, KeyexprDeclared, KeyexprStage, Plane, Present, SubscriberRow,
    TableRows, Unpublished, Watching, RETIRES,
};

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
    type Told = ToldRows<1>;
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
    type Told = Untold;
    type GetLegs = crate::get_legs::OwedLegs<1, 2>;
    type Published<Row> = Unpublished;
}

type OfFaces = SessionTables<Kept, Built>;
type Tables = std::boxed::Box<OfFaces>;

const FACE: ToldFace = ToldFace::of(FaceLink::UNNAMED);

/// Whether a row told on `on` is told to [`FACE`].
#[cfg(feature = "declare-subscriber")]
fn reach(on: ToldOn) -> bool {
    FACE.hears(on)
}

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

/// Mark the declaration `row` names owed to every face that came up, as the engine marks one none
/// of their links took.
fn owe<F: RowCallbacks, P: Storage>(tables: &mut SessionTables<F, P>, row: DeclaredRow) {
    let up = tables.up_faces();
    tables.owe(Owed::Declared(row), &up);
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

/// Undeclare the subscriber `declared`: its retraction, which the faces told it are owed.
fn retract(tables: &mut Tables, declared: &Declared<kind::Subscriber>) -> Owed {
    tables
        .undeclare_subscriber(declared.handle)
        .expect("a declared row");
    Owed::Retraction(sub_row(declared))
}

/// The row of the subscriber `declared`, as the tables name it.
fn sub_row(declared: &Declared<kind::Subscriber>) -> DeclaredRow {
    DeclaredRow {
        table: DeclaredTable::Subscribers,
        row: declared.handle.to_bits(),
    }
}

/// What `owed` tells `face`, the face at `at`, as an operation's telling reads it
/// ([`SessionTables::say_owed`]).
#[cfg(any(feature = "declare-subscriber", feature = "shared-key-ids"))]
fn said_on(tables: &Tables, at: usize, owed: Owed, face: ToldFace) -> Option<Said<'_>> {
    let mut said = None;
    tables.say_owed(at, owed, face, Telling::AsMade, &mut said);
    said
}

/// What a face is told, as these tests read it: the parts of the kinds the rows are told as.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Said<'t> {
    Keyexpr(ExprId, &'t str),
    Entity(DeclaredKind, EntityId, Option<&'t str>, bool),
    Ask(EntityId, &'t str),
    Interest(EntityId, &'t str),
    /// A write filter's ask of the groups alone, by the id and the key it names.
    Groups(EntityId, &'t str),
    KeyexprGone(ExprId),
    EntityGone(DeclaredKind, EntityId),
    InterestEnds(EntityId),
}

impl<'t> OwedAs<'t> for Said<'t> {
    fn keyexpr(id: ExprId, key: &'t str) -> Self {
        Self::Keyexpr(id, key)
    }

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

    fn filter(
        _: Plane,
        links: Option<FilterInterest<'t>>,
        groups: Option<FilterInterest<'t>>,
    ) -> Option<Self> {
        match (links, groups) {
            (Some(interest), _) => Some(Self::Interest(interest.id, interest.key)),
            (None, Some(ask)) => Some(Self::Groups(ask.id, ask.key)),
            (None, None) => None,
        }
    }

    fn keyexpr_gone(id: ExprId) -> Self {
        Self::KeyexprGone(id)
    }

    fn entity_gone(
        kind: DeclaredKind,
        id: EntityId,
        _: Option<(ExprId, &'t str)>,
        _: Option<&'t str>,
        _: Option<(ExprId, &'t str)>,
        _: bool,
    ) -> Self {
        Self::EntityGone(kind, id)
    }

    fn interest_ends(id: EntityId) -> Self {
        Self::InterestEnds(id)
    }
}

/// What the face at `at` is owed next.
fn owed_to<F: RowCallbacks, P: Storage>(tables: &SessionTables<F, P>, at: usize) -> Option<Owed> {
    tables.next_owed::<Said<'_>>(at, FACE, Telling::AsMade, &mut 0, &mut None)
}

/// What the face at `at` is told of what it is owed next.
fn said_to(tables: &Tables, at: usize) -> Option<Said<'_>> {
    let mut said = None;
    tables.next_owed(at, FACE, Telling::AsMade, &mut 0, &mut said);
    said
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

/// A build that declares no subscriber tells a face none: the walk passes over its row and hands
/// the rows on either side of it, after which the face is owed nothing, and the row's going owes
/// the face no retraction. Turned red by a walk that hands a row with nothing said of it
/// (`next_declared`).
#[cfg(not(feature = "declare-subscriber"))]
#[test]
fn a_kind_the_build_declares_to_no_peer_is_passed_over() {
    let mut tables = faces_up();
    let key = declare_key(&mut tables, "demo/quiet");
    let sub = subscribe(&mut tables, "demo/quiet/a");
    let filter = declare_filter(&mut tables, "demo/quiet/b");
    assert_eq!(
        tell_all(&mut tables, 0),
        [
            Owed::Declared(DeclaredRow::of(key.handle)),
            Owed::Declared(DeclaredRow::of(filter.handle)),
        ]
    );
    assert!(!tables.owes_face(0), "the face is settled");
    retract(&mut tables, &sub);
    assert_eq!(
        owed_to(&tables, 0),
        None,
        "no retraction of what was never told"
    );
}

/// The walk of the rows that stand gives each from the place asked, in the order a face is told
/// them, and moves past it; a row is told at the place just before the one the walk moves to. The
/// CONTROL is the whole walk. Turned red by a place of a row the walk does not give there
/// (`told_place`), by a walk that does not move past what it gave, or by one that gives a row it
/// was not to (`wanted`).
#[cfg(feature = "declare-subscriber")]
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
        DeclaredRow::of(filter.handle),
        sub_row(&sub),
    ];
    let next = |from: &mut usize, wanted: &dyn Fn(ToldTable) -> bool| {
        tables.next_declared::<Said<'_>>(
            from,
            ToldPasses::EVERY,
            reach,
            Telling::AsMade,
            |table, _| wanted(table),
            &mut None,
        )
    };
    let mut from = 0;
    let mut walked = std::vec::Vec::new();
    while let Some(row) = next(&mut from, &|_| true) {
        let place = OfFaces::told_place(row).expect("a told row's place");
        assert_eq!(from, place + 1, "the walk moved past {row:?}");
        let mut again = place;
        assert_eq!(next(&mut again, &|_| true), Some(row), "the row at {place}");
        walked.push(row);
        assert!(walked.len() < 64, "a walk that does not end");
    }
    assert_eq!(walked, rows, "CONTROL");
    assert_eq!(
        next(&mut 0, &|table| table == ToldTable::Entities),
        Some(rows[2]),
        "a row not wanted is passed over"
    );
    let past = OfFaces::told_place(rows[0]).expect("a place") + 1;
    let mut past = past;
    assert_eq!(next(&mut past, &|_| true), Some(rows[1]), "from a place on");
}

/// A face is owed every standing declaration in the replay's order, the key expressions first,
/// then the write filters' Interests, then the entities, each once; a face told everything is
/// owed nothing while another face is still owed all of it. The CONTROL is the first declaration
/// owed. Turned red by a walk out of that order, by `settle_owed` not telling the row, or by a
/// face's bit told on another's.
#[cfg(feature = "declare-subscriber")]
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
            Owed::Declared(DeclaredRow::of(filter.handle)),
            Owed::Declared(DeclaredRow {
                table: DeclaredTable::Subscribers,
                row: sub.handle.to_bits(),
            }),
        ]
    );
    assert_eq!(owed_to(&tables, 0), None);
    assert_eq!(
        owed_to(&tables, 1),
        Some(Owed::Declared(DeclaredRow::of(key.handle))),
        "another face is still owed all of it"
    );
}

/// A declaration a face was held as told and had no room for is owed to it again, and to no other face;
/// one that goes meanwhile owes that face no retraction, and its slot is let go of. The CONTROL is the
/// face held as told both. Turned red by `unsettle` that leaves the row told, or that leaves the slot of
/// a row told to nobody.
#[cfg(feature = "declare-subscriber")]
#[test]
fn a_declaration_a_face_had_no_room_for_after_all_is_owed_to_it_and_no_retraction_of_it() {
    let mut tables = faces_up();
    let [stands, goes] = ["demo/a", "demo/b"].map(|key| subscribe(&mut tables, key));
    tell_all(&mut tables, 0);
    assert_eq!(owed_to(&tables, 0), None, "CONTROL");
    for row in [&stands, &goes] {
        tables.unsettle(0, sub_row(row));
        assert!(!tables.is_told(sub_row(row), 0));
        assert!(tables.owes_row(0, FACE, sub_row(row)), "owed again");
    }
    retract(&mut tables, &goes);
    assert!(
        tables.owed_retraction(sub_row(&goes)).is_none(),
        "told to nobody, it owes no end"
    );
    tables.settle_owed(0, Owed::Declared(sub_row(&stands)));
    let end = retract(&mut tables, &stands);
    tables.unsettle(0, sub_row(&stands));
    assert!(
        tables.owed_retraction(sub_row(&stands)).is_none(),
        "nor one that went before: {end:?}"
    );
}

/// A key declared under the id the dictionary every node holds names it by is told to a face whose
/// link names keys by those ids by no walk and no question of the row, so its undeclaration owes
/// that face nothing; a second declaration of the key apart, under another id, and a key outside
/// the dictionary are told to it as any is. The CONTROL is the face beside it, whose link names
/// keys by what its peer is told: it is told all three and owed the first's retraction. Turned red
/// by a row that does not keep that its id is the dictionary's (`SessionTables::mint_expr`), by a
/// walk or a row's own question that does not ask it (`ToldFace::hears`), or by one that asks it
/// of a face that names keys otherwise.
#[cfg(feature = "shared-key-ids")]
#[test]
fn a_face_that_names_keys_by_the_shared_ids_is_told_none_of_them() {
    let ids = crate::shared_key_ids::KeyIds::new([(7, "demo/in")]).expect("valid");
    let mut tables = faces_up();
    tables.hold_shared_key_ids(Some(ids));
    let [inside, apart, outside] = [("demo/in", false), ("demo/in", true), ("demo/out", false)]
        .map(|(key, apart)| {
            let declared = tables.declare_keyexpr_where(key, apart).expect("a key");
            owe(&mut tables, DeclaredRow::of(declared.handle));
            declared
        });
    assert_eq!(inside.id, 7, "CONTROL: the dictionary's own id");
    let row = DeclaredRow::of(inside.handle);
    let by_ids = FACE.told(crate::shared_key_ids::KeysTold::Outside);
    let silent = FACE.told(crate::shared_key_ids::KeysTold::None);
    assert!(tables.told_on(row).is_some_and(ToldOn::held_by_all));
    for other in [apart.handle, outside.handle] {
        let on = tables.told_on(DeclaredRow::of(other)).expect("a key's row");
        assert!(!on.held_by_all() && by_ids.hears(on));
        assert!(!silent.hears(on), "a face told no key");
    }
    assert!(!tables.tells(row, silent));
    assert!(
        silent.hears(RowLinks::ANY.into()),
        "CONTROL: any other declaration is told"
    );
    assert!(!tables.tells(row, by_ids) && !tables.owes_row(0, by_ids, row));
    assert_eq!(said_on(&tables, 0, Owed::Declared(row), by_ids), None);
    assert!(
        tables.tells(row, FACE) && tables.owes_row(1, FACE, row),
        "CONTROL"
    );

    let mut told = |at: usize, face: ToldFace| {
        let mut told = std::vec::Vec::new();
        while let Some(owed) =
            tables.next_owed::<Said<'_>>(at, face, Telling::AsMade, &mut 0, &mut None)
        {
            tables.settle_owed(at, owed);
            told.push(owed);
            assert!(told.len() < 64, "a walk that does not end");
        }
        told
    };
    let declared = |handle| Owed::Declared(DeclaredRow::of(handle));
    assert_eq!(
        told(0, by_ids),
        [declared(apart.handle), declared(outside.handle)]
    );
    assert_eq!(
        told(1, FACE),
        [
            declared(inside.handle),
            declared(apart.handle),
            declared(outside.handle)
        ],
        "CONTROL"
    );
    let gone = tables
        .let_go_of_keyexpr(inside.handle, KeyGoes::WithRow)
        .expect("its last hold");
    assert!(gone.on.held_by_all(), "its going says whom it was told to");
    assert_eq!(owed_to(&tables, 0), None, "nothing it was told went");
    assert_eq!(owed_to(&tables, 1), Some(Owed::Retraction(row)), "CONTROL");
}

/// An entity that takes the session's own traffic alone is told to no face, and its undeclaration
/// owes none a retraction. The CONTROL is the one beside it that takes a peer's, which the face is
/// told. Turned red by `told_entity` reading no origin.
#[cfg(feature = "declare-subscriber")]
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
    assert!(tables.tells(sub_row(&peers), FACE), "CONTROL");
    assert!(!tables.tells(sub_row(&own), FACE));
    retract(&mut tables, &own);
    assert_eq!(owed_to(&tables, 0), None, "nothing it was told went");
}

/// A row that goes marks no face: its retraction is its undeclaration's to tell each face it was
/// told to, the entity's and its key's, and a face told neither is told neither. Marked instead, as
/// one its link did not take is, it is owed to those faces alone, and once each took it nothing is
/// left of it. The CONTROL is that the row owed nothing while it stood. Turned red by a going that
/// marks its faces (`ToldState::went`), by a retraction told to a face never told the row
/// (`SessionTables::say_owed`, `key_gone`), or by one marked that marks a declaration.
#[cfg(feature = "declare-subscriber")]
#[test]
fn a_row_that_goes_is_its_undeclarations_to_tell() {
    use crate::session_tables::OwnDeclaration;
    let mut tables = faces_up();
    let key = declare_key(&mut tables, "demo/on");
    let form = KeyForm::default().owning(Some(OwnDeclaration::held(key.handle)));
    let sub = tables
        .declare_subscriber("demo/on", Locality::Any, form, 0)
        .expect("a row");
    let _ = tables.let_go_of_keyexpr(key.handle, KeyGoes::AsRuled);
    let rows = [sub_row(&sub), DeclaredRow::of(key.handle)];
    owe(&mut tables, rows[0]);
    for at in 0..2 {
        assert_eq!(tell_all(&mut tables, at).len(), 2);
    }
    for at in 0..FACES {
        tables.owes_nothing(at);
    }
    assert!(
        rows.iter().all(|row| !tables.owes_retraction(*row)),
        "CONTROL"
    );
    let gone = retract(&mut tables, &sub);
    assert!(tables.owes_no_face(), "no face is marked");
    assert!(rows.iter().all(|row| tables.owes_retraction(*row)));
    let said = |at| said_on(&tables, at, gone, FACE);
    assert!(said(0).is_some() && said(1).is_some());
    assert_eq!(said(2), None, "never told it");
    assert_eq!(tables.key_gone(0, rows[1]), Some(key.id));
    assert_eq!(tables.key_gone(2, rows[1]), None, "never told it");
    assert_eq!(tables.key_gone(0, rows[0]), None, "no key's row");
    for row in rows {
        let told = tables.told_to(row);
        tables.owe(Owed::Retraction(row), &told);
    }
    assert!(tables.owes_face(0) && tables.owes_face(1) && !tables.owes_face(2));
    for at in 0..2 {
        assert_eq!(tell_all(&mut tables, at), rows.map(Owed::Retraction));
    }
    assert!(rows.iter().all(|row| !tables.owes_retraction(*row)));
}

/// An entity's retraction is owed to the faces told its declaration alone, and goes once each
/// of them took it; a declaration retracted before any face was told it is owed to none. The
/// CONTROL is the debt owed to the told face. Turned red by a retraction owed to a face never
/// told the declaration, by a debt kept after its last face took it, or by `owe_if_told`
/// holding a row no face was told.
#[cfg(feature = "declare-subscriber")]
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
#[cfg(feature = "declare-subscriber")]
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
    let gone = tables
        .let_go_of_keyexpr(key.handle, KeyGoes::AsRuled)
        .expect("the last hold");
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

/// A told key's slot is kept as its row goes whichever way it goes: let go of by its last hold,
/// retracted whatever holds it, and taken out as a retired one. The CONTROL is the same key told to
/// no face, whose slot is free as the row goes. Turned red by a way that asks the told set of
/// nothing (`owe_if_told`), whose slot the next key takes with the retraction owed.
#[test]
fn a_told_keys_slot_is_kept_whichever_way_its_row_goes() {
    type Ends = fn(&mut Tables, &KeyexprDeclared);
    let let_go: Ends = |tables, key| {
        let _ = tables.let_go_of_keyexpr(key.handle, KeyGoes::WithRow);
    };
    let retract: Ends = |tables, key| {
        assert_eq!(tables.retract_keyexpr(key.handle), Some(key.id));
        let _ = tables.let_go_of_keyexpr(key.handle, KeyGoes::WithRow);
    };
    let evict: Ends = |tables, key| {
        let row = tables.keyexpr(key.handle).expect("the row");
        row.row().stage.set(KeyexprStage::Retired);
        assert!(tables.evict_retired_keyexpr().is_some());
    };
    let ways = [let_go, retract, evict];
    for ends in ways.into_iter().take(if RETIRES { 3 } else { 2 }) {
        let slots = |tables: &Tables| tables.slots_of(DeclaredTable::Keyexprs).len();
        let mut tables = faces_up();
        let untold = declare_key(&mut tables, "demo/untold");
        ends(&mut tables, &untold);
        assert_eq!(slots(&tables), 0, "CONTROL");
        let told = declare_key(&mut tables, "demo/told");
        tell_all(&mut tables, 0);
        ends(&mut tables, &told);
        assert!(tables.keyexpr(told.handle).is_none(), "the row went");
        assert_eq!(slots(&tables), 1, "its slot is kept");
        let owed = Owed::Retraction(DeclaredRow::of(told.handle));
        assert_eq!(owed_to(&tables, 0), Some(owed));
        tables.settle_owed(0, owed);
        assert_eq!(slots(&tables), 0, "let go of once told");
    }
}

/// A face whose link came up again holds nothing: it is owed every declaration that stands and
/// no retraction, and a retraction owed to it alone goes, with the slot that held it. The CONTROL
/// is the face owed nothing before. Turned red by `forget_told` leaving a bit of the face, or a
/// retraction no face is owed, or its slot kept.
#[cfg(feature = "declare-subscriber")]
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
#[cfg(feature = "declare-subscriber")]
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
#[cfg(feature = "declare-subscriber")]
#[test]
fn a_row_told_again_after_a_forget_is_let_go_by_the_next_forget() {
    let mut tables = faces_up();
    let sub = subscribe(&mut tables, "demo/again");
    tell_all(&mut tables, 0);
    tables.forget_told(0);
    tables.untell(sub_row(&sub));
    owe(&mut tables, sub_row(&sub));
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
#[cfg(feature = "declare-subscriber")]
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

/// A row that went and waits on its retraction counts under no bound: it keeps a slot of the table,
/// so a kind declares again as many rows as went while the table has slots idle. A row that finds
/// the table full of slots so kept is refused as one waiting on retractions, whatever its kind, and
/// as a full table where its kind's standing rows alone meet the bound. The CONTROL is a subscriber
/// past its bound of standing rows with none gone. Turned red by a kept slot counted under its
/// kind's bound (the first subscriber declared again is refused), by either refusal named as the
/// other, or by a slot still kept once its retraction was told.
#[cfg(feature = "declare-subscriber")]
#[test]
fn a_kinds_slots_kept_for_its_retractions_count_under_no_bound() {
    let mut tables = faces_up();
    tables.limit_to(&TableRows {
        subscribers: 2,
        queryables: 2,
        ..TableRows::default()
    });
    fn ask(tables: &mut Tables, key: &str) -> Option<RegisterError> {
        match tables.declare_subscriber(key, Locality::Any, KeyForm::default(), 0) {
            Ok(declared) => {
                owe(tables, sub_row(&declared));
                None
            }
            Err(refused) => Some(refused.why),
        }
    }
    let rows: std::vec::Vec<_> = ["a", "b"]
        .iter()
        .map(|key| subscribe(&mut tables, key))
        .collect();
    assert_eq!(
        ask(&mut tables, "c"),
        Some(RegisterError::TableFull),
        "CONTROL"
    );
    tell_all(&mut tables, 3);
    for row in &rows {
        retract(&mut tables, row);
    }
    for key in ["c", "d"] {
        assert_eq!(ask(&mut tables, key), None, "{key} takes an idle slot");
    }
    assert_eq!(
        ask(&mut tables, "e"),
        Some(RegisterError::TableFull),
        "the standing rows meet the bound"
    );
    let queryable = |tables: &mut Tables| {
        tables
            .declare_queryable("q", Locality::Any, false, KeyForm::default(), 0)
            .err()
            .map(|refused| refused.why)
    };
    assert_eq!(
        queryable(&mut tables),
        Some(RegisterError::RetractionsOwed),
        "no slot is left until a retraction is told"
    );
    // Whatever ends the wait gives the slots back at once: the retractions told, and the end of
    // the link they are owed to.
    tell_all(&mut tables, 3);
    assert_eq!(
        queryable(&mut tables),
        None,
        "the retractions told give the slots back"
    );
    let standing: std::vec::Vec<_> = tables
        .subscribers()
        .iter()
        .filter(|(_, row)| row.callback.kind() == ListenerKind::Samples)
        .map(|(handle, _)| handle)
        .collect();
    assert_eq!(standing.len(), 2, "CONTROL: c and d stand, told");
    for handle in standing {
        tables.undeclare_subscriber(handle).expect("a declared row");
    }
    assert_eq!(ask(&mut tables, "g"), None, "the idle slot takes it");
    assert_eq!(
        ask(&mut tables, "h"),
        Some(RegisterError::RetractionsOwed),
        "CONTROL: the table is full again"
    );
    tables.forget_told(3);
    assert_eq!(
        ask(&mut tables, "h"),
        None,
        "a face whose link ended is owed none of it"
    );
}

/// A queryable's slot kept until its retraction is told counts neither under the share kept for
/// caches nor under the common bound: a queryable its kind's bound has room for is refused, where
/// the table has no slot idle, as waiting on retractions, and one the standing queryables leave no
/// room for as by a full table. Turned red by a kept slot counted under either bound (an
/// application's is refused by it with a slot idle), by a cache's row lent to an application, or by
/// a refusal that names the other cause.
#[cfg(feature = "declare-queryable")]
#[test]
fn a_queryables_slot_kept_for_its_retraction_counts_under_no_bound() {
    let mut tables = faces_up();
    tables.limit_to(&TableRows {
        queryables: 1,
        history_queryables: 1,
        ..TableRows::default()
    });
    fn ask(tables: &mut Tables, key: &str, cache: bool) -> Result<DeclaredRow, RegisterError> {
        let ask = EntityAsk::queryable(Locality::Any, false, cache, 0);
        let row = tables
            .declare_entity(key, KeyForm::default(), ask)
            .map(|declared| declared.row)
            .map_err(|refused| refused.why)?;
        owe(tables, row);
        Ok(row)
    }
    let cache = ask(&mut tables, "h/c1", true).expect("the row kept for caches");
    let app = ask(&mut tables, "h/a1", false).expect("the common row");
    assert_eq!(
        ask(&mut tables, "h/a2", false),
        Err(RegisterError::TableFull),
        "CONTROL"
    );
    tell_all(&mut tables, 3);

    assert!(tables.undeclare_entity(app).is_some());
    for of_cache in [false, true] {
        assert_eq!(
            ask(&mut tables, "h/x", of_cache),
            Err(RegisterError::RetractionsOwed),
            "the common row waits on its retraction, for a cache past the share too: {of_cache}"
        );
    }
    tell_all(&mut tables, 3);
    ask(&mut tables, "h/a2", false).expect("the retraction told gives the common row back");
    tell_all(&mut tables, 3);

    assert!(tables.undeclare_entity(cache).is_some());
    assert_eq!(
        ask(&mut tables, "h/a3", false),
        Err(RegisterError::TableFull),
        "the slot that waits is of the caches' share"
    );
    assert_eq!(
        ask(&mut tables, "h/c2", true),
        Err(RegisterError::RetractionsOwed)
    );
    tell_all(&mut tables, 3);
    ask(&mut tables, "h/c2", true).expect("the retraction told gives the share back");
}

/// A write filter's slot kept for its Interest's end counts under no owner's bound: a publisher's
/// filter is declared again in an idle slot, and a querier's that finds the table full of slots so
/// kept is refused as one waiting on retractions. The CONTROL is a publisher's filter past its bound
/// of standing filters, refused as a full table. Turned red by a kept filter slot counted under its
/// owner's bound, or by the refusal named a full table.
#[test]
fn a_filters_slot_kept_for_its_interests_end_counts_under_no_bound() {
    let mut tables = faces_up();
    tables.limit_to(&TableRows {
        publishers: 1,
        queriers: 1,
        ..TableRows::default()
    });
    let querier = Plane::Queryables {
        complete_required: false,
    };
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
        .undeclare_filter_alone(filter.handle)
        .expect("a declared filter");
    assert!(
        tables
            .declare_write_filter(Plane::Subscribers, "demo/p2", false)
            .is_ok(),
        "an idle slot takes it"
    );
    assert_eq!(
        tables.declare_write_filter(querier, "demo/q", false).err(),
        Some(RegisterError::RetractionsOwed)
    );
    tell_all(&mut tables, 3);
    assert!(
        tables
            .declare_write_filter(querier, "demo/q", false)
            .is_ok(),
        "the Interest's end told gives the slot back"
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
    tables.let_go_of_keyexpr(key.handle, KeyGoes::WithRow);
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

/// The places of the rows that went owing their retraction, read off the rows themselves, against the
/// set of gone places the tables keep beside them: the two are the same after every change.
#[cfg(feature = "declare-subscriber")]
fn assert_gone_index(tables: &Tables, when: &str) {
    for table in [ToldTable::Keyexprs, ToldTable::Entities, ToldTable::Filters] {
        let marked: std::vec::Vec<usize> = (0..table.place_words() * 64)
            .filter(|place| {
                tables
                    .told_at(table, *place)
                    .is_some_and(|(_, told)| told.went() != 0)
            })
            .collect();
        let indexed: std::vec::Vec<usize> = tables.told.gone().places_of(table).collect();
        assert_eq!(indexed, marked, "{when}: {table:?}");
    }
}

/// The retractions owed are read off the set of gone places, which names exactly the rows marked
/// gone through every change that marks or pays one: a retraction made, taken by one of its faces,
/// taken by the last, and dropped as the faces owed it are forgotten; and they are owed in the order the
/// rows went across the tables, not in the tables' order. The CONTROL is the filter's Interest end
/// owed first, the first made. Turned red by `went` not marking the gone set (no retraction is
/// owed), by `paid` leaving a paid place in it, by `first_retraction` reading the set in the
/// tables' order (the key's retraction first), or by a forget leaving a row it let go of named as
/// told (the slot's next row keeps it for good).
#[cfg(feature = "declare-subscriber")]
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
        .undeclare_filter_alone(filter.handle)
        .expect("a declared filter");
    let sub_gone = retract(&mut tables, &sub);
    let key_gone = tables
        .let_go_of_keyexpr(key.handle, KeyGoes::AsRuled)
        .expect("the last hold");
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
    tables.forget_told(0);
    assert_gone_index(&tables, "face 0 forgotten");
    assert_eq!(
        tables.slots_of(DeclaredTable::Subscribers).len(),
        0,
        "the last face forgotten lets go of the slot its debt kept"
    );
    assert_eq!(owed_to(&tables, 0), None, "nothing is owed past it");
    // The next rows to take the slots are told to no face, though the ones before them were.
    let next = ["demo/g/n", "demo/g/m"].map(|key| subscribe(&mut tables, key));
    assert!(
        next.iter()
            .any(|next| next.handle.place() == stays.handle.place()),
        "CONTROL: the slot let go of is taken again"
    );
    for next in &next {
        let _ = tables.undeclare_subscriber(next.handle);
    }
    assert_eq!(
        tables.slots_of(DeclaredTable::Subscribers).len(),
        0,
        "a row told to no face keeps no slot"
    );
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
    assert!(set.has(ToldTable::Filters, last_filter) && set.has(ToldTable::Keyexprs, last_key));
    assert!(!set.has(ToldTable::Entities, last_entity) && !set.has(ToldTable::Filters, 1));
}

/// A row that takes the slot of one that went is told to no face, whatever its slot's last row
/// was told. The CONTROL is the first row told. Turned red by a row made with the told set of the
/// one before it.
#[cfg(feature = "declare-subscriber")]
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

/// Tables that keep nothing of what the faces were told owe nothing and hold no debt. The
/// CONTROL is the row declared. Turned red by a state of no bytes that answers a face owed.
#[test]
fn tables_that_keep_nothing_owe_nothing() {
    let mut tables = of_build::<NotKept>();
    let declared = tables
        .declare_subscriber("demo/none", Locality::Any, KeyForm::default(), 0)
        .expect("CONTROL");
    assert_eq!(owed_to(&tables, 0), None);
    tables
        .undeclare_subscriber(declared.handle)
        .expect("declared");
    let row = DeclaredRow::of(declared.handle);
    assert!(tables.owed_retraction(row).is_none());
    assert_eq!(
        tables.slots_of(DeclaredTable::Subscribers).len(),
        0,
        "its slot is free"
    );
    assert_eq!(core::mem::size_of::<Untold>(), 0);
}

/// What a row keeps of its telling is its going's four bytes and a bit a face, in single bytes: laid in
/// the bytes the fields of a key expression's row leave, it widens that row by nothing where they hold
/// it, and by one word in a build whose row also keeps whether the shared dictionary names its key and
/// whose faces take a third byte. It widens an entity's by the one word its other fields fill to the
/// byte. The CONTROL is that it keeps something. Turned red by a set kept in wider words, or by a field
/// that takes the bytes left.
#[test]
fn a_told_set_lies_in_the_bytes_its_row_leaves() {
    use core::mem::{align_of, size_of};
    type Key = <crate::bounded::Region as Storage>::Key;
    type KeyRow = crate::session_tables::KeyDeclarationRow<Key>;
    let told = size_of::<RowTold>();
    assert!(told > 4, "CONTROL");
    assert_eq!(told, 4 + ROW_FACES.div_ceil(8));
    // A build of a thousand faces keeps their bits in words of its rows' own.
    if ROW_FACES > 24 {
        return;
    }
    let word = align_of::<usize>();
    let in_dictionary = usize::from(cfg!(feature = "shared-key-ids"));
    let apart = size_of::<Key>() + size_of::<KeyexprStage>() + in_dictionary;
    if word == 8 {
        let left = apart.next_multiple_of(word) - apart;
        assert!(left + in_dictionary >= told, "{left} bytes left of {told}");
        let wider = if told > left { word } else { 0 };
        assert_eq!(
            size_of::<KeyRow>(),
            apart.next_multiple_of(word) + wider,
            "{told}"
        );
    }
    let entity = size_of::<SubscriberRow<Key, usize>>();
    let fields = size_of::<crate::session_tables::EntityKey<Key>>()
        + size_of::<EntityId>()
        + size_of::<crate::session_tables::RowFacts>()
        + size_of::<crate::session_tables::KeyLoan>()
        + size_of::<RowLinks>()
        + size_of::<usize>();
    assert!(entity <= fields.next_multiple_of(word) + 8);
}

/// The marks of a row's told set part: its going counts beside the faces, the close's keep beside the
/// going, and each face's bit beside the next, the last place's too. The CONTROL is the row that
/// stands told to no face. Turned red by a going written over a face's byte, by a place that marks
/// another's bit, or by the going's count taking the close's bit.
#[test]
fn a_rows_going_and_its_faces_are_kept_apart() {
    let row = RowTold::default();
    assert!(row.none() && row.went() == 0, "CONTROL");
    let last = ROW_FACES - 1;
    row.mark(0, true);
    row.mark(last, true);
    assert!(row.has(0) && row.has(last) && !row.has(1));
    row.goes(RowTold::WENT);
    assert_eq!(row.went(), RowTold::WENT);
    assert!(row.has(0) && row.has(last) && !row.has(1));
    #[cfg(feature = "carries-zenoh-session-rules")]
    {
        assert!(!row.kept_closed());
        row.keep_closed(true);
        assert!(row.kept_closed() && row.went() == RowTold::WENT);
        row.goes(0);
        assert!(row.kept_closed() && row.went() == 0);
        row.keep_closed(false);
        assert!(!row.kept_closed());
    }
    row.goes(0);
    row.mark(0, false);
    assert!(!row.none(), "the last place holds it still");
    row.mark(last, false);
    assert!(row.none());
    row.mark(ROW_FACES.next_multiple_of(8), true);
    assert!(row.none(), "a place past the last marks nothing");
}

/// What a face is told of each thing it is owed is read off/// A session of many faces with its groups beside them keeps a place in every row's told set for the
/// dial's face, each other face and each group: the last group's place is marked and read, and no place
/// past the set's bytes is. The CONTROL is that the build holds a group. Turned red by a count that
/// leaves the groups, or the dial's place, out.
#[test]
#[cfg(all(wz_many_faces, feature = "told-group-faces"))]
fn a_told_set_has_a_place_for_every_face_and_group() {
    const { assert!(caps::MAX_TASKS > 0, "CONTROL") };
    let places = 1 + caps::MAX_FACES + caps::MAX_TASKS;
    assert_eq!(ROW_FACES, places);
    let row = RowTold::default();
    row.mark(places - 1, true);
    assert!(row.has(places - 1) && !row.has(places - 2));
}

/// A session of its dial alone keeps the places one word names in every row's told set, whether or not
/// what its peer writes lies in pools: a row of it grows by no place of a face it never holds. Turned
/// red by a count read off the pools.
#[test]
#[cfg(not(wz_many_faces))]
fn a_told_set_of_one_face_keeps_no_place_of_another() {
    assert_eq!(ROW_FACES, 16);
}

/// What a write of a row's faces leaves says whether a face is still told it, and, where none is,
/// whether the row owed a retraction, which alone lets its slot go. Turned red by a row that stands
/// taken for one whose retraction is paid, or the reverse.
#[test]
#[cfg(feature = "told-rows")]
fn what_a_write_leaves_tells_a_row_that_stands_from_one_that_went() {
    let row = RowTold::default();
    assert_eq!(row.left(), Left::Untold);
    row.mark(0, true);
    assert_eq!(row.left(), Left::Told);
    row.goes(1);
    assert_eq!(row.left(), Left::Told);
    row.mark(0, false);
    assert_eq!(row.left(), Left::Paid);
    row.goes(0);
    assert_eq!(row.left(), Left::Untold);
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
    let interest = tables
        .write_filter(filter.interest.expect("an Interest"))
        .and_then(|row| tables.filter_interest(row))
        .expect("the filter holds its Interest")
        .id;
    let pay = |tables: &mut Tables, said: Said<'_>| {
        assert_eq!(said_to(tables, 0), Some(said));
        let owed = owed_to(tables, 0).expect("owed");
        tables.settle_owed(0, owed);
    };
    pay(&mut tables, Said::Keyexpr(key.id, "demo/told"));
    pay(&mut tables, Said::Interest(interest, "demo/told/b"));
    pay(
        &mut tables,
        Said::Entity(DeclaredKind::Subscriber, sub.id, Some("demo/told/a"), false),
    );
    assert_eq!(owed_to(&tables, 0), None, "CONTROL: told everything");
    retract(&mut tables, &sub);
    pay(
        &mut tables,
        Said::EntityGone(DeclaredKind::Subscriber, sub.id),
    );
    let gone = tables
        .undeclare_filter_alone(filter.handle)
        .expect("a filter");
    assert_eq!(gone.interest_final, Some(interest));
    pay(&mut tables, Said::InterestEnds(interest));
    assert_eq!(owed_to(&tables, 0), None);
}

/// What a destination other than a face is told of a declaration (a group, an Interest's answer)
/// is read off the row by the reader the walk of what a face is owed reads it by: for each row the
/// walk hands, `declared_as` answers what the walk handed with it; an entity of the session's own
/// traffic, which the walk passes over, and a row that went answer nothing. A face told a row as it
/// is made (`say_owed`) is told what the walk hands of it, and nothing of a row the walk passes
/// over, a filter that asks the groups alone among them. The CONTROL is the walk itself. Turned red
/// by a row told in place that the walk passes over (`SessionTables::told_links`), by `declared_as` reading a row otherwise than `next_declared` reads it, or
/// answering an entity told to no peer.
#[test]
#[cfg(feature = "declare-subscriber")]
fn a_declaration_is_read_alike_by_the_walk_and_off_its_row() {
    use crate::session_tables::own_key::{Asking, FilterAsk};

    let mut tables = faces_up();
    let key = declare_key(&mut tables, "demo/read");
    let sub = subscribe(&mut tables, "demo/read/a");
    let filter = declare_filter(&mut tables, "demo/read/b");
    let own = tables
        .declare_subscriber(
            "demo/read/own",
            Locality::SessionLocal,
            KeyForm::default(),
            0,
        )
        .expect("a row");
    let quiet = tables
        .put_filter(
            "demo/read/quiet",
            KeyForm::default(),
            &FilterAsk::new(Plane::Subscribers, 0, Asking::Never),
            RowLinks::ANY,
        )
        .map(Declared::entity)
        .expect("a filter that asks the groups alone")
        .row;
    {
        let mut from = 0;
        let mut walked = std::vec::Vec::new();
        let mut said = None;
        while let Some(row) = tables.next_declared::<Said<'_>>(
            &mut from,
            ToldPasses::EVERY,
            reach,
            Telling::AsMade,
            |_, _| true,
            &mut said,
        ) {
            walked.push((row, said));
            assert!(walked.len() < 64, "a walk that does not end");
        }
        let rows: std::vec::Vec<DeclaredRow> = walked.iter().map(|(row, _)| *row).collect();
        assert_eq!(
            rows,
            [
                DeclaredRow::of(key.handle),
                DeclaredRow::of(filter.handle),
                sub_row(&sub)
            ],
            "CONTROL: the walk passes over the entity of the session's own traffic and the filter \
             that asks no peer"
        );
        assert!(
            matches!(
                tables.declared_as::<Said<'_>>(quiet, Telling::AsMade),
                Some(Said::Groups(..))
            ),
            "CONTROL: the groups are asked by it"
        );
        for row in rows.iter().copied().chain([sub_row(&own), quiet]) {
            let handed = walked.iter().find(|(walked, _)| *walked == row);
            assert_eq!(
                said_on(&tables, 0, Owed::Declared(row), FACE),
                handed.and_then(|(_, said)| *said),
                "{row:?} told as it is made and by the walk"
            );
        }
        for (row, said) in &walked {
            assert!(said.is_some(), "CONTROL: {row:?} tells a face something");
            assert_eq!(
                &tables.declared_as::<Said<'_>>(*row, Telling::AsMade),
                said,
                "{row:?}"
            );
        }
    }
    assert_eq!(
        tables.declared_as::<Said<'_>>(sub_row(&own), Telling::AsMade),
        None,
        "an entity told to no peer"
    );
    retract(&mut tables, &sub);
    assert_eq!(
        tables.declared_as::<Said<'_>>(sub_row(&sub), Telling::AsMade),
        None,
        "a row that went"
    );
}

/// The key expression a face is to hold before an entity is the one the entity's key is named by
/// as it is told: as made, the one its declaration named; told again, the declaration of its own
/// key where its row holds one. A key named whole, a key expression's own row and a row that went
/// name none. The CONTROL is the entity named by the key expression it was made on, either way.
/// Turned red by `key_told_by` reading the declaration as made where the entity is told again, or
/// naming one for a key that goes whole.
#[test]
fn an_entity_is_told_after_the_key_expression_it_is_named_by() {
    let mut tables = faces_up();
    let key = declare_key(&mut tables, "demo/named");
    let key_row = DeclaredRow::of(key.handle);
    let on_key = KeyForm {
        prefix: Some(key.handle),
        ..KeyForm::default()
    };
    let on_key = tables
        .declare_subscriber("demo/named/a", Locality::Any, on_key, 0)
        .expect("a row");
    for telling in [Telling::AsMade, Telling::Again] {
        assert_eq!(
            tables.key_told_by(sub_row(&on_key), telling),
            Some(key_row),
            "CONTROL"
        );
    }
    let own = declare_key(&mut tables, "demo/own");
    let owning = KeyForm::default().owning(Some(crate::session_tables::OwnDeclaration::held(
        own.handle,
    )));
    let owning = tables
        .declare_subscriber("demo/own", Locality::Any, owning, 0)
        .expect("a row");
    assert_eq!(
        tables.key_told_by(sub_row(&owning), Telling::AsMade),
        None,
        "made naming its key whole"
    );
    assert_eq!(
        tables.key_told_by(sub_row(&owning), Telling::Again),
        Some(DeclaredRow::of(own.handle)),
        "told again by its own"
    );
    let whole = subscribe(&mut tables, "demo/whole");
    assert_eq!(tables.key_told_by(sub_row(&whole), Telling::Again), None);
    assert_eq!(
        tables.key_told_by(key_row, Telling::Again),
        None,
        "a key expression's row"
    );
    let _ = retract(&mut tables, &on_key);
    assert_eq!(
        tables.key_told_by(sub_row(&on_key), Telling::AsMade),
        None,
        "a row that went"
    );
}

/// A walk writes what it tells a face into the place its writer holds for it, and a step that
/// tells nothing leaves nothing there: what an earlier step wrote is not read as this one's. Each
/// step of what a face is owed and of the rows that stand hands the row and writes what it tells;
/// past the last, the place is emptied. The CONTROL is the first step, which overwrites what the
/// writer put there before. Turned red by a step that leaves the writer's place as it was
/// (`next_owed`, `next_declared`), or that writes another row's change than the one it hands.
#[test]
#[cfg(feature = "declare-subscriber")]
fn a_walk_writes_what_it_tells_into_the_writers_place() {
    let mut tables = faces_up();
    let key = declare_key(&mut tables, "demo/slot");
    let sub = subscribe(&mut tables, "demo/slot/a");
    let stale = Said::Keyexpr(7, "demo/stale");
    let mut said = Some(stale);
    assert_eq!(
        tables.next_owed(0, FACE, Telling::AsMade, &mut 0, &mut said),
        Some(Owed::Declared(DeclaredRow::of(key.handle)))
    );
    assert_eq!(said, Some(Said::Keyexpr(key.id, "demo/slot")), "CONTROL");
    tables.settle_owed(0, Owed::Declared(DeclaredRow::of(key.handle)));
    let mut said = Some(stale);
    assert_eq!(
        tables.next_owed(0, FACE, Telling::AsMade, &mut 0, &mut said),
        Some(Owed::Declared(sub_row(&sub)))
    );
    assert_eq!(
        said,
        Some(Said::Entity(
            DeclaredKind::Subscriber,
            sub.id,
            Some("demo/slot/a"),
            false
        ))
    );
    tables.settle_owed(0, Owed::Declared(sub_row(&sub)));
    let mut said = Some(stale);
    assert_eq!(
        tables.next_owed(0, FACE, Telling::AsMade, &mut 0, &mut said),
        None
    );
    assert_eq!(said, None, "a face owed nothing is told nothing");
    retract(&mut tables, &sub);
    let mut said = Some(stale);
    assert_eq!(
        tables.next_owed(0, FACE, Telling::AsMade, &mut 0, &mut said),
        Some(Owed::Retraction(sub_row(&sub)))
    );
    assert_eq!(
        said,
        Some(Said::EntityGone(DeclaredKind::Subscriber, sub.id))
    );
    let mut from = 0;
    let mut said = Some(stale);
    assert_eq!(
        tables.next_declared(
            &mut from,
            ToldPasses::EVERY,
            reach,
            Telling::AsMade,
            |_, _| true,
            &mut said
        ),
        Some(DeclaredRow::of(key.handle))
    );
    assert_eq!(said, Some(Said::Keyexpr(key.id, "demo/slot")));
    assert_eq!(
        tables.next_declared::<Said<'_>>(
            &mut from,
            ToldPasses::EVERY,
            reach,
            Telling::AsMade,
            |_, _| true,
            &mut said
        ),
        None,
        "the entity went"
    );
    assert_eq!(said, None, "past the last row nothing is told");
}

/// A declaration held as told to some faces is owed to none of them until it is told again, and
/// then to every face: what a liveliness subscriber's Interest asked after its declaration marks.
/// The CONTROL is the face not in the set, owed it at once. Turned red by `tell_faces` leaving a
/// face of the set owed, or `untell` leaving one told.
#[cfg(feature = "declare-subscriber")]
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
    tables.untell(row);
    owe(&mut tables, row);
    assert!(tables.owes_face(0));
    assert!(owed_to(&tables, 0).is_some());
}

/// What a face's peer holds is read whole, by the row it was told: the retraction it is owed still,
/// and each row that stands. The CONTROLS are the row declared since, which no peer holds yet, and
/// the face that was told nothing. Turned red by `each_told_to` reading the rows of every face, by
/// one that hands a row the face was not told, or by one that passes over the rows that went.
#[cfg(feature = "declare-subscriber")]
#[test]
fn what_a_peer_holds_is_read_with_what_it_is_owed_still() {
    let mut tables = faces_up();
    let key = declare_key(&mut tables, "demo/held");
    let stands = subscribe(&mut tables, "demo/held/a");
    let goes = subscribe(&mut tables, "demo/held/b");
    let filter = declare_filter(&mut tables, "demo/held/c");
    let asked = tables
        .write_filter(filter.interest.expect("an Interest"))
        .and_then(|row| tables.filter_interest(row))
        .expect("the filter holds its Interest")
        .id;
    tell_all(&mut tables, 0);
    retract(&mut tables, &goes);
    subscribe(&mut tables, "demo/held/d");
    let held = |tables: &Tables, at: usize| {
        let mut rows = std::vec::Vec::new();
        tables.each_told_to::<Said<'_>>(at, &mut |row, said| {
            rows.push((row, std::format!("{said:?}")));
        });
        rows
    };
    let said = |said: Said<'_>| std::format!("{said:?}");
    assert_eq!(
        held(&tables, 0),
        [
            (
                sub_row(&goes),
                said(Said::EntityGone(DeclaredKind::Subscriber, goes.id))
            ),
            (
                DeclaredRow::of(key.handle),
                said(Said::Keyexpr(key.id, "demo/held"))
            ),
            (
                DeclaredRow::of(filter.handle),
                said(Said::Interest(asked, "demo/held/c"))
            ),
            (
                sub_row(&stands),
                said(Said::Entity(
                    DeclaredKind::Subscriber,
                    stands.id,
                    Some("demo/held/a"),
                    false
                ))
            ),
        ]
    );
    assert_eq!(held(&tables, 1), [], "CONTROL: a face told nothing");
}

/// An operation's rows are kept in the order it declares them, as many as it has places for and one
/// past them refused, which its caller then marks owed; once taken, the declaration it fails whole
/// stays. CONTROL: no row before the first. Turned red by a row that takes the place of an earlier
/// one, or one past the last kept (`MadeRows::push`), or by `MadeRows::take_rows` leaving one.
#[test]
fn an_operations_rows_are_kept_in_order_until_there_is_no_place_for_one() {
    let row = |bits| DeclaredRow {
        table: DeclaredTable::Subscribers,
        row: core::num::NonZeroU32::new(bits).expect("a row"),
    };
    let made_of = |bits| match bits {
        2 => Owed::Retraction(row(bits)),
        _ => Owed::Declared(row(bits)),
    };
    let mut made = MadeRows::<3>::NONE;
    assert!(made.is_empty(), "CONTROL");
    assert!((1..=3).all(|bits| made.push(made_of(bits))));
    assert!(!made.push(made_of(4)), "no place is left");
    assert_eq!(
        [0, 1, 2, 3].map(|at| made.row(at)),
        [Some(made_of(1)), Some(made_of(2)), Some(made_of(3)), None]
    );
    made.whole = Some(made_of(3));
    made.take_rows();
    assert!(made.is_empty());
    assert_eq!(made.whole, Some(made_of(3)));
}

/// The faces marked owed are stepped through lowest first: a change of the declarations marks
/// the faces it was not taken by and no other, a face found owed nothing is passed over, and a face marked alone is found again.
/// Tables that keep nothing of it mark none. CONTROL: the mark of every face names face 0 first.
/// Turned red by a step that reads past a face it should name (`ToldRows::next_owing`), by a mark
/// of one face that marks nothing (`ToldRows::owe`), or by a row one link did not take marked owed
/// to the rest (`ToldRows::owe_faces`).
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
    owe(&mut tables, row);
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
    let mut one = FaceBits::<1>::NONE;
    one.set(2);
    tables.owe(Owed::Declared(row), &one);
    assert_eq!(tables.next_owing_face(0), Some(2), "one face's miss");
    assert_eq!(tables.next_owing_face(3), None, "is owed to it alone");
    owe(&mut tables, row);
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
    let mut untold = of_build::<NotKept>();
    let row = DeclaredRow::of(
        untold
            .declare_subscriber("demo/faces", Locality::Any, KeyForm::default(), 0)
            .expect("a row")
            .handle,
    );
    owe(&mut untold, row);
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
#[cfg(feature = "declare-subscriber")]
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
    let place =
        |row: &Declared<kind::Subscriber>| OfFaces::told_place(sub_row(row)).expect("a told row");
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

/// A retraction marked owed while no face may be owed anything lets go of the span of the rows
/// marked: a write of it walks no row after it. The CONTROL is the span of the declaration before it,
/// kept while a face may be owed. Turned red by `owe_faces` joining the faces of the retraction
/// without letting go of the span (`end_quiet`).
#[cfg(feature = "declare-subscriber")]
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
    let told = tables.told_to(sub_row(&sub));
    tables.owe(gone, &told);
    assert!(tables.told.owed.is_empty(), "no row is owed");
    assert_eq!(tell_all(&mut tables, 0), [gone]);
}

/// What the tables keep over every row they tell is the sets of the rows and of the faces alone: each
/// row's own told set lies in the row, so no bound of a table adds a byte between the state's heads.
/// The CONTROL is the rows', which do keep one each. Turned red by a column of the rows kept in
/// `ToldRows`.
#[test]
fn the_state_of_the_rows_told_keeps_no_byte_a_row() {
    use core::mem::size_of;
    const FACE_WORDS: usize = 3;
    // The rows told and gone, the faces owing and up, the span of the rows marked, and two counts.
    let most = 2 * size_of::<RowPlaces>()
        + 2 * size_of::<FaceBits<FACE_WORDS>>()
        + size_of::<Range<usize>>()
        + 2 * size_of::<u64>();
    assert!(size_of::<ToldRows<FACE_WORDS>>() <= most);
    assert!(size_of::<RowTold>() > 4, "CONTROL");
}

/// A state whose sets lie apart from it reads and writes them where they were laid out, and holds
/// none of their words itself: a row told and one that went are named there and taken out again.
/// The CONTROL is a state whose sets were laid out nowhere, which names no row. Turned red by a state
/// that keeps a set of its own beside the handle, or by a write of one set in the other.
#[test]
fn sets_laid_out_apart_name_the_rows_where_they_lie() {
    use core::mem::size_of;
    type Apart = ToldRows<1, RowSetsApart>;
    let place = SUBSCRIBER_ROWS - 1;
    let mut unlaid = Apart::default();
    unlaid.name(ToldTable::Entities, place, true);
    assert!(unlaid.named().is_empty(), "CONTROL: no sets, no row named");

    let mut sets = std::boxed::Box::new(RowSets::NONE);
    let mut told = Apart {
        rows: RowSetsApart(Some(NonNull::from(&mut *sets))),
        ..Apart::default()
    };
    let row = RowTold::default();
    told.name(ToldTable::Entities, place, true);
    told.went(ToldTable::Filters, 0, &row);
    let named: std::vec::Vec<_> = told.named().places().collect();
    assert_eq!(named, [(ToldTable::Entities, place)]);
    let gone: std::vec::Vec<_> = told.gone().places().collect();
    assert_eq!(gone, [(ToldTable::Filters, 0)]);
    assert!(told.retracts());
    told.name(ToldTable::Entities, place, false);
    assert!(told.paid(ToldTable::Filters, 0, &row));
    assert!(told.named().is_empty() && !told.retracts());
    assert!(
        size_of::<Apart>() < size_of::<RowSets>(),
        "the state holds a handle of the sets"
    );
}

/// The id a key expression's retraction names is the one its slot's head keeps past the row's going:
/// the retraction owed names it once the row left every lookup, and a slot not made owes none. The
/// CONTROL is the declaration's own id, and the next one's, which differs. Turned red by a head that
/// is written over as its row goes.
#[test]
fn a_key_retraction_names_the_id_its_slots_head_keeps() {
    let mut tables = faces_up();
    let first = tables.declare_keyexpr("demo/first").expect("a row");
    let second = tables.declare_keyexpr("demo/second").expect("a row");
    assert_ne!(first.id, second.id, "CONTROL");
    let row = DeclaredRow::of(second.handle);
    tables.tell_faces(row, {
        let mut faces = FaceBits::<1>::NONE;
        faces.set(0);
        faces
    });
    assert_eq!(tables.retract_keyexpr(second.handle), Some(second.id));
    assert!(tables.keyexpr(second.handle).is_none(), "the row went");
    let gone = tables.owed_retraction(row).expect("its retraction is owed");
    assert_eq!(gone.id, EntityId::from(second.id));
    assert_eq!(gone.table, DeclaredTable::Keyexprs);
    let past = ToldTable::Keyexprs.place_words() * 64;
    assert!(
        tables.gone_at(ToldTable::Keyexprs, past).is_none(),
        "no slot"
    );
}

/// Tables that owe no retraction answer none, and so do they again once the one owed was taken:
/// the set of rows gone is read empty, and a retraction owed to one face is not another's. The
/// CONTROL is the retraction owed to the face told its declaration. Turned red by `first_retraction`
/// answering from a set it reads empty when it is not (`RowPlaces::is_empty`), or by a
/// retraction left in the set once taken.
#[cfg(feature = "declare-subscriber")]
#[test]
fn no_retraction_is_owed_by_tables_whose_rows_gone_were_all_taken() {
    let mut tables = faces_up();
    assert!(tables.told.gone().is_empty());
    assert_eq!(owed_to(&tables, 0), None);
    let sub = subscribe(&mut tables, "demo/gone/a");
    tell_all(&mut tables, 0);
    let gone = retract(&mut tables, &sub);
    assert!(!tables.told.gone().is_empty());
    assert_eq!(owed_to(&tables, 0), Some(gone), "CONTROL");
    assert_eq!(owed_to(&tables, 1), None, "face 1 was never told it");
    assert_eq!(tell_all(&mut tables, 0), [gone]);
    assert!(tables.told.gone().is_empty(), "the retraction was taken");
    assert_eq!(owed_to(&tables, 0), None);
}

/// Each write of a row's told set names the row among those told while a face holds it, and no longer:
/// a face told, one of two untold, the last untold, and a set handed over, empty or not. The CONTROL
/// is the first tell. Turned red by a write that names the row by the set as it was before it.
#[test]
fn a_told_sets_write_names_its_row_while_a_face_holds_it() {
    let mut tables = faces_up();
    let sub = subscribe(&mut tables, "demo/held");
    let row = DeclaredRow::of(sub.handle);
    let place = sub.handle.place();
    let named = |tables: &Tables| {
        let mut places = tables.told.named().places();
        places.any(|at| at == (ToldTable::Entities, place))
    };
    let faces = |of: &[usize]| {
        let mut faces = FaceBits::<1>::NONE;
        for at in of {
            faces.set(*at);
        }
        faces
    };
    assert!(!named(&tables));
    tables.settle_owed(0, Owed::Declared(row));
    assert!(named(&tables) && tables.is_told(row, 0), "CONTROL");
    tables.settle_owed(1, Owed::Declared(row));
    tables.forget_told(0);
    assert!(named(&tables), "face 1 holds it still");
    assert!(!tables.is_told(row, 0) && tables.is_told(row, 1));
    tables.forget_told(1);
    assert!(!named(&tables), "no face holds it");
    tables.tell_faces(row, FaceBits::NONE);
    assert!(!named(&tables));
    tables.tell_faces(row, faces(&[2, 3]));
    assert!(named(&tables));
    assert_eq!(tables.told_to(row), faces(&[2, 3]));
    tables.untell(row);
    assert!(!named(&tables) && tables.told_to(row).is_empty());
}

/// The slot of a row that owes its retraction is taken by no other until the retraction was taken,
/// so what the retraction says is read off that row whatever is declared after it; a stale handle of
/// the slot tells nothing. The CONTROL is the slot taken again once it was. Turned red by a row that
/// leaves its slot with its retraction owed, or by a told set reached by a place alone.
#[cfg(feature = "declare-subscriber")]
#[test]
fn a_slot_whose_row_owes_its_retraction_is_taken_by_no_other() {
    let mut tables = faces_up();
    let sub = subscribe(&mut tables, "demo/slot/first");
    tell_all(&mut tables, 0);
    let owed = retract(&mut tables, &sub);
    let next = subscribe(&mut tables, "demo/slot/next");
    assert_ne!(next.handle.place(), sub.handle.place());
    let gone = tables.owed_retraction(sub_row(&sub)).expect("owed still");
    assert_eq!((gone.id, gone.key), (sub.id, Some("demo/slot/first")));
    tables.settle_owed(0, owed);
    let again = subscribe(&mut tables, "demo/slot/again");
    assert_eq!(again.handle.place(), sub.handle.place(), "CONTROL");
    tables.tell_faces(sub_row(&sub), {
        let mut faces = FaceBits::<1>::NONE;
        faces.set(1);
        faces
    });
    assert!(tables.told_to(sub_row(&again)).is_empty(), "a stale handle");
    assert!(tables.told_to(sub_row(&sub)).is_empty());
}

/// The retraction owed names the declaration its row's announcement named, though that declaration
/// went with the row, its last holder, and the rest of the key; it names the whole key where the row
/// named none, and nothing where it is retracted by its id alone. The CONTROL is the key's own
/// retraction, owed after the entity's. Turned red by names read off the declaration as it stands
/// now, or by a rest that is not counted.
#[cfg(feature = "declare-subscriber")]
#[test]
fn a_retraction_owed_names_its_key_as_the_row_that_went_did() {
    use crate::session_tables::{OwnDeclaration, Retraction};
    let mut tables = faces_up();
    let own = declare_key(&mut tables, "demo/named");
    let declare = |tables: &mut Tables, key: &str, form: KeyForm| {
        let declared = tables
            .declare_subscriber(key, Locality::Any, form, 0)
            .expect("a row");
        owe(tables, sub_row(&declared));
        declared
    };
    let named = declare(
        &mut tables,
        "demo/named/**",
        KeyForm {
            prefix: None,
            own: Some(OwnDeclaration::held(own.handle)),
            retraction: Retraction::Own,
        },
    );
    let whole = declare(
        &mut tables,
        "demo/whole",
        KeyForm {
            retraction: Retraction::AsAnnounced,
            ..KeyForm::default()
        },
    );
    let by_id = declare(&mut tables, "demo/id", KeyForm::default());
    tell_all(&mut tables, 0);
    assert_eq!(
        tables.undeclare_keyexpr(own.handle),
        None,
        "held by the row"
    );
    let owed = [&named, &whole, &by_id].map(|sub| retract(&mut tables, sub));
    let names = |tables: &Tables, sub: &Declared<kind::Subscriber>| {
        let gone = tables.owed_retraction(sub_row(sub)).expect("owed");
        gone.names()
            .map(|(id, rest)| (id, std::string::String::from(rest)))
    };
    assert_eq!(names(&tables, &named), Some((own.id, "/**".into())));
    assert_eq!(names(&tables, &whole), Some((0, "demo/whole".into())));
    assert_eq!(names(&tables, &by_id), None);
    assert!(tables.keyexpr(own.handle).is_none(), "it went with the row");
    let key = Owed::Retraction(DeclaredRow::of(own.handle));
    assert_eq!(
        tell_all(&mut tables, 0),
        [owed[0], key, owed[1], owed[2]],
        "CONTROL"
    );
}

/// A row that went keeps the form its key was announced in though its retraction names none, for the
/// peers told every end by its key: the declaration that went with the row, and the rest of the key.
/// The CONTROL is that its retraction names no key. Turned red by a form kept only where the
/// retraction names it.
#[cfg(feature = "declare-subscriber")]
#[test]
fn a_row_retracted_by_its_id_keeps_the_form_it_was_announced_in() {
    let mut tables = faces_up();
    let own = declare_key(&mut tables, "demo/form");
    let sub = tables
        .declare_subscriber(
            "demo/form/tail",
            Locality::Any,
            KeyForm {
                prefix: Some(own.handle),
                ..KeyForm::default()
            },
            0,
        )
        .expect("a row");
    owe(&mut tables, sub_row(&sub));
    tell_all(&mut tables, 0);
    assert_eq!(
        tables.undeclare_keyexpr(own.handle),
        None,
        "the row's still"
    );
    let _ = retract(&mut tables, &sub);
    let gone = tables.owed_retraction(sub_row(&sub)).expect("owed");
    assert_eq!(gone.names(), None, "CONTROL");
    assert_eq!(gone.wire, Some((own.id, "/tail")));
}

/// An undeclaration waits for no peer: a row its retraction alone holds in its slot is held by nothing
/// `holds_row` answers of, of each table told. The CONTROL is the row that stands. Turned red by a
/// `holds_row` read off the slot alone, which waits until the peer took the retraction.
#[cfg(feature = "declare-subscriber")]
#[test]
fn a_row_held_for_its_retraction_alone_is_waited_for_by_no_undeclaration() {
    let mut tables = faces_up();
    let key = declare_key(&mut tables, "demo/wait/k");
    let sub = subscribe(&mut tables, "demo/wait/s");
    let filter = declare_filter(&mut tables, "demo/wait/f");
    tell_all(&mut tables, 0);
    let rows = [
        DeclaredRow::of(key.handle),
        sub_row(&sub),
        DeclaredRow::of(filter.handle),
    ];
    for row in rows {
        assert!(tables.holds_row(row, None), "CONTROL");
    }
    let _ = tables.let_go_of_keyexpr(key.handle, KeyGoes::WithRow);
    retract(&mut tables, &sub);
    tables
        .undeclare_filter_alone(filter.handle)
        .expect("a declared filter");
    for row in rows {
        assert_eq!(tables.slots_of(row.table).len(), 1, "its slot is held");
        assert!(!tables.holds_row(row, None), "{:?}", row.table);
    }
    assert_eq!(tell_all(&mut tables, 0).len(), 3);
}

/// A row whose retraction is owed already keeps that one/// A row whose retraction is owed already goes no second time, and keeps the retraction and its slot;
/// a row told to no face owes none, its slot held by none. The CONTROL is the retraction owed under
/// the row's own id. Turned red by an undeclaration that finds a row that went, or by `owe_if_told`
/// holding the slot of a row told to no face.
#[cfg(feature = "declare-subscriber")]
#[test]
fn a_row_that_owes_its_retraction_keeps_it_when_said_to_go_again() {
    let mut tables = faces_up();
    let sub = subscribe(&mut tables, "demo/twice");
    tell_all(&mut tables, 0);
    let owed = retract(&mut tables, &sub);
    let row = sub_row(&sub);
    let id = tables.owed_retraction(row).expect("CONTROL").id;
    assert_eq!(id, sub.id);
    assert!(tables.undeclare_subscriber(sub.handle).is_none());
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
#[cfg(feature = "declare-subscriber")]
#[test]
fn a_write_reads_on_from_the_last_declaration_it_was_handed() {
    let mut tables = faces_up();
    let first = subscribe(&mut tables, "demo/on/a");
    let second = subscribe(&mut tables, "demo/on/b");
    let mut from = 0;
    let next = |tables: &Tables, from: &mut usize| {
        tables.next_owed::<Said<'_>>(0, FACE, Telling::AsMade, from, &mut None)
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

// A standing entity's origin and completeness changed in place, as each face is owed them.
#[cfg(feature = "entity-change")]
mod entity_change;

/// A face is told the entities one kind after another whatever order they were declared in: every
/// subscriber, then every queryable, then every token, as zenoh-pico pushes them to a new peer, and
/// a walk stopped past a kind's last row goes on at the next kind's first, each row handed once.
/// The CONTROL is the slot order the kinds were declared in, which mixes them. Turned red by a step
/// of `next_declared` that reads no `told_pass` (the slot order), by a `told_place` other than
/// the place the walk moves past, or by an `owe_row` span that leaves a later kind's row out.
#[cfg(all(
    feature = "declare-subscriber",
    feature = "declare-queryable",
    feature = "declare-token"
))]
#[test]
fn the_entities_are_told_one_kind_after_another_and_a_stopped_walk_goes_on_at_the_next() {
    let mut tables = faces_up();
    let token = tables
        .declare_token("demo/kinds/t", KeyForm::default())
        .expect("a token");
    let token = DeclaredRow::of(token.handle);
    owe(&mut tables, token);
    let queryable = |tables: &mut Tables, key: &str| {
        let declared = tables
            .declare_queryable(key, Locality::Any, false, KeyForm::default(), 0)
            .expect("a queryable");
        let row = DeclaredRow::of(declared.handle);
        owe(tables, row);
        row
    };
    let first_queryable = queryable(&mut tables, "demo/kinds/q1");
    let first_sub = sub_row(&subscribe(&mut tables, "demo/kinds/s1"));
    let second_queryable = queryable(&mut tables, "demo/kinds/q2");
    let second_sub = sub_row(&subscribe(&mut tables, "demo/kinds/s2"));
    let declared = [
        token,
        first_queryable,
        first_sub,
        second_queryable,
        second_sub,
    ];
    let slots = declared.map(|row| RawHandle::from_bits(row.row).expect("a handle").place());
    assert!(
        slots.windows(2).all(|pair| pair[0] < pair[1]),
        "CONTROL: the kinds lie mixed in the slots, in the order declared: {slots:?}"
    );
    let told = [
        first_sub,
        second_sub,
        first_queryable,
        second_queryable,
        token,
    ];
    let mut from = 0;
    let mut walked = std::vec::Vec::new();
    while let Some(row) = tables.next_declared::<Said<'_>>(
        &mut from,
        ToldPasses::EVERY,
        reach,
        Telling::AsMade,
        |_, _| true,
        &mut None,
    ) {
        assert_eq!(OfFaces::told_place(row), Some(from - 1), "{row:?}");
        walked.push(row);
        assert!(walked.len() < 64, "a walk that does not end");
    }
    assert_eq!(walked, told, "subscribers, then queryables, then the token");
    for (stopped_past, next) in [(second_sub, first_queryable), (second_queryable, token)] {
        let mut from = OfFaces::told_place(stopped_past).expect("a place") + 1;
        assert_eq!(
            tables.next_declared::<Said<'_>>(
                &mut from,
                ToldPasses::EVERY,
                reach,
                Telling::AsMade,
                |_, _| true,
                &mut None
            ),
            Some(next),
            "a walk stopped past {stopped_past:?} goes on at {next:?}"
        );
    }
    assert_eq!(
        tell_all(&mut tables, 0),
        told.map(Owed::Declared),
        "a face that came up is owed them in the same order"
    );
}

/// A walk of some of the tables hands the rows of those alone, in the order of the whole walk, and
/// reads no row in the pass of any other: over the one table of entities it takes the steps of the
/// kinds it is to read. One that stopped goes on from its place, and one of no table ends at once.
/// The CONTROL is the walk of every table. Turned red by a walk that reads a table it was not to
/// and passes its rows over (`ToldPasses::reads` answering every pass), or by a
/// table read in another's pass (`told_pass`).
#[cfg(all(
    feature = "declare-subscriber",
    feature = "declare-queryable",
    feature = "declare-token"
))]
#[test]
fn a_walk_of_some_tables_reads_no_row_of_another() {
    use DeclaredTable::{Interests, Keyexprs, Queryables, Subscribers, Tokens};

    let mut tables = faces_up();
    let key = DeclaredRow::of(declare_key(&mut tables, "demo/some").handle);
    let sub = sub_row(&subscribe(&mut tables, "demo/some/s"));
    let queryable = tables
        .declare_queryable("demo/some/q", Locality::Any, false, KeyForm::default(), 0)
        .expect("a queryable");
    let queryable = DeclaredRow::of(queryable.handle);
    let token = tables
        .declare_token("demo/some/t", KeyForm::default())
        .expect("a token");
    let token = DeclaredRow::of(token.handle);
    let filter = DeclaredRow::of(declare_filter(&mut tables, "demo/some/f").handle);
    let walked = || crate::session_tables::plans::WALKED.with(core::cell::Cell::get);
    let rows = |read: ToldPasses| {
        let (mut from, before) = (0, walked());
        let mut rows = std::vec::Vec::new();
        while let Some(row) = tables.next_declared::<Said<'_>>(
            &mut from,
            read,
            reach,
            Telling::AsMade,
            |_, _| true,
            &mut None,
        ) {
            assert_eq!(OfFaces::told_place(row), Some(from - 1), "{row:?}");
            rows.push(row);
            assert!(rows.len() < 64, "a walk that does not end");
        }
        (rows, walked() - before)
    };
    let (every, steps) = rows(ToldPasses::EVERY);
    assert_eq!(every, [key, filter, sub, queryable, token], "CONTROL");
    // Three rows and the end of the table, once for each of the four kinds.
    assert_eq!(steps, 16, "CONTROL: every kind's pass reads the table");
    let some = |tables: &[DeclaredTable]| {
        tables
            .iter()
            .fold(ToldPasses::NONE, |read, table| read.with(*table, true))
    };
    for (read, handed, steps) in [
        (some(&[]), std::vec![], 0),
        (some(&[Keyexprs]), std::vec![key], 0),
        (some(&[Interests]), std::vec![filter], 0),
        (some(&[Tokens]), std::vec![token], 4),
        (
            some(&[Queryables, Subscribers]),
            std::vec![sub, queryable],
            8,
        ),
        (some(&[Tokens, Keyexprs]), std::vec![key, token], 4),
    ] {
        assert_eq!(rows(read), (handed, steps), "{read:?}");
    }
    assert_eq!(
        some(&[Tokens]).with(Subscribers, false),
        some(&[Tokens]),
        "a table not to be read is not added"
    );
    assert_eq!(
        ToldPasses::NONE.with(DeclaredTable::MatchingListeners, true),
        ToldPasses::NONE,
        "no row of a matching listener is told"
    );
    let mut past = OfFaces::told_place(sub).expect("a place") + 1;
    assert_eq!(
        tables.next_declared::<Said<'_>>(
            &mut past,
            some(&[Subscribers, Tokens]),
            reach,
            Telling::AsMade,
            |_, _| true,
            &mut None
        ),
        Some(token),
        "a walk goes on past the kind it is not to read"
    );
}

/// A key's declaration held back until a later telling is moved to the wire by the next entity on
/// it, once, whatever `declared-key-announce` says, and by the program's own hold of it where the
/// session tells a key as it is declared alone; its next find reads that it waits. Tables that keep
/// nothing of what a face was told hold none back, so where each is told as it is declared they
/// answer every one as told. Turned red by a move that takes every declaration of an `at-declare`
/// session for told (`SessionTables::holds_local`), or a program's hold that moves one with no entity
/// on it (`SessionTables::tell_held_keyexpr`).
#[test]
fn a_key_held_back_is_moved_by_the_next_that_names_it_under_either_rule() {
    use crate::policy::{DeclaredKeyAnnounce, SessionPolicy};
    let ruled = |announce| {
        let mut policy = SessionPolicy::defaults();
        policy
            .select_declared_key_announce(announce)
            .expect("the test build's domain holds every value");
        policy
    };
    for announce in [
        DeclaredKeyAnnounce::AtDeclare,
        DeclaredKeyAnnounce::AtFirstEntity,
        DeclaredKeyAnnounce::AtFirstMatch,
    ] {
        let mut tables: Tables = of_build();
        tables.rule(&ruled(announce));
        let at_declare = announce == DeclaredKeyAnnounce::AtDeclare;
        let declared = tables.declare_keyexpr("demo/k").expect("a key");
        assert_eq!(declared.told, at_declare, "{announce:?}: as it is made");
        let key = declared.handle;
        tables.untell_keyexprs(&[None, Some(key)]);
        let stage = |tables: &Tables| tables.keyexpr(key).expect("the key's row").stage();
        assert_eq!(stage(&tables), KeyexprStage::Local);
        let again = tables.declare_keyexpr("demo/k").expect("a hold more");
        assert_eq!((again.new, again.told), (false, false), "{announce:?}");
        assert_eq!(
            tables.tell_held_keyexpr(key),
            at_declare.then_some(key),
            "{announce:?}: the program's hold"
        );
        tables.untell_keyexprs(&[Some(key)]);
        assert_eq!(
            tables.tell_keyexpr(key),
            Some(key),
            "{announce:?}: an entity"
        );
        assert_eq!(tables.tell_keyexpr(key), None, "told once");
        assert_eq!(tables.tell_held_keyexpr(key), None);
        assert_eq!(stage(&tables), KeyexprStage::OnWire);
    }

    let mut none = of_build::<NotKept>();
    none.rule(&ruled(DeclaredKeyAnnounce::AtDeclare));
    let key = none.declare_keyexpr("demo/k").expect("a key").handle;
    none.untell_keyexprs(&[Some(key)]);
    assert_eq!(none.tell_keyexpr(key), None, "none is held back there");
    none.rule(&ruled(DeclaredKeyAnnounce::AtFirstEntity));
    assert_eq!(
        none.tell_keyexpr(key),
        Some(key),
        "the first entity's to tell"
    );
}

/// Tables of [`faces_up`] that tell a key expression at its first match, its filters' answer of
/// `scope` and its going of `retire`.
#[cfg(feature = "declare-subscriber")]
fn told_at_first_match(
    scope: crate::policy::WriteFilterScope,
    retire: crate::policy::DeclaredKeyRetire,
) -> Tables {
    let every = "the test build's domain holds every value";
    let mut policy = crate::policy::SessionPolicy::defaults();
    policy
        .select_declared_key_announce(crate::policy::DeclaredKeyAnnounce::AtFirstMatch)
        .expect(every);
    policy.select_write_filter_scope(scope).expect(every);
    policy.select_declared_key_retire(retire).expect(every);
    let mut tables = faces_up();
    tables.rule(&policy);
    tables
}

/// Where the key expression `key` stands.
#[cfg(feature = "declare-subscriber")]
fn stage(tables: &Tables, key: crate::session_tables::KeyexprHandle) -> KeyexprStage {
    tables.keyexpr(key).expect("the key's row").stage()
}

/// A declaration told by match names keys to the faces that were told it alone: an entity's key named
/// by it goes whole, a filter's Interest is stated by it for the faces that hold it, a peer's match
/// finds it until an entity's own declaration tells it to every link, and its going back holds it by
/// match again while a face was told it, and back altogether where none was. Turned red by a key told
/// by match that names an entity's (`wire_form`), one an entity finds told
/// (`SessionTables::tell_keyexpr`), one that counts as told to a face it was not told to
/// (`SessionTables::names_filter_on`), or one held back altogether though a face holds it
/// (`SessionTables::untell_keyexprs`).
#[cfg(feature = "declare-subscriber")]
#[test]
fn a_key_told_by_match_names_keys_to_the_faces_that_hold_it() {
    use crate::policy::{DeclaredKeyRetire, WriteFilterScope};
    use crate::session_tables::{KeyexprRef, Retraction};
    let any = |tables: &Tables| tables.held_back_for(&mut 0, |_, _| true);

    let mut tables = told_at_first_match(WriteFilterScope::Link, DeclaredKeyRetire::AtUndeclare);
    assert!(tables.tells_by_match());
    let declared = tables.declare_keyexpr("demo/k").expect("a key");
    let (key, row) = (declared.handle, DeclaredRow::of(declared.handle));
    let at = KeyexprRef {
        id: declared.id,
        row: Some(key),
    };
    assert_eq!(stage(&tables, key), KeyexprStage::Local);
    assert_eq!(
        tables.matched_at(at),
        None,
        "told no face, so it names none"
    );
    let form = tables.key_form(declared.id, Retraction::AsAnnounced);
    let filter = tables
        .declare_write_filter(Plane::Subscribers, "demo/k", false)
        .expect("a filter");
    let filter = DeclaredRow::of(filter.handle);
    assert!(tables.names_filter_on(filter, 0), "of no declaration");
    assert_eq!(tables.tell_matched_keyexpr(key), Some(key));
    assert_eq!(tables.tell_matched_keyexpr(key), None, "once");
    assert_eq!(stage(&tables, key), KeyexprStage::Matched);
    assert_eq!(
        (tables.matched_at(at), any(&tables)),
        (Some(key), Some(key))
    );
    assert!(tables.told_by_match(key));
    let sub = tables
        .declare_subscriber("demo/k/a", Locality::Any, form, 0)
        .expect("a row");
    assert_eq!(
        tables.key_told_by(sub_row(&sub), Telling::AsMade),
        None,
        "its key goes whole"
    );

    tables.untell_keyexprs(&[Some(key)]);
    assert_eq!(stage(&tables, key), KeyexprStage::Local, "no face holds it");
    assert_eq!(tables.tell_matched_keyexpr(key), Some(key));
    let mut one = FaceBits::<1>::NONE;
    assert!(one.set(1));
    tables.tell_faces(row, one);
    assert_eq!(tables.tell_keyexpr(key), Some(key), "an entity's to tell");
    assert_eq!(stage(&tables, key), KeyexprStage::OnWire);
    assert_eq!((tables.matched_at(at), any(&tables)), (None, None));
    assert_eq!(
        tables.key_told_by(sub_row(&sub), Telling::AsMade),
        Some(row)
    );
    tables.untell_keyexprs(&[Some(key)]);
    assert_eq!(
        stage(&tables, key),
        KeyexprStage::Matched,
        "a face holds it"
    );
}

/// Under `at-close` a key told by match is kept as its declaration goes, and held again as it was
/// told. Turned red by a kept key that counts as told to every link, or as told to none.
#[cfg(feature = "declare-subscriber")]
#[test]
fn a_key_told_by_match_is_kept_and_held_again_as_it_was_told() {
    use crate::policy::{DeclaredKeyRetire, WriteFilterScope};
    let mut kept = told_at_first_match(WriteFilterScope::Link, DeclaredKeyRetire::AtClose);
    let key = kept.declare_keyexpr("demo/k").expect("a key").handle;
    assert_eq!(kept.tell_matched_keyexpr(key), Some(key));
    assert_eq!(kept.let_go_of_keyexpr(key, KeyGoes::AsRuled), None);
    assert_eq!(stage(&kept, key), KeyexprStage::Retired);
    assert!(kept.told_by_match(key), "told as it was");
    assert!(!kept.declare_keyexpr("demo/k").expect("a hold").new);
    assert_eq!(stage(&kept, key), KeyexprStage::Matched);
}

/// Where the filters' answer is the session's own, a key's first match tells it to every link, as
/// any other telling does. Turned red by tables that hold it as told by match there.
#[cfg(feature = "declare-subscriber")]
#[test]
fn a_key_is_told_whole_at_its_match_where_the_session_answers_its_filters() {
    use crate::policy::{DeclaredKeyRetire, WriteFilterScope};
    let mut session =
        told_at_first_match(WriteFilterScope::Session, DeclaredKeyRetire::AtUndeclare);
    assert!(!session.tells_by_match());
    let key = session.declare_keyexpr("demo/k").expect("a key").handle;
    assert_eq!(session.tell_matched_keyexpr(key), Some(key));
    assert_eq!(stage(&session, key), KeyexprStage::OnWire);
}

/// A token's word finds, in one look, its id, the links it is limited to and the faces it is told to,
/// as the lookups of its row find them one by one; a token's word names none once the token went, and
/// a word of another table's row, of another generation or of no index names none while its row
/// stands. Turned red by `SessionTables::standing_token` reading a slot whatever its table or its
/// generation, or by a told set read of another row of the slot (`Told::at`).
#[test]
fn a_tokens_word_finds_all_its_slot_says_in_one_look() {
    use crate::slot_map::finds;

    let mut tables = faces_up();
    let token = tables
        .declare_token("demo/t", KeyForm::default())
        .expect("a row");
    let row = DeclaredRow::of(token.handle);
    let word = tables.entity_word(row).expect("a standing token's word");
    let mut told = FaceBits::<1>::NONE;
    for at in [0, 2] {
        assert!(told.set(at));
    }
    tables.tell_faces(row, told);
    let (looks, found) = finds::of(|| tables.standing_token(word));
    let found = found.expect("the token stands");
    assert_eq!(looks, 1);
    assert_eq!(Some(found.id), tables.entity_of(row).map(|(id, _)| id));
    assert_eq!(found.links, tables.links_of(row));
    assert_eq!(found.told, told);
    assert_eq!(found.told, tables.told_to(row), "CONTROL");
    for (refused, why) in [
        (word + (1 << 32), "another generation"),
        (word & !0xFFFF, "no index"),
    ] {
        assert!(tables.standing_token(refused).is_none(), "{why}");
    }
    let sub = tables
        .declare_subscriber("demo/t", Locality::Any, KeyForm::default(), 0)
        .expect("a row");
    let subs = tables
        .entity_word(DeclaredRow::of(sub.handle))
        .expect("a standing subscriber's word");
    assert!(tables.standing_token(subs).is_none(), "a subscriber's");
    assert!(tables.undeclare_token(token.handle).is_some());
    assert!(tables.standing_token(word).is_none(), "a token gone");

    let mut none = of_build::<NotKept>();
    let token = none
        .declare_token("demo/t", KeyForm::default())
        .expect("a row");
    let word = none
        .entity_word(DeclaredRow::of(token.handle))
        .expect("a standing token's word");
    let found = none.standing_token(word).expect("the token stands");
    assert!(found.told.is_empty(), "tables that keep no told sets");
}

/// What a token's row keeps of where it stands is answered at the told set and the links' count it
/// was read at and at no other of either, and before anything is kept none is, whatever is asked; told
/// sets of more than a word keep nothing. Turned red by a note that compares one of the two alone, or
/// one whose empty form is a set or a count that may be asked of it.
#[cfg(all(feature = "link-sets", target_pointer_width = "64"))]
#[test]
fn what_a_token_keeps_of_where_it_stands_is_answered_where_it_was_read_alone() {
    let faces = |at: usize| {
        let mut faces = FaceBits::<1>::NONE;
        assert!(faces.set(at));
        faces
    };
    let note = StandsAs::default();
    for links in [0, 1] {
        assert_eq!(note.kept(&FaceBits::<1>::NONE, links), None, "never kept");
        assert_eq!(note.kept(&faces(0), links), None, "never kept");
    }
    note.keep(&faces(0), 3, 1 << 32);
    assert_eq!(note.kept(&faces(0), 3), Some(1 << 32));
    assert_eq!(note.kept(&faces(0), 4), None, "a link moved");
    assert_eq!(note.kept(&faces(1), 3), None, "told to another face");
    assert_eq!(note.kept(&FaceBits::<1>::NONE, 3), None, "told to none");
    note.keep(&faces(1), 4, 1);
    assert_eq!(note.kept(&faces(1), 4), Some(1), "kept anew");
    assert_eq!(note.kept(&faces(0), 3), None, "the one before is gone");

    let wide = StandsAs::default();
    wide.keep(&FaceBits::<2>::EVERY, 3, 1);
    assert_eq!(wide.kept(&FaceBits::<2>::EVERY, 3), None, "two words");
}
