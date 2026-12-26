// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A document a session of the process was opened from, known again.
//!
//! The sessions of a program are opened from one document, and the dictionary of key ids it states
//! is one for them all. The dictionary keeps the document's text and, beside it, what the rest of
//! the document states in the build's own places ([`KeyIds::keeping`]), so a config handed the same
//! text states the same with the text compared and nothing read ([`again`]). A document of any
//! other text is read. What is kept goes with the last holder of the dictionary.
//!
//! Only a document that states its key ids, its profile, its policies, its limits, its transport
//! and its node's address is kept ([`rows_of`]): any other thing it states has rows of its own, or
//! is written to the config's keys.

use wz_session_core::bounded::{BoundedVec, Static};
use wz_session_core::limit_binding::LimitValue;
use wz_session_core::policy::PROFILES;
use wz_session_core::policy_document::DocumentTransport;
use wz_session_core::shared_key_ids::KeyIds;

use super::{DocumentRows, DocumentTables, PolicyStatements};
use crate::session::OPENING_POLICY;

/// The most bytes the rows of a document kept take: a document that states more is read each time.
const ROWS_MOST: usize = 256;

/// What each row states, its first byte.
mod row {
    /// The profile, by its place in the build's table.
    pub(super) const PROFILE: u8 = 0;
    /// The transport of the system.
    pub(super) const SYSTEM: u8 = 1;
    /// The transport of the program.
    pub(super) const APPLICATION: u8 = 2;
    /// The node's own address.
    pub(super) const ADDRESS: u8 = 3;
    /// A policy and its value, by their places.
    pub(super) const POLICY: u8 = 4;
    /// A limit without a bound, by its place.
    pub(super) const UNBOUNDED: u8 = 5;
    /// A limit, by its place, and its bound.
    pub(super) const BOUND: u8 = 6;
}

/// The rows of a document as they are kept, one after another.
struct Rows(BoundedVec<u8, ROWS_MOST, Static>);

impl Rows {
    /// Each of `bytes` put last; `None` where the rows have no room for them.
    // Out of line: each kind of row puts one.
    #[inline(never)]
    fn put(&mut self, bytes: &[u8]) -> Option<()> {
        bytes.iter().try_for_each(|&byte| self.0.push(byte).ok())
    }
}

/// Keep `document`, which `statements` hold what it states of, with its dictionary, for the next
/// config that is handed it.
pub(super) fn keep(statements: &mut PolicyStatements, document: &str) {
    let Some(rows) = rows_of(statements) else {
        return;
    };
    if let Some(tables) = &mut statements.document.tables {
        let ids = tables.key_ids.ids.take();
        tables.key_ids.ids = ids.map(|ids| ids.keeping(document, &rows.0));
    }
}

/// What the document whose dictionary is held states beside its key ids, by the build's places:
/// `None` for one without a dictionary, one that states anything no row is for, and one a door of
/// the caller states a policy over.
fn rows_of(statements: &PolicyStatements) -> Option<Rows> {
    // Destructured whole, so a member a document gains is refused here until it is kept or not.
    let DocumentRows {
        profile,
        limits,
        transport,
        owned_address,
        #[cfg(feature = "gossip")]
        gossip,
        tables,
    } = &statements.document;
    let DocumentTables {
        key_ids,
        #[cfg(feature = "entity-link-table")]
        link_sets,
        #[cfg(feature = "session-groups")]
        groups,
        #[cfg(feature = "session-groups")]
        listened_groups,
        #[cfg(feature = "config-e2e")]
        e2e,
    } = tables.as_ref()?;
    let beside = key_ids.ids.is_none() || !key_ids.links.is_empty();
    #[cfg(feature = "gossip")]
    let beside = beside || *gossip != crate::gossip::DocumentGossip::default();
    #[cfg(feature = "entity-link-table")]
    let beside = beside || !link_sets.is_empty();
    #[cfg(feature = "session-groups")]
    let beside = beside || !groups.is_empty() || !listened_groups.is_empty();
    #[cfg(feature = "config-e2e")]
    let beside = beside || e2e.is_some();
    if beside {
        return None;
    }
    let mut rows = Rows(BoundedVec::new_static());
    if let Some(profile) = profile {
        rows.put(&[row::PROFILE, u8::try_from(profile.place()).ok()?])?;
    }
    match transport {
        None => {}
        Some(DocumentTransport::System) => rows.put(&[row::SYSTEM])?,
        Some(DocumentTransport::Application) => rows.put(&[row::APPLICATION])?,
    }
    if let Some([one, two, three, four]) = *owned_address {
        rows.put(&[row::ADDRESS, one, two, three, four])?;
    }
    for [place, at] in statements.stated.placed_of_document()? {
        rows.put(&[row::POLICY, place, at])?;
    }
    for (place, value) in limits.placed() {
        match value {
            LimitValue::Unbounded => rows.put(&[row::UNBOUNDED, place])?,
            LimitValue::Integer(bound) => {
                rows.put(&[row::BOUND, place])?;
                rows.put(&bound.to_ne_bytes())?;
            }
        }
    }
    Some(rows)
}

/// Whether `document` is the one the live dictionary is kept with; `statements`, which hold no
/// document, then state what it does, as if it were read. What a reader judges with the rest of the
/// config is judged by the caller as after a reading.
pub(super) fn again(statements: &mut PolicyStatements, document: &[u8]) -> bool {
    let Some(ids) = KeyIds::of_document(document) else {
        return false;
    };
    if state(statements, ids.stated()).is_none() {
        // No row `rows_of` writes: the document is read.
        statements.leave_document();
        return false;
    }
    statements.document.tables_mut().key_ids.ids = Some(ids);
    true
}

/// What `rows`, those [`rows_of`] wrote, state, stated of the document of `statements`.
fn state(statements: &mut PolicyStatements, mut rows: &[u8]) -> Option<()> {
    while let Some((&kind, stated)) = rows.split_first() {
        rows = match kind {
            row::PROFILE => {
                let (&place, rest) = stated.split_first()?;
                statements.start_from_document(PROFILES.get(usize::from(place))?);
                rest
            }
            row::SYSTEM => {
                statements.document.transport = Some(DocumentTransport::System);
                stated
            }
            row::APPLICATION => {
                statements.document.transport = Some(DocumentTransport::Application);
                stated
            }
            row::ADDRESS => {
                let (&address, rest) = stated.split_first_chunk()?;
                statements.document.owned_address = Some(address);
                rest
            }
            row::POLICY => {
                let (&policy, rest) = stated.split_first_chunk()?;
                if !statements.stated.admit_placed(&OPENING_POLICY, policy) {
                    return None;
                }
                rest
            }
            row::UNBOUNDED => {
                let (&place, rest) = stated.split_first()?;
                limit(statements, place, LimitValue::Unbounded)?;
                rest
            }
            row::BOUND => {
                let (&place, rest) = stated.split_first()?;
                let (&bound, rest) = rest.split_first_chunk()?;
                let bound = LimitValue::Integer(usize::from_ne_bytes(bound));
                limit(statements, place, bound)?;
                rest
            }
            _ => return None,
        };
    }
    Some(())
}

/// The limit at `place` stated of the document at `value`.
fn limit(statements: &mut PolicyStatements, place: u8, value: LimitValue) -> Option<()> {
    let limits = &mut statements.document.limits;
    limits.admit_placed(place, value).then_some(())
}
