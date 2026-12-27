// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A standing entity's origin and completeness changed in place (`entity-change`): what each face
//! is owed of the change, under the id the entity was told by.

use super::*;
use crate::session_tables::change::{ChangeRefused, EntityChange, ToldChange};

/// The change of the origin of `row` to `origin`, whose answer must be what is owed of it.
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
#[cfg(feature = "declare-subscriber")]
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
    tables.untell(row);
    owe(&mut tables, row);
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
#[cfg(feature = "declare-queryable")]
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
    tables.untell(row);
    owe(&mut tables, row);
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
#[test]
fn a_change_of_a_fact_the_kind_lacks_or_of_a_row_that_went_is_refused() {
    let mut tables = faces_up();
    let sub = subscribe(&mut tables, "demo/refused");
    let row = sub_row(&sub);
    // A write filter stands to be judged by the change (`SessionTables::count_declared`).
    tables
        .declare_write_filter(Plane::Subscribers, "demo/judged", true)
        .expect("a row is free");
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

/// A withdrawal is looked for until each face it is owed to took it, whatever is declared
/// meanwhile, and by no write once none may owe it. The CONTROL is that none is looked for before
/// one is made. Turned red by `end_quiet` letting go of the mark while a face is owed the
/// withdrawal, or keeping it past the last, or by `owe_withdrawals` marking it before the faces.
#[cfg(feature = "declare-subscriber")]
#[test]
fn a_withdrawal_is_looked_for_until_every_face_took_it() {
    let mut tables = faces_up();
    let sub = subscribe(&mut tables, "demo/withdrawn");
    let row = sub_row(&sub);
    for at in 0..FACES {
        assert_eq!(tell_all(&mut tables, at), [Owed::Declared(row)]);
    }
    assert!(!tables.told.retracts(), "CONTROL");
    let _ = change_origin(&mut tables, row, Locality::SessionLocal);
    tables.owe_withdrawals();
    assert!(tables.told.withdrawn());
    assert_eq!(tell_all(&mut tables, 0), [Owed::Retraction(row)]);
    let other = subscribe(&mut tables, "demo/other");
    let declared = Owed::Declared(sub_row(&other));
    assert_eq!(tell_all(&mut tables, 0), [declared]);
    for at in 1..FACES {
        assert_eq!(
            tell_all(&mut tables, at),
            [Owed::Retraction(row), declared],
            "the face at {at}"
        );
    }
    subscribe(&mut tables, "demo/later");
    assert!(!tables.told.retracts(), "none is owed it still");
}

/// A subscriber withdrawn and then undeclared before the face took the withdrawal is owed one
/// retraction, the one of its going. Turned red by `first_withdrawn` reading a row that went, which
/// would owe the face a second retraction of the same id.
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
