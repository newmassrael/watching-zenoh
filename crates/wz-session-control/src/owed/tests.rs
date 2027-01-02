// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

extern crate std;

use std::boxed::Box;
use std::vec::Vec;

use super::*;
use wz_session_core::bounded::{Static, ZeroEmpty};
use wz_session_core::caps;
use wz_session_core::link_restriction::FaceLink;
use wz_session_core::row_callback::RowCallback;
use wz_session_core::session_tables::told::ToldRows;
use wz_session_core::session_tables::{
    Absent, DeclaredRow, Going, KeyForm, KeyGoes, OwnDeclaration, Present, RowGone, TableRows,
    Unpublished,
};

/// A callback the tables never call.
#[derive(Debug)]
struct Quiet;

impl RowCallback for Quiet {
    const CALLED: bool = false;
}

/// Tables that keep what each face was told: subscribers, and tokens where a test declares some.
enum Kept {}

impl RowCallbacks for Kept {
    type Subscriber = Quiet;
    type Queryable = Quiet;
    type LivelinessSubscriber = Quiet;
    type Matching = Quiet;
    type Reply = Quiet;
    type Latch = wz_session_core::row_callback::NoCalls;
    type QueryablePresence = Present;
    type LivelinessPresence = Present;
    type FilterPresence = Present;
    type GetPresence = Absent;
    type Told = ToldRows<1>;
    type GetLegs = wz_session_core::get_legs::OwedLegs<0, 0>;
    type Published<Row> = Unpublished;
}

type Tables = SessionTables<Kept, Static>;

const FACE: ToldFace = ToldFace::of(FaceLink::UNNAMED);

/// Mark the declaration `row` names owed to every face that came up, as the engine marks one none
/// of their links took.
fn owe(tables: &mut Tables, row: DeclaredRow) {
    let up = tables.up_faces();
    tables.owe(Owed::Declared(row), &up);
}

/// An empty value at zero bytes in memory of its own, never a value on a stack: tables that hold
/// the build's whole bound of rows in themselves outgrow a test thread's.
fn placed<T: ZeroEmpty>() -> Box<T> {
    // SAFETY: `ZeroEmpty`: a value of all zero bytes is a valid one, and empty.
    unsafe { Box::<T>::new_zeroed().assume_init() }
}

/// Tables of the build's bound, whose faces at places 0 and 1 came up, with a key expression and
/// a subscriber named by it, each owed to those faces as the engine marks a declaration it makes.
fn tables() -> (Box<Tables>, DeclaredRow) {
    let mut tables = placed::<Tables>();
    tables.limit_to(&TableRows {
        keyexprs: caps::MAX_DECLARED_KEYEXPRS,
        subscribers: caps::MAX_SUBSCRIPTIONS,
        queryables: 2,
        history_queryables: 0,
        tokens: 2,
        liveliness_subscribers: 0,
        publishers: caps::MAX_PUBLISHERS,
        queriers: caps::MAX_QUERIERS,
        matching_listeners: 0,
        key_listeners: 0,
        pending_gets: 0,
        held_replies: 0,
    });
    tables.forget_told(0);
    tables.forget_told(1);
    let key = tables.declare_keyexpr("demo/k").expect("a key");
    owe(&mut tables, DeclaredRow::of(key.handle));
    let sub = tables
        .declare_subscriber("demo/k/a", Locality::Any, KeyForm::default(), Quiet)
        .expect("a subscriber");
    let row = DeclaredRow::of(sub.handle);
    owe(&mut tables, row);
    (tables, row)
}

/// What a test's link is handed: the kind of each change, and how many more it takes.
struct Link {
    /// Whether its frame holds a key expression's message beside a change's.
    holds_two: bool,
    /// How many frames it took.
    frames: usize,
    room: usize,
    /// Whether it is told no declaration of a key expression, which it holds with nothing written.
    untold_keys: bool,
    /// Whether its face waits for its peer before it is told one.
    held_keys: bool,
    refuses: bool,
    refused: Option<Owed>,
    written: Vec<&'static str>,
}

impl Link {
    fn with_room(room: usize) -> Self {
        Self {
            holds_two: false,
            frames: 0,
            room,
            untold_keys: false,
            held_keys: false,
            refuses: false,
            refused: None,
            written: Vec::new(),
        }
    }

    /// A link with room for `room` frames, each of which holds two messages.
    fn holding_two(room: usize) -> Self {
        Self {
            holds_two: true,
            ..Self::with_room(room)
        }
    }

