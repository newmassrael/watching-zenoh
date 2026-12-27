// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A document a session of the process was opened from, known again.
//!
//! The sessions of a program are opened from one document, so what a config read of it is kept
//! with its text ([`KeptDocument`]), and a config handed the same text states the same with the
//! text compared and nothing read. A document of any other text is read.
//!
//! One that states a dictionary of key ids, which is one for them all, is kept with that
//! dictionary, past the text it was read from, and goes with its last holder ([`again`]). One
//! that states none is kept with the place of the config that read it, past the config's values, for
//! the next config that takes the place ([`in_place`]): the pool of configs hands out the place given
//! back last, which for a program that opens one session after another is the same.
//!
//! Only a document that states its key ids, its profile, its policies, its limits, its transport
//! and its node's address is kept ([`KeptDocument::of`]): any other thing it states has rows of its own, or
//! is written to the config's keys.

use wz_session_core::policy_document::{DocumentTransport, LimitMarks, Profile};
#[cfg(feature = "shared-key-ids")]
use wz_session_core::shared_key_ids::KeyIds;
use wz_session_core::stated_policies::StatedPolicies;

#[cfg(any(
    feature = "key-wire-forms",
    feature = "entity-link-table",
    feature = "session-groups",
    feature = "config-e2e"
))]
use super::DocumentTables;
use super::{under, DocumentRows, PolicyStatements, BYTE_ORDER_MARK};
use crate::config::ConfigState;

/// What a document states beside its dictionary, but for the numbers of its limits, which lie after
/// it, each a `usize`, in the order of the build's table. `Copy`, as whatever is kept beside a
/// dictionary must be, so it holds none: the document goes with the last config or session that
/// holds the dictionary.
#[derive(Clone, Copy)]
struct KeptDocument {
    profile: Option<&'static Profile>,
    transport: Option<DocumentTransport>,
    owned_address: Option<[u8; 4]>,
    /// The policies with nothing of a door's.
    policies: StatedPolicies,
    limits: LimitMarks,
}

impl KeptDocument {
    /// What the document of `statements` states: `None` for one that states anything this holds no
    /// place for but a dictionary, and one a door of the caller states a policy over.
    fn of(statements: &PolicyStatements) -> Option<Self> {
        // Destructured whole, so a member a document gains is refused here until it is kept or not.
        let DocumentRows {
            profile,
            limits,
            transport,
            owned_address,
            #[cfg(feature = "gossip")]
            gossip,
            #[cfg(any(
                feature = "key-wire-forms",
                feature = "entity-link-table",
                feature = "session-groups",
                feature = "config-e2e"
            ))]
            tables,
        } = &statements.document;
        #[cfg(feature = "gossip")]
        if *gossip != crate::gossip::DocumentGossip::default() {
            return None;
        }
        #[cfg(any(
            feature = "key-wire-forms",
            feature = "entity-link-table",
            feature = "session-groups",
            feature = "config-e2e"
        ))]
        if tables.as_ref().is_some_and(states_a_table) {
            return None;
        }
        Some(Self {
            profile: *profile,
            transport: *transport,
            owned_address: *owned_address,
            policies: statements
                .stated
                .document_alone(under(*profile), statements.profile.is_some())?,
            limits: limits.marks(),
        })
    }
}

/// Whether `tables` hold a row of any but the dictionary.
#[cfg(any(
    feature = "key-wire-forms",
    feature = "entity-link-table",
    feature = "session-groups",
    feature = "config-e2e"
))]
fn states_a_table(tables: &DocumentTables) -> bool {
    let DocumentTables {
        #[cfg(feature = "key-wire-forms")]
        key_ids,
        #[cfg(feature = "entity-link-table")]
        link_sets,
        #[cfg(feature = "session-groups")]
        groups,
        #[cfg(feature = "session-groups")]
        listened_groups,
        #[cfg(feature = "config-e2e")]
        e2e,
    } = tables;
    let stated = false;
    #[cfg(feature = "key-wire-forms")]
    let stated = stated || !key_ids.links.is_empty();
    #[cfg(feature = "entity-link-table")]
    let stated = stated || !link_sets.is_empty();
    #[cfg(feature = "session-groups")]
    let stated = stated || !groups.is_empty() || !listened_groups.is_empty();
    #[cfg(feature = "config-e2e")]
    let stated = stated || e2e.is_some();
    stated
}

