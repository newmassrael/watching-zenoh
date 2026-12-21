// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

extern crate std;

use std::vec::Vec;

use super::*;
use wz_session_core::bounded::Static;
use wz_session_core::caps;
use wz_session_core::row_callback::RowCallback;
use wz_session_core::session_tables::told::ToldRows;
use wz_session_core::session_tables::{
    Absent, DeclaredRow, KeyForm, Present, TableRows, Undone, Unpublished,
};

/// A callback the tables never call.
#[derive(Debug)]
struct Quiet;

impl RowCallback for Quiet {
    const CALLED: bool = false;
}

/// Tables that keep what each face was told: subscribers alone.
enum Kept {}

impl RowCallbacks for Kept {
    type Subscriber = Quiet;
    type Queryable = Quiet;
    type LivelinessSubscriber = Quiet;
    type Matching = Quiet;
    type Reply = Quiet;
    type Latch = wz_session_core::row_callback::NoCalls;
    type QueryablePresence = Absent;
    type LivelinessPresence = Absent;
    type FilterPresence = Present;
    type GetPresence = Absent;
    type Told<K> = ToldRows<K, 1>;
    type GetLegs = wz_session_core::get_legs::OwedLegs<0, 0>;
    type Published<Row> = Unpublished;
}

type Tables = SessionTables<Kept, Static>;

const LINK: FaceLink = FaceLink::UNNAMED;

/// Tables of the build's bound, whose faces at places 0 and 1 came up, with a key expression and
/// a subscriber named by it, each owed to those faces as the engine marks a declaration it makes.
fn tables() -> (Tables, DeclaredRow) {
    let mut tables = Tables::new();
    tables.limit_to(&TableRows {
        keyexprs: caps::MAX_DECLARED_KEYEXPRS,
        subscribers: caps::MAX_SUBSCRIPTIONS,
        queryables: 0,
        history_queryables: 0,
        tokens: 0,
        liveliness_subscribers: 0,
        publishers: caps::MAX_PUBLISHERS,
        queriers: caps::MAX_QUERIERS,
        matching_listeners: 0,
        key_listeners: 0,
        pending_queries: 0,
        pending_snapshots: 0,
        held_replies: 0,
    });
    tables.forget_told(0);
    tables.forget_told(1);
    let key = tables.declare_keyexpr("demo/k").expect("a key");
    tables.owe_declared(DeclaredRow::of(key.handle));
    let sub = tables
        .declare_subscriber("demo/k/a", Locality::Any, KeyForm::default(), Quiet)
        .expect("a subscriber");
    let row = DeclaredRow::of(sub.handle);
    tables.owe_declared(row);
    (tables, row)
}

/// What a test's link is handed: the kind of each change, and how many more it takes.
struct Link {
    room: usize,
    refuses: bool,
    refused: Option<Owed>,
    written: Vec<&'static str>,
}

impl Link {
    fn with_room(room: usize) -> Self {
        Self {
            room,
            refuses: false,
            refused: None,
            written: Vec::new(),
        }
    }

    fn write(&mut self, owed: Owed, change: &Change<&str, NamedKey<'_>>) -> Wrote {
        if self.refuses {
            self.refused = Some(owed);
            return Wrote::Refused;
        }
        if self.room == 0 {
            return Wrote::NoRoom;
        }
        self.room -= 1;
        self.written.push(match change {
            Change::Keyexpr(..) => "keyexpr",
            Change::Entity { .. } => "entity",
            Change::EntityGone { .. } => "entity gone",
            Change::KeyexprGone(_) => "keyexpr gone",
            _ => "other",
        });
        Wrote::Took
    }
}

fn write(tables: &mut Tables, at: usize, budget: usize, link: &mut Link) -> WriteEnd {
    write_owed(
        tables,
        at,
        LINK,
        Telling::AsMade,
        budget,
        &mut |_, owed, change| link.write(owed, change),
    )
}

/// A face with no room for the rest of what it is owed is written up to that, and the rest once
/// it has room, in order, each once; a face written everything is owed nothing. The CONTROL is
/// the first change written. Turned red by a change told to the face that its link did not take,
/// or by a walk that does not stop at a link with no room.
#[test]
fn a_face_with_no_room_is_written_the_rest_once_it_has_room() {
    let (mut tables, _) = tables();
    let mut link = Link::with_room(1);
    assert_eq!(
        write(&mut tables, 0, usize::MAX, &mut link),
        WriteEnd::NoRoom
    );
    assert_eq!(link.written, ["keyexpr"], "CONTROL");
    link.room = 8;
    assert_eq!(write(&mut tables, 0, usize::MAX, &mut link), WriteEnd::Done);
    assert_eq!(link.written, ["keyexpr", "entity"]);
    assert!(!tables.owes_face(0));
    assert_eq!(write(&mut tables, 0, usize::MAX, &mut link), WriteEnd::Done);
    assert_eq!(link.written.len(), 2, "nothing written twice");
}

/// A walk given a budget writes that many changes and says the face may be owed more; a refusal
/// ends the walk with the change still owed. The CONTROL is the budget's one change. Turned red by
/// a walk past its budget, or a refused change told to the face.
#[test]
fn a_walk_stops_at_its_budget_and_at_a_refusal() {
    let (mut tables, row) = tables();
    let mut link = Link::with_room(8);
    assert_eq!(write(&mut tables, 0, 1, &mut link), WriteEnd::Spent);
    assert_eq!(link.written, ["keyexpr"], "CONTROL");
    link.refuses = true;
    assert_eq!(write(&mut tables, 0, 1, &mut link), WriteEnd::Refused);
    assert_eq!(
        link.refused,
        Some(Owed::Declared(row)),
        "the refused one named"
    );
    link.refuses = false;
    assert_eq!(write(&mut tables, 0, 8, &mut link), WriteEnd::Done);
    assert_eq!(link.written, ["keyexpr", "entity"]);
}

/// An entity told to a face and undeclared is written to it as its retraction, then nothing more;
/// a face never told it is written nothing of it. The CONTROL is the declaration told first.
/// Turned red by a retraction written to a face never told the declaration, or not written as one.
#[test]
fn an_undeclared_entity_is_written_as_its_retraction_to_the_faces_told_it() {
    let (mut tables, row) = tables();
    let mut told = Link::with_room(8);
    assert_eq!(write(&mut tables, 0, 8, &mut told), WriteEnd::Done);
    assert_eq!(told.written, ["keyexpr", "entity"], "CONTROL");
    let Some(Undone::Gone(gone)) = tables.undeclare(
        row,
        None,
        wz_session_core::session_tables::Going::Told,
        false,
    ) else {
        panic!("declared");
    };
    tables.settle(gone);
    let mut untold = Link::with_room(8);
    assert_eq!(write(&mut tables, 1, 8, &mut untold), WriteEnd::Done);
    assert_eq!(untold.written, ["keyexpr"], "never told the entity");
    assert_eq!(write(&mut tables, 0, 8, &mut told), WriteEnd::Done);
    assert_eq!(told.written, ["keyexpr", "entity", "entity gone"]);
}