    fn write(
        &mut self,
        owed: Owed,
        change: &Change<&str, NamedKey<'_>>,
        beside: Option<&KeyBeside<'_>>,
    ) -> Wrote {
        if beside.is_some() && !self.holds_two {
            return Wrote::Apart;
        }
        if self.untold_keys && matches!(change, Change::Keyexpr(..)) {
            return Wrote::Untold;
        }
        if self.held_keys && matches!(change, Change::Keyexpr(..)) {
            return Wrote::Held;
        }
        if self.refuses {
            self.refused = Some(owed);
            return Wrote::Refused;
        }
        if self.room == 0 {
            return Wrote::NoRoom;
        }
        self.room -= 1;
        self.frames += 1;
        self.written.push(match change {
            Change::Keyexpr(..) => "keyexpr",
            Change::Entity { .. } => "entity",
            Change::EntityGone { .. } => "entity gone",
            Change::KeyexprGone(_) => "keyexpr gone",
            _ => "other",
        });
        match beside {
            Some(key) if key.goes_ahead() => self.written.push("keyexpr beside"),
            Some(_) => self.written.push("keyexpr gone"),
            None => {}
        }
        Wrote::Took
    }
}

/// Hand `link` what `walk` gives, to its end, as the engine's one writer does.
fn written(mut walk: OwedWalk, tables: &mut Tables, link: &mut Link) -> WriteEnd {
    loop {
        let (mut beside, mut change) = (None, None);
        let owed = match walk.next(tables, &mut beside, &mut change) {
            Ok(next) => next,
            Err(end) => return walk.ends(tables, end),
        };
        let wrote = match &change {
            None | Some(Change::Unnamed) => Wrote::Untold,
            Some(change) => link.write(owed, change, beside.as_ref()),
        };
        if let Some(end) = walk.wrote(tables, wrote) {
            return end;
        }
    }
}

fn write(tables: &mut Tables, at: usize, budget: usize, link: &mut Link) -> WriteEnd {
    written(
        OwedWalk::new(at, FACE, Telling::AsMade, budget),
        tables,
        link,
    )
}