/// Keep `document`, which `state` read, for the process's next reading of it: with the dictionary
/// it states, which is named for the next reading either way, or with the config's place. One that
/// states a key of a config's (`states_keys`) is not kept: what a config's keys take of a document
/// is the config's alone.
// A frame of its own: what is kept is composed after the reading, and none of it lies beside that.
#[inline(never)]
pub(super) fn keep(state: &mut ConfigState, document: &[u8], states_keys: bool) {
    let kept = if states_keys {
        None
    } else {
        KeptDocument::of(&state.policies)
    };
    let ConfigState {
        policies, entries, ..
    } = state;
    #[cfg(feature = "shared-key-ids")]
    let DocumentRows { limits, tables, .. } = &mut policies.document;
    #[cfg(not(feature = "shared-key-ids"))]
    let DocumentRows { limits, .. } = &policies.document;
    #[cfg(feature = "shared-key-ids")]
    if let Some(held) = tables.as_mut().map(|tables| &mut tables.key_ids.ids) {
        if let Some(ids) = held.take() {
            *held = Some(ids.named(kept.as_ref().map(|kept| (kept, limits.numbers()))));
            return;
        }
    }
    if let Some(kept) = kept {
        entries.keep_document(unmarked(document), &kept, limits.numbers());
    }
}

/// Whether `document` is the one kept with the place of the config `state`, which holds none and
/// then states what it does, as if it were read. What a reader judges with the rest of the config is
/// judged by the caller as after a reading.
#[inline(always)]
pub(super) fn in_place(state: &mut ConfigState, document: &[u8]) -> bool {
    state.entries.keeps_a_document() && stated_in_place(state, document)
}

/// [`in_place`] of a place that keeps a document. A frame of its own, which the reading of a
/// document that is not that one does not lie over.
#[inline(never)]
fn stated_in_place(state: &mut ConfigState, document: &[u8]) -> bool {
    let ConfigState {
        policies, entries, ..
    } = state;
    entries
        .kept_document(unmarked(document))
        .is_some_and(|(kept, numbers)| self::state(policies, kept, numbers).is_some())
}

/// Whether `document` is the one the live dictionary is kept with; `statements`, which hold no
/// document, then state what it does, as [`in_place`] has them. The dictionary, for a reading to
/// know its list by, where it is not.
#[cfg(feature = "shared-key-ids")]
#[inline(always)]
pub(super) fn again(
    statements: &mut PolicyStatements,
    document: &[u8],
) -> Result<(), Option<KeyIds>> {
    match KeyIds::live() {
        Some(ids) => stated_with(ids, statements, document).map_err(Some),
        None => Err(None),
    }
}

/// [`again`] of the live dictionary `ids`, handed back where it is kept with another document. A
/// frame of its own, as [`stated_in_place`]'s.
#[cfg(feature = "shared-key-ids")]
#[inline(never)]
fn stated_with(
    ids: KeyIds,
    statements: &mut PolicyStatements,
    document: &[u8],
) -> Result<(), KeyIds> {
    let kept = ids
        .is_of(unmarked(document))
        .then(|| ids.beside())
        .flatten();
    if kept
        .and_then(|(kept, numbers)| state(statements, kept, numbers))
        .is_none()
    {
        return Err(ids);
    }
    statements.document.tables_mut().key_ids.ids = Some(ids);
    Ok(())
}

/// `document` past the byte order mark it may be written after.
fn unmarked(document: &[u8]) -> &[u8] {
    let mut mark = [0; BYTE_ORDER_MARK.len_utf8()];
    let mark = BYTE_ORDER_MARK.encode_utf8(&mut mark).as_bytes();
    document.strip_prefix(mark).unwrap_or(document)
}

/// What is kept of a document, `kept` and the `numbers` of its limits, stated of `statements`:
/// `None`, and nothing stated, where nothing whole is kept.
fn state(
    statements: &mut PolicyStatements,
    kept: KeptDocument,
    mut numbers: impl Iterator<Item = usize>,
) -> Option<()> {
    let DocumentRows {
        profile,
        limits,
        transport,
        owned_address,
        ..
    } = &mut statements.document;
    limits.state_again(kept.limits, || numbers.next())?;
    *profile = kept.profile;
    *transport = kept.transport;
    *owned_address = kept.owned_address;
    let profiled = statements.profile.is_some();
    statements.stated.state_document(&kept.policies, profiled);
    Some(())
}
