// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `zext_entity_kind_t` (`zext/routing.h`): the kind of an entity a session declares, one family
//! for every door that names one, a closed key set's rows and a declaration listener alike. Its
//! values are the order of a key's selection cells in a key set, the key catalogue's
//! `EntityKind` index (`wz_session_core::key_catalogue`), so a row a program lays out is read in
//! place.

/// The kind of an entity a session declares.
pub type zext_entity_kind_t = u8;
/// A publisher.
pub const ZEXT_ENTITY_PUBLISHER: zext_entity_kind_t = 0;
/// A subscriber.
pub const ZEXT_ENTITY_SUBSCRIBER: zext_entity_kind_t = 1;
/// A queryable.
pub const ZEXT_ENTITY_QUERYABLE: zext_entity_kind_t = 2;
/// A querier.
pub const ZEXT_ENTITY_QUERIER: zext_entity_kind_t = 3;
/// A liveliness token.
pub const ZEXT_ENTITY_LIVELINESS_TOKEN: zext_entity_kind_t = 4;

// A key set's row is read in place as the catalogue's: each code is the kind's index there. The
// catalogue is in a build that reads key sets.
#[cfg(feature = "key-set-closed")]
const _: () = {
    use wz_session_core::key_catalogue::EntityKind;
    assert!(EntityKind::Publisher.index() == ZEXT_ENTITY_PUBLISHER as usize);
    assert!(EntityKind::Subscriber.index() == ZEXT_ENTITY_SUBSCRIBER as usize);
    assert!(EntityKind::Queryable.index() == ZEXT_ENTITY_QUERYABLE as usize);
    assert!(EntityKind::Querier.index() == ZEXT_ENTITY_QUERIER as usize);
    assert!(EntityKind::LivelinessToken.index() == ZEXT_ENTITY_LIVELINESS_TOKEN as usize);
};
