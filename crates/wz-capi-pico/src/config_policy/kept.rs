// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A document a session of the process was opened from, known again.
//!
//! The sessions of a program are opened from one document, and the dictionary of key ids it states
//! is one for them all. The dictionary lies beside the document it was read from, and past that
//! lies what the rest of the document states, as the config that read it holds it ([`KeptDocument`]), so a
//! config handed the same text states the same with the text compared and nothing read ([`again`]).
//! A document of any other text is read. What is kept goes with the last holder of the dictionary.
//!
//! Only a document that states its key ids, its profile, its policies, its limits, its transport
//! and its node's address is kept ([`KeptDocument::of`]): any other thing it states has rows of its own, or
//! is written to the config's keys.

use wz_session_core::policy_document::{DocumentTransport, LimitMarks, Profile};
use wz_session_core::shared_key_ids::KeyIds;
use wz_session_core::stated_policies::StatedPolicies;

use super::{under, DocumentRows, DocumentTables, PolicyStatements, BYTE_ORDER_MARK};

/// What a document states beside its dictionary, but for the numbers of its limits, which lie after
/// it, each a `usize`, in the order of the build's table.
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
    /// What the document of `statements` states: `None` for one that states no dictionary or
    /// anything this holds no place for, and one a door of the caller states a policy over.
    fn of(statements: &PolicyStatements) -> Option<Self> {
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
        let beside = !key_ids.links.is_empty();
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

/// Name the dictionary `statements` read of their document for the process's next reading, and keep
/// the document with it where it states no key of a config's (`states_keys`): what a config's keys
/// take of a document is the config's alone.
pub(super) fn name(statements: &mut PolicyStatements, states_keys: bool) {
    let kept = if states_keys {
        None
    } else {
        KeptDocument::of(statements)
    };
    let DocumentRows { limits, tables, .. } = &mut statements.document;
    if let Some(tables) = tables {
        let ids = tables.key_ids.ids.take();
        tables.key_ids.ids = ids.map(|ids| {
            ids.named(|beside| {
                beside.put(&kept?)?;
                limits.numbers().try_for_each(|number| beside.put(&number))
            })
        });
    }
}

/// Whether `document` is the one the live dictionary is kept with; `statements`, which hold no
/// document, then state what it does, as if it were read. What a reader judges with the rest of the
/// config is judged by the caller as after a reading. The dictionary, for a reading to know its list
/// by, where it is not.
pub(super) fn again(
    statements: &mut PolicyStatements,
    document: &[u8],
) -> Result<(), Option<KeyIds>> {
    let Some(ids) = KeyIds::live() else {
        return Err(None);
    };
    let mut mark = [0; BYTE_ORDER_MARK.len_utf8()];
    let mark = BYTE_ORDER_MARK.encode_utf8(&mut mark).as_bytes();
    let text = document.strip_prefix(mark).unwrap_or(document);
    if !ids.is_of(text) || state(statements, &ids).is_none() {
        return Err(Some(ids));
    }
    statements.document.tables_mut().key_ids.ids = Some(ids);
    Ok(())
}

/// What is kept with `ids`, whose document the caller was handed, stated of `statements`: `None`,
/// and nothing stated, where nothing whole is kept.
fn state(statements: &mut PolicyStatements, ids: &KeyIds) -> Option<()> {
    let mut beside = ids.beside();
    // SAFETY: `name` alone puts anything beside a dictionary: a `KeptDocument` and then the numbers.
    let kept = unsafe { beside.next::<KeptDocument>() }?;
    let DocumentRows {
        profile,
        limits,
        transport,
        owned_address,
        ..
    } = &mut statements.document;
    // SAFETY: as above.
    limits.state_again(kept.limits, || unsafe { beside.next::<usize>() })?;
    *profile = kept.profile;
    *transport = kept.transport;
    *owned_address = kept.owned_address;
    let profiled = statements.profile.is_some();
    statements.stated.state_document(&kept.policies, profiled);
    Some(())
}
