// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a config states of its policies and of its document, as an open table holds it
//! (`crate::open_table`): stated again of a config that states nothing, by the bodies that judge a
//! door's statement and a document's, and handed out for a table to be written of.

#[cfg(any(
    feature = "shared-key-ids",
    feature = "named-link-sets",
    feature = "open-table-tool"
))]
use alloc::vec::Vec;

#[cfg(any(feature = "entity-link-table", feature = "open-table-tool"))]
use wz_session_core::bounded::push_heap_row;
use wz_session_core::limit_binding::LimitValue;
#[cfg(feature = "open-table-tool")]
use wz_session_core::limits::SESSION_LIMITS;
#[cfg(feature = "open-table-tool")]
use wz_session_core::policy::POLICIES;
#[cfg(feature = "open-table-tool")]
use wz_session_core::policy_binding::{Binding, PolicyEntry};
use wz_session_core::policy_document::DocumentTransport;

use super::PolicyStatements;
#[cfg(feature = "open-table-tool")]
use super::{DocumentRows, DocumentSaid};
use crate::open_table::frame::{absent, absent_part, Part, Row, NO_TABLE};
use crate::result::ZResult;

/// The answer of a heap with no room for a row.
#[cfg(any(
    feature = "key-wire-forms",
    feature = "entity-link-table",
    feature = "config-e2e"
))]
const NO_ROOM: ZResult = crate::result::Z_ERR_SYSTEM_OUT_OF_MEMORY;

impl PolicyStatements {
    /// `row` of `part` stated, one a document or a door of the policies states. What the library does
    /// not have is refused by its name.
    pub(crate) fn state_row(&mut self, part: Part, row: &Row<'_>) -> Result<(), ZResult> {
        let said = &mut self.document.said;
        match part {
            Part::Profile => {
                let id = row.text(0);
                let found = super::composed_profile(id)
                    .ok_or_else(|| absent(format_args!("the profile {id}")))?;
                said.profile = Some(found);
            }
            Part::Policies => {
                let (id, value) = (row.text(0), row.text(1));
                self.state_policy(id.as_bytes(), value.as_bytes())
                    .map_err(|_| absent(format_args!("the policy {id} as {value}")))?;
            }
            Part::Limits => {
                let (id, number) = (row.text(0), row.long(2));
                let value = match (row.word(1), usize::try_from(number)) {
                    (0, Ok(number)) => Some(LimitValue::Integer(number)),
                    (1, _) => Some(LimitValue::Unbounded),
                    _ => None,
                };
                value
                    .and_then(|value| self.document.limits.admit(id, value).ok())
                    .ok_or_else(|| absent(format_args!("the limit {id} as {number}")))?;
            }
            Part::Transport => {
                let id = row.text(0);
                let transport = DocumentTransport::from_id(id).filter(|transport| {
                    cfg!(feature = "app-transport") || *transport == DocumentTransport::System
                });
                said.transport =
                    Some(transport.ok_or_else(|| absent(format_args!("the transport {id}")))?);
            }
            Part::OwnedAddress => said.owned_address = Some(owned_address(row.raw(0))?),
            Part::Waits => {
                let wait = match row.word(0) {
                    1 => &mut said.waits.before_drop_us,
                    2 => &mut said.waits.drop_fragments_us,
                    3 => &mut said.waits.before_close_us,
                    wait => return Err(absent(format_args!("the wait numbered {wait}"))),
                };
                *wait = Some(row.long(1));
            }
            #[cfg(feature = "gossip")]
            Part::Gossip => said.gossip.state_row(row)?,
            Part::Protections => said.protections.state_row(row)?,
            #[cfg(feature = "entity-link-table")]
            Part::LinkSets => {
                let set = link_set(row)?;
                let sets = &mut self.document.tables_mut().link_sets;
                if sets.len() == crate::link_table::MOST_SETS {
                    return Err(NO_TABLE);
                }
                push_heap_row(sets, set).map_err(|_| NO_ROOM)?;
            }
            #[cfg(feature = "config-e2e")]
            Part::E2e => {
                let statement = crate::config_e2e::E2eStatement::read(row.text(0), row.text(1))
                    .map_err(crate::config_members::code_of)?;
                let shared = wz_session_core::kept::Shared::try_boxed(statement);
                self.document.tables_mut().e2e = Some(shared.map_err(|_| NO_ROOM)?);
            }
            part => return Err(absent_part(part)),
        }
        Ok(())
    }