/// Hand `link` the declaration `row` names ahead of what else the face is owed.
fn write_ahead(
    tables: &mut Tables,
    at: usize,
    telling: Telling,
    row: DeclaredRow,
    link: &mut Link,
) -> WriteEnd {
    match OwedWalk::ahead(tables, at, FACE, telling, row) {
        Some(walk) => written(walk, tables, link),
        None => WriteEnd::Done,
    }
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

/// A change its link says the face waits for is passed over: the walk writes what comes after it
/// within a budget of one, ends owing the face nothing, and leaves the change untold. Given ahead of
/// a row, the key expression is passed over alike and the row is written. Turned red by a walk that
/// ends at it, or one that counts it as told or in its budget.
#[test]
fn a_change_the_face_waits_for_is_passed_over_and_left_untold() {
    for ahead in [false, true] {
        let (mut tables, row) = tables();
        let mut link = Link::with_room(8);
        link.held_keys = true;
        let end = if ahead {
            write_ahead(&mut tables, 0, Telling::AsMade, row, &mut link)
        } else {
            write(&mut tables, 0, 1, &mut link)
        };
        assert_eq!((end, &link.written[..]), (WriteEnd::Done, &["entity"][..]));
        assert!(tables.is_told(row, 0), "what comes after it");
        assert!(ahead || !tables.owes_face(0));
        let key = tables.keyexpr_by_id(1).expect("the first key");
        assert!(!tables.is_told(DeclaredRow::of(key), 0), "left untold");
    }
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

/// What a link holds with nothing written takes no part of a walk's budget: a budget of one writes
/// the entity past its key expression's declaration, which the link is told nothing of, and the walk
/// ends with the face owed nothing. The CONTROL is
/// [`a_walk_stops_at_its_budget_and_at_a_refusal`], whose link takes the declaration and is written no
/// more by a budget of one. Turned red by a walk that counts [`Wrote::Untold`] in its budget.
#[test]
fn a_change_its_link_is_told_nothing_of_spends_no_budget() {
    let (mut tables, _) = tables();
    let mut link = Link::with_room(8);
    link.untold_keys = true;
    assert_eq!(write(&mut tables, 0, 1, &mut link), WriteEnd::Done);
    assert_eq!(link.written, ["entity"]);
    assert!(!tables.owes_face(0), "the declaration is settled too");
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
    let mut gone = RowGone::of(row);
    let went = tables.undeclare(row, None, Going::Told, false, &mut gone);
    assert_eq!(went, Some(Ok(())), "declared");
    tables.settle(&mut gone);
    let mut untold = Link::with_room(8);
    assert_eq!(write(&mut tables, 1, 8, &mut untold), WriteEnd::Done);
    assert_eq!(untold.written, ["keyexpr"], "never told the entity");
    assert_eq!(write(&mut tables, 0, 8, &mut told), WriteEnd::Done);
    assert_eq!(told.written, ["keyexpr", "entity", "entity gone"]);
}

/// How many frames a link that holds two messages in one is sent a key expression's message and
/// the one made on it in.
const FRAMES_OF_A_PAIR: usize = if KEY_BESIDE { 1 } else { 2 };

/// A key expression's declaration owed and the entity's made on it are handed the link one after
/// the other, the key's first, though its frame holds two; a budget of one change takes the first
/// alone, and the face stays owed the second. The CONTROL is the face owed neither after. Turned
/// red by a walk that hands a debt's declaration beside another.
#[test]
fn a_debts_key_goes_in_a_frame_ahead_of_the_entity_on_it() {
    let (mut tables, _) = tables();
    let mut link = Link::holding_two(8);
    assert_eq!(write(&mut tables, 0, 1, &mut link), WriteEnd::Spent);
    assert_eq!(link.written, ["keyexpr"], "a budget of one");
    assert!(tables.owes_face(0));
    assert_eq!(write(&mut tables, 0, usize::MAX, &mut link), WriteEnd::Done);
    assert_eq!(link.written, ["keyexpr", "entity"]);
    assert_eq!(link.frames, 2);
    assert!(!tables.owes_face(0), "CONTROL");
}

/// A key expression's message is held in its text and its id, not in the room of a whole change: a
/// walk holds one of those. Turned red by a `KeyBeside` that holds a [`Change`].
#[test]
fn a_keys_message_takes_no_room_of_a_change() {
    assert!(core::mem::size_of::<Option<KeyBeside<'_>>>() <= 3 * core::mem::size_of::<usize>());
}

/// An entity's retraction and that of the key expression it let go of are handed the link as one,
/// where the build's links send the two in one frame, the key's behind; and a retraction of an
/// entity whose key stands is handed alone. The CONTROL is a face whose link holds one message in
/// a frame, sent the same two in two. Turned red by a key's retraction handed ahead of the
/// entity's, beside one it did not follow, or not settled with it
/// (`SessionTables::key_retraction_after`).
#[test]
fn a_retraction_and_that_of_its_key_are_handed_as_one() {
    let (mut tables, stands_on) = tables();
    let own = tables.declare_keyexpr("other/own").expect("a key");
    owe(&mut tables, DeclaredRow::of(own.handle));
    let form = KeyForm::default().owning(Some(OwnDeclaration::held(own.handle)));
    let sub = tables
        .declare_subscriber("other/own", Locality::Any, form, Quiet)
        .expect("a subscriber");
    // The subscriber's hold is the last.
    let let_go = tables.let_go_of_keyexpr(own.handle, KeyGoes::AsRuled);
    assert!(let_go.is_none(), "the subscriber holds its key");
    let sub = DeclaredRow::of(sub.handle);
    owe(&mut tables, sub);
    let mut links = [Link::with_room(8), Link::holding_two(8)];
    for (at, link) in links.iter_mut().enumerate() {
        assert_eq!(write(&mut tables, at, usize::MAX, link), WriteEnd::Done);
        link.written.clear();
        link.frames = 0;
    }
    let go = |tables: &mut Tables, row| {
        let mut gone = RowGone::of(row);
        let went = tables.undeclare(row, None, Going::Told, false, &mut gone);
        assert_eq!(went, Some(Ok(())), "declared");
        tables.settle(&mut gone);
    };
    go(&mut tables, sub);
    for (at, (link, frames)) in links.iter_mut().zip([2, FRAMES_OF_A_PAIR]).enumerate() {
        assert_eq!(write(&mut tables, at, usize::MAX, link), WriteEnd::Done);
        assert_eq!(link.written, ["entity gone", "keyexpr gone"], "face {at}");
        assert_eq!(link.frames, frames, "face {at}");
        assert!(!tables.owes_face(at), "face {at}");
    }
    go(&mut tables, stands_on);
    let link = &mut links[1];
    link.written.clear();
    assert_eq!(write(&mut tables, 1, usize::MAX, link), WriteEnd::Done);
    assert_eq!(link.written, ["entity gone"], "its key stands");
}

fn write_first(tables: &mut Tables, at: usize, row: DeclaredRow, link: &mut Link) -> WriteEnd {
    write_ahead(tables, at, Telling::Again, row, link)
}

/// A second subscriber of `tables`, its key named whole, each face owed it. Declared in the caller's
/// tables: in a debug build they are moved by copies a test thread's stack holds few of.
fn second_subscriber(tables: &mut Tables) -> DeclaredRow {
    let second = tables
        .declare_subscriber("other/k", Locality::Any, KeyForm::default(), Quiet)
        .expect("a subscriber");
    let second = DeclaredRow::of(second.handle);
    owe(tables, second);
    second
}

/// A declaration written ahead is written alone, with nothing of what stands before it in the
/// walk's order, and the walk after it tells the rest and not it again; written ahead twice it is
/// written once. The CONTROL is that the face is owed the rest still. Turned red by a write that
/// walks the rows before it, or one that does not settle what the link took.
#[test]
fn a_declaration_written_ahead_is_told_alone_and_once() {
    let (mut tables, _) = tables();
    let second = second_subscriber(&mut tables);
    let mut link = Link::with_room(8);
    assert_eq!(
        write_first(&mut tables, 0, second, &mut link),
        WriteEnd::Done
    );
    assert_eq!(link.written, ["entity"], "it alone");
    assert!(tables.owes_face(0), "CONTROL: owed the rest");
    assert_eq!(
        write_first(&mut tables, 0, second, &mut link),
        WriteEnd::Done
    );
    assert_eq!(link.written.len(), 1, "once");
    assert_eq!(write(&mut tables, 0, usize::MAX, &mut link), WriteEnd::Done);
    assert_eq!(link.written[1..], ["keyexpr", "entity"], "the rest alone");
}

/// A declaration its link had no room for, or refused, is owed still and written once it takes it;
/// a retraction owed the face goes before it. The CONTROL is the entity told and undeclared, whose
/// retraction the face is owed. Turned red by a declaration settled whatever the link made of it, or
/// one written before a retraction.
#[test]
fn a_declaration_written_ahead_waits_for_room_behind_the_retractions() {
    let (mut tables, first) = tables();
    let second = second_subscriber(&mut tables);
    let mut link = Link::with_room(0);
    assert_eq!(
        write_first(&mut tables, 0, second, &mut link),
        WriteEnd::NoRoom
    );
    link.refuses = true;
    assert_eq!(
        write_first(&mut tables, 0, second, &mut link),
        WriteEnd::Refused
    );
    assert_eq!(link.refused, Some(Owed::Declared(second)));
    link.refuses = false;
    link.room = 8;
    assert_eq!(
        write_first(&mut tables, 0, first, &mut link),
        WriteEnd::Done
    );
    let told_first = link.written.len();
    let mut gone = RowGone::of(first);
    let went = tables.undeclare(first, None, Going::Told, false, &mut gone);
    assert_eq!(went, Some(Ok(())), "declared");
    tables.settle(&mut gone);
    assert_eq!(
        write_first(&mut tables, 0, second, &mut link),
        WriteEnd::Done
    );
    assert_eq!(link.written[told_first..], ["entity gone", "entity"]);
}

/// A declaration that stands no more is written nothing, nor is the rest of what the face is owed.
/// The CONTROL is that it stood and was owed. Turned red by a write that tells the row its place
/// holds now, or walks on to the next.
#[test]
fn a_declaration_that_went_is_written_nothing_ahead() {
    let (mut tables, _) = tables();
    let second = second_subscriber(&mut tables);
    assert!(tables.owes_row(0, FACE, second), "CONTROL: owed");
    let mut gone = RowGone::of(second);
    let went = tables.undeclare(second, None, Going::Told, false, &mut gone);
    assert_eq!(went, Some(Ok(())), "declared");
    tables.settle(&mut gone);
    let mut link = Link::with_room(8);
    assert_eq!(
        write_first(&mut tables, 0, second, &mut link),
        WriteEnd::Done
    );
    assert!(link.written.is_empty());
}

/// A declaration written ahead goes after the key expression its key is named by as the face is
/// told it: told again, a subscriber whose row holds the declaration of its own key is named by
/// that one, which goes first though the subscriber was made naming its key whole; a link with
/// room for the key expression alone is written the entity once it has room. The CONTROL is the
/// same subscriber written as made, alone. Turned red by `OwedWalk::ahead` reading the key expression
/// as the declaration was made where it is told again.
#[test]
fn a_declaration_written_ahead_goes_after_the_key_expression_it_is_named_by() {
    let (mut tables, _) = tables();
    let own = tables.declare_keyexpr("other/own").expect("a key");
    owe(&mut tables, DeclaredRow::of(own.handle));
    let form = KeyForm::default().owning(Some(OwnDeclaration::held(own.handle)));
    let sub = tables
        .declare_subscriber("other/own", Locality::Any, form, Quiet)
        .expect("a subscriber");
    let row = DeclaredRow::of(sub.handle);
    owe(&mut tables, row);
    let mut made = Link::with_room(8);
    assert_eq!(
        write_ahead(&mut tables, 1, Telling::AsMade, row, &mut made),
        WriteEnd::Done
    );
    assert_eq!(made.written, ["entity"], "CONTROL");
    let mut again = Link::with_room(1);
    assert_eq!(
        write_first(&mut tables, 0, row, &mut again),
        WriteEnd::NoRoom
    );
    assert_eq!(again.written, ["keyexpr"]);
    again.room = 8;
    assert_eq!(write_first(&mut tables, 0, row, &mut again), WriteEnd::Done);
    assert_eq!(again.written, ["keyexpr", "entity"]);
}

/// The tokens a face is owed are given ahead one after another, each alone, in the order they were
/// made, and none of them twice: a link with no room is left owing the one it did not take, which a
/// walk begun again gives first, and the subscriber before them in the walk's order stays owed. The
/// CONTROL is the first token written. Turned red by a walk of the tokens that reads the rows before
/// them (`SessionTables::next_untold_token`), or that goes on from no place past the last given.
#[test]
fn the_tokens_a_face_is_owed_are_given_ahead_one_after_another() {
    let (mut tables, subscriber) = tables();
    let tokens = ["live/a", "live/b"].map(|key| {
        let token = tables
            .declare_token(key, KeyForm::default())
            .expect("a token");
        DeclaredRow::of(token.handle)
    });
    for token in tokens {
        owe(&mut tables, token);
    }
    let mut link = Link::with_room(1);
    let mut from = 0;
    let next = |tables: &mut Tables, from: &mut usize, link: &mut Link| {
        OwedWalk::next_token(tables, 0, FACE, Telling::Again, from)
            .and_then(|row| OwedWalk::ahead(tables, 0, FACE, Telling::Again, row))
            .map(|walk| written(walk, tables, link))
    };
    assert_eq!(
        next(&mut tables, &mut from, &mut link),
        Some(WriteEnd::Done)
    );
    assert_eq!(link.written, ["entity"], "CONTROL");
    assert!(!tables.owes_row(0, FACE, tokens[0]) && tables.owes_row(0, FACE, tokens[1]));
    assert_eq!(
        next(&mut tables, &mut from, &mut link),
        Some(WriteEnd::NoRoom)
    );
    assert_eq!(
        next(&mut tables, &mut from, &mut link),
        None,
        "past the last"
    );
    link.room = 8;
    assert_eq!(next(&mut tables, &mut 0, &mut link), Some(WriteEnd::Done));
    assert_eq!(next(&mut tables, &mut 0, &mut link), None, "each told");
    assert_eq!(link.written, ["entity", "entity"], "each once, alone");
    assert!(
        tables.owes_row(0, FACE, subscriber),
        "the subscriber is owed"
    );
    assert!(tables.owes_row(1, FACE, tokens[0]), "and the other face");
}

/// Undeclare `row` of `tables`, its retraction owed to the faces told it.
fn go(tables: &mut Tables, row: DeclaredRow) {
    let mut gone = RowGone::of(row);
    let went = tables.undeclare(row, None, Going::Told, false, &mut gone);
    assert_eq!(went, Some(Ok(())), "declared");
    tables.settle(&mut gone);
}

/// A subscriber of `tables` on `key`, each face owed it.
fn owed_subscriber(tables: &mut Tables, key: &str) -> DeclaredRow {
    let sub = tables
        .declare_subscriber(key, Locality::Any, KeyForm::default(), Quiet)
        .expect("a subscriber");
    let row = DeclaredRow::of(sub.handle);
    owe(tables, row);
    row
}

/// A subscriber of `tables` on `key` that holds the declaration of `own`, each face owed both.
fn owed_subscriber_by(tables: &mut Tables, own: &str, key: &str) {
    let own = tables.declare_keyexpr(own).expect("a key");
    owe(tables, DeclaredRow::of(own.handle));
    let form = KeyForm::default().owning(Some(OwnDeclaration::held(own.handle)));
    let sub = tables
        .declare_subscriber(key, Locality::Any, form, Quiet)
        .expect("a subscriber");
    owe(tables, DeclaredRow::of(sub.handle));
}

/// A queryable of `tables` on `demo/q`, each face owed it.
fn owed_queryable(tables: &mut Tables) -> DeclaredRow {
    let declared = tables
        .declare_queryable("demo/q", Locality::Any, false, KeyForm::default(), Quiet)
        .expect("a queryable");
    let row = DeclaredRow::of(declared.handle);
    owe(tables, row);
    row
}

/// A link to the face at place 0, which took all it was owed.
fn told_all(tables: &mut Tables) -> Link {
    let mut link = Link::with_room(16);
    assert_eq!(write(tables, 0, usize::MAX, &mut link), WriteEnd::Done);
    link.written.clear();
    link
}

/// A face owed the retraction of a subscriber and the declaration of one on a key meeting it is
/// written the declaration first, its key expression before it. The CONTROL is a declaration on a
/// key that does not meet it, which stays behind the retraction. Turned red by a walk that writes
/// every retraction first, or one that names a key the face has not taken.
#[test]
fn a_replacements_declaration_goes_ahead_of_the_retraction() {
    for (own, key, expected) in [
        (None, "x/y", &["entity", "entity gone"][..]),
        (
            Some("x/y"),
            "x/y",
            &["keyexpr", "entity", "entity gone"][..],
        ),
        (None, "other/k", &["entity gone", "entity"][..]),
    ] {
        let (mut tables, _) = tables();
        let first = owed_subscriber(&mut tables, "x/y");
        let mut link = told_all(&mut tables);
        match own {
            Some(own) => owed_subscriber_by(&mut tables, own, key),
            None => {
                owed_subscriber(&mut tables, key);
            }
        }
        go(&mut tables, first);
        // Told again, an entity that holds a declaration of its key is named by that one.
        let walk = OwedWalk::new(0, FACE, Telling::Again, usize::MAX);
        assert_eq!(written(walk, &mut tables, &mut link), WriteEnd::Done);
        assert_eq!(link.written, expected, "{own:?} {key}");
        assert!(!tables.owes_face(0), "{own:?} {key}");
    }
}

/// A queryable's replacement goes ahead of its retraction as a subscriber's does, and a subscriber
/// takes no queryable's place. Turned red by a replacement looked for among subscribers alone.
#[test]
fn a_queryables_replacement_goes_ahead_of_its_retraction() {
    for (other, written) in [
        (false, ["entity", "entity gone"]),
        (true, ["entity gone", "entity"]),
    ] {
        let (mut tables, _) = tables();
        let first = owed_queryable(&mut tables);
        let mut link = told_all(&mut tables);
        if other {
            owed_subscriber(&mut tables, "demo/q");
        } else {
            owed_queryable(&mut tables);
        }
        go(&mut tables, first);
        assert_eq!(write(&mut tables, 0, usize::MAX, &mut link), WriteEnd::Done);
        assert_eq!(link.written, written, "a subscriber: {other}");
    }
}

/// A replacement whose key expression the face waits for its peer to be told keeps the retraction
/// from nobody: the walk writes it and ends. Turned red by a walk that offers the held key again.
#[test]
fn a_replacement_the_face_waits_for_keeps_no_retraction_back() {
    let (mut tables, _) = tables();
    let first = owed_subscriber(&mut tables, "x/y");
    let mut link = told_all(&mut tables);
    owed_subscriber_by(&mut tables, "x/y", "x/y");
    go(&mut tables, first);
    link.held_keys = true;
    let walk = OwedWalk::new(0, FACE, Telling::Again, usize::MAX);
    written(walk, &mut tables, &mut link);
    assert_eq!(
        link.written.first(),
        Some(&"entity gone"),
        "{:?}",
        link.written
    );
}