    /// The node's own address `address`, in place of one stated before: `ZEXT_ERR_UNSUPPORTED` for
    /// one of IPv6, which no reader of an own address takes.
    pub(crate) fn state_owned_address(&mut self, address: &[u8]) -> Result<(), ZResult> {
        self.document.said.owned_address = Some(owned_address(address)?);
        Ok(())
    }

    /// The key form `id` names stated for the link to `locator`.
    #[cfg(feature = "key-wire-forms")]
    pub(crate) fn state_key_form(&mut self, locator: &str, id: &str) -> Result<(), ZResult> {
        use wz_session_core::shared_key_ids::{form_in_domain, key_wire_form_named};
        let form = key_wire_form_named(id)
            .filter(|form| form_in_domain(*form))
            .ok_or_else(|| absent(format_args!("the key form {id}")))?;
        let key_ids = &mut self.document.tables_mut().key_ids;
        key_ids.set_link(locator, form).map_err(|_| NO_ROOM)
    }

    /// `row`, a group's that `zext/groups` states.
    #[cfg(feature = "session-groups")]
    pub(crate) fn state_group(
        &mut self,
        row: crate::session_groups::GroupRow,
    ) -> Result<(), ZResult> {
        self.document.tables_mut().groups.state(row)
    }

    /// The dictionary `ids` and the nodes `holders` stated to hold it.
    #[cfg(feature = "shared-key-ids")]
    pub(crate) fn state_key_ids(
        &mut self,
        ids: &[(wz_session_core::wire_id::ExprId, &str)],
        holders: Vec<u128>,
    ) -> Result<(), ZResult> {
        use wz_session_core::shared_key_ids::{KeyIds, KeyIdsRefused};
        if !ids.is_empty() {
            let ids = KeyIds::new(ids.iter().copied()).map_err(|refused| match refused {
                KeyIdsRefused::NoRoom => NO_ROOM,
                refused => {
                    wz_session_core::diag_error!("the open table's key numbers: {refused}");
                    crate::result::Z_ERR_CONFIG_INVALID_VALUE
                }
            })?;
            self.document.tables_mut().key_ids.ids = Some(ids);
        }
        if !holders.is_empty() {
            #[cfg(feature = "group-key-form")]
            {
                use wz_session_core::shared_key_ids::ListHolders;
                self.document.tables_mut().key_ids.holders =
                    ListHolders::new(holders).map_err(|_| NO_ROOM)?;
            }
            #[cfg(not(feature = "group-key-form"))]
            return Err(absent_part(Part::KeyHolders));
        }
        Ok(())
    }

    /// Whether what the table stated is what an open composes, judged as a document's is.
    pub(crate) fn judge_stated(&self) -> Result<(), ZResult> {
        super::judge_document(self)
    }
}

/// The address `address` is, one a document's `zext/owned-address` may state.
fn owned_address(address: &[u8]) -> Result<[u8; 4], ZResult> {
    let address = match (<[u8; 4]>::try_from(address), address.len()) {
        (Ok(address), _) => address,
        (Err(_), 16) => return Err(absent(format_args!("an own address of IPv6"))),
        (Err(_), _) => return Err(NO_TABLE),
    };
    wz_session_core::zid_derivation::admit_address(address).map_err(|refused| {
        wz_session_core::diag_error!("the node's own address: {refused}");
        crate::result::Z_ERR_CONFIG_INVALID_VALUE
    })?;
    Ok(address)
}

/// The set of links `row` states: a set of nothing is none.
#[cfg(feature = "entity-link-table")]
fn link_set(row: &Row<'_>) -> Result<crate::link_table::StatedSet, ZResult> {
    let slots = row.long(0);
    let mut groups = row.rows(1).peekable();
    if slots == 0 && groups.peek().is_none() {
        return Err(NO_TABLE);
    }
    #[cfg(feature = "named-link-sets")]
    {
        let mut named = Vec::new();
        for group in groups {
            let id = wz_session_core::link_restriction::LinkName::new(group?.text(0))
                .map_err(|_| NO_TABLE)?;
            push_heap_row(&mut named, id).map_err(|_| NO_ROOM)?;
        }
        Ok(crate::link_table::StatedSet {
            slots,
            groups: named,
        })
    }
    #[cfg(not(feature = "named-link-sets"))]
    match groups.next() {
        Some(_) => Err(absent(format_args!("a set of links that names a group"))),
        None => Ok(crate::link_table::StatedSet { slots }),
    }
}

/// What a config states of its policies and of its document, each layer over the one below as an open
/// reads them.
#[cfg(feature = "open-table-tool")]
pub(crate) struct StatedView<'c> {
    /// The profile in force.
    pub(crate) profile: Option<&'static str>,
    /// Each policy stated, by its id with its value's.
    pub(crate) policies: Vec<(&'static str, &'static str)>,
    /// Each limit stated.
    pub(crate) limits: Vec<(&'static str, LimitValue)>,
    pub(crate) transport: Option<DocumentTransport>,
    pub(crate) owned_address: Option<[u8; 4]>,
    pub(crate) waits: crate::session::StatedWaits,
    #[cfg(feature = "gossip")]
    pub(crate) gossip: crate::gossip::DocumentGossip,
    pub(crate) protections: crate::protections::Protections,
    #[cfg(feature = "key-wire-forms")]
    pub(crate) key_ids: &'c wz_session_core::shared_key_ids::KeyIdsAtOpen,
    #[cfg(feature = "entity-link-table")]
    pub(crate) link_sets: &'c [crate::link_table::StatedSet],
    #[cfg(feature = "session-groups")]
    pub(crate) groups: &'c [crate::session_groups::GroupRow],
    #[cfg(feature = "config-e2e")]
    pub(crate) e2e: Option<&'c crate::config_e2e::E2eStatement>,
    of: core::marker::PhantomData<&'c ()>,
}

#[cfg(feature = "open-table-tool")]
impl PolicyStatements {
    /// Each policy an open decides, then each limit, that one of these statements runs under, by its id
    /// with its value.
    pub(crate) fn each_value(
        &self,
        mut write: impl FnMut(Part, &'static str, &dyn core::fmt::Display) -> core::fmt::Result,
    ) -> core::fmt::Result {
        let policy = self.policy();
        // A table states no policy the build alone decides.
        let decided_at_open = |entry: &&PolicyEntry| entry.binding() != Binding::Build;
        for entry in POLICIES.iter().filter(decided_at_open) {
            write(Part::Policies, entry.id(), &entry.value_in(policy.get()))?;
        }
        let mut limits = crate::session::opening_limits();
        self.write_limits(&mut limits);
        for entry in &SESSION_LIMITS {
            write(Part::Limits, entry.id(), &entry.value_in(&limits))?;
        }
        Ok(())
    }

    /// [`StatedView`] of these statements, `None` where the heap has no room for it.
    pub(crate) fn view(&self) -> Option<StatedView<'_>> {
        // Destructured whole, so a member one of them gains is refused here until a table holds it.
        let Self {
            profile: _,
            document,
            stated,
        } = self;
        let DocumentRows {
            said,
            limits,
            #[cfg(any(
                feature = "key-wire-forms",
                feature = "entity-link-table",
                feature = "session-groups",
                feature = "config-e2e"
            ))]
                tables: _,
        } = document;
        let DocumentSaid {
            profile: _,
            transport,
            owned_address,
            waits,
            #[cfg(feature = "gossip")]
            gossip,
            protections,
            // What the document states to no effect is no statement of the config's.
            #[cfg(feature = "log-sink")]
                unread: _,
        } = *said;
        #[cfg(any(
            feature = "key-wire-forms",
            feature = "entity-link-table",
            feature = "session-groups",
            feature = "config-e2e"
        ))]
        let super::DocumentTables {
            #[cfg(feature = "key-wire-forms")]
            key_ids,
            #[cfg(feature = "entity-link-table")]
            link_sets,
            #[cfg(feature = "session-groups")]
            groups,
            #[cfg(feature = "config-e2e")]
            e2e,
        } = document.tables();
        let mut policies = Vec::new();
        let layers = [stated.of_document(), stated.of_doors()];
        for entry in &super::POLICIES {
            // A policy is stated by one of the two: what a door states is not the document's.
            let mut values = layers.iter().filter_map(|layer| layer.value_of(entry.id()));
            if let Some(value) = values.next() {
                push_heap_row(&mut policies, (entry.id(), value)).ok()?;
            }
        }
        let mut stated_limits = Vec::new();
        for limit in limits.statements() {
            push_heap_row(&mut stated_limits, limit).ok()?;
        }
        Some(StatedView {
            profile: self.profile_in_force().map(|profile| profile.id()),
            policies,
            limits: stated_limits,
            transport,
            owned_address,
            waits,
            #[cfg(feature = "gossip")]
            gossip,
            protections,
            #[cfg(feature = "key-wire-forms")]
            key_ids,
            #[cfg(feature = "entity-link-table")]
            link_sets,
            #[cfg(feature = "session-groups")]
            groups: groups.rows(),
            #[cfg(feature = "config-e2e")]
            e2e: e2e.as_deref(),
            of: core::marker::PhantomData,
        })
    }
}
