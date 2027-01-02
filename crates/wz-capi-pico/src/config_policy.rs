// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `zext_config_set_policy`, `zext_config_set_profile` and `zext_config_apply_document`: the policies
//! and the limits a config states for the session [`z_open`](crate::session::z_open) opens from
//! it.
//!
//! pico's config is a set of numbered keys and has none for wz's policies, so these are doors wz
//! has and zenoh-pico does not: `zext_*`, declared in `zext.h`. The first two are in a build
//! with the `config-policy` capability, which a build that names nothing has and the zenoh-pico
//! preset leaves out; `zext_config_apply_document` is in a build with the `config-document` capability,
//! since it links a JSON5 reader. An MCU image whose domain of a policy holds one value refuses
//! every other value of it by name.
//!
//! A build without `config-policy` has no statement to resolve: its config states nothing of its
//! policies, and a session opens under the build's policies and limits, with no resolver linked.
//!
//! What the doors state is kept in the config (`PolicyStatements`), and an open composes its
//! policies once, lowest first ([`StatedPolicies`]), or reads the image's own where the config
//! states none; what the composition answers is what
//! [`policy_document::resolve_document_under`] does, the reader the other ABIs compose a document
//! and their open's statements with:
//!
//! 1. the build defaults;
//! 2. the profile `zext_config_set_profile` named, else the one the document names;
//! 3. the `zext/policies` of the document `zext_config_apply_document` was handed
//!    ([`policy_document::Origin::Document`]);
//! 4. the statements of `zext_config_set_policy` ([`policy_document::Origin::Api`]).
//!
//! The `zext/limits` of the document are written by the open over the profile's and the limits a session
//! of this ABI opens under (`crate::session::opening_limits`, zenoh-pico's): a pico session holds
//! no runtime's limits, so a runtime's limit the document states is refused, as a limit the build
//! does not have is.
//!
//! The runtime is the process's (`wz_session_core::process_limits`): its limits are stated by
//! `zext_runtime_limits_apply_document`, from the `zext/limits` of a document of their own, before the
//! first machine of the process that reads them is made.
//!
//! Each door refuses what the open would, with `Z_ERR_CONFIG_INVALID_VALUE`, and leaves the config
//! as it was: a statement is judged by its own row of the build's table, a profile by the build, and
//! a document's key ids by the one limit they are counted against, so the open refuses none of it.
//! The document is the zenoh JSON5 document the zenoh-c ABI reads: its `zext` member states
//! the policies here, so one document gives both ABIs the same policies, and its other members are
//! written to a config's keys (`crate::config_members`).
//!
//! [`policy_document::resolve_document_under`]: wz_session_core::policy_document::resolve_document_under
//! [`StatedPolicies`]: wz_session_core::stated_policies::StatedPolicies
//! [`policy_document::Origin::Document`]: wz_session_core::policy_document::Origin::Document
//! [`policy_document::Origin::Api`]: wz_session_core::policy_document::Origin::Api

#[cfg(feature = "config-document")]
mod kept;
#[cfg(feature = "open-table")]
mod table;

#[cfg(feature = "config-policy")]
use core::ffi::{c_char, CStr};

#[cfg(all(feature = "config-document", feature = "entity-link-table"))]
use wz_session_core::bounded::push_heap_row;
#[cfg(feature = "config-document")]
use wz_session_core::caps;
#[cfg(feature = "config-document")]
use wz_session_core::diag::Doublings;
#[cfg(feature = "config-document")]
use wz_session_core::json5_lex::Json5Error;
#[cfg(all(feature = "config-document", feature = "gossip"))]
use wz_session_core::json5_lex::Json5Keyword;
#[cfg(all(feature = "config-document", feature = "gossip"))]
use wz_session_core::json5_lex::Json5Str;
#[cfg(feature = "config-document")]
use wz_session_core::json5_lex::Lexer;
#[cfg(feature = "config-document")]
use wz_session_core::json5_rows::Refused;
#[cfg(all(feature = "config-document", feature = "gossip"))]
use wz_session_core::json5_rows::{after_element, first, next_element, open_list};
#[cfg(all(
    feature = "config-document",
    any(feature = "gossip", feature = "config-e2e")
))]
use wz_session_core::json5_rows::{after_member, open_object};
#[cfg(all(
    feature = "config-document",
    any(feature = "entity-link-table", feature = "session-groups")
))]
use wz_session_core::json5_rows::{read_rows, RowMember, RowValue};
#[cfg(feature = "config-document")]
use wz_session_core::limit_binding::{LimitValue, UNBOUNDED};
use wz_session_core::limits::SessionLimits;
#[cfg(feature = "config-document")]
use wz_session_core::limits::{RuntimeLimits, RUNTIME_LIMITS, RUNTIME_LIMIT_COUNT};
use wz_session_core::policy::SessionPolicy;
#[cfg(all(test, feature = "config-policy"))]
use wz_session_core::policy::POLICIES;
#[cfg(feature = "config-policy")]
use wz_session_core::policy::PROFILE_COUNT;
#[cfg(all(test, feature = "config-document"))]
use wz_session_core::policy_document::PolicySet;
#[cfg(feature = "config-policy")]
use wz_session_core::policy_document::Profile;
#[cfg(test)]
use wz_session_core::policy_document::Resolved;
#[cfg(all(test, feature = "config-policy"))]
use wz_session_core::policy_document::Stated;
#[cfg(all(feature = "config-policy", any(test, feature = "config-document")))]
use wz_session_core::policy_document::{self, Overrides};
#[cfg(feature = "config-document")]
use wz_session_core::policy_document::{
    DocumentLayers, LimitNotAdmitted, LimitSet, LimitStatement, StatedLimits,
};
#[cfg(feature = "config-document")]
use wz_session_core::policy_document::{DocumentTransport, DOCUMENT_VERSION};
#[cfg(feature = "config-policy")]
use wz_session_core::stated_policies::StatedPolicies;

#[cfg(feature = "config-policy")]
use crate::abi::z_loaned_config_t;
#[cfg(feature = "config-policy")]
use crate::config::stating;
#[cfg(all(feature = "config-policy", any(test, feature = "config-document")))]
use crate::config::ConfigState;
#[cfg(all(feature = "config-document", wz_document_rows))]
use crate::config_members::RowsForm;
#[cfg(all(feature = "config-document", feature = "log-sink"))]
use crate::config_members::Unread;
#[cfg(all(feature = "config-document", feature = "gossip"))]
use crate::config_members::{at_keyword, read_null, KnownRoom};
#[cfg(feature = "config-document")]
use crate::config_members::{code_of, DocumentKeys, OneValue, ReadsRows, ValueForm};
#[cfg(feature = "config-document")]
use crate::ffi::guarded;
#[cfg(feature = "config-document")]
use crate::protections::{Guard, Protections};
#[cfg(any(test, feature = "config-policy", feature = "key-wire-forms"))]
use crate::result::ZResult;
#[cfg(feature = "config-document")]
use crate::result::Z_EINVAL;
#[cfg(all(feature = "config-policy", any(test, feature = "config-document")))]
use crate::result::Z_OK;
#[cfg(feature = "config-policy")]
use crate::result::{Z_ERR_CONFIG_INVALID_VALUE, Z_ERR_NULL};
use crate::session::OPENING_POLICY;

/// The policies an open of a config runs under ([`PolicyStatements::policy`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum OpenPolicy {
    /// Those the image holds, of a config that states no policy.
    Held(&'static SessionPolicy),
    /// Those composed of what the config and how its session is driven state.
    #[cfg(any(
        feature = "config-policy",
        all(feature = "concurrent-reads", feature = "config-drive")
    ))]
    Composed(SessionPolicy),
}

impl OpenPolicy {
    /// The policies, where this or the image holds them.
    pub(crate) fn get(&self) -> &SessionPolicy {
        match self {
            Self::Held(held) => held,
            #[cfg(any(
                feature = "config-policy",
                all(feature = "concurrent-reads", feature = "config-drive")
            ))]
            Self::Composed(composed) => composed,
        }
    }
}

/// What a config's doors stated about its policies, each judged by the door that took it: the
/// profile, the policies and the limits as the build's own rows and values, which an open writes
/// over the build's. Of a build without the doors it is a type of no size that states nothing, so
/// the open runs a session under the build's policies and limits and links no resolver of a
/// statement.
#[derive(Default)]
pub(crate) struct PolicyStatements {
    /// The profile `zext_config_set_profile` named; it replaces the profile the document names.
    #[cfg(feature = "config-policy")]
    profile: Option<&'static Profile>,
    /// What the `zext` member of the document `zext_config_apply_document` was handed states.
    #[cfg(feature = "config-document")]
    document: DocumentRows,
    /// The policies the document states and those of `zext_config_set_policy` over them.
    #[cfg(feature = "config-policy")]
    stated: StatedPolicies,
}

impl PolicyStatements {
    /// These statements again, or `None` where the heap has no room for a table of them.
    pub(crate) fn try_copy(&self) -> Option<Self> {
        Some(Self {
            #[cfg(feature = "config-policy")]
            profile: self.profile,
            #[cfg(feature = "config-document")]
            document: self.document.try_copy()?,
            #[cfg(feature = "config-policy")]
            stated: self.stated,
        })
    }

    /// A config that stated nothing: what a scout opens under, and the tests.
    #[cfg(test)]
    pub(crate) fn none() -> Self {
        Self::default()
    }
}

#[cfg(not(feature = "config-policy"))]
impl PolicyStatements {
    /// The policies a session of this ABI opens under, which no statement can move here.
    #[inline(always)]
    pub(crate) fn policy(&self) -> OpenPolicy {
        OpenPolicy::Held(&OPENING_POLICY)
    }

    /// `limits` as they are: no statement can move them here.
    #[inline(always)]
    pub(crate) fn write_limits(&self, _limits: &mut SessionLimits) {}

    /// The snapshots a session of this ABI opens under, with no layer over them.
    #[cfg(test)]
    pub(crate) fn compose(&self) -> Result<Resolved, ZResult> {
        let mut resolved = Resolved::unchanged(OPENING_POLICY);
        resolved.limits.session = crate::session::opening_limits();
        Ok(resolved)
    }

    /// No key ids: a config handed no document states none, and only `config-document`, which
    /// brings the doors, hands one.
    #[cfg(feature = "key-wire-forms")]
    pub(crate) fn document_key_ids(
        &self,
    ) -> Result<wz_session_core::shared_key_ids::KeyIdsAtOpen, ZResult> {
        Ok(Default::default())
    }

    /// No table: a config handed no document states none.
    #[cfg(any(
        feature = "key-wire-forms",
        feature = "link-settings",
        feature = "session-groups"
    ))]
    #[inline(always)]
    pub(crate) fn document_states_tables(&self) -> bool {
        false
    }

    /// No wait: a config handed no document states none.
    #[inline(always)]
    pub(crate) fn document_waits(&self) -> crate::session::StatedWaits {
        Default::default()
    }

    /// No address of the node's own: a config handed no document states none, and only
    /// `config-document`, which brings the doors, hands one.
    #[inline(always)]
    pub(crate) fn document_owned_address(&self) -> Option<[u8; 4]> {
        None
    }

    /// Whether the document states what the open has a question about: a config handed no document
    /// states nothing.
    #[cfg(feature = "app-transport")]
    #[inline(always)]
    pub(crate) fn document_asks_at_open(&self, _program_transport: bool) -> bool {
        false
    }

    /// No transport: a config handed no document states none.
    #[cfg(feature = "app-transport")]
    pub(crate) fn document_transport(
        &self,
    ) -> Option<wz_session_core::policy_document::DocumentTransport> {
        None
    }

    /// No key of `scouting/gossip`: a config handed no document states none.
    #[cfg(feature = "gossip")]
    pub(crate) fn document_gossip(&self) -> crate::gossip::DocumentGossip {
        Default::default()
    }
    /// No group row: a config handed no document states none.
    #[cfg(feature = "session-groups")]
    pub(crate) fn document_groups(&self) -> &[crate::session_groups::GroupRow] {
        &[]
    }

    /// No group row, and so nothing that admits one.
    #[cfg(feature = "session-groups")]
    pub(crate) fn document_groups_admission(&self) -> Option<crate::session_groups::AdmitGroups> {
        None
    }
}

/// What a session of this ABI opens under that names a profile and states no policy, a row for each
/// profile of the build by its place ([`Profile::place`]): made when the build is compiled, so no
/// door and no open composes a profile.
#[cfg(feature = "config-policy")]
static UNDER_PROFILES: [SessionPolicy; PROFILE_COUNT] = Profile::each_over(OPENING_POLICY);

/// The row of `profile` ([`UNDER_PROFILES`]); what a session of this ABI opens under without one.
#[cfg(feature = "config-policy")]
fn under(profile: Option<&'static Profile>) -> &'static SessionPolicy {
    profile
        .and_then(|profile| UNDER_PROFILES.get(profile.place()))
        .unwrap_or(&OPENING_POLICY)
}

#[cfg(feature = "config-policy")]
impl PolicyStatements {
    /// The policies an open of the config runs under: what it states over the profile in force, or
    /// the image's row of that profile where it states none.
    pub(crate) fn policy(&self) -> OpenPolicy {
        let base = under(self.profile_in_force());
        match self.stated.over(base) {
            Some(composed) => OpenPolicy::Composed(composed),
            None => OpenPolicy::Held(base),
        }
    }

    /// The limits the profile in force and the document over it state, written over `limits`, the
    /// snapshot of a session's.
    pub(crate) fn write_limits(&self, limits: &mut SessionLimits) {
        if let Some(profile) = self.profile_in_force() {
            profile.write_limits(limits);
        }
        #[cfg(feature = "config-document")]
        self.document.limits.write_over(limits);
    }

    /// The profile a door named, else the document's.
    fn profile_in_force(&self) -> Option<&'static Profile> {
        #[cfg(feature = "config-document")]
        let of_document = self.document.said.profile;
        #[cfg(not(feature = "config-document"))]
        let of_document = None;
        self.profile.or(of_document)
    }

    /// The key ids the document states counted against the `MAX_SHARED_KEY_IDS` an open composes of
    /// the layers, or `Z_ERR_CONFIG_INVALID_VALUE`: the one thing of a layer that another layer
    /// moves, so a door that changes a profile or a limit asks it, and composes nothing.
    fn check_key_ids(&self) -> Result<(), ZResult> {
        #[cfg(all(feature = "config-document", feature = "shared-key-ids"))]
        if let Some(ids) = &self.document.tables().key_ids.ids {
            let quota = self
                .document
                .limits
                .max_shared_key_ids(self.profile_in_force(), &crate::session::opening_limits());
            ids.within(quota)
                .map_err(|refused| document_refused_for(format_args!("{refused}")))?;
        }
        Ok(())
    }

    /// What a session of this ABI opens under with the layers over it, resolved again from the
    /// statements by their ids with where each value came from, which this ABI reports nowhere: the
    /// tests' alone. What an open reads ([`Self::policy`], [`Self::write_limits`]) is held here to
    /// be what the resolution answers, so every test that reads the record reads what an open runs
    /// under too.
    #[cfg(test)]
    pub(crate) fn compose(&self) -> Result<Resolved, ZResult> {
        let resolved = self.compose_recorded()?;
        let mut limits = crate::session::opening_limits();
        self.write_limits(&mut limits);
        assert_eq!(
            *self.policy().get(),
            resolved.policy,
            "the open runs under the record's policies"
        );
        assert_eq!(limits, resolved.limits.session, "and the record's limits");
        Ok(resolved)
    }

    /// [`Self::compose`] as the record resolves it alone.
    #[cfg(test)]
    fn compose_recorded(&self) -> Result<Resolved, ZResult> {
        let base = policy_document::Base {
            policy: OPENING_POLICY,
            session_limits: crate::session::opening_limits(),
            runtime_limits: None,
        };
        let doors = self.stated.of_doors();
        let overrides = Overrides {
            profile: self.profile,
            statements: Stated::Set(&doors),
            ..Overrides::default()
        };
        #[cfg(feature = "config-document")]
        if !self.document.states_nothing() || self.stated.document_states() {
            let statements = self.stated.of_document();
            return self.document.resolve_under(base, &statements, overrides);
        }
        // A config handed no document is resolved as one with no `zext` member, without the reader
        // of a document (`policy_document::resolve_under`), which a build with no document door
        // then does not link.
        policy_document::resolve_under(base, overrides).map_err(|_| Z_ERR_CONFIG_INVALID_VALUE)
    }

    /// Whether the config holds nothing of a document: none was handed, or one that states nothing.
    #[cfg(feature = "config-document")]
    fn holds_no_document(&self) -> bool {
        self.document.hold_nothing() && !self.stated.document_states()
    }

    /// What the documents the config was handed ask its session to be protected by.
    #[cfg(feature = "config-document")]
    pub(crate) fn protections(&self) -> Protections {
        self.document.said.protections
    }

    /// The members of those documents that no reader reads.
    #[cfg(all(feature = "config-document", feature = "log-sink"))]
    pub(crate) fn document_unread(&self) -> Unread {
        self.document.said.unread
    }

    /// The places in `POLICIES` of the policies the config states, by its document or a door of the
    /// caller, a bit each.
    #[cfg(feature = "log-sink")]
    pub(crate) fn stated_policies(&self) -> u128 {
        self.stated.stated_places()
    }

    /// The places in `SESSION_LIMITS` of the limits its document states, a bit each.
    #[cfg(all(feature = "config-document", feature = "log-sink"))]
    pub(crate) fn stated_limits(&self) -> u128 {
        self.document.limits.stated_places()
    }

    /// The document let go, what the caller's own doors state staying.
    #[cfg(feature = "config-document")]
    fn leave_document(&mut self) {
        self.document = DocumentRows::default();
        self.stated.leave_document();
    }

    /// The members of the document `text` that state a session's policies, read into the config,
    /// which holds none, and every other into `keys` ([`read_document_text`]), beside the dictionary
    /// `live` the process holds.
    #[cfg(feature = "config-document")]
    fn read_document<'t>(
        &mut self,
        text: &'t str,
        keys: &mut DocumentKeys<'t>,
        live: LiveIds<'_>,
    ) -> Result<(), ZResult> {
        debug_assert!(self.holds_no_document(), "the rows state one document");
        let of = DocumentOf::Session(&mut self.stated);
        read_document_text(
            text,
            Some(keys),
            RowsReader::of(&mut self.document, of, live),
        )
    }

    /// The key ids the `zext/key-ids` of the document `zext_config_apply_document` was handed states,
    /// which its door read, or none when the config was handed no document.
    #[cfg(feature = "key-wire-forms")]
    pub(crate) fn document_key_ids(
        &self,
    ) -> Result<wz_session_core::shared_key_ids::KeyIdsAtOpen, ZResult> {
        #[cfg(feature = "config-document")]
        let stated = match &self.document.tables {
            Some(tables) => tables
                .key_ids
                .try_copy()
                .map_err(|_| crate::result::Z_ERR_SYSTEM_OUT_OF_MEMORY)?,
            None => Default::default(),
        };
        #[cfg(not(feature = "config-document"))]
        let stated = Default::default();
        Ok(stated)
    }

    /// The sets the `zext/link-sets` of the document `zext_config_apply_document` was handed
    /// states, in its order, which its door read; none when the config was handed no document.
    #[cfg(all(feature = "config-document", feature = "entity-link-table"))]
    pub(crate) fn document_link_sets(&self) -> &[crate::link_table::StatedSet] {
        &self.document.tables().link_sets
    }

    /// The group rows the `zext/groups` of the document `zext_config_apply_document` was handed
    /// states, which its door read, in its order.
    #[cfg(all(feature = "config-document", feature = "session-groups"))]
    pub(crate) fn document_groups(&self) -> &[crate::session_groups::GroupRow] {
        self.document.tables().groups.rows()
    }

    /// What admits those rows, none where the document states none.
    #[cfg(all(feature = "config-document", feature = "session-groups"))]
    pub(crate) fn document_groups_admission(&self) -> Option<crate::session_groups::AdmitGroups> {
        self.document.tables().groups.admission()
    }

    /// See the twin with the document door: a build without it hands no document, so it states
    /// no group row.
    #[cfg(all(not(feature = "config-document"), feature = "session-groups"))]
    pub(crate) fn document_groups(&self) -> &[crate::session_groups::GroupRow] {
        &[]
    }

    /// No group row, and so nothing that admits one.
    #[cfg(all(not(feature = "config-document"), feature = "session-groups"))]
    pub(crate) fn document_groups_admission(&self) -> Option<crate::session_groups::AdmitGroups> {
        None
    }

    /// The node's own address the `zext/owned-address` of the document `zext_config_apply_document` was
    /// handed states, which its door read, or none when the config was handed no document.
    #[cfg(feature = "config-document")]
    pub(crate) fn document_owned_address(&self) -> Option<[u8; 4]> {
        self.document.said.owned_address
    }

    /// The waits of a congested queue the document `zext_config_apply_document` was handed states,
    /// which its door read, or none when the config was handed no document.
    #[cfg(feature = "config-document")]
    pub(crate) fn document_waits(&self) -> crate::session::StatedWaits {
        self.document.said.waits
    }

    /// See the twin with the document door: a build without it hands no document, so it states
    /// no wait.
    #[cfg(not(feature = "config-document"))]
    pub(crate) fn document_waits(&self) -> crate::session::StatedWaits {
        Default::default()
    }

    /// What the `zext/e2e` of the document `zext_config_apply_document` was handed states, which
    /// its door read and judged, or none when the config was handed no document or one without it.
    #[cfg(feature = "config-e2e")]
    pub(crate) fn document_e2e(&self) -> Option<&crate::config_e2e::E2eStatement> {
        self.document.tables().e2e.as_deref()
    }

    /// See the twin with the document door: a build without it hands no document, so it states
    /// no address.
    #[cfg(not(feature = "config-document"))]
    pub(crate) fn document_owned_address(&self) -> Option<[u8; 4]> {
        None
    }

    /// The keys the `scouting/gossip` of the document `zext_config_apply_document` was handed
    /// states, which its door read, or none when the config was handed no document.
    #[cfg(all(feature = "gossip", feature = "config-document"))]
    pub(crate) fn document_gossip(&self) -> crate::gossip::DocumentGossip {
        self.document.said.gossip
    }

    /// See the twin with the document door: a build without it hands no document, so it states
    /// none of the keys.
    #[cfg(all(feature = "gossip", not(feature = "config-document")))]
    pub(crate) fn document_gossip(&self) -> crate::gossip::DocumentGossip {
        Default::default()
    }

    /// Whether a member of the document `zext_config_apply_document` was handed made its tables
    /// ([`DocumentRows::tables`]).
    #[cfg(any(
        feature = "key-wire-forms",
        feature = "link-settings",
        feature = "session-groups"
    ))]
    #[inline]
    pub(crate) fn document_states_tables(&self) -> bool {
        #[cfg(all(
            feature = "config-document",
            any(feature = "key-wire-forms", feature = "session-groups")
        ))]
        return self.document.tables.is_some();
        // Without a document, or with one that states neither key ids nor groups, no table of it is
        // the open's to admit.
        #[cfg(not(all(
            feature = "config-document",
            any(feature = "key-wire-forms", feature = "session-groups")
        )))]
        false
    }

    /// Whether the document `zext_config_apply_document` was handed states what the open has a
    /// question about (`crate::session::read_asked`), the config handed a transport of the program's
    /// or not (`program_transport`). Its profile and its limits are composed with no question of
    /// their own, its address answers a policy's, and what it states of gossip is a peer's.
    #[cfg(feature = "app-transport")]
    #[inline(always)]
    pub(crate) fn document_asks_at_open(&self, program_transport: bool) -> bool {
        #[cfg(feature = "config-document")]
        {
            // Every row is named, so one added is judged here.
            let DocumentRows {
                said,
                limits: _,
                #[cfg(any(
                    feature = "key-wire-forms",
                    feature = "entity-link-table",
                    feature = "session-groups",
                    feature = "config-e2e"
                ))]
                tables,
            } = &self.document;
            let DocumentSaid {
                profile: _,
                transport,
                owned_address: _,
                waits: _,
                #[cfg(feature = "gossip")]
                    gossip: _,
                // Judged by the open of every config that states one (`crate::protections`).
                protections: _,
                #[cfg(feature = "log-sink")]
                    unread: _,
            } = said;
            let asks =
                transport.is_some_and(|transport| transport.refusal(program_transport).is_some());
            #[cfg(any(
                feature = "key-wire-forms",
                feature = "entity-link-table",
                feature = "session-groups",
                feature = "config-e2e"
            ))]
            let asks = asks || tables.as_ref().is_some_and(DocumentTables::asks_at_open);
            asks
        }
        #[cfg(not(feature = "config-document"))]
        {
            let _ = program_transport;
            false
        }
    }

    /// What the `zext/transport` of the document `zext_config_apply_document` was handed states the
    /// links of the session open on, which the open holds to the transport the config is handed
    /// (`crate::session::transport_refused`); none when the config was handed no document.
    #[cfg(all(feature = "app-transport", feature = "config-document"))]
    pub(crate) fn document_transport(&self) -> Option<DocumentTransport> {
        self.document.said.transport
    }

    /// No transport: a build without the document door is handed no document to state one.
    #[cfg(all(feature = "app-transport", not(feature = "config-document")))]
    pub(crate) fn document_transport(
        &self,
    ) -> Option<wz_session_core::policy_document::DocumentTransport> {
        None
    }

    /// The policy whose id's bytes are `policy` is to take the value whose id's are `value` in the
    /// API layer; an earlier statement of the policy is replaced. One the open's resolution would
    /// refuse is `Z_ERR_CONFIG_INVALID_VALUE`, the code it gives it, and changes nothing: the
    /// layer is judged by the row of each policy it states, so the statement is judged alone
    /// ([`StatedPolicies::admit`]), and what the config stated before stays.
    pub(crate) fn state_policy(&mut self, policy: &[u8], value: &[u8]) -> Result<(), ZResult> {
        if self.stated.admit(&OPENING_POLICY, policy, value) {
            Ok(())
        } else {
            Err(Z_ERR_CONFIG_INVALID_VALUE)
        }
    }

    /// The profile of the build whose id is `id` is the one the sessions start from; a profile
    /// the build does not have, or one that states what the build refuses, is
    /// `Z_ERR_CONFIG_INVALID_VALUE`, the code the open's resolution gives it, and the profile
    /// named before stays. The build judged what it states ([`Profile::composes`]); it states
    /// limits too, which the key ids of a document are counted against.
    fn state_profile(&mut self, id: &str) -> Result<(), ZResult> {
        let found = composed_profile(id).ok_or(Z_ERR_CONFIG_INVALID_VALUE)?;
        let held = self.profile.replace(found);
        let judged = self.check_key_ids();
        if judged.is_err() {
            self.profile = held;
        }
        judged
    }

    /// A statement no door takes, by its policy's id and its value's: a policy only the build
    /// decides, or a value the build's domain leaves out, and in a build that refuses none of its
    /// own, a value no policy has.
    #[cfg(test)]
    pub(crate) fn refused_statement() -> (&'static str, &'static str) {
        use wz_session_core::policy_binding::Binding;
        let of_the_build = POLICIES.iter().find_map(|entry| {
            let value = if entry.binding() == Binding::Build {
                entry.values().get(0)
            } else {
                entry
                    .values()
                    .iter()
                    .find(|value| !entry.domain().contains(value))
            }?;
            Some((entry.id(), value))
        });
        of_the_build.unwrap_or((POLICIES[0].id(), "no-such-value"))
    }
}

/// What the `zext` member of the document `zext_config_apply_document` was handed states, read by the
/// door into the build's own ids with no tree kept: the profile, the statements of `zext/limits`,
/// each held by the build's table, the key ids of `zext/key-ids`, and the node's own address
/// `zext/owned-address` states. Those of `zext/policies` are held with the doors'
/// ([`PolicyStatements::stated`]). `Default` is a document with no `zext`
/// member, which states nothing.
#[cfg(feature = "config-document")]
#[derive(Default)]
struct DocumentRows {
    said: DocumentSaid,
    limits: LimitSet,
    /// The tables it states, none until a member states one: a config that is made, copied and
    /// dropped asks once ([`Self::tables`]).
    #[cfg(any(
        feature = "key-wire-forms",
        feature = "entity-link-table",
        feature = "session-groups",
        feature = "config-e2e"
    ))]
    tables: Option<DocumentTables>,
}

/// What a document states in a value of its own for each member, apart from what lies in rows.
#[cfg(feature = "config-document")]
#[derive(Clone, Copy, Default)]
struct DocumentSaid {
    profile: Option<&'static Profile>,
    /// What `zext/transport` states, which the open judges; a session's statement, so a runtime's
    /// document that states it is refused.
    transport: Option<DocumentTransport>,
    owned_address: Option<[u8; 4]>,
    /// The waits `transport/link/tx/queue/congestion_control` states.
    waits: crate::session::StatedWaits,
    /// What `scouting/gossip` states, which the open resolves for the session's role.
    #[cfg(feature = "gossip")]
    gossip: crate::gossip::DocumentGossip,
    /// What it asks its session to be protected by, which the open judges.
    protections: Protections,
    /// The members it states that no reader reads, which the open tells the log of.
    #[cfg(feature = "log-sink")]
    unread: Unread,
}

#[cfg(feature = "config-document")]
impl DocumentRows {
    /// These rows again, or `None` where the heap has no room for a table of them.
    fn try_copy(&self) -> Option<Self> {
        Some(Self {
            said: self.said,
            limits: self.limits,
            #[cfg(any(
                feature = "key-wire-forms",
                feature = "entity-link-table",
                feature = "session-groups",
                feature = "config-e2e"
            ))]
            tables: match &self.tables {
                Some(tables) => Some(tables.try_copy()?),
                None => None,
            },
        })
    }
}

#[cfg(feature = "config-document")]
impl DocumentSaid {
    /// What stands once this, a document's, is taken over `held`, that of the document before it:
    /// what the `zext` member states is this document's alone, and each value a member beside it
    /// states stands until a document states it again, as a key of the config does.
    fn over(self, held: Self) -> Self {
        // Every value is named, so one added is judged here.
        let Self {
            profile: _,
            transport: _,
            owned_address: _,
            waits,
            #[cfg(feature = "gossip")]
            gossip,
            protections,
            #[cfg(feature = "log-sink")]
            unread,
        } = held;
        Self {
            waits: self.waits.else_held(waits),
            #[cfg(feature = "gossip")]
            gossip: self.gossip.else_held(gossip),
            protections: self.protections.over(protections),
            #[cfg(feature = "log-sink")]
            unread: self.unread.with(unread),
            ..self
        }
    }
}

/// The tables a document states, which its rows own.
#[cfg(all(
    feature = "config-document",
    any(
        feature = "key-wire-forms",
        feature = "entity-link-table",
        feature = "session-groups",
        feature = "config-e2e"
    )
))]
#[derive(Default)]
struct DocumentTables {
    #[cfg(feature = "key-wire-forms")]
    key_ids: wz_session_core::shared_key_ids::KeyIdsAtOpen,
    /// The sets `zext/link-sets` states, in its order: what `zext_config_set_link_sets` lends.
    #[cfg(feature = "entity-link-table")]
    link_sets: alloc::vec::Vec<crate::link_table::StatedSet>,
    /// The rows `zext/groups` states, in its order: what `zext_config_group` adds.
    #[cfg(feature = "session-groups")]
    groups: crate::session_groups::StatedGroups,
    /// What `zext/e2e` states, read and judged once (`crate::config_e2e`), which the config's
    /// clones share.
    #[cfg(feature = "config-e2e")]
    e2e: Option<wz_session_core::kept::Shared<crate::config_e2e::E2eStatement>>,
}

#[cfg(all(
    feature = "config-document",
    any(
        feature = "key-wire-forms",
        feature = "entity-link-table",
        feature = "session-groups",
        feature = "config-e2e"
    )
))]
impl DocumentTables {
    /// These tables again, or `None` where the heap has no room for a row of them.
    fn try_copy(&self) -> Option<Self> {
        Some(Self {
            #[cfg(feature = "key-wire-forms")]
            key_ids: self.key_ids.try_copy().ok()?,
            #[cfg(feature = "entity-link-table")]
            link_sets: crate::link_table::copy_stated(&self.link_sets)?,
            #[cfg(feature = "session-groups")]
            groups: self.groups.try_copy()?,
            #[cfg(feature = "config-e2e")]
            e2e: self.e2e.clone(),
        })
    }
}

#[cfg(all(
    feature = "app-transport",
    feature = "config-document",
    any(
        feature = "key-wire-forms",
        feature = "entity-link-table",
        feature = "session-groups",
        feature = "config-e2e"
    )
))]
impl DocumentTables {
    /// Whether a row of them is one the open has a question about: a set or a group. The key ids are
    /// admitted whether or not the open asks, and `zext/e2e` was judged as the document was read.
    #[inline(always)]
    fn asks_at_open(&self) -> bool {
        // Every table is named, so one added is judged here.
        let Self {
            #[cfg(feature = "key-wire-forms")]
                key_ids: _,
            #[cfg(feature = "entity-link-table")]
            link_sets,
            #[cfg(feature = "session-groups")]
            groups,
            #[cfg(feature = "config-e2e")]
                e2e: _,
        } = self;
        let asks = false;
        #[cfg(feature = "entity-link-table")]
        let asks = asks | !link_sets.is_empty();
        #[cfg(feature = "session-groups")]
        let asks = asks | !groups.rows().is_empty();
        asks
    }
}

/// The limits of a runtime the `zext/limits` of a runtime's document states, each once, in the
/// document's order: what `zext_runtime_limits_apply_document` resolves over the build's. Each id is
/// the build's own, from its table, so the rows keep no text of the document, and the table has a
/// row for each, so they never run out.
#[cfg(feature = "config-document")]
struct RuntimeRows {
    stated: [LimitStatement<'static>; RUNTIME_LIMIT_COUNT],
    len: usize,
}

#[cfg(feature = "config-document")]
impl RuntimeRows {
    /// Rows that state nothing.
    const fn new() -> Self {
        Self {
            stated: [LimitStatement::new("", LimitValue::Unbounded); RUNTIME_LIMIT_COUNT],
            len: 0,
        }
    }

    /// What the rows state, in the document's order.
    fn stated(&self) -> &[LimitStatement<'static>] {
        self.stated.get(..self.len).unwrap_or_default()
    }

    /// `limit`, an id of the build's table, is to take `value`; a limit stated twice is refused,
    /// as the resolution refuses a limit a layer states twice.
    fn state(&mut self, limit: &'static str, value: LimitValue) -> Result<(), Refused> {
        if self.stated().iter().any(|held| held.limit == limit) {
            return Err(Refused::Value);
        }
        let (Some(row), Some(next)) = (self.stated.get_mut(self.len), self.len.checked_add(1))
        else {
            return Err(Refused::Value);
        };
        *row = LimitStatement::new(limit, value);
        self.len = next;
        Ok(())
    }

    /// The runtime's limits the rows state over the build's, as a node resolves a document that
    /// states them and nothing else ([`policy_document::resolve_layers_into`]), or
    /// `Z_ERR_CONFIG_INVALID_VALUE`.
    fn resolve(&self) -> Result<RuntimeLimits, ZResult> {
        let layers = DocumentLayers {
            limits: StatedLimits::Read(self.stated()),
            ..DocumentLayers::default()
        };
        // A node's snapshots: the session's two are written and dropped, as the rows state only
        // the runtime's.
        let mut policy = SessionPolicy::defaults();
        let mut session = SessionLimits::defaults();
        let mut runtime = RuntimeLimits::defaults();
        policy_document::resolve_layers_into(
            layers,
            Overrides::default(),
            &mut policy,
            &mut session,
            Some(&mut runtime),
        )
        .map_err(|_| {
            document_refused_for(format_args!(
                "a limit it states is past this build's or outside its domain"
            ))
        })?;
        Ok(runtime)
    }
}

/// A boolean key of `scouting/gossip`: `true` or `false`, or `null`, which states nothing.
#[cfg(all(feature = "config-document", feature = "gossip"))]
fn read_flag(lex: &mut Lexer<'_>) -> Result<Option<bool>, Refused> {
    if !at_keyword(lex) {
        return Err(Refused::Value);
    }
    Ok(match lex.keyword()? {
        Json5Keyword::True => Some(true),
        Json5Keyword::False => Some(false),
        Json5Keyword::Null => None,
    })
}

/// The role a member of a mode table names, by zenoh's spelling of it.
#[cfg(all(feature = "config-document", feature = "gossip"))]
fn mode_named(name: &Json5Str<'_>) -> Option<wz_session_core::WhatAmI> {
    use wz_session_core::WhatAmI;
    [WhatAmI::Router, WhatAmI::Peer, WhatAmI::Client]
        .into_iter()
        .find(|mode| name.eq_str(mode.to_str()))
}

/// A list of roles whose `[` is next, each `router`, `peer` or `client`, as the set it names; an
/// empty list names none. `depth` is how deep the list may nest.
#[cfg(all(feature = "config-document", feature = "gossip"))]
fn read_roles(
    lex: &mut Lexer<'_>,
    depth: usize,
) -> Result<wz_router_core::gossip::WhatAmIMatcher, Refused> {
    use wz_session_core::WhatAmI;
    open_list(lex, depth)?;
    let mut roles = wz_router_core::gossip::WhatAmIMatcher::empty();
    while next_element(lex)? {
        if !lex.at_string() {
            return Err(Refused::Value);
        }
        let mut room = KnownRoom::new();
        let text = lex.string()?.text_in(&mut room).ok_or(Refused::Value)?;
        roles = match [WhatAmI::Router, WhatAmI::Peer, WhatAmI::Client]
            .into_iter()
            .find(|mode| text == mode.to_str())
            .ok_or(Refused::Value)?
        {
            WhatAmI::Router => roles.router(),
            WhatAmI::Peer => roles.peer(),
            WhatAmI::Client => roles.client(),
        };
        after_element(lex)?;
    }
    Ok(roles)
}

/// The rows of a mode table whose `{` was read, `first` its first member's name: each row read
/// by `row`, or `null`, which gives that role none, each role once. A member that names no role
/// is refused rather than read as a value for every role, so a misspelt role is not taken for a
/// setting that took effect.
#[cfg(all(feature = "config-document", feature = "gossip"))]
fn read_mode_rows<'t, T: Copy>(
    lex: &mut Lexer<'t>,
    first: Json5Str<'t>,
    mut row: impl FnMut(&mut Lexer<'t>) -> Result<T, Refused>,
) -> Result<crate::gossip::ByMode<T>, Refused> {
    let mut table = crate::gossip::ByMode::default();
    let mut seen = crate::gossip::ByMode::<()>::default();
    let mut next = Some(first);
    while let Some(member) = next {
        let mode = mode_named(&member).ok_or(Refused::Value)?;
        if seen.row_mut(mode).replace(()).is_some() {
            return Err(Refused::Value);
        }
        *table.row_mut(mode) = if read_null(lex)? {
            None
        } else {
            Some(row(lex)?)
        };
        after_member(lex)?;
        next = lex.next_member()?;
    }
    Ok(table)
}

/// `scouting/gossip/target` or `autoconnect`: a list of roles for every role, a `{ router, peer,
/// client }` table of them with at least one row, or `null`. `depth` is how deep the value may
/// nest.
#[cfg(all(feature = "config-document", feature = "gossip"))]
fn read_roles_by_mode(
    lex: &mut Lexer<'_>,
    depth: usize,
) -> Result<crate::gossip::ByMode<wz_router_core::gossip::WhatAmIMatcher>, Refused> {
    if read_null(lex)? {
        return Ok(crate::gossip::ByMode::default());
    }
    if lex.peek() != Some(b'{') {
        return read_roles(lex, depth).map(crate::gossip::ByMode::every);
    }
    // The table and each row's list: two levels.
    if depth < 2 {
        return Err(Refused::Value);
    }
    open_object(lex)?;
    let first = lex.next_member()?.ok_or(Refused::Value)?;
    read_mode_rows(lex, first, |lex| read_roles(lex, depth.saturating_sub(1)))
}

/// A tie-break, `always` or `greater-zid`, by zenoh's spelling of it.
#[cfg(all(feature = "config-document", feature = "gossip"))]
fn read_strategy(
    lex: &mut Lexer<'_>,
) -> Result<wz_router_core::gossip::AutoConnectStrategy, Refused> {
    use wz_router_core::gossip::AutoConnectStrategy;
    if !lex.at_string() {
        return Err(Refused::Value);
    }
    let mut room = KnownRoom::new();
    let text = lex.string()?.text_in(&mut room).ok_or(Refused::Value)?;
    AutoConnectStrategy::ALL
        .iter()
        .copied()
        .find(|strategy| text == strategy.to_config_str())
        .ok_or(Refused::Value)
}

/// The rest of a `{ to_router, to_peer, to_client }` table whose `{` was read, `next` its first
/// member's name or `None` for one with none: a tie-break per target role, each once.
#[cfg(all(feature = "config-document", feature = "gossip"))]
fn read_targets<'t>(
    lex: &mut Lexer<'t>,
    mut next: Option<Json5Str<'t>>,
) -> Result<wz_router_core::gossip::AutoConnectStrategies, Refused> {
    let (mut to_router, mut to_peer, mut to_client) = (None, None, None);
    while let Some(member) = next {
        let slot = if member.eq_str("to_router") {
            &mut to_router
        } else if member.eq_str("to_peer") {
            &mut to_peer
        } else if member.eq_str("to_client") {
            &mut to_client
        } else {
            return Err(Refused::Value);
        };
        if slot.replace(read_strategy(lex)?).is_some() {
            return Err(Refused::Value);
        }
        after_member(lex)?;
        next = lex.next_member()?;
    }
    Ok(wz_router_core::gossip::AutoConnectStrategies::PerTarget {
        to_router,
        to_peer,
        to_client,
    })
}

/// One role's tie-break: a strategy for every target, or a table of them per target. `depth` is
/// how deep the value may nest.
#[cfg(all(feature = "config-document", feature = "gossip"))]
fn read_strategies(
    lex: &mut Lexer<'_>,
    depth: usize,
) -> Result<wz_router_core::gossip::AutoConnectStrategies, Refused> {
    if lex.peek() != Some(b'{') {
        return read_strategy(lex).map(wz_router_core::gossip::AutoConnectStrategies::Unique);
    }
    if depth == 0 {
        return Err(Refused::Value);
    }
    open_object(lex)?;
    let first = lex.next_member()?;
    read_targets(lex, first)
}

/// `scouting/gossip/autoconnect_strategy`: one role's tie-break for every role, a `{ router, peer,
/// client }` table of them, or `null`. Only the first member's name tells the two tables apart, a
/// role's name opening a table of roles and a `to_` name one of targets, as zenoh reads a table of
/// roles first and one of targets where that fails. `depth` is how deep the value may nest.
#[cfg(all(feature = "config-document", feature = "gossip"))]
fn read_strategies_by_mode(
    lex: &mut Lexer<'_>,
    depth: usize,
) -> Result<crate::gossip::ByMode<wz_router_core::gossip::AutoConnectStrategies>, Refused> {
    if read_null(lex)? {
        return Ok(crate::gossip::ByMode::default());
    }
    if lex.peek() != Some(b'{') {
        return read_strategies(lex, depth).map(crate::gossip::ByMode::every);
    }
    if depth == 0 {
        return Err(Refused::Value);
    }
    open_object(lex)?;
    match lex.next_member()? {
        Some(first) if mode_named(&first).is_some() => read_mode_rows(lex, first, |lex| {
            read_strategies(lex, depth.saturating_sub(1))
        }),
        first => read_targets(lex, first).map(crate::gossip::ByMode::every),
    }
}

#[cfg(all(feature = "config-document", feature = "gossip"))]
impl DocumentRows {
    /// How deep a key of `scouting/gossip` may nest, three levels below the document's object.
    const GOSSIP_KEY_DEPTH: usize = caps::CONFIG_DOCUMENT_DEPTH - 3;

    /// `scouting/gossip`: an object of the keys a session acts on, each once, or `null`. A
    /// member the reader does not know is refused rather than stepped over, so a misspelt key is
    /// not taken for a setting that took effect.
    fn read_gossip(&mut self, lex: &mut Lexer<'_>) -> Result<(), Refused> {
        if read_null(lex)? {
            return Ok(());
        }
        open_object(lex)?;
        let (mut enabled, mut multihop, mut target, mut autoconnect, mut strategy) =
            (false, false, false, false, false);
        while let Some(name) = lex.next_member()? {
            let mut room = KnownRoom::new();
            match name.text_in(&mut room).ok_or(Refused::Value)? {
                "enabled" => {
                    first(&mut enabled)?;
                    self.said.gossip.enabled = read_flag(lex)?;
                }
                "multihop" => {
                    first(&mut multihop)?;
                    self.said.gossip.multihop = read_flag(lex)?;
                }
                "target" => {
                    first(&mut target)?;
                    self.said.gossip.target = read_roles_by_mode(lex, Self::GOSSIP_KEY_DEPTH)?;
                }
                "autoconnect" => {
                    first(&mut autoconnect)?;
                    self.said.gossip.autoconnect = read_roles_by_mode(lex, Self::GOSSIP_KEY_DEPTH)?;
                }
                "autoconnect_strategy" => {
                    first(&mut strategy)?;
                    self.said.gossip.autoconnect_strategy =
                        read_strategies_by_mode(lex, Self::GOSSIP_KEY_DEPTH)?;
                }
                _ => return Err(Refused::Value),
            }
            after_member(lex)?;
        }
        Ok(())
    }
}

/// The rows of the group entries a document's listen list names beside the one its listen key
/// takes, each unnamed and judged as `zext_config_group` judges a locator, in the list's order:
/// `Z_ERR_CONFIG_INVALID_VALUE` for one it refuses, `Z_ERR_CONFIG_FAILED_INSERT` past the rows a
/// config holds.
#[cfg(all(feature = "config-document", feature = "session-groups"))]
fn listened_rows(
    entries: impl Iterator<Item = Result<alloc::string::String, ZResult>>,
) -> Result<crate::session_groups::StatedGroups, ZResult> {
    use crate::session_groups::{GroupOptions, GroupRow, StatedGroups};
    let mut rows = StatedGroups::default();
    for entry in entries {
        let row = GroupRow::judged(None, &entry?, GroupOptions::default())
            .map_err(|code| code_of(refusal_of(code)))?;
        if rows.is_full() {
            return Err(crate::result::Z_ERR_CONFIG_FAILED_INSERT);
        }
        rows.state(row).map_err(|code| code_of(refusal_of(code)))?;
    }
    Ok(rows)
}

/// The refusal of a group's row answered `code` where the rows are not full: the heap's, or the
/// row's own.
#[cfg(all(feature = "config-document", feature = "session-groups"))]
fn refusal_of(code: ZResult) -> Refused {
    match code {
        crate::result::Z_ERR_CONFIG_FAILED_INSERT => Refused::NoRoom,
        _ => Refused::Value,
    }
}

/// A group row's `loopback` by its name: `session`, which states none, `os-default`, `on` or
/// `off`, the names `zext_config_group`'s constants stand for.
#[cfg(all(feature = "config-document", feature = "session-groups"))]
fn loopback_named(
    name: &str,
) -> Result<Option<wz_session_core::policy::MulticastLoopback>, Refused> {
    use wz_session_core::policy::MulticastLoopback;
    match name {
        "session" => Ok(None),
        "os-default" => Ok(Some(MulticastLoopback::OsDefault)),
        "on" => Ok(Some(MulticastLoopback::On)),
        "off" => Ok(Some(MulticastLoopback::Off)),
        _ => Err(Refused::Value),
    }
}

#[cfg(all(feature = "config-document", feature = "session-groups"))]
impl DocumentRows {
    /// `zext/groups`: a list of rows, each `{ endpoint, id, loopback, members, batch_bytes }`,
    /// the arguments of `zext_config_group` written as members: `endpoint` required, each member
    /// at most once, `loopback` a name [`loopback_named`] reads. A row is judged as the door judges
    /// its arguments (`crate::session_groups::GroupRow::judged`); a member a row does not have, an
    /// id an earlier row has, more rows than the group slots and a list nested deeper than the
    /// document's depth are refused too. A list of no row states none.
    fn read_groups(&mut self, lex: &mut Lexer<'_>) -> Result<(), Refused> {
        use crate::session_groups::{GroupOptions, GroupRow, StatedGroups};
        const ROW: [RowMember; 5] = [
            RowMember {
                name: "endpoint",
                value: RowValue::Text,
            },
            RowMember {
                name: "id",
                value: RowValue::Text,
            },
            RowMember {
                name: "loopback",
                value: RowValue::Text,
            },
            RowMember {
                name: "members",
                value: RowValue::Whole,
            },
            RowMember {
                name: "batch_bytes",
                value: RowValue::Whole,
            },
        ];
        let two_bytes = |value: Option<u64>| value.map(u16::try_from).transpose();
        let mut rows = StatedGroups::default();
        read_rows(lex, Self::EXT_MEMBER_DEPTH, &ROW, &mut |row| {
            let endpoint = row.text(0)?.ok_or(Refused::Value)?;
            let id = row.text(1)?;
            let loopback = row.text(2)?;
            let options = GroupOptions {
                loopback: loopback.as_deref().map_or(Ok(None), loopback_named)?,
                members: two_bytes(row.whole(3)).map_err(|_| Refused::Value)?,
                batch_bytes: two_bytes(row.whole(4)).map_err(|_| Refused::Value)?,
            };
            let row = GroupRow::judged(id.as_deref(), &endpoint, options).map_err(refusal_of)?;
            if row.id.is_some() && rows.rows().iter().any(|held| held.id == row.id) {
                return Err(Refused::Value);
            }
            if rows.is_full() {
                return Err(Refused::Value);
            }
            rows.state(row).map_err(refusal_of)
        })?;
        if !rows.is_empty() {
            self.tables_mut().groups = rows;
        }
        Ok(())
    }
}

#[cfg(feature = "config-document")]
impl DocumentRows {
    /// How deep a member of the `zext` member may nest, two levels below the document's object.
    #[cfg(any(
        feature = "key-wire-forms",
        feature = "entity-link-table",
        feature = "session-groups"
    ))]
    const EXT_MEMBER_DEPTH: usize = caps::CONFIG_DOCUMENT_DEPTH - 2;

    /// How deep `zext/e2e/catalog` may nest, three levels below the document's object.
    #[cfg(feature = "config-e2e")]
    const E2E_CATALOG_DEPTH: usize = caps::CONFIG_DOCUMENT_DEPTH - 3;

    /// The tables the document states, each empty where it states none.
    #[cfg(any(
        feature = "key-wire-forms",
        feature = "entity-link-table",
        feature = "session-groups",
        feature = "config-e2e"
    ))]
    fn tables(&self) -> &DocumentTables {
        const NONE: &DocumentTables = &DocumentTables {
            #[cfg(feature = "key-wire-forms")]
            key_ids: wz_session_core::shared_key_ids::KeyIdsAtOpen {
                holders: wz_session_core::shared_key_ids::ListHolders::NONE,
                #[cfg(feature = "shared-key-ids")]
                ids: None,
                links: alloc::vec::Vec::new(),
            },
            #[cfg(feature = "entity-link-table")]
            link_sets: alloc::vec::Vec::new(),
            #[cfg(feature = "session-groups")]
            groups: crate::session_groups::StatedGroups::NONE,
            #[cfg(feature = "config-e2e")]
            e2e: None,
        };
        self.tables.as_ref().unwrap_or(NONE)
    }

    /// The tables for a member to write, made on the first call.
    #[cfg(any(
        feature = "key-wire-forms",
        feature = "entity-link-table",
        feature = "session-groups",
        feature = "config-e2e"
    ))]
    fn tables_mut(&mut self) -> &mut DocumentTables {
        self.tables.get_or_insert_default()
    }

    /// Whether the rows state nothing, so a config resolves as one handed no document but for the
    /// policies one states, which are held apart ([`PolicyStatements::stated`]).
    fn states_nothing(&self) -> bool {
        let stated = self.said.profile.is_some()
            || !self.limits.is_empty()
            || self.said.owned_address.is_some()
            || self.said.waits != crate::session::StatedWaits::default()
            || self.said.transport.is_some();
        #[cfg(feature = "key-wire-forms")]
        let stated = stated
            || self.tables().key_ids != wz_session_core::shared_key_ids::KeyIdsAtOpen::default();
        #[cfg(feature = "entity-link-table")]
        let stated = stated || !self.tables().link_sets.is_empty();
        // A group a session joins: a runtime's document that states one is refused by it.
        #[cfg(feature = "session-groups")]
        let stated = stated || !self.tables().groups.is_empty();
        #[cfg(feature = "config-e2e")]
        let stated = stated || self.tables().e2e.is_some();
        !stated
    }

    /// Whether the rows hold nothing of any document, what no resolution reads among it: the keys of
    /// `scouting/gossip`, the protections it asks for and the names no reader reads.
    fn hold_nothing(&self) -> bool {
        let nothing = self.states_nothing();
        #[cfg(feature = "gossip")]
        let nothing = nothing && self.said.gossip == crate::gossip::DocumentGossip::default();
        #[cfg(feature = "log-sink")]
        let nothing = nothing && self.said.unread == Unread::default();
        nothing && self.said.protections == Protections::default()
    }

    /// The resolution of the rows and of `statements`, the policies the document states, over `base`
    /// with where each value came from ([`policy_document::resolve_layers_under`]), which the tests
    /// read.
    #[cfg(test)]
    fn resolve_under(
        &self,
        base: policy_document::Base,
        statements: &PolicySet,
        overrides: Overrides<'_, 'static>,
    ) -> Result<Resolved, ZResult> {
        let layers = DocumentLayers {
            profile: self.said.profile,
            statements: Stated::Set(statements),
            limits: StatedLimits::Set(&self.limits),
        };
        let resolved = policy_document::resolve_layers_under(base, layers, overrides)
            .map_err(|_| Z_ERR_CONFIG_INVALID_VALUE)?;
        #[cfg(feature = "shared-key-ids")]
        self.tables()
            .key_ids
            .check_limits(&resolved.limits.session)
            .map_err(|_| Z_ERR_CONFIG_INVALID_VALUE)?;
        Ok(resolved)
    }

    /// `zext/link-sets`: a list of sets, each `{ links }`, the slots of the set as a list of whole
    /// numbers, the sets `zext_config_set_link_sets` is lent written as text and numbered as they
    /// are, from 1. A set is judged as the door judges a set it is lent: a set of no slot, a slot
    /// past the last a set names, a slot named twice, a member a set does not have or states
    /// twice, a set without its member, more sets than a number names and a list nested deeper
    /// than the document's depth are refused. A list of no set states none.
    ///
    /// In a build with `named-link-sets` a set is `{ links, groups, name }`, each member optional:
    /// `groups` the ids of the group rows whose groups it names, each once, and `name` the set's
    /// own, which no other set of the list bears; both under the rule of a link's name. A set that
    /// names neither a slot nor a group is refused; an id no row has is the open's to refuse,
    /// which composes the rows.
    #[cfg(feature = "entity-link-table")]
    fn read_link_sets(&mut self, lex: &mut Lexer<'_>) -> Result<(), Refused> {
        use crate::link_table::StatedSet;
        const LINKS: RowMember = RowMember {
            name: "links",
            value: RowValue::Set(wz_session_core::link_restriction::LINK_SLOTS),
        };
        #[cfg(not(feature = "named-link-sets"))]
        const ROW: [RowMember; 1] = [LINKS];
        #[cfg(feature = "named-link-sets")]
        const ROW: [RowMember; 3] = [
            LINKS,
            RowMember {
                name: "groups",
                value: RowValue::Names,
            },
            RowMember {
                name: "name",
                value: RowValue::Text,
            },
        ];
        let mut sets = alloc::vec::Vec::new();
        #[cfg(feature = "named-link-sets")]
        let mut names: alloc::vec::Vec<wz_session_core::link_restriction::LinkName> =
            alloc::vec::Vec::new();
        read_rows(lex, Self::EXT_MEMBER_DEPTH, &ROW, &mut |row| {
            if sets.len() == crate::link_table::MOST_SETS {
                return Err(Refused::Value);
            }
            #[cfg(not(feature = "named-link-sets"))]
            let set = StatedSet {
                slots: row.whole(0).ok_or(Refused::Value)?,
            };
            #[cfg(feature = "named-link-sets")]
            let set = {
                use wz_session_core::link_restriction::LinkName;
                let named = |text: &str| LinkName::new(text).map_err(|_| Refused::Value);
                if let Some(name) = row.text(2)? {
                    let name = named(&name)?;
                    if names.contains(&name) {
                        return Err(Refused::Value);
                    }
                    push_heap_row(&mut names, name).map_err(|_| Refused::NoRoom)?;
                }
                let mut groups = alloc::vec::Vec::new();
                for id in &row.names(1).unwrap_or_default() {
                    push_heap_row(&mut groups, named(id)?).map_err(|_| Refused::NoRoom)?;
                }
                StatedSet {
                    slots: row.whole(0).unwrap_or(0),
                    groups,
                }
            };
            #[cfg(not(feature = "named-link-sets"))]
            let names_none = set.slots == 0;
            #[cfg(feature = "named-link-sets")]
            let names_none = set.slots == 0 && set.groups.is_empty();
            if names_none {
                return Err(Refused::Value);
            }
            push_heap_row(&mut sets, set).map_err(|_| Refused::NoRoom)
        })?;
        if !sets.is_empty() {
            self.tables_mut().link_sets = sets;
        }
        Ok(())
    }

    /// `zext/e2e`: `node`, the name of the node the program runs as, and `catalog`, the
    /// deployment's message catalog, each once and nothing else. The catalog is stepped over as a
    /// value of the document, within its depth, and its text handed whole to the catalog's reader,
    /// which judges it as `zext_message_catalog_new` does (`crate::config_e2e::E2eStatement`).
    #[cfg(feature = "config-e2e")]
    fn read_e2e(&mut self, lex: &mut Lexer<'_>) -> Result<(), Refused> {
        open_object(lex)?;
        let (mut node, mut catalog) = (None, None);
        while let Some(field) = lex.next_member()? {
            if field.eq_str("node") && node.is_none() {
                node = Some(wz_session_core::json5_rows::read_text(lex)?);
            } else if field.eq_str("catalog") && catalog.is_none() {
                if lex.peek() != Some(b'{') {
                    return Err(Refused::Value);
                }
                let start = lex.clone();
                lex.skip_value(Self::E2E_CATALOG_DEPTH)?;
                catalog = Some(lex.since(&start));
            } else {
                return Err(Refused::Value);
            }
            after_member(lex)?;
        }
        let (Some(node), Some(catalog)) = (node, catalog) else {
            return Err(Refused::Value);
        };
        let statement = crate::config_e2e::E2eStatement::read(&node, catalog)?;
        let shared = wz_session_core::kept::Shared::try_boxed(statement);
        self.tables_mut().e2e = Some(shared.map_err(|_| Refused::NoRoom)?);
        Ok(())
    }
}

/// The zenoh document `text` read into `rows`, which state nothing, or
/// `Z_ERR_CONFIG_INVALID_VALUE`: the document is walked once by the table of
/// `crate::config_members`, keeping no tree, at most `CONFIG_DOCUMENT_DEPTH` deep, the
/// outermost object being 1. A leading byte order mark, which an editor may write, is left out of
/// the text the rows keep, so a document is known with it and without. Its
/// `zext` member is read into the rows; with `keys`, a config's, every other member is read
/// into them, and without, a runtime's, stepped over and still checked.
#[cfg(feature = "config-document")]
fn read_document_text<'r, 't: 'r>(
    text: &'t str,
    keys: Option<&mut DocumentKeys<'t>>,
    mut rows: RowsReader<'r>,
) -> Result<(), ZResult> {
    let text = text.strip_prefix(BYTE_ORDER_MARK).unwrap_or(text);
    #[cfg(feature = "key-wire-forms")]
    {
        rows.document = text;
    }
    let mut lex = Lexer::new(text);
    crate::config_members::read_document(&mut lex, keys, &mut rows).map_err(|refused| match refused
    {
        Refused::Value => document_refused_at(text, lex.pos()),
        Refused::NoRoom => code_of(refused),
    })
}

/// The code of the document `text`, refused where its reader stopped at `stopped`, and why in the
/// log: where the text leaves JSON5, or, of one that does not, where it states what the build does not
/// take. The place is all a record holds of the text, whose values may be secrets.
// The text is walked again to tell the two apart, which a reader that refuses at the first fault does
// not say; a build that tells neither the log nor a cause walks nothing.
#[cfg(feature = "config-document")]
#[cold]
#[inline(never)]
fn document_refused_at(text: &str, stopped: usize) -> ZResult {
    fn walk(lex: &mut Lexer<'_>) -> Result<(), Json5Error> {
        lex.skip_trivia()?;
        lex.skip_value(caps::CONFIG_DOCUMENT_DEPTH)?;
        lex.skip_trivia()?;
        match lex.at_end() {
            true => Ok(()),
            false => Err(lex.err("the end of the document")),
        }
    }
    if !Doublings::TELLS && !cfg!(feature = "call-cause") {
        return Z_ERR_CONFIG_INVALID_VALUE;
    }
    match walk(&mut Lexer::new(text)) {
        Err(fault) => refused_in(
            text.as_bytes(),
            fault.offset,
            fault.expected,
            "expected there",
        ),
        Ok(()) => refused_in(
            text.as_bytes(),
            stopped,
            "what stands there or just before",
            "none this build takes",
        ),
    }
}

/// The code of the document `text`, refused at the byte `at` as `subject` is `fault`: the log is told
/// so with the line and the column an editor shows, and the call's cause has the line.
#[cfg(feature = "config-document")]
#[cold]
fn refused_in(text: &[u8], at: usize, subject: &str, fault: &str) -> ZResult {
    let before = text.get(..at).unwrap_or(text);
    let line = before.iter().filter(|byte| **byte == b'\n').count();
    // A character is counted by its first byte.
    let column = before
        .iter()
        .rev()
        .take_while(|byte| **byte != b'\n')
        .filter(|byte| **byte & 0xC0 != 0x80)
        .count();
    let (line, column) = (line.saturating_add(1), column.saturating_add(1));
    wz_session_core::diag_warn!(
        "the document is refused at line {line}, column {column}: {subject} is {fault}"
    );
    #[cfg(feature = "call-cause")]
    {
        use crate::call_cause::{because, Why};
        let line = i32::try_from(line).unwrap_or(i32::MAX);
        let why = Why::with_native(wz_session_core::link::LinkCauseKind::Config, line);
        because(Z_ERR_CONFIG_INVALID_VALUE, why)
    }
    #[cfg(not(feature = "call-cause"))]
    Z_ERR_CONFIG_INVALID_VALUE
}

/// The code of a document refused for `why`, which no place of its text tells, and why in the log.
#[cfg(feature = "config-document")]
#[cold]
#[inline(never)]
fn document_refused_for(why: core::fmt::Arguments<'_>) -> ZResult {
    wz_session_core::diag_warn!("the document is refused: {why}");
    Z_ERR_CONFIG_INVALID_VALUE
}

/// `code`, the answer of a door whose document's file holds nothing, or which the system did not read
/// for its number `native`, told in the log and in the call's cause.
#[cfg(all(feature = "config-document", feature = "os-host", any(unix, windows)))]
#[cold]
#[inline(never)]
fn file_unread(code: ZResult, native: i32) -> ZResult {
    if code == Z_ERR_CONFIG_INVALID_VALUE {
        wz_session_core::diag_warn!("the document's file is empty");
    } else {
        wz_session_core::diag_warn!("the document's file cannot be read (native {native})");
    }
    #[cfg(feature = "call-cause")]
    {
        use crate::call_cause::{because, Why};
        let kind = wz_session_core::link::LinkCauseKind::File;
        because(code, Why::with_native(kind, native))
    }
    #[cfg(not(feature = "call-cause"))]
    code
}

/// The mark an editor may write before a document's text.
#[cfg(feature = "config-document")]
const BYTE_ORDER_MARK: char = '\u{feff}';

/// The dictionary the process holds, which a document's list is known by: none in a build that
/// reads none.
#[cfg(all(feature = "config-document", feature = "shared-key-ids"))]
type LiveIds<'l> = Option<&'l wz_session_core::shared_key_ids::KeyIds>;
/// See the twin with the capability.
#[cfg(all(feature = "config-document", not(feature = "shared-key-ids")))]
type LiveIds<'l> = Option<&'l core::convert::Infallible>;

/// Whose document a walk reads.
#[cfg(feature = "config-document")]
enum DocumentOf<'r> {
    /// A config's: the policies the config states, the document's among them.
    Session(&'r mut StatedPolicies),
    /// The process's runtime's, which states no profile and no policy: its limits' rows.
    Runtime(&'r mut RuntimeRows),
}

/// The reader of the members a document's walk reads into its rows
/// (`crate::config_members::read_document`).
#[cfg(feature = "config-document")]
struct RowsReader<'r> {
    rows: &'r mut DocumentRows,
    of: DocumentOf<'r>,
    /// The document, whose places the walk's lexer names.
    #[cfg(feature = "key-wire-forms")]
    document: &'r str,
    #[cfg(feature = "shared-key-ids")]
    live: LiveIds<'r>,
}

#[cfg(feature = "config-document")]
impl<'r> RowsReader<'r> {
    /// Into `rows`, of the document `of` says whose, beside the dictionary `live`.
    fn of(rows: &'r mut DocumentRows, of: DocumentOf<'r>, live: LiveIds<'r>) -> Self {
        #[cfg(not(feature = "shared-key-ids"))]
        let _ = live;
        Self {
            rows,
            of,
            #[cfg(feature = "key-wire-forms")]
            document: "",
            #[cfg(feature = "shared-key-ids")]
            live,
        }
    }

    /// `zext/profile`: the id of a profile of the build, a session's statement.
    fn take_profile(&mut self, id: &str) -> Result<(), Refused> {
        if matches!(self.of, DocumentOf::Runtime(_)) {
            return Err(Refused::Value);
        }
        self.rows.said.profile = Some(composed_profile(id).ok_or(Refused::Value)?);
        Ok(())
    }

    /// The limit of `zext/limits` whose id is `limit`, each once. A limit of a runtime is read into
    /// the rows of a runtime's document, and refused in a config's, as a session holds none.
    fn take_limit(&mut self, limit: &str, value: LimitValue) -> Result<(), Refused> {
        match self.rows.limits.admit(limit, value) {
            Ok(()) => Ok(()),
            // No limit of a session: a runtime's, where the document is one's.
            Err(LimitNotAdmitted::NoLimitOfASession) => {
                let DocumentOf::Runtime(rows) = &mut self.of else {
                    return Err(Refused::Value);
                };
                let entry = policy_document::runtime_limit(limit)
                    .and_then(|place| RUNTIME_LIMITS.get(place))
                    .ok_or(Refused::Value)?;
                rows.state(entry.id(), value)
            }
            Err(LimitNotAdmitted::Refused) => Err(Refused::Value),
        }
    }
}

#[cfg(feature = "config-document")]
impl<'t> ReadsRows<'t> for RowsReader<'_> {
    fn guards(&mut self, guard: Guard, value: Lexer<'t>, depth: usize) {
        self.rows.said.protections.read(guard, value, depth);
    }

    #[cfg(feature = "log-sink")]
    fn passes(&mut self, place: usize) {
        self.rows.said.unread.note(place);
    }

    /// A value the document states of a form that takes no such value, a word where a number is
    /// due among them, is refused.
    fn take(&mut self, form: ValueForm, id: &str, value: OneValue<'_>) -> Result<(), Refused> {
        match (form, value) {
            // Any other version is refused, as the document's resolution refuses it.
            (ValueForm::Version, OneValue::Whole(DOCUMENT_VERSION)) => {}
            // Whether the open is handed a transport of the program's is the open's to judge. A
            // build that carries none refuses `application` here, as no open of it could carry it.
            (ValueForm::Transport, OneValue::Word(id)) => {
                let transport = DocumentTransport::from_id(id).ok_or(Refused::Value)?;
                #[cfg(not(feature = "app-transport"))]
                if transport == DocumentTransport::Application {
                    return Err(Refused::Value);
                }
                self.rows.said.transport = Some(transport);
            }
            (ValueForm::Profile, OneValue::Word(id)) => self.take_profile(id)?,
            // The node's own IPv4 address, as the reader of the other ABIs reads it, so text that
            // is no address of a node is refused alike.
            (ValueForm::OwnedAddress, OneValue::Word(text)) => {
                let address = wz_session_core::zid_derivation::parse_owned_address(text)
                    .map_err(|_| Refused::Value)?;
                self.rows.said.owned_address = Some(address);
            }
            // Each policy of the build once; a session's statements.
            (ValueForm::Policies, OneValue::Word(value)) => {
                let DocumentOf::Session(stated) = &mut self.of else {
                    return Err(Refused::Value);
                };
                if !stated.admit_of_document(&OPENING_POLICY, id.as_bytes(), value.as_bytes()) {
                    return Err(Refused::Value);
                }
            }
            // A whole number a `usize` holds or `unbounded`.
            (ValueForm::Limits, OneValue::Whole(whole)) => {
                let whole = usize::try_from(whole).map_err(|_| Refused::Value)?;
                self.take_limit(id, LimitValue::Integer(whole))?;
            }
            (ValueForm::Limits, OneValue::Word(UNBOUNDED)) => {
                self.take_limit(id, LimitValue::Unbounded)?;
            }
            (ValueForm::WaitBeforeDrop, OneValue::Whole(us)) => {
                self.rows.said.waits.before_drop_us = Some(us);
            }
            (ValueForm::MaxWaitBeforeDropFragments, OneValue::Whole(us)) => {
                self.rows.said.waits.drop_fragments_us = Some(us);
            }
            (ValueForm::WaitBeforeClose, OneValue::Whole(us)) => {
                self.rows.said.waits.before_close_us = Some(us);
            }
            _ => return Err(Refused::Value),
        }
        Ok(())
    }

    #[cfg(wz_document_rows)]
    fn read_rows(&mut self, form: RowsForm, lex: &mut Lexer<'t>) -> Result<(), Refused> {
        match form {
            // Read where it lies, into the rows of its entries, by the rules of the reader the
            // other ABIs read it with.
            #[cfg(feature = "key-wire-forms")]
            RowsForm::KeyIds => {
                let reading = wz_session_core::shared_key_ids::DictionaryReading::of(
                    self.document,
                    crate::key_ids::DICTIONARY_DOOR,
                );
                #[cfg(feature = "shared-key-ids")]
                let reading = reading.beside(self.live);
                let key_ids = wz_session_core::shared_key_ids::read_member_in(
                    lex,
                    DocumentRows::EXT_MEMBER_DEPTH,
                    reading,
                    wz_session_core::shared_key_ids::form_in_domain,
                )?;
                self.rows.tables_mut().key_ids = key_ids;
                Ok(())
            }
            #[cfg(feature = "entity-link-table")]
            RowsForm::LinkSets => self.rows.read_link_sets(lex),
            #[cfg(feature = "session-groups")]
            RowsForm::Groups => self.rows.read_groups(lex),
            // A session's statement, which a runtime's document does not make.
            #[cfg(feature = "config-e2e")]
            RowsForm::E2e if matches!(self.of, DocumentOf::Runtime(_)) => Err(Refused::Value),
            #[cfg(feature = "config-e2e")]
            RowsForm::E2e => self.rows.read_e2e(lex),
            #[cfg(feature = "gossip")]
            RowsForm::Gossip => self.rows.read_gossip(lex),
        }
    }
}

/// The profile of the build whose id is `id`, when an open composes it ([`Profile::composes`]).
#[cfg(feature = "config-policy")]
fn composed_profile(id: &str) -> Option<&'static Profile> {
    Profile::find(id).filter(|profile| profile.composes())
}

/// The bytes of a C string argument, `Z_ERR_NULL` for a null one. They are compared with the names
/// of the build's tables as they are, so those that are no UTF-8 name nothing.
///
/// # Safety
/// `text` must be null or a NUL-terminated string that outlives `'a`.
#[cfg(feature = "config-policy")]
unsafe fn bytes_of<'a>(text: *const c_char) -> Result<&'a [u8], ZResult> {
    if text.is_null() {
        return Err(Z_ERR_NULL);
    }
    Ok(CStr::from_ptr(text).to_bytes())
}

/// The text of a C string argument, `Z_ERR_NULL` for a null one and `Z_ERR_CONFIG_INVALID_VALUE`
/// for one that is not UTF-8, which names no policy, value or profile.
///
/// # Safety
/// `text` must be null or a NUL-terminated string that outlives `'a`.
#[cfg(feature = "config-policy")]
unsafe fn text_of<'a>(text: *const c_char) -> Result<&'a str, ZResult> {
    if text.is_null() {
        return Err(Z_ERR_NULL);
    }
    CStr::from_ptr(text)
        .to_str()
        .map_err(|_| Z_ERR_CONFIG_INVALID_VALUE)
}

/// States that the policy whose id is `policy` is to take the value whose id is `value` in the
/// sessions opened from `config`, over the profile and the document: the API layer. A second
/// statement of the same policy replaces the first. A policy the build does not have, a value the
/// policy does not have, a value the build's domain leaves out and a policy only the build decides
/// are refused with `Z_ERR_CONFIG_INVALID_VALUE`, and the config is left as it was.
///
/// # Safety
/// `config` must be null or a live loaned config; `policy` and `value` must be null or
/// NUL-terminated strings.
#[cfg(feature = "config-policy")]
#[no_mangle]
pub unsafe extern "C" fn zext_config_set_policy(
    config: *mut z_loaned_config_t,
    policy: *const c_char,
    value: *const c_char,
) -> ZResult {
    stating(config, |state| {
        let (policy, value) = (bytes_of(policy)?, bytes_of(value)?);
        state.policies.state_policy(policy, value)
    })
}

/// Names the profile the sessions opened from `config` start from, in place of the one its
/// document names; a second call replaces the first. A profile the build does not have, or one
/// that states a value the build refuses, is refused with `Z_ERR_CONFIG_INVALID_VALUE`, and the
/// config is left as it was.
///
/// # Safety
/// `config` must be null or a live loaned config; `profile` must be null or a NUL-terminated
/// string.
#[cfg(feature = "config-policy")]
#[no_mangle]
pub unsafe extern "C" fn zext_config_set_profile(
    config: *mut z_loaned_config_t,
    profile: *const c_char,
) -> ZResult {
    stating(config, |state| {
        state.policies.state_profile(text_of(profile)?)
    })
}

/// Hands `config` a zenoh JSON5 document. Its `zext` member is read: the profile it names, its
/// `zext/policies`, its `zext/limits`, the limits of a session it states, and, in a build with
/// the `shared-key-ids` capability, its `zext/key-ids`, the key ids every node shares, under what
/// `zext_config_set_key_ids` and `zext_config_set_key_wire_form` state, and, in a build with the
/// `entity-link-table` capability, its `zext/link-sets`, the sets `zext_config_set_link_sets` is
/// lent, which sets the program lends replace. In a build with the `gossip` capability its
/// `scouting/gossip` is read too, the keys a peer gossips under (`crate::gossip`), and a shape of
/// them zenoh does not read is refused. A second call replaces what the first's `zext` member
/// stated, all of it, one that states no `zext` member among them, and leaves what the first's other
/// members stated and it does not. Its other members are read by the table of
/// `crate::config_members` (`docs/design/pico-config-file.md`): `mode`, the endpoints, the
/// timeouts, the scouting and the timestamping are written to the numbered keys of pico's config
/// that spell them, when the door is called, as `zp_config_insert` writes them, so the config
/// holds the last value written to a key by either door; each locator of `connect/endpoints` is a
/// value of `Z_CONFIG_CONNECT_KEY` in place of those it held, which the open dials in the order
/// the list names them; a member zenoh has and a pico session has
/// no counterpart of is stepped over and named in the log as the session opens, so the document a
/// zenoh-c program opens with configures these sessions alike; and one that asks for a protection no
/// session gives (`access_control`, `low_pass_filter`, `transport/auth`, `transport/link/tls` and a
/// `transport/link/protocols` without the link of an endpoint the config names) has `z_open` refuse
/// the config with `ZEXT_ERR_UNSUPPORTED` (`crate::protections`). A name zenoh's config does not have, a value of a form it does not take
/// (`null` for an object such as `connect` or `scouting` among them), a member stated twice, `mode`
/// `router`, more than one locator of `listen/endpoints` for the session's mode (in a build with
/// `session-groups`, more than one unicast locator: the key takes it, else the first group, and
/// each other group is an unnamed row), an `id` or a `namespace` other than
/// `null` and a scouting interface other than `auto` are refused with
/// `Z_ERR_CONFIG_INVALID_VALUE`; values the config's keys have no room for are refused with
/// `Z_ERR_CONFIG_FAILED_INSERT`. Text that is no JSON5 object, a `zext` member whose shape is
/// refused (one that is not an object, a value that is not a string, a limit's value that is
/// neither a whole number nor `unbounded`, a member wz does not read, `zext/key-ids` in a build
/// without the capability, `zext/link-sets` in a build without the doors, a member stated
/// twice), a profile or a limit the build does not have, a limit only the build decides, a limit of
/// a runtime, a statement the build refuses, a refused part of `zext/key-ids`, a row of
/// `zext/link-sets` the door that is lent sets refuses, a `zext/version`
/// other than the one this build reads, and a `zext/transport` that is neither `system` nor, in a
/// build with the `app-transport` capability, `application` are refused with
/// `Z_ERR_CONFIG_INVALID_VALUE`. On every refusal the config is left as it was, its keys and what its
/// documents stated. A document that states `application` opens only a config handed the
/// program's transport (`zext_config_set_transport`).
///
/// The door walks the document once and keeps no tree: what the `zext` member states is kept as
/// the build's own ids, and a document nested deeper than `CONFIG_DOCUMENT_DEPTH` (the outermost
/// object being 1) is refused with `Z_ERR_CONFIG_INVALID_VALUE`.
///
/// In a build with the `config-document` capability alone: the door links a JSON5 reader that a
/// build stating its policies through [`zext_config_set_policy`] and [`zext_config_set_profile`] does
/// not need.
///
/// # Safety
/// `config` must be null or a live loaned config; `json5` must be null or a NUL-terminated string.
#[cfg(feature = "config-document")]
#[no_mangle]
pub unsafe extern "C" fn zext_config_apply_document(
    config: *mut z_loaned_config_t,
    json5: *const c_char,
) -> ZResult {
    let _told = crate::ffi::HandsOn;
    stating(config, |state| apply_document(state, bytes_of(json5)?))
}

/// The document `text` applied to `state` whole or not at all: read where the config holds its
/// document, which holds none before the first, and emptied again by a refusal.
#[cfg(feature = "config-document")]
fn apply_document(state: &mut ConfigState, text: &[u8]) -> Result<(), ZResult> {
    if !state.policies.holds_no_document() {
        return replace_document(state, text);
    }
    let taken = take_document(state, text);
    if taken.is_err() {
        state.policies.leave_document();
    }
    taken
}

/// The document `text` over the one `state` holds ([`DocumentSaid::over`]), which is set aside while
/// the text's is read and put back by a refusal. A frame of its own: the first document sets nothing
/// aside.
#[cfg(feature = "config-document")]
#[cold]
#[inline(never)]
fn replace_document(state: &mut ConfigState, text: &[u8]) -> Result<(), ZResult> {
    let stated = state.policies.stated;
    let document = core::mem::take(&mut state.policies.document);
    state.policies.leave_document();
    let taken = take_document(state, text);
    if taken.is_err() {
        state.policies.document = document;
        state.policies.stated = stated;
    } else {
        // Past the reading, which keeps what the text alone states (`kept`).
        let said = &mut state.policies.document.said;
        *said = said.over(document.said);
    }
    taken
}

/// The document `text` stated of `state`, which holds none: as the config of the process that
/// read it before states it, where it is kept (`kept`), and read otherwise. Refused, the
/// document's rows are left as far as they were written, for the caller to replace.
#[cfg(feature = "config-document")]
#[inline(never)]
fn take_document(state: &mut ConfigState, text: &[u8]) -> Result<(), ZResult> {
    #[cfg(feature = "shared-key-ids")]
    let mut live = None;
    let known = kept::in_place(state, text);
    #[cfg(feature = "shared-key-ids")]
    let known = known
        || match kept::again(&mut state.policies, text) {
            Ok(()) => true,
            Err(named) => {
                live = named;
                false
            }
        };
    if known {
        return judge_document(&state.policies);
    }
    let document = text;
    let text = core::str::from_utf8(text).map_err(|refused| {
        refused_in(text, refused.valid_up_to(), "UTF-8 text", "expected there")
    })?;
    #[cfg(feature = "shared-key-ids")]
    let states_keys = read_document(state, text, live.as_ref())?;
    #[cfg(not(feature = "shared-key-ids"))]
    let states_keys = read_document(state, text, None)?;
    kept::keep(state, document, states_keys);
    Ok(())
}

/// The document `text` read into `state`, which holds none: its `zext` member into the document's
/// rows, each statement judged as it is read, its other members into rows of keys, resolved for the
/// session's mode, and the keys written, all of them or none; a document that states no key, only
/// policies and limits, leaves them as they are. The answer is whether it states one. The write is
/// a frame of its own, so what it holds while it works is not beside the reading's.
#[cfg(feature = "config-document")]
#[inline(never)]
fn read_document(state: &mut ConfigState, text: &str, live: LiveIds<'_>) -> Result<bool, ZResult> {
    let mut keys = DocumentKeys::new();
    state.policies.read_document(text, &mut keys, live)?;
    judge_document(&state.policies)?;
    if keys.states_nothing() {
        return Ok(false);
    }
    match write_document(state, &keys) {
        Z_OK => Ok(true),
        code => Err(code),
    }
}

/// Whether `statements`, a document read into them, are ones the open composes, or the code it
/// refuses them with: what the reader could not judge of a member by itself.
#[cfg(feature = "config-document")]
fn judge_document(statements: &PolicyStatements) -> Result<(), ZResult> {
    // What `zext/e2e` asks of the node, judged by making the session's table of it once: a shape
    // this form does not take yet is `ZEXT_ERR_UNSUPPORTED`, apart from one that is wrong.
    #[cfg(feature = "config-e2e")]
    if let Some(Err(code)) = statements
        .document_e2e()
        .map(crate::config_e2e::E2eStatement::judged)
    {
        return Err(code);
    }
    statements.check_key_ids()
}

/// The keys a document's rows `keys` resolve to for `state`'s mode, written to `state` all of
/// them or none, the groups its listen list names beside the key's rows with that key: the write's
/// code.
#[cfg(feature = "config-document")]
#[inline(never)]
fn write_document(state: &mut ConfigState, keys: &DocumentKeys<'_>) -> ZResult {
    let written = match keys.written(state.get(crate::config::Z_CONFIG_MODE_KEY)) {
        Ok(written) => written,
        Err(Z_ERR_CONFIG_INVALID_VALUE) => {
            return document_refused_for(format_args!(
                "a list it states for the session's mode names more endpoints than its key takes, \
                 or ones that are not opened together"
            ))
        }
        Err(code) => return code,
    };
    #[cfg(feature = "session-groups")]
    let groups = match listened_rows(written.listened_beside()) {
        Ok(rows) => rows,
        Err(code) => return code,
    };
    // The all-or-none write walks the values several times: they are read once here, the
    // document's locator lists lexed once, and walked as a slice. The list lies on the stack, as
    // the door may be called after a session opens and takes no memory then, and only the rows
    // filled are written; a config holds at most `CONFIG_ENTRIES` values, one a row, so a
    // document naming more is refused as the write refuses it.
    let mut values = wz_session_core::bounded::BoundedVec::<
        (u8, crate::config_members::Value<'_>),
        { caps::CONFIG_ENTRIES },
        wz_session_core::bounded::Static,
    >::new_static();
    if written
        .each_value(|key, value| values.push((key, value)))
        .is_err()
    {
        return crate::result::Z_ERR_CONFIG_FAILED_INSERT;
    }
    // The shares of the listen addresses are kept with them, all or none.
    #[cfg(feature = "listen-set")]
    let shares = written.listen_shares();
    let code = state.insert_each(&values.iter().copied());
    #[cfg(feature = "listen-set")]
    if let Some(shares) = shares.filter(|_| code == Z_OK) {
        state.listen_shares = shares;
    }
    #[cfg(feature = "session-groups")]
    if code == Z_OK && written.writes_listen() {
        state.list_groups(groups);
    }
    code
}

/// The most bytes a config file holds (`zext_config_apply_file`): the read stops one past it.
/// zenoh's own reference document is about 51 KB.
#[cfg(all(feature = "config-document", feature = "os-host", any(unix, windows)))]
pub const ZEXT_CONFIG_FILE_MOST_BYTES: usize = 1 << 20;

/// Whether `path` names a JSON5 document by zenoh's rule for a config file (zenoh-config 1.10.2
/// `Config::_from_file`, which reads `.yaml` and `.yml` as YAML, a form this reader does not
/// take): its file name has the extension `json5` or `json`,
/// read as Rust's `Path::extension` reads it (a name that only starts with a dot has none).
#[cfg(all(feature = "config-document", feature = "os-host", any(unix, windows)))]
fn names_a_document(path: &str) -> bool {
    let separator = |c: char| c == '/' || (cfg!(windows) && c == '\\');
    let name = path.rsplit(separator).next().unwrap_or(path);
    match name.rfind('.') {
        Some(dot) if dot > 0 => matches!(name.get(dot.saturating_add(1)..), Some("json5" | "json")),
        _ => false,
    }
}

/// Hands `config` the zenoh JSON5 document in the file at `path`, as
/// [`zext_config_apply_document`] hands it a text: the same reader, the same members, the same
/// refusals, and on every refusal the config left as it was. The path is UTF-8 and resolved against the process's current directory;
/// on Windows it is opened through the wide API, so a name outside ASCII opens the file it names.
/// The file's name ends in `.json5` or `.json`, the names zenoh reads as JSON5, it may
/// start with one UTF-8 byte order mark, and it holds at most [`ZEXT_CONFIG_FILE_MOST_BYTES`].
///
/// A null `config` or `path` answers `Z_ERR_NULL`; a path that is not UTF-8 or names no
/// `.json5` or `.json` file `Z_EINVAL`; a file that cannot be opened or read to its end
/// `Z_ERR_SYSTEM_GENERIC`; a file past the bound, text that is not UTF-8 and every document the
/// reader refuses `Z_ERR_CONFIG_INVALID_VALUE`; values the config's keys have no room for
/// `Z_ERR_CONFIG_FAILED_INSERT`; a heap with no room for the file
/// `Z_ERR_SYSTEM_OUT_OF_MEMORY`.
///
/// In a build with the `config-document` capability on a host (`os-host`): an image without a
/// file system reads its document with `zext_config_apply_document`. The file is read into the
/// heap and dropped before the call returns, so a program that reads its config before it opens
/// a session takes no memory after the open.
///
/// # Safety
/// `config` must be null or a live loaned config; `path` must be null or a NUL-terminated string.
#[cfg(all(feature = "config-document", feature = "os-host", any(unix, windows)))]
#[no_mangle]
pub unsafe extern "C" fn zext_config_apply_file(
    config: *mut z_loaned_config_t,
    path: *const c_char,
) -> ZResult {
    use crate::result::{Z_ERR_SYSTEM_GENERIC, Z_ERR_SYSTEM_OUT_OF_MEMORY};
    use wz_platform::file::ReadRefused;
    let _told = crate::ffi::HandsOn;
    stating(config, |state| {
        if path.is_null() {
            return Err(Z_ERR_NULL);
        }
        let path = CStr::from_ptr(path).to_str().map_err(|_| Z_EINVAL)?;
        if !names_a_document(path) {
            return Err(Z_EINVAL);
        }
        let read = wz_platform::file::read(path, ZEXT_CONFIG_FILE_MOST_BYTES);
        let bytes = read.map_err(|refused| match refused {
            ReadRefused::Unreadable(native) => file_unread(Z_ERR_SYSTEM_GENERIC, native),
            ReadRefused::PastBound => document_refused_for(format_args!(
                "its file holds more than {ZEXT_CONFIG_FILE_MOST_BYTES} bytes"
            )),
            ReadRefused::NoMemory => Z_ERR_SYSTEM_OUT_OF_MEMORY,
        })?;
        if bytes.is_empty() {
            return Err(file_unread(Z_ERR_CONFIG_INVALID_VALUE, 0));
        }
        apply_document(state, &bytes)
    })
}

/// The runtime's limits the `zext/limits` of the zenoh document `text` states, over the build's, or
/// `Z_ERR_CONFIG_INVALID_VALUE`. The document states the process's runtime and nothing of a
/// session: a profile, a policy, key ids and a limit of a session are its config's to state, and
/// are refused here with everything the reader of a node's document refuses.
///
/// Read by the walker of `zext_config_apply_document`, with no tree and at most
/// `CONFIG_DOCUMENT_DEPTH` deep, so the two doors read one document by one set of rules and the
/// build links one reader of it.
#[cfg(feature = "config-document")]
fn runtime_limits_of(text: &str) -> Result<RuntimeLimits, ZResult> {
    let mut document = DocumentRows::default();
    let mut runtime = RuntimeRows::new();
    let rows = RowsReader::of(&mut document, DocumentOf::Runtime(&mut runtime), None);
    read_document_text(text, None, rows)?;
    if !document.states_nothing() {
        return Err(document_refused_for(format_args!(
            "it states for the runtime what a session's config states"
        )));
    }
    let limits = runtime.resolve()?;
    #[cfg(feature = "log-sink")]
    document
        .said
        .unread
        .tell("the runtime's document states what a runtime does not read: ");
    #[cfg(feature = "log-sink")]
    crate::unread_settings::tell_runtime_limits(runtime.stated());
    Ok(limits)
}

/// States the limits of the process's runtime from a zenoh JSON5 document, of which the
/// `zext/limits` member is read: the limits of the machines the process makes apart from any
/// session, its supervisor of checkpoints (`SUPERVISION_CHECKPOINTS`), its message catalogs
/// (`MESSAGE_CATALOG_ENTRIES`) and the replay depth of their messages (`CATALOG_REPLAY_DEPTH_MAX`),
/// its reception supervisors (`E2E_SUPERVISED_STREAMS`), its
/// receiving judges' sender slots (`E2E_SENDER_SLOTS`), its keyers' fields and instances
/// (`INSTANCE_KEY_FIELDS`, `INSTANCES_PER_MESSAGE`), the slots of its event log
/// (`EVENT_RING_SLOTS`, `event-ring`) and the places of its clock registry (`CLOCK_SOURCES`,
/// `clock-source`), each at most the build's value, and the bound of the node clock its sessions
/// stamp with (`CLOCK_MAX_FORWARD_STEP_MS`, any value the build's domain holds), which no
/// environment variable moves here. A limit the
/// document does not state keeps the build's value, and a second call replaces the first.
///
/// The process's first machine of those takes the limits: the first call of a
/// `zext_supervision_*` door, `zext_stream_supervisor_new_in`, `zext_message_catalog_new`,
/// `zext_e2e_receiver_new` or a door that makes an instance keyer, and in a build with
/// `event-ring` or `clock-source` the process's first object, which lays the event log and the
/// clock registry in the block it reserves (`crate::process_pool`). A call after it is refused with `Z_EINVAL` and the process keeps the limits it took.
///
/// Text that is no JSON5 object, a document nested deeper than `CONFIG_DOCUMENT_DEPTH` (the
/// outermost object being 1), a `zext` member whose shape is refused, a profile, a policy, key ids,
/// a limit of a session, a limit the build does not have, a limit only the build decides and a
/// value the build's domain leaves out or that is over the build's value are refused with
/// `Z_ERR_CONFIG_INVALID_VALUE`, whenever the call comes, and the process keeps what it held. A
/// null `json5` is `Z_ERR_NULL`.
///
/// In a build with the `config-document` capability alone, as `zext_config_apply_document` is.
///
/// # Safety
/// `json5` must be null or a NUL-terminated string.
#[cfg(feature = "config-document")]
#[no_mangle]
pub unsafe extern "C" fn zext_runtime_limits_apply_document(json5: *const c_char) -> ZResult {
    use wz_session_core::process_limits::snapshot::{self, StateRefused};

    guarded(|| {
        let _told = crate::ffi::HandsOn;
        let limits = match text_of(json5).and_then(runtime_limits_of) {
            Ok(limits) => limits,
            Err(code) => return code,
        };
        match snapshot::state(&limits) {
            Ok(_) => Z_OK,
            Err(StateRefused::Limit(_)) => Z_ERR_CONFIG_INVALID_VALUE,
            Err(StateRefused::Taken) => Z_EINVAL,
        }
    })
}

#[cfg(all(test, feature = "config-policy"))]
pub(crate) mod tests {
    use super::*;
    use crate::abi::z_owned_config_t;
    use crate::config::{z_config_default, z_config_drop, z_config_loan_mut, z_config_move};
    #[cfg(feature = "config-document")]
    use crate::config_members::KNOWN_TEXT_MAX;
    #[cfg(feature = "config-document")]
    use crate::prelude::*;
    use crate::session::{resolve_policy, resolve_snapshots};
    use alloc::ffi::CString;
    #[cfg(feature = "config-document")]
    use wz_session_core::json5::{self, Json5Value};
    #[cfg(feature = "config-document")]
    use wz_session_core::limits::SESSION_LIMITS;
    use wz_session_core::policy_binding::{Binding, PolicyEntry};
    use wz_session_core::policy_document::Origin;
    #[cfg(feature = "config-document")]
    use wz_session_core::policy_document::{Statement, EXT_MEMBER};

    /// A config made by `z_config_default`, which the test drops.
    pub(crate) struct Config(pub(crate) z_owned_config_t);

    impl Config {
        pub(crate) fn new() -> Self {
            let mut owned = z_owned_config_t::null_value();
            // SAFETY: `owned` is a live local.
            assert_eq!(unsafe { z_config_default(&mut owned) }, Z_OK);
            Self(owned)
        }

        pub(crate) fn loaned(&mut self) -> *mut z_loaned_config_t {
            // SAFETY: the owned config is live.
            unsafe { z_config_loan_mut(&mut self.0) }
        }

        pub(crate) fn policy(&mut self, policy: &str, value: &str) -> ZResult {
            let (policy, value) = (CString::new(policy).unwrap(), CString::new(value).unwrap());
            // SAFETY: a live config and two live strings.
            unsafe { zext_config_set_policy(self.loaned(), policy.as_ptr(), value.as_ptr()) }
        }

        pub(crate) fn profile(&mut self, profile: &str) -> ZResult {
            let profile = CString::new(profile).unwrap();
            // SAFETY: a live config and a live string.
            unsafe { zext_config_set_profile(self.loaned(), profile.as_ptr()) }
        }

        #[cfg(feature = "config-document")]
        pub(crate) fn document(&mut self, text: &str) -> ZResult {
            let text = CString::new(text).unwrap();
            // SAFETY: a live config and a live string.
            unsafe { zext_config_apply_document(self.loaned(), text.as_ptr()) }
        }

        pub(crate) fn state(&self) -> &ConfigState {
            // SAFETY: the owned config is live and holds a `ConfigState`.
            unsafe { &*(self.0.handle as *const ConfigState) }
        }

        pub(crate) fn state_mut(&mut self) -> &mut ConfigState {
            // SAFETY: the owned config is live and holds a `ConfigState`, borrowed through
            // `self` alone.
            unsafe { &mut *(self.0.handle as *mut ConfigState) }
        }

        /// What an open of the config resolves.
        fn resolved(&self) -> Resolved {
            resolve_policy(&self.state().policies).expect("the doors keep what the open composes")
        }
    }

    impl Drop for Config {
        fn drop(&mut self) {
            // SAFETY: the owned config is live or already null.
            unsafe { z_config_drop(z_config_move(&mut self.0)) }
        }
    }

    /// What a config keeps on the heap, stated by its document and by its doors.
    #[cfg(all(
        feature = "config-document",
        feature = "shared-key-ids",
        feature = "link-settings",
        feature = "session-groups"
    ))]
    fn stated_on_the_heap() -> Config {
        use wz_session_core::link_settings::LinkSettings;
        use wz_session_core::policy::KeyWireForm;
        const LINK: &str = "tcp/192.0.2.7:7447";
        let mut config = Config::new();
        assert_eq!(
            config.document(
                "{ zext: { \"key-ids\": { dictionary: [ { id: 9, key: \"lab/one\" } ], \
                 links: [ { locator: \"tcp/192.0.2.8:7447\", form: \"shared\" } ] }, \
                 groups: [ { id: \"cell\", endpoint: \"udp/224.0.0.226:7450#iface=lo\" } ] } }"
            ),
            Z_OK
        );
        #[cfg(feature = "entity-link-table")]
        {
            config.state_mut().policies.document.tables_mut().link_sets =
                alloc::vec![crate::link_table::StatedSet {
                    slots: 1 << 1,
                    #[cfg(feature = "named-link-sets")]
                    groups: alloc::vec![
                        wz_session_core::link_restriction::LinkName::new("cell").expect("a name")
                    ],
                }];
        }
        let beside = config.state_mut().beside_mut();
        beside
            .key_ids
            .set_link(LINK, KeyWireForm::Declared)
            .expect("the heap has room");
        beside
            .link_settings
            .state(LINK, LinkSettings::default())
            .expect("the heap has room");
        let row = crate::session_groups::GroupRow::judged(
            Some("site"),
            "udp/224.0.0.227:7450#iface=lo",
            Default::default(),
        )
        .expect("a group's row");
        beside.groups.state(row).expect("the heap has room");
        config
    }

    /// Each allocation of a config's clone refused alone: the clone states what the config does,
    /// or the door answers that memory ran out and hands out none. The CONTROL is the call whose
    /// every allocation is given. Turned red by a table copied by a `Clone`, which ends the
    /// program at a refusal, and by one left out of the copy.
    #[cfg(all(
        feature = "config-document",
        feature = "shared-key-ids",
        feature = "link-settings",
        feature = "session-groups"
    ))]
    #[test]
    fn a_clone_is_whole_or_refused_as_the_heaps_at_each_allocation_refused_alone() {
        use crate::result::Z_ERR_SYSTEM_OUT_OF_MEMORY;
        let config = stated_on_the_heap();
        let same = |copy: &ConfigState| {
            let of = |state: &ConfigState| {
                let tables = state.policies.document.tables();
                #[cfg(feature = "entity-link-table")]
                let sets = &tables.link_sets;
                #[cfg(not(feature = "entity-link-table"))]
                let sets = ();
                std::format!(
                    "{:?} {:?} {:?} {:?}",
                    tables.key_ids,
                    sets,
                    tables.groups,
                    state.beside().map(|beside| (
                        &beside.key_ids,
                        &beside.link_settings,
                        &beside.groups
                    ))
                )
            };
            of(config.state()) == of(copy)
        };
        let mut given = 0;
        loop {
            let mut copy = Config(z_owned_config_t::null_value());
            let (code, reached) = crate::test_heap::refused_at(given, || {
                // SAFETY: a live config and a live place for its copy.
                unsafe {
                    crate::config::z_config_clone(
                        &mut copy.0,
                        crate::config::z_config_loan(&config.0),
                    )
                }
            });
            if copy.0.handle.is_null() {
                assert_eq!(code, Z_ERR_SYSTEM_OUT_OF_MEMORY, "allocation {given}");
            } else {
                assert_eq!(code, Z_OK, "allocation {given}");
                assert!(
                    same(copy.state()),
                    "allocation {given}: a clone that lost a row"
                );
            }
            if !reached {
                assert_eq!(code, Z_OK, "CONTROL: every one given");
                break;
            }
            given += 1;
        }
        assert!(given > 8, "each table asks the heap: {given}");
    }

    /// Each allocation of a document's reading refused alone: the config states what the document
    /// does, or the door answers that memory ran out and the config states nothing. The CONTROL is
    /// the reading whose every allocation is given. Turned red by a value read into memory asked
    /// for with no answer, which ends the program, and by a refusal answered as the document's.
    #[cfg(all(
        feature = "config-document",
        feature = "group-key-form",
        feature = "entity-link-table",
        feature = "listen-set",
        feature = "session-groups"
    ))]
    #[test]
    fn a_document_is_whole_or_refused_as_the_heaps_at_each_allocation_refused_alone() {
        use crate::result::Z_ERR_SYSTEM_OUT_OF_MEMORY;
        // The keys and the locators written with an escape are decoded apart from the document.
        let text = CString::new(
            r#"{ listen: { endpoints: [ "tcp/192.0.2.1:7447", "tcp/192.0.2.\u0032:7447",
                   "udp/224.0.0.228:7450#iface=lo", "udp/224.0.0.229:7450#iface=lo" ] },
                 zext: { "key-ids": {
                     dictionary: [ { id: 9, key: "lab/heap/one" }, { id: 4, key: "lab/heap/tw\u006f" } ],
                     links: [ { locator: "tcp/192.0.2.8:7447", form: "shared" } ],
                     holders: [ "a1" ] },
                   "link-sets": [ { links: [1] }, { links: [0, 2] } ],
                   groups: [ { id: "cell", endpoint: "udp/224.0.0.226:7450#iface=lo" } ] } }"#,
        )
        .expect("no NUL");
        let mut given = 0;
        loop {
            let mut config = Config::new();
            let at = config.loaned();
            let (code, reached) = crate::test_heap::refused_at(given, || {
                // SAFETY: a live config and a live string.
                unsafe { zext_config_apply_document(at, text.as_ptr()) }
            });
            let state = config.state();
            let tables = state.policies.document.tables();
            let listens = state.get(crate::config::Z_CONFIG_LISTEN_KEY).is_some();
            let listed = state
                .beside()
                .map_or(0, |beside| beside.listed_groups.rows().len());
            let stated = (
                tables.key_ids.ids.as_ref().map_or(0, |ids| ids.len()),
                tables.key_ids.links.len(),
                tables.key_ids.holders != Default::default(),
                tables.link_sets.len(),
                tables.groups.rows().len(),
                (listens, listed),
            );
            match code {
                Z_OK => assert_eq!(stated, (2, 1, true, 2, 1, (true, 2)), "allocation {given}"),
                _ => {
                    assert_eq!(code, Z_ERR_SYSTEM_OUT_OF_MEMORY, "allocation {given}");
                    assert_eq!(
                        stated,
                        (0, 0, false, 0, 0, (false, 0)),
                        "allocation {given}"
                    );
                }
            }
            if !reached {
                assert_eq!(code, Z_OK, "CONTROL: every one given");
                break;
            }
            given += 1;
        }
        assert!(given > 10, "each member asks the heap: {given}");
    }

    /// Each allocation of the reading of a document that states `zext/e2e` refused alone: the config
    /// states the protection, or the door answers that memory ran out and the config states none.
    /// Turned red by a catalog or a statement read into memory asked for with no answer, which ends
    /// the program, and by a refusal answered as the document's.
    #[cfg(feature = "config-e2e")]
    #[test]
    fn a_document_of_e2e_is_whole_or_refused_as_the_heaps() {
        let text = CString::new(std::format!(
            "{{ zext: {{ e2e: {{ node: 'dst', catalog: {} }} }} }}",
            crate::config_e2e::SYNTHETIC_CATALOG
        ))
        .expect("no NUL");
        let taken = crate::test_heap::each_refused(|given| {
            let mut config = Config::new();
            let at = config.loaned();
            let (code, reached) = crate::test_heap::refused_at(given, || {
                // SAFETY: a live config and a live string.
                unsafe { zext_config_apply_document(at, text.as_ptr()) }
            });
            let stated = config.state().policies.document_e2e().is_some();
            assert_eq!(stated, code == Z_OK, "allocation {given}");
            (code, reached)
        });
        assert!(taken > 10, "the catalog and its statement: {taken}");
    }

    /// Each allocation refused alone of the two tables an open copies of a config's document: the
    /// open is answered, never ended. The CONTROL is the copy whose every allocation is given.
    /// Turned red by a copy of either that asks the heap for a place it must be given.
    #[cfg(all(
        feature = "config-document",
        feature = "shared-key-ids",
        feature = "link-settings",
        feature = "session-groups"
    ))]
    #[test]
    fn an_opens_copies_of_a_document_are_refused_as_the_heaps() {
        use crate::result::Z_ERR_SYSTEM_OUT_OF_MEMORY;
        let config = stated_on_the_heap();
        let state = config.state();
        let mut refusals = 0;
        for given in 0.. {
            let (copied, reached) = crate::test_heap::refused_at(given, || {
                state.policies.document_key_ids().map(|_| ())
            });
            if !reached {
                assert_eq!(copied, Ok(()), "CONTROL: every one given");
                break;
            }
            assert_eq!(
                copied,
                Err(Z_ERR_SYSTEM_OUT_OF_MEMORY),
                "allocation {given}"
            );
            refusals += 1;
        }
        #[cfg(feature = "entity-link-table")]
        for given in 0.. {
            let (copied, reached) = crate::test_heap::refused_at(given, || {
                crate::link_table::LinkSets::of_config(
                    state,
                    #[cfg(feature = "named-link-sets")]
                    None,
                )
                .is_some()
            });
            assert_eq!(copied, !reached, "allocation {given}");
            if !reached {
                break;
            }
            refusals += 1;
        }
        assert!(refusals >= 2, "the forms and a locator: {refusals}");
    }

    /// The policies a later stage may decide.
    fn decidable() -> impl Iterator<Item = &'static PolicyEntry> {
        POLICIES
            .iter()
            .filter(|entry| entry.binding() != Binding::Build)
    }

    /// The origin `profile`'s layer gives `entry`: no profile states a policy only the build
    /// decides, so it keeps the build default under every profile.
    fn origin_under_profile(entry: &PolicyEntry, profile: &'static str) -> Origin {
        if entry.binding() == Binding::Build {
            Origin::BuildDefault
        } else {
            Origin::Profile(profile)
        }
    }

    /// What the open's reading answers for `config`, before any engine is asked.
    fn read_open_of(config: &Config) -> Result<(), crate::session::OpenRefused> {
        let mut stated = crate::config_limits::Stated::OPENING;
        let open = crate::session::open_config(config.state());
        let mut endpoints = crate::session::ReadEndpoints::unread();
        crate::session::read_open(config.state(), &open, &mut endpoints, stated.at()).map(|_| ())
    }

    /// A config whose zid is derived from the node's address and that gives the open no address
    /// (no `zext/owned-address`, no listener, no stated zid) is refused by the open's reading,
    /// before any engine is asked, with the code and the words that name the missing address. A
    /// listener, a document's own address and a random zid each pass that step. Turned red by a reading that leaves the case to the engine.
    #[test]
    fn a_derived_zid_with_no_own_address_is_refused_by_name() {
        use crate::config::{Z_CONFIG_CONNECT_KEY, Z_CONFIG_LISTEN_KEY};
        use crate::result::ZEXT_ERR_NO_OWNED_ADDRESS;
        use crate::session::{OpenRefused, NO_OWNED_ADDRESS};
        let dial = |config: &mut Config| {
            config
                .state_mut()
                .insert(Z_CONFIG_CONNECT_KEY, "tcp/127.0.0.1:7447")
        };
        let mut derived = Config::new();
        if derived.policy("zid-derivation", "address-ports") != Z_OK {
            // A build whose domain keeps the random zid alone derives none.
            return;
        }
        assert_eq!(dial(&mut derived), Z_OK);
        assert_eq!(read_open_of(&derived), Err(OpenRefused::NoOwnedAddress));
        assert_eq!(
            OpenRefused::NoOwnedAddress.code(),
            ZEXT_ERR_NO_OWNED_ADDRESS
        );
        assert!(NO_OWNED_ADDRESS.contains("zext/owned-address"));

        let mut random = Config::new();
        assert_eq!(dial(&mut random), Z_OK);
        assert_ne!(read_open_of(&random), Err(OpenRefused::NoOwnedAddress));

        let mut listening = Config::new();
        assert_eq!(listening.policy("zid-derivation", "address-ports"), Z_OK);
        assert_eq!(
            listening
                .state_mut()
                .insert(Z_CONFIG_LISTEN_KEY, "tcp/127.0.0.1:7448"),
            Z_OK
        );
        assert_ne!(read_open_of(&listening), Err(OpenRefused::NoOwnedAddress));

        #[cfg(feature = "config-document")]
        {
            let mut owned = Config::new();
            assert_eq!(
                owned.document(
                    r#"{ zext: { policies: { "zid-derivation": "address-ports" }, "owned-address": "127.0.0.1" } }"#
                ),
                Z_OK
            );
            assert_eq!(dial(&mut owned), Z_OK);
            assert_ne!(read_open_of(&owned), Err(OpenRefused::NoOwnedAddress));
        }
    }

    /// A config whose door selects the `shared` key wire and that is given no key ids is refused by
    /// the open's reading, given a listener: with no dictionary to name keys by in a build with
    /// `key-wire-forms`, and as a form the build lacks in one without. Turned red by an open that
    /// takes the `shared` key wire with no dictionary.
    #[test]
    fn the_shared_key_wire_with_no_key_ids_is_refused_at_the_open() {
        use crate::config::Z_CONFIG_LISTEN_KEY;
        use crate::session::OpenRefused;
        let mut config = Config::new();
        if config.policy("key-wire-form", "shared") != Z_OK {
            // A build whose domain keeps the shared key wire out has nothing to refuse.
            return;
        }
        assert_eq!(
            config
                .state_mut()
                .insert(Z_CONFIG_LISTEN_KEY, "tcp/127.0.0.1:7448"),
            Z_OK
        );
        #[cfg(feature = "key-wire-forms")]
        let no_key_ids = crate::result::Z_EINVAL;
        #[cfg(not(feature = "key-wire-forms"))]
        let no_key_ids = crate::result::ZEXT_ERR_UNSUPPORTED;
        assert_eq!(read_open_of(&config), Err(OpenRefused::KeyIds(no_key_ids)));
    }

    /// A document that selects the `shared` key wire and a zid derived from the node's address,
    /// with the inputs those two need, the key ids and the node's own address, configures a session
    /// that only dials: the open's reading admits it and both values come from the document.
    /// Turned red by a document door that does not reach the two inputs, or by an open that asks
    /// for more.
    #[cfg(all(feature = "config-document", feature = "shared-key-ids"))]
    #[test]
    fn a_document_with_the_inputs_of_its_key_wire_and_zid_opens_a_dialling_session() {
        use crate::config::Z_CONFIG_CONNECT_KEY;
        const SELECTED: [(&str, &str); 2] = [
            ("key-wire-form", "shared"),
            ("zid-derivation", "address-ports"),
        ];
        const DOCUMENT: &str = r#"{ zext: { policies: { "key-wire-form": "shared",
                     "zid-derivation": "address-ports" }, "owned-address": "192.0.2.7",
                     "key-ids": { dictionary: [ { id: 7, key: "lab/fixed" } ] } } }"#;
        let allowed = SELECTED.iter().all(|(policy, value)| {
            POLICIES
                .iter()
                .find(|entry| entry.id() == *policy)
                .is_some_and(|entry| entry.domain().contains(value))
        });
        let mut config = Config::new();
        if !allowed {
            // The build leaves a value the document states out of a domain: the document is refused.
            assert_eq!(config.document(DOCUMENT), Z_ERR_CONFIG_INVALID_VALUE);
            return;
        }
        assert_eq!(config.document(DOCUMENT), Z_OK);
        let resolved = config.resolved();
        for (policy, value) in SELECTED {
            let entry = POLICIES
                .iter()
                .find(|entry| entry.id() == policy)
                .expect("declared");
            assert_eq!(entry.value_in(&resolved.policy), value);
            assert_eq!(resolved.provenance.origin(policy), Some(Origin::Document));
        }
        assert_eq!(
            config
                .state_mut()
                .insert(Z_CONFIG_CONNECT_KEY, "tcp/127.0.0.1:7447"),
            Z_OK
        );
        assert_eq!(read_open_of(&config), Ok(()));
    }

    /// A session opened from a config whose door names a profile the build declares, and that is
    /// handed no document, runs under the limits of the profile's row: the open's reading holds
    /// each limit the row states at the row's value and every other at the value a session opens
    /// at, and where the profile turns `declaration-sync-pacing` on, the pace the session tells a
    /// peer its declarations at is the row's burst and interval. A config that names no profile
    /// opens at the opening limits, and a name the build does not declare is refused at the door
    /// and leaves them so. Turned red by an open that, with no document, writes a profile's
    /// policies and not its limits.
    #[cfg(feature = "link-tcp")]
    #[test]
    fn a_profile_named_without_a_document_opens_at_the_limits_of_its_row() {
        use crate::config::Z_CONFIG_CONNECT_KEY;
        use wz_session_core::limit_binding::LimitValue;
        use wz_session_core::limits::{SessionLimits, SESSION_LIMITS};
        use wz_session_core::replay_pacing::ReplayPacing;

        let opening = crate::session::opening_limits();
        // What the open's reading hands the engine for `config`, which dials so that it reads on.
        let opened = |config: &mut Config| -> (SessionPolicy, SessionLimits) {
            assert_eq!(
                config
                    .state_mut()
                    .insert(Z_CONFIG_CONNECT_KEY, "tcp/127.0.0.1:7447"),
                Z_OK
            );
            let mut stated = crate::config_limits::Stated::OPENING;
            let open = crate::session::open_config(config.state());
            let mut endpoints = crate::session::ReadEndpoints::unread();
            match crate::session::read_open(config.state(), &open, &mut endpoints, stated.at()) {
                Ok(reading) => (*reading.policy.get(), stated.limits),
                Err(refused) => panic!("the open reads the config: {refused:?}"),
            }
        };
        assert_eq!(
            opened(&mut Config::new()).1,
            opening,
            "CONTROL: a config that names no profile opens at the opening limits"
        );
        let mut unknown = Config::new();
        assert_eq!(
            unknown.profile("no-such-profile"),
            Z_ERR_CONFIG_INVALID_VALUE
        );
        assert_eq!(opened(&mut unknown).1, opening);

        for profile in wz_session_core::policy::PROFILES.iter() {
            let row: Vec<_> = profile.limits().collect();
            if row.is_empty() {
                continue;
            }
            let mut config = Config::new();
            assert_eq!(config.profile(profile.id()), Z_OK, "{}", profile.id());
            let (policy, limits) = opened(&mut config);
            let expected = |limit: &str| {
                row.iter()
                    .find(|statement| statement.limit == limit)
                    .map(|statement| statement.value)
                    .or_else(|| {
                        SESSION_LIMITS
                            .iter()
                            .find(|entry| entry.id() == limit)
                            .map(|entry| entry.value_in(&opening))
                    })
            };
            for entry in SESSION_LIMITS.iter() {
                assert_eq!(
                    Some(entry.value_in(&limits)),
                    expected(entry.id()),
                    "{}: {}",
                    profile.id(),
                    entry.id()
                );
            }
            let pace = ReplayPacing::of_snapshot(&policy, &limits);
            assert_eq!(
                pace.is_some(),
                policy.declaration_sync_pacing(),
                "{}",
                profile.id()
            );
            if let Some(pace) = pace {
                assert_eq!(
                    Some(LimitValue::Integer(pace.burst())),
                    expected("DECLARATION_SYNC_BURST_MESSAGES"),
                    "{}",
                    profile.id()
                );
                assert_eq!(
                    usize::try_from(pace.interval_ms())
                        .ok()
                        .map(LimitValue::Integer),
                    expected("DECLARATION_SYNC_INTERVAL_MS"),
                    "{}",
                    profile.id()
                );
            }
        }
    }

    /// A policy a later stage may decide and the first value the build allows it.
    fn one_allowed() -> (&'static PolicyEntry, &'static str) {
        decidable()
            .find_map(|entry| Some((entry, entry.domain().iter().next()?)))
            .expect("a policy a document may state")
    }

    /// A policy a later stage may decide whose build domain holds two values, and the two.
    ///
    /// The crate's test build keeps every value of such a policy (`policy-selection`, a
    /// dev-dependency's); `WZ_POLICY_DOMAINS=defaults` narrows it, and that build fails here by
    /// name rather than pass a test it did not run.
    fn two_allowed() -> (&'static PolicyEntry, &'static str, &'static str) {
        decidable()
            .find_map(|entry| {
                let mut allowed = entry.domain().iter();
                Some((entry, allowed.next()?, allowed.next()?))
            })
            .expect("a test build keeps a second value of a policy")
    }

    /// The standard profile, when the build allows every value it states.
    fn standard_allowed() -> Option<&'static Profile> {
        let standard = Profile::find("standard").expect("declared");
        standard
            .statements
            .iter()
            .all(|statement| {
                POLICIES
                    .iter()
                    .find(|entry| entry.id() == statement.policy)
                    .is_some_and(|entry| entry.domain().contains(statement.value))
            })
            .then_some(standard)
    }

    /// What a config that states nothing resolves: the policies a session of this ABI opens under
    /// (`crate::session::opening_policy`, zenoh-pico's own where the build states none), no layer
    /// over them, over the limits every session of this ABI opens under
    /// (`crate::session::opening_limits`), not the build's.
    fn stating_nothing() -> Resolved {
        let mut resolved = Resolved::unchanged(crate::session::opening_policy());
        resolved.limits.session = crate::session::opening_limits();
        resolved
    }

    /// What the resolution of a session of this ABI starts from: the policies and the limits a
    /// session opens under, with no runtime's limits, which a pico session does not hold.
    #[cfg(feature = "config-document")]
    fn opening_base() -> policy_document::Base {
        policy_document::Base {
            policy: crate::session::opening_policy(),
            session_limits: crate::session::opening_limits(),
            runtime_limits: None,
        }
    }

    /// The `zext` members of the zenoh document `text`, gathered in their order as the members of a
    /// document of their own, or `Z_ERR_CONFIG_INVALID_VALUE` for text that is no JSON5 object. A
    /// `zext: null` states nothing, as the zenoh-c ABI's reader of the same document takes it.
    #[cfg(feature = "config-document")]
    fn ext_members(text: &str) -> Result<Json5Value, ZResult> {
        let Ok(Json5Value::Object(members)) = json5::parse(text) else {
            return Err(Z_ERR_CONFIG_INVALID_VALUE);
        };
        Ok(Json5Value::Object(
            members
                .into_iter()
                .filter(|(key, value)| key == EXT_MEMBER && !matches!(value, Json5Value::Null))
                .collect(),
        ))
    }

    /// What the runtime's door answers for `text` when its document is read as a tree, by the
    /// reader of a node's document the other ABIs read it with: the reference the door's walker is
    /// held to.
    #[cfg(feature = "config-document")]
    fn runtime_limits_by_tree(text: &str) -> Result<RuntimeLimits, ZResult> {
        let document = ext_members(text)?;
        let read = policy_document::statements_from_json5(&document)
            .map_err(|_| Z_ERR_CONFIG_INVALID_VALUE)?;
        let of_a_session = read.profile.is_some()
            || read.transport.is_some()
            || !read.statements.is_empty()
            || read.limits.iter().any(|stated| {
                SESSION_LIMITS
                    .iter()
                    .any(|entry| entry.id() == stated.limit)
            });
        #[cfg(feature = "key-wire-forms")]
        let of_a_session = of_a_session
            || read.key_ids != wz_session_core::shared_key_ids::KeyIdsAtOpen::default();
        let of_a_session = of_a_session || read.owned_address.is_some();
        if of_a_session {
            return Err(Z_ERR_CONFIG_INVALID_VALUE);
        }
        policy_document::resolve_document(
            policy_document::Base::node(SessionPolicy::defaults()),
            &document,
        )
        .map(|resolved| resolved.limits.runtime)
        .map_err(|_| Z_ERR_CONFIG_INVALID_VALUE)
    }

    /// What a reading of a document leaves: each thing it states in words, or `None` for a document
    /// refused. A thing no document states is not written, so a field a form of the build adds to
    /// the rows, or a policy or a limit the declaration adds, moves no reading.
    #[cfg(all(
        feature = "config-document",
        feature = "gossip",
        feature = "session-groups",
        feature = "key-wire-forms",
        feature = "entity-link-table",
        feature = "config-e2e"
    ))]
    type Reading = Option<Vec<String>>;

    /// The documents the reading of a document is held to, each with what it states as a config's
    /// and as a runtime's: every member of `zext` and of `scouting/gossip`, taken and refused,
    /// stated twice, `null`, unknown, escaped and nested to the bound, and text that is no
    /// document.
    #[cfg(all(
        feature = "config-document",
        feature = "gossip",
        feature = "session-groups",
        feature = "key-wire-forms",
        feature = "entity-link-table",
        feature = "config-e2e"
    ))]
    fn reading_corpus() -> Vec<(String, Reading, Reading)> {
        use crate::config_e2e::SYNTHETIC_CATALOG;
        let states = |facts: &[&str]| -> Reading {
            Some(facts.iter().map(|fact| String::from(*fact)).collect())
        };
        // A member both read; one a runtime passes over; and the refusals of both and of the
        // config's alone, for a member a runtime passes over unread.
        let both = |text: &str, facts: &[&str]| (String::from(text), states(facts), states(facts));
        let config = |text: &str, facts: &[&str]| (String::from(text), states(facts), states(&[]));
        let refused = |text: &str| (String::from(text), None, None);
        let config_refuses = |text: &str| (String::from(text), None, states(&[]));
        // A session's statement, refused as a runtime's document states it.
        let session = |text: &str, facts: &[&str]| (String::from(text), states(facts), None);
        // The program's transport and the ids of keys are refused by a build without them.
        let application = "{ zext: { transport: \"application\" } }";
        let application = if cfg!(feature = "app-transport") {
            both(application, &["transport Application"])
        } else {
            refused(application)
        };
        let dictionary =
            "{ zext: { \"key-ids\": { dictionary: [ { id: 40, key: \"lab/rig\" } ] } } }";
        let dictionary = if cfg!(feature = "shared-key-ids") {
            both(dictionary, &["a dictionary of key ids"])
        } else {
            refused(dictionary)
        };
        let e2e = format!("{{ node: 'dst', catalog: {SYNTHETIC_CATALOG} }}");
        let nested = |levels: usize| format!("{}{}", "[".repeat(levels), "]".repeat(levels));
        let within = MEMBER_DEPTH_OF_A_DOCUMENT;
        let past = within + 1;
        let mut corpus = std::vec![
            both("{}", &[]),
            config("{ mode: \"peer\" }", &["key 64 = peer"]),
            config("\u{feff}{ mode: \"client\" }", &["key 64 = client"]),
            config("{ \"mod\\u0065\": \"peer\" }", &["key 64 = peer"]),
            both("{ zext: null }", &[]),
            both("{ zext: {} }", &[]),
            refused("{ zext: {}, zext: {} }"),
            both("{ zext: { version: 1 }, zext: null }", &[]),
            both("{ zext: null, zext: { version: 1 } }", &[]),
            both("{ zext: null, zext: null }", &[]),
            refused("{ zext: true }"),
            refused("{ zext: [] }"),
            refused("{ zext: 1 }"),
            refused("{ zext: \"x\" }"),
            session(
                "{ \"z\\u0065xt\": { profile: \"standard\" } }",
                &["profile standard"],
            ),
            refused("{ zext: { version: 1, version: 1 } }"),
            refused("{ zext: { version: 2 } }"),
            both("{ zext: { transport: \"system\" } }", &["transport System"],),
            application,
            refused("{ zext: { transport: \"carrier-pigeon\" } }"),
            session("{ zext: { profile: \"standard\" } }", &["profile standard"],),
            session(
                "{ zext: { profile: \"standard\", \"owned-address\": \"192.0.2.7\" } }",
                &["profile standard", "owned address 192.0.2.7"],
            ),
            refused("{ zext: { profile: \"no-such-profile\" } }"),
            refused("{ zext: { profile: 1 } }"),
            session(
                "{ zext: { policies: { \"zid-derivation\": \"address-ports\" } } }",
                &["policy zid-derivation = address-ports"],
            ),
            refused("{ zext: { policies: [\"a\"] } }"),
            refused("{ zext: { policies: {}, policies: {} } }"),
            both(
                "{ zext: { limits: { MAX_SUBSCRIPTIONS: 1 } } }",
                &["limit MAX_SUBSCRIPTIONS = 1"],
            ),
            refused("{ zext: { limits: { MAX_SUBSCRIPTIONS: 1, MAX_SUBSCRIPTIONS: 1 } } }"),
            refused("{ zext: { limits: { NO_SUCH_LIMIT: 4 } } }"),
            (
                String::from("{ zext: { limits: { CATALOG_REPLAY_DEPTH_MAX: 1 } } }"),
                None,
                states(&["runtime limit CATALOG_REPLAY_DEPTH_MAX = 1"]),
            ),
            both(
                "{ zext: { \"limit\\u0073\": { MAX_SUBSCRIPTIONS: 1 } } }",
                &["limit MAX_SUBSCRIPTIONS = 1"],
            ),
            refused("{ zext: { colour: \"blue\" } }"),
            both("{ zext: { \"key-ids\": {} } }", &[]),
            dictionary,
            refused("{ zext: { \"key-ids\": {}, \"key-ids\": {} } }"),
            both(
                "{ zext: { \"owned-address\": \"127.0.0.1\" } }",
                &["owned address 127.0.0.1"],
            ),
            refused("{ zext: { \"owned-address\": \"127.0.0\" } }"),
            refused(
                "{ zext: { \"owned-address\": \"10.0.0.1\", \"owned-address\": \"10.0.0.2\" } }"
            ),
            both(
                "{ zext: { \"link-sets\": [ { links: [0, 3] } ] } }",
                &["link set 0b1001"],
            ),
            refused("{ zext: { \"link-sets\": [ { links: [64] } ] } }"),
            refused("{ zext: { \"link-sets\": [], \"link-sets\": [] } }"),
            refused("{ zext: { groups: [ { endpoint: \"tcp/192.0.2.1:7447\" } ] } }"),
            refused("{ zext: { groups: [], groups: [] } }"),
            refused("{ zext: { e2e: { node: 'dst' } } }"),
            config(
                "{ scouting: { gossip: { enabled: false } } }",
                &["gossip enabled = false"],
            ),
            config("{ scouting: { gossip: null } }", &[]),
            config(
                r#"{ scouting: { timeout: 1500, delay: 500, multicast: { enabled: false },
                    gossip: { enabled: true, multihop: false,
                              target: { peer: ["peer", "client"] } } } }"#,
                &[
                    "gossip enabled = true",
                    "gossip multihop = false",
                    "gossip target of a Peer = WhatAmIMatcher(6)",
                    "key 71 = 1500",
                    "key 69 = false",
                ],
            ),
            config_refuses("{ scouting: { gossip: { enable: true } } }"),
            config_refuses("{ scouting: { gossip: { target: { peer: [\"peer\"], peer: [] } } } }"),
            config_refuses("{ scouting: { gossip: {}, gossip: {} } }"),
            config_refuses("{ scouting: {}, scouting: {} }"),
            config_refuses("{ scouting: { gossip: 1 } }"),
            config_refuses("{ scouting: [] }"),
            config_refuses("{ scouting: null }"),
            config_refuses("{ scouting: { timeout: -1 } }"),
            config_refuses("{ scouting: { gossip: { bogus: 1 } } }"),
            config(
                "{ mode: \"client\", connect: { endpoints: [\"tcp/127.0.0.1:7447\"] } }",
                &["key 64 = client", "key 65 = tcp/127.0.0.1:7447"],
            ),
            config(
                "{ mode: \"peer\", listen: { endpoints: [\"tcp/127.0.0.1:1\"] } }",
                &["key 64 = peer", "key 66 = tcp/127.0.0.1:1"],
            ),
            config_refuses("{ mode: \"router\" }"),
            config_refuses("{ mode: \"peer\", mode: \"peer\" }"),
            config(
                "{ timestamping: { enabled: { router: true, peer: false, client: true } } }",
                &["key 74 = true"],
            ),
            config("{ metadata: { a: [1, { b: 2 }] }, id: null }", &[]),
            config_refuses("{ unknown: 1 }"),
            refused("{ zext: {} } {}"),
            refused("not a document"),
            refused(""),
            refused("[]"),
            (
                format!("{{ mode: \"peer\", zext: {{ e2e: {e2e} }} }}"),
                states(&["e2e", "key 64 = peer"]),
                None,
            ),
            refused(&format!("{{ zext: {{ e2e: {e2e}, e2e: {e2e} }} }}")),
            refused(&format!(
                "{{ zext: {{ e2e: {e2e} }}, zext: {{ e2e: {e2e} }} }}"
            )),
            config_refuses(&format!("{{ \"{}\": 1 }}", "a".repeat(70))),
            both(&format!("{{ metadata: {} }}", nested(within)), &[]),
            both(
                &format!("{{ zext: {{}}, metadata: {} }}", nested(within)),
                &[],
            ),
            refused(&format!("{{ metadata: {} }}", nested(past))),
            refused(&format!("{{ zext: {{}}, metadata: {} }}", nested(past))),
        ];
        // The runtime reads the groups' rows, and not the list the config's keys take.
        let groups = [
            "group cell udp/239.10.0.3:7452#iface=lo Some(Off) Some(8) Some(1024)",
            "group - udp/239.10.0.4:7453#iface=lo None None None",
        ];
        let listened = [
            "key 64 = peer",
            "key 66 = tcp/192.0.2.1:7447",
            "listened beside udp/239.10.0.1:7450#iface=lo",
        ];
        corpus.push((
            String::from(
                r#"{ mode: "peer",
                listen: { endpoints: ["udp/239.10.0.1:7450#iface=lo", "tcp/192.0.2.1:7447"] },
                zext: { groups: [
                    { id: "cell", endpoint: "udp/239.10.0.3:7452#iface=lo", loopback: "off",
                      members: 8, batch_bytes: 1024 },
                    { loopback: "session", endpoint: 'udp/239.10.0.4:7453#iface=lo' } ] } }"#,
            ),
            states(&[groups.as_slice(), &listened].concat()),
            states(&groups),
        ));
        for levels in [within - 2, past - 2] {
            corpus.push(refused(&format!(
                "{{ zext: {{ e2e: {{ node: 'dst', catalog: {} }} }} }}",
                nested(levels)
            )));
            corpus.push(refused(&format!(
                "{{ zext: {{ \"key-ids\": {{ dictionary: {} }} }} }}",
                nested(levels)
            )));
        }
        corpus
    }

    /// How deep a member of the document's object may nest.
    #[cfg(all(
        feature = "config-document",
        feature = "gossip",
        feature = "session-groups",
        feature = "key-wire-forms",
        feature = "entity-link-table",
        feature = "config-e2e"
    ))]
    const MEMBER_DEPTH_OF_A_DOCUMENT: usize = caps::CONFIG_DOCUMENT_DEPTH - 1;

    /// What `rows` state, in words.
    #[cfg(all(
        feature = "config-document",
        feature = "gossip",
        feature = "session-groups",
        feature = "key-wire-forms",
        feature = "entity-link-table",
        feature = "config-e2e"
    ))]
    fn stated_by(rows: &DocumentRows, policies: &PolicySet) -> Vec<String> {
        use wz_session_core::WhatAmI;
        let mut said = Vec::new();
        said.extend(
            rows.said
                .profile
                .map(|profile| format!("profile {}", profile.id())),
        );
        said.extend(
            policies
                .iter()
                .map(|stated| format!("policy {} = {}", stated.policy, stated.value)),
        );
        said.extend(
            wz_session_core::limits::SESSION_LIMITS
                .iter()
                .filter_map(|entry| {
                    let value = rows.limits.value_of(entry.id())?;
                    Some(format!("limit {} = {value}", entry.id()))
                }),
        );
        said.extend(
            rows.said
                .transport
                .as_ref()
                .map(|transport| format!("transport {transport:?}")),
        );
        if rows.tables().key_ids.holds_dictionary() {
            said.push(String::from("a dictionary of key ids"));
        }
        said.extend(
            rows.tables()
                .key_ids
                .links
                .iter()
                .map(|(link, form)| format!("keys of {link} {form:?}")),
        );
        said.extend(
            rows.said
                .owned_address
                .map(|own| format!("owned address {}", core::net::Ipv4Addr::from(own))),
        );
        for set in &rows.tables().link_sets {
            said.push(format!("link set {:#b}", set.slots));
            #[cfg(feature = "named-link-sets")]
            said.extend(
                set.groups
                    .iter()
                    .map(|group| format!("link set of {}", group.as_str())),
            );
        }
        let gossip = &rows.said.gossip;
        for (key, value) in [("enabled", gossip.enabled), ("multihop", gossip.multihop)] {
            said.extend(value.map(|value| format!("gossip {key} = {value}")));
        }
        for mode in [WhatAmI::Router, WhatAmI::Peer, WhatAmI::Client] {
            let keys = gossip.keys_for(mode);
            said.extend(
                keys.target
                    .map(|target| format!("gossip target of a {mode:?} = {target:?}")),
            );
            said.extend(
                keys.autoconnect
                    .map(|whom| format!("gossip autoconnect of a {mode:?} = {whom:?}")),
            );
            said.extend(
                keys.autoconnect_strategy
                    .map(|how| format!("gossip strategy of a {mode:?} = {how:?}")),
            );
        }
        for row in rows.tables().groups.rows() {
            let id = row.id.as_ref().map_or("-", |id| id.as_str());
            let options = &row.options;
            said.push(format!(
                "group {id} {} {:?} {:?} {:?}",
                row.endpoint, options.loopback, options.members, options.batch_bytes
            ));
        }
        if rows.tables().e2e.is_some() {
            said.push(String::from("e2e"));
        }
        said
    }

    /// What reading `text` as a config's document leaves, and as a runtime's: the config's keys to
    /// write and the groups its listen list names beside the one kept, and the runtime's limits.
    #[cfg(all(
        feature = "config-document",
        feature = "gossip",
        feature = "session-groups",
        feature = "key-wire-forms",
        feature = "entity-link-table",
        feature = "config-e2e"
    ))]
    fn readings_of(text: &str) -> (Reading, Reading) {
        use crate::config::ValueText;
        let refused = |code| assert_eq!(code, Z_ERR_CONFIG_INVALID_VALUE, "{text}");
        let mut policies = PolicyStatements::none();
        let mut keys = DocumentKeys::new();
        let config = policies
            .read_document(text, &mut keys, None)
            .and_then(|()| {
                let written = keys.written(None)?;
                let mut said = stated_by(&policies.document, &policies.stated.of_document());
                written
                    .each_value(|key, value| {
                        let mut read = String::new();
                        value
                            .write_text(&mut read)
                            .expect("a value of one key is written whole");
                        said.push(format!("key {key} = {read}"));
                        Ok::<(), core::convert::Infallible>(())
                    })
                    .unwrap_or_else(|never| match never {});
                for group in written.listened_beside() {
                    let read = group.expect("a locator of the document decodes");
                    said.push(format!("listened beside {read}"));
                }
                Ok(said)
            })
            .map_err(refused)
            .ok();
        let mut rows = DocumentRows::default();
        let mut stated = RuntimeRows::new();
        let reader = RowsReader::of(&mut rows, DocumentOf::Runtime(&mut stated), None);
        let runtime = read_document_text(text, None, reader)
            .map(|()| {
                let mut said = stated_by(&rows, &PolicySet::new());
                said.extend(
                    stated
                        .stated()
                        .iter()
                        .map(|row| format!("runtime limit {} = {}", row.limit, row.value)),
                );
                said
            })
            .map_err(refused)
            .ok();
        (config, runtime)
    }

    /// Each document of the corpus leaves what it states and nothing beside, or is refused, read as
    /// a config's and as a runtime's, whichever members of `zext` and `scouting/gossip` it states.
    /// Turned red by a walk that takes what the reader refuses or reads a member into other rows,
    /// such as one that counts `zext: null` as a statement of the member; not by a field, a policy
    /// or a limit no document of the corpus states.
    #[cfg(all(
        feature = "config-document",
        feature = "gossip",
        feature = "session-groups",
        feature = "key-wire-forms",
        feature = "entity-link-table",
        feature = "config-e2e"
    ))]
    #[test]
    fn each_document_reads_as_it_did_before_the_table_walked_zext() {
        let differs: Vec<String> = reading_corpus()
            .into_iter()
            .filter_map(|(text, config, runtime)| {
                let read = readings_of(&text);
                (read != (config.clone(), runtime.clone()))
                    .then(|| format!("{text}\n  read: {read:?}\n  want: {:?}", (config, runtime)))
            })
            .collect();
        assert!(
            differs.is_empty(),
            "{} readings differ:\n{}",
            differs.len(),
            differs.join("\n")
        );
    }

    #[cfg(feature = "config-document")]
    fn policies_document(statements: &[(&str, &str)]) -> String {
        let members: Vec<String> = statements
            .iter()
            .map(|(policy, value)| format!("\"{policy}\": \"{value}\""))
            .collect();
        format!(
            "{{ mode: \"peer\", zext: {{ policies: {{ {} }} }} }}",
            members.join(", ")
        )
    }

    /// A config that states nothing resolves the build's policies and the limits every session of
    /// this ABI opens under (`crate::session::opening_limits`), no value from any layer. Turned
    /// red by a resolution that starts from the build's limits instead.
    #[test]
    fn a_config_that_states_nothing_opens_under_the_opening_limits() {
        let expected = stating_nothing();
        let config = Config::new();
        assert_eq!(config.resolved(), expected);
        assert_eq!(resolve_policy(&PolicyStatements::none()), Ok(expected));
    }

    /// What the open resolves for a config is what the record of where each value came from
    /// resolves: the two snapshots of a config that states nothing and of one whose door kept a
    /// statement. Turned red by an open that resolves its snapshots by another path than the
    /// record.
    #[test]
    fn the_open_resolves_the_snapshots_the_record_of_origins_resolves() {
        assert_eq!(
            resolve_snapshots(&PolicyStatements::none()),
            (OPENING_POLICY, crate::session::opening_limits())
        );
        let (entry, value) = one_allowed();
        let mut config = Config::new();
        assert_eq!(config.policy(entry.id(), value), Z_OK);
        let recorded = config.resolved();
        assert_eq!(
            resolve_snapshots(&config.state().policies),
            (recorded.policy, recorded.limits.session)
        );
    }

    /// A statement the build refuses reaches no open: each door that takes one answers
    /// `Z_ERR_CONFIG_INVALID_VALUE`, and the config opens as one that states nothing. Turned red by
    /// a door that keeps a statement it did not judge.
    #[test]
    fn a_statement_the_build_refuses_reaches_no_open() {
        let (policy, value) = PolicyStatements::refused_statement();
        let mut config = Config::new();
        assert_eq!(config.policy(policy, value), Z_ERR_CONFIG_INVALID_VALUE);
        #[cfg(feature = "config-document")]
        assert_eq!(
            config.document(&policies_document(&[(policy, value)])),
            Z_ERR_CONFIG_INVALID_VALUE
        );
        assert_eq!(config.resolved(), stating_nothing());
        let policy = config.state().policies.policy();
        assert_eq!(policy, OpenPolicy::Held(&OPENING_POLICY));
    }

    /// zenoh's value of a rule of a session is one a program may state only in a build with
    /// `zenoh-session-rules`, which the pico ABI has off: without it the door refuses the value as it
    /// does any other the build left out. CONTROL: a policy of another kind is taken in either
    /// build. Turned red by a feature that brings no domain its second value.
    #[test]
    fn zenohs_value_of_a_session_rule_is_taken_only_where_the_build_carries_the_rules() {
        let (entry, value) = one_allowed();
        let mut config = Config::new();
        assert_eq!(config.policy(entry.id(), value), Z_OK, "CONTROL");
        let answer = if cfg!(feature = "zenoh-session-rules") {
            Z_OK
        } else {
            Z_ERR_CONFIG_INVALID_VALUE
        };
        for (policy, zenohs) in [
            ("open-initial-sn", "zid-hash"),
            ("droppable", "best-effort-or-drop"),
        ] {
            assert_eq!(config.policy(policy, zenohs), answer, "{policy}");
        }
    }

    /// The retired `outbound-key-canon`, `congestion-control-check`, `dial-in-flight`,
    /// `reply-ext-chain`, `stale-sn-chain`, `consolidation-numbering`,
    /// `held-replies-at-deadline`, `link-lease` and `lease-expiry` are names no policy has: the policy
    /// door refuses each with the code it gives any unknown policy and records nothing. The CONTROL is
    /// the same of a name no policy ever had. Turned red by a policy brought back under one of the names.
    #[test]
    fn a_retired_policy_is_refused_as_an_unknown_one() {
        let retired = [
            "outbound-key-canon",
            "congestion-control-check",
            "dial-in-flight",
            "reply-ext-chain",
            "stale-sn-chain",
            "consolidation-numbering",
            "held-replies-at-deadline",
            "link-lease",
            "lease-expiry",
        ];
        assert!(POLICIES.iter().all(|entry| !retired.contains(&entry.id())));
        for name in [
            "outbound-key-canon",
            "congestion-control-check",
            "dial-in-flight",
            "reply-ext-chain",
            "stale-sn-chain",
            "consolidation-numbering",
            "held-replies-at-deadline",
            "link-lease",
            "lease-expiry",
            "no-such-policy",
        ] {
            for value in [
                "on",
                "off",
                "read-past",
                "refuse",
                "end",
                "keep",
                "none-at-zero",
                "deliver",
                "discard",
                "dialler-adopts",
                "peers",
                "after-last-receipt",
                "once-a-lease",
            ] {
                let mut config = Config::new();
                assert_eq!(
                    config.policy(name, value),
                    Z_ERR_CONFIG_INVALID_VALUE,
                    "{name}"
                );
                assert!(
                    config.state().policies.stated.of_doors().is_empty(),
                    "{name}"
                );
            }
        }
    }

    /// The policy door refuses what the build refuses, by the same code, and a refused statement
    /// leaves the earlier one standing.
    #[test]
    fn the_policy_door_refuses_what_the_build_refuses_and_changes_nothing() {
        let (entry, value) = one_allowed();
        let mut config = Config::new();
        assert_eq!(config.policy(entry.id(), value), Z_OK);
        assert_eq!(
            config.policy("no-such-policy", value),
            Z_ERR_CONFIG_INVALID_VALUE
        );
        assert_eq!(
            config.policy(entry.id(), "no-such-value"),
            Z_ERR_CONFIG_INVALID_VALUE
        );
        // A value the policy has and the build's domain leaves out, where the build has one.
        if let Some((outside, left_out)) = decidable().find_map(|entry| {
            let left_out = entry
                .values()
                .iter()
                .find(|value| !entry.domain().contains(value))?;
            Some((entry, left_out))
        }) {
            assert_eq!(
                config.policy(outside.id(), left_out),
                Z_ERR_CONFIG_INVALID_VALUE
            );
        }
        // A policy only the build decides, where the build has one.
        if let Some(bound) = POLICIES
            .iter()
            .find(|entry| entry.binding() == Binding::Build)
        {
            assert_eq!(
                config.policy(
                    bound.id(),
                    bound.values().get(0).expect("a policy has a value")
                ),
                Z_ERR_CONFIG_INVALID_VALUE
            );
        }
        let resolved = config.resolved();
        assert_eq!(entry.value_in(&resolved.policy), value);
        assert_eq!(resolved.provenance.origin(entry.id()), Some(Origin::Api));
        assert_eq!(
            config.state().policies.stated.of_doors().len(),
            1,
            "only the kept one"
        );
    }

    /// A config that names a profile and states no policy opens under the image's own row of it, and
    /// one that states a policy under a composition of its own, whichever of the two its document
    /// or a door says. Turned red by an open that composes a profile nothing is stated over.
    #[cfg(feature = "config-document")]
    #[test]
    fn a_config_of_a_profile_alone_opens_under_the_images_row() {
        let (entry, value) = one_allowed();
        let mut composing = 0;
        for profile in wz_session_core::policy::PROFILES
            .iter()
            .filter(|profile| profile.composes())
        {
            let id = profile.id();
            let mut named = Config::new();
            assert_eq!(named.profile(id), Z_OK);
            let mut read = Config::new();
            assert_eq!(
                read.document(&format!("{{ zext: {{ profile: \"{id}\" }} }}")),
                Z_OK
            );
            for mut config in [named, read] {
                let policy = config.state().policies.policy();
                assert_eq!(policy, OpenPolicy::Held(under(Some(profile))));
                assert!(core::ptr::eq(policy.get(), under(Some(profile))), "{id}");
                assert_eq!(config.policy(entry.id(), value), Z_OK);
                let stated = config.state().policies.policy();
                assert!(matches!(stated, OpenPolicy::Composed(_)), "{id}");
                assert_eq!(entry.value_in(stated.get()), value);
                composing += 1;
            }
        }
        assert!(composing > 0, "CONTROL: a profile an open composes");
    }

    /// A refused statement or profile leaves what the config stated as it was, byte for byte: the
    /// statements of the policies and the profile, with one of each stated before. A policy or a
    /// value that is no UTF-8 is refused as any other unknown name. A profile the build has is
    /// refused by a document's dictionary past its limit, set here as no document door keeps it.
    /// Turned red by a door that writes before it judged and does not put back what it took.
    #[test]
    fn a_refused_door_leaves_what_the_config_stated_as_it_was() {
        let (entry, value) = one_allowed();
        let mut config = Config::new();
        assert_eq!(config.policy(entry.id(), value), Z_OK);
        let stated = |config: &Config| {
            let policies = &config.state().policies;
            (
                policies.stated.of_doors(),
                *policies.policy().get(),
                policies.profile.map(core::ptr::from_ref::<Profile>),
            )
        };
        let before = stated(&config);
        let unread = CString::new(&b"\xff\xfe"[..]).unwrap();
        let id = CString::new(entry.id()).unwrap();
        for (policy, value) in [(&unread, &unread), (&id, &unread), (&unread, &id)] {
            // SAFETY: a live config and two live strings.
            let code =
                unsafe { zext_config_set_policy(config.loaned(), policy.as_ptr(), value.as_ptr()) };
            assert_eq!(code, Z_ERR_CONFIG_INVALID_VALUE);
            assert_eq!(stated(&config), before);
        }
        for value in ["", "no-such-value"] {
            assert_eq!(config.policy(entry.id(), value), Z_ERR_CONFIG_INVALID_VALUE);
            assert_eq!(stated(&config), before, "{value:?}");
        }
        assert_eq!(
            config.profile("no-such-profile"),
            Z_ERR_CONFIG_INVALID_VALUE
        );
        assert_eq!(stated(&config), before);

        #[cfg(all(feature = "config-document", feature = "shared-key-ids"))]
        {
            use wz_session_core::shared_key_ids::KeyIds;
            let two = KeyIds::new([(40, "lab/rig"), (41, "lab/rig/alpha")]).expect("two keys");
            let document = &mut config.state_mut().policies.document;
            document.tables_mut().key_ids.ids = Some(two);
            document
                .limits
                .admit("MAX_SHARED_KEY_IDS", LimitValue::Integer(1))
                .expect("the build takes a lower bound");
            let standard = Profile::find("standard").expect("declared");
            for held in [None, Some(standard)] {
                config.state_mut().policies.profile = held;
                let before = stated(&config);
                assert_eq!(config.profile("standard"), Z_ERR_CONFIG_INVALID_VALUE);
                assert_eq!(stated(&config), before, "the profile named before stays");
            }
        }
    }

    /// A behaviour's policy is admitted where the build carries the behaviour, whatever layout it
    /// has, and refused by its key, whatever the value, where it does not. Turned red by a domain
    /// that follows the option fields' layout rather than the delivery, or by a build that admits
    /// a policy of a behaviour it has no code of.
    #[test]
    fn a_behaviours_policy_is_admitted_on_where_the_build_carries_it() {
        let mut config = Config::new();
        for (policy, carried) in [
            ("local-subscriber", cfg!(feature = "local-subscriber")),
            ("local-queryable", cfg!(feature = "local-queryable")),
            (
                "multicast-declarations",
                cfg!(feature = "multicast-declarations"),
            ),
        ] {
            let want = if carried {
                Z_OK
            } else {
                Z_ERR_CONFIG_INVALID_VALUE
            };
            assert_eq!(config.policy(policy, "on"), want, "{policy} on");
            assert_eq!(config.policy(policy, "off"), want, "{policy} off");
        }
    }

    #[test]
    fn a_door_refuses_a_null_config_or_argument() {
        let (entry, value) = one_allowed();
        let (policy, value) = (
            CString::new(entry.id()).unwrap(),
            CString::new(value).unwrap(),
        );
        let mut config = Config::new();
        // SAFETY: each pointer is null or live.
        unsafe {
            assert_eq!(
                zext_config_set_policy(core::ptr::null_mut(), policy.as_ptr(), value.as_ptr()),
                Z_ERR_NULL
            );
            assert_eq!(
                zext_config_set_policy(config.loaned(), core::ptr::null(), value.as_ptr()),
                Z_ERR_NULL
            );
            assert_eq!(
                zext_config_set_policy(config.loaned(), policy.as_ptr(), core::ptr::null()),
                Z_ERR_NULL
            );
            assert_eq!(
                zext_config_set_profile(core::ptr::null_mut(), policy.as_ptr()),
                Z_ERR_NULL
            );
            assert_eq!(
                zext_config_set_profile(config.loaned(), core::ptr::null()),
                Z_ERR_NULL
            );
            #[cfg(feature = "config-document")]
            assert_eq!(
                zext_config_apply_document(config.loaned(), core::ptr::null()),
                Z_ERR_NULL
            );
        }
        assert!(config.state().policies.stated.of_doors().is_empty());
    }

    /// A second statement of a policy replaces the first rather than being refused as one stated
    /// twice.
    #[test]
    fn a_second_statement_of_a_policy_replaces_the_first() {
        let (entry, first, second) = two_allowed();
        let mut config = Config::new();
        assert_eq!(config.policy(entry.id(), first), Z_OK);
        assert_eq!(config.policy(entry.id(), second), Z_OK);
        assert_eq!(entry.value_in(&config.resolved().policy), second);
        assert_eq!(config.state().policies.stated.of_doors().len(), 1);
    }

    /// A statement and a profile the doors keep are the build's own rows, not copies of the text the
    /// caller handed, so a config holds them in no memory of its own. Turned red by a door that
    /// keeps a copy of what it is handed.
    #[test]
    fn the_doors_keep_the_builds_own_ids() {
        let (entry, value) = one_allowed();
        let mut config = Config::new();
        assert_eq!(config.policy(entry.id(), value), Z_OK);
        let held = config
            .state()
            .policies
            .stated
            .of_doors()
            .value_of(entry.id())
            .expect("a statement kept");
        assert!(entry
            .values()
            .iter()
            .any(|known| core::ptr::eq(known, held)));
        if standard_allowed().is_some() {
            assert_eq!(config.profile("standard"), Z_OK);
            let kept = config.state().policies.profile.expect("a profile kept");
            let declared = Profile::find("standard").expect("declared");
            assert!(core::ptr::eq(kept, declared));
        }
    }

    #[test]
    fn the_profile_door_refuses_a_profile_the_build_does_not_have() {
        let mut config = Config::new();
        let standard = standard_allowed();
        match standard {
            Some(_) => assert_eq!(config.profile("standard"), Z_OK),
            // The build leaves a value the profile states out of a domain.
            None => assert_eq!(config.profile("standard"), Z_ERR_CONFIG_INVALID_VALUE),
        }
        assert_eq!(
            config.profile("no-such-profile"),
            Z_ERR_CONFIG_INVALID_VALUE
        );
        let resolved = config.resolved();
        assert!(resolved.provenance.iter().all(|(entry, origin)| {
            origin
                == match standard {
                    Some(_) => origin_under_profile(entry, "standard"),
                    None => Origin::BuildDefault,
                }
        }));
    }

    /// Every shape step 4a refuses in a document's `zext` member, and text that is no JSON5 object,
    /// is refused by the document door, which keeps the document it held.
    #[cfg(feature = "config-document")]
    #[test]
    fn the_document_door_refuses_each_refused_shape_and_keeps_the_last_document() {
        let (entry, value) = one_allowed();
        let mut config = Config::new();
        assert_eq!(
            config.document(&policies_document(&[(entry.id(), value)])),
            Z_OK
        );
        let refused = [
            String::from("{ zext: "),
            String::from("[1, 2]"),
            String::from("{ zext: \"standard\" }"),
            String::from("{ zext: { policies: [\"a\", \"b\"] } }"),
            String::from("{ zext: { profile: 1 } }"),
            String::from("{ zext: { limits: { NO_SUCH_LIMIT: 4 } } }"),
            String::from("{ zext: { limits: [4] } }"),
            String::from("{ zext: { colour: \"blue\" } }"),
            String::from("{ zext: { profile: \"no-such-profile\" } }"),
            String::from("{ zext: {}, zext: {} }"),
            policies_document(&[("no-such-policy", value)]),
            policies_document(&[(entry.id(), "no-such-value")]),
            policies_document(&[(entry.id(), value), (entry.id(), value)]),
        ];
        for text in &refused {
            assert_eq!(config.document(text), Z_ERR_CONFIG_INVALID_VALUE, "{text}");
        }
        let resolved = config.resolved();
        assert_eq!(entry.value_in(&resolved.policy), value);
        assert_eq!(
            resolved.provenance.origin(entry.id()),
            Some(Origin::Document)
        );
    }

    /// The document door takes the version this build reads and refuses any other, and takes
    /// `zext/transport` as `system`, or as `application` in a build that carries the program's
    /// transport; a value of neither, one that is no string, and either member stated twice are
    /// refused. Turned red by a door that steps over either member, or takes a version it does
    /// not read.
    #[cfg(feature = "config-document")]
    #[test]
    fn the_document_door_reads_the_version_and_the_transport() {
        let mut config = Config::new();
        assert_eq!(config.document("{ zext: { version: 1 } }"), Z_OK);
        assert_eq!(config.document("{ zext: { transport: \"system\" } }"), Z_OK);
        for refused in [
            "{ zext: { version: 2 } }",
            "{ zext: { version: \"1\" } }",
            "{ zext: { version: 1, version: 1 } }",
            "{ zext: { transport: \"carrier-pigeon\" } }",
            "{ zext: { transport: 1 } }",
            "{ zext: { transport: \"system\", transport: \"system\" } }",
        ] {
            assert_eq!(
                config.document(refused),
                Z_ERR_CONFIG_INVALID_VALUE,
                "{refused}"
            );
        }
        let application = config.document("{ zext: { transport: \"application\" } }");
        if cfg!(feature = "app-transport") {
            assert_eq!(application, Z_OK);
        } else {
            assert_eq!(application, Z_ERR_CONFIG_INVALID_VALUE);
        }
    }

    /// The open is refused for a document that asks for the program's transport while the config
    /// is handed none, and not for one that states the system's sockets. Turned red by an open
    /// that opens such a config on the system's sockets.
    #[cfg(all(feature = "config-document", feature = "app-transport"))]
    #[test]
    fn an_open_without_the_program_transport_its_document_asks_for_is_refused() {
        let mut config = Config::new();
        assert_eq!(config.document("{ zext: { transport: \"system\" } }"), Z_OK);
        assert_eq!(crate::session::transport_refused(config.state()), None);
        assert_eq!(
            config.document("{ zext: { transport: \"application\" } }"),
            Z_OK
        );
        assert_eq!(
            crate::session::transport_refused(config.state()),
            Some(Z_ERR_CONFIG_INVALID_VALUE)
        );
    }

    /// A build without the `shared-key-ids` capability refuses a document that states key ids,
    /// by name, and keeps the config as it was.
    #[cfg(all(feature = "config-document", not(feature = "shared-key-ids")))]
    #[test]
    fn the_document_door_refuses_key_ids_without_the_capability() {
        let mut config = Config::new();
        assert_eq!(
            config.document(
                r#"{ zext: { "key-ids": { dictionary: [ { id: 40, key: "lab/rig" } ] } } }"#
            ),
            Z_ERR_CONFIG_INVALID_VALUE
        );
        assert_eq!(config.resolved(), stating_nothing());
    }

    /// The door reads `zext/key-ids` where it lies, into the rows of its entries, as the tree
    /// reader the other ABIs read it with reads it; a refused part of it refuses the document, and
    /// the config keeps the key ids it held. Turned red by a door whose reader drops a link or an
    /// entry, or keeps what a refused document stated.
    #[cfg(all(feature = "config-document", feature = "shared-key-ids"))]
    #[test]
    fn the_document_door_reads_key_ids_as_the_tree_reader_does() {
        let text = r#"{ mode: "peer", zext: { "key-ids": {
            dictionary: [ { id: 40, key: "lab/rig" }, { key: 'lab/rig/alpha', id: 0x29 } ],
            links: [ { locator: "tcp/192.0.2.7:7447", form: "declared" } ] } } }"#;
        let mut config = Config::new();
        assert_eq!(config.document(text), Z_OK);
        let tree = policy_document::statements_from_json5(&ext_members(text).expect("an object"))
            .expect("well formed")
            .key_ids;
        assert!(
            tree.ids.is_some() && !tree.links.is_empty(),
            "CONTROL: the document states a dictionary and a link"
        );
        let read = |config: &Config| {
            config
                .state()
                .policies
                .document_key_ids()
                .expect("the door's rows")
        };
        assert_eq!(read(&config), tree);

        assert_eq!(
            config.document(
                r#"{ zext: { "key-ids": { dictionary: [ { id: 0, key: "lab/a" } ] } } }"#
            ),
            Z_ERR_CONFIG_INVALID_VALUE
        );
        assert_eq!(
            read(&config),
            tree,
            "a refused document keeps the key ids the config held"
        );
    }

    /// The document's waits of a congested queue are kept for the open and state no policy; a
    /// refused document leaves those the config held, and so does one that states none, each wait
    /// apart. Turned red by a door that drops what the walk handed it, or what a document before
    /// stated.
    #[cfg(feature = "config-document")]
    #[test]
    fn the_document_door_keeps_the_waits_of_a_congested_queue() {
        use crate::session::StatedWaits;
        let text = |congestion: &str| {
            format!(
                "{{ transport: {{ link: {{ tx: {{ queue: {{ \
                 congestion_control: {{ {congestion} }} }} }} }} }} }}"
            )
        };
        let mut config = Config::new();
        let waits = |config: &Config| config.state().policies.document_waits();
        assert_eq!(waits(&config), StatedWaits::default());
        let stated = StatedWaits {
            before_drop_us: Some(500_000),
            drop_fragments_us: Some(7),
            before_close_us: Some(0),
        };
        let all = "drop: { wait_before_drop: 500000, max_wait_before_drop_fragments: 7 }, \
                   block: { wait_before_close: 0 }";
        assert_eq!(config.document(&text(all)), Z_OK);
        assert_eq!(waits(&config), stated);
        assert_eq!(config.resolved(), stating_nothing(), "no policy");
        assert_eq!(
            config.document(&text("drop: { wait_before_drop: 'long' }")),
            Z_ERR_CONFIG_INVALID_VALUE
        );
        assert_eq!(waits(&config), stated, "a refused document moves nothing");
        assert_eq!(
            config.document(&text("block: { wait_before_close: 9 }")),
            Z_OK
        );
        assert_eq!(
            waits(&config),
            StatedWaits {
                before_close_us: Some(9),
                ..stated
            }
        );
        for silent in ["{ mode: \"client\" }", "{ zext: { version: 1 } }"] {
            assert_eq!(config.document(silent), Z_OK);
            assert_eq!(
                waits(&config),
                StatedWaits {
                    before_close_us: Some(9),
                    ..stated
                },
                "{silent}"
            );
        }
    }

    /// A document that states `value` for the member at `path`, whose names a `/` parts.
    #[cfg(feature = "config-document")]
    fn stating(path: &str, value: &str) -> String {
        path.rsplit('/').fold(String::from(value), |inner, name| {
            format!("{{ \"{name}\": {inner} }}")
        })
    }

    /// Two values of the member at `path` of a document, each stating something of a config; none
    /// of one the build refuses whatever it states.
    #[cfg(feature = "config-document")]
    fn two_values(path: &str) -> Option<[String; 2]> {
        let two = |one: &str, other: &str| Some([String::from(one), String::from(other)]);
        match path {
            "mode" => two("\"peer\"", "\"client\""),
            "connect/endpoints" | "listen/endpoints" => {
                two("[\"tcp/192.0.2.1:7447\"]", "[\"tcp/192.0.2.2:7447\"]")
            }
            "connect/timeout_ms" | "listen/timeout_ms" | "scouting/timeout" => two("100", "200"),
            "connect/exit_on_failure"
            | "listen/exit_on_failure"
            | "scouting/multicast/enabled"
            | "scouting/gossip/enabled"
            | "scouting/gossip/multihop"
            | "timestamping/enabled" => two("true", "false"),
            "scouting/multicast/address" => two("\"224.0.0.225:7446\"", "\"224.0.0.226:7446\""),
            "scouting/gossip/target" => two("[\"router\"]", "{ peer: [\"peer\"] }"),
            "scouting/gossip/autoconnect" => two("[\"router\"]", "{ peer: [\"peer\"] }"),
            "scouting/gossip/autoconnect_strategy" => {
                two("\"always\"", "{ peer: \"greater-zid\" }")
            }
            "transport/link/tx/queue/congestion_control/drop/wait_before_drop"
            | "transport/link/tx/queue/congestion_control/drop/max_wait_before_drop_fragments"
            | "transport/link/tx/queue/congestion_control/block/wait_before_close" => two("0", "7"),
            "zext/version" => two("1", "1"),
            "zext/transport" => two("\"system\"", "\"system\""),
            "zext/profile" => standard_allowed().and(two("\"standard\"", "\"standard\"")),
            "zext/policies" => {
                let (entry, value) = one_allowed();
                let stated = format!("{{ \"{}\": \"{value}\" }}", entry.id());
                two(&stated, &stated)
            }
            "zext/limits" => two("{ MAX_SUBSCRIPTIONS: 1 }", "{ MAX_SUBSCRIPTIONS: 1 }"),
            "zext/owned-address" => two("\"192.0.2.7\"", "\"192.0.2.8\""),
            "zext/key-ids" => {
                let links =
                    "{ links: [ { locator: \"tcp/192.0.2.7:7447\", form: \"declared\" } ] }";
                two(links, links)
            }
            "zext/link-sets" => two("[ { links: [1] } ]", "[ { links: [0] } ]"),
            "zext/groups" => two(
                "[ { endpoint: \"udp/239.10.0.3:7452#iface=lo\" } ]",
                "[ { endpoint: \"udp/239.10.0.4:7452#iface=lo\" } ]",
            ),
            #[cfg(feature = "config-e2e")]
            "zext/e2e" => {
                let catalog = crate::config_e2e::SYNTHETIC_CATALOG;
                let [dst, src] =
                    ["dst", "src"].map(|node| format!("{{ node: '{node}', catalog: {catalog} }}"));
                Some([dst, src])
            }
            other => panic!("the document's {other} has no value here: state two"),
        }
    }

    /// Every member of a document that states something of a config, by its path, against a second
    /// document. What one of `zext` states goes with that member, whatever the second states; what
    /// any other states stands until a document states that member again. The members are the
    /// table's, so one it gains fails here until its values are written. Turned red by a member
    /// beside `zext` whose value goes with the document, or one of `zext` that outlives it.
    #[cfg(feature = "config-document")]
    #[test]
    fn a_second_document_leaves_every_member_it_does_not_state_but_the_whole_of_zext() {
        /// What a config holds: its keys' values, and what its document states beside them.
        fn held(config: &Config) -> (Vec<(u8, String)>, String) {
            let state = config.state();
            let mut keys = Vec::new();
            for key in 0..=u8::MAX {
                let values = state.values(key);
                keys.extend(values.iter().map(|value| (key, String::from(value))));
            }
            let said = &state.policies.document.said;
            let beside = format!("{:?}", said.waits);
            #[cfg(feature = "gossip")]
            let beside = format!("{beside} {:?}", said.gossip);
            let zext = said.profile.is_some()
                || said.transport.is_some()
                || said.owned_address.is_some()
                || !state.policies.document.limits.is_empty()
                || state.policies.stated.document_states();
            #[cfg(any(
                feature = "key-wire-forms",
                feature = "entity-link-table",
                feature = "session-groups",
                feature = "config-e2e"
            ))]
            let zext = zext || state.policies.document.tables.is_some();
            (keys, format!("{beside} zext: {zext}"))
        }
        let mut stated = 0;
        for path in crate::config_members::stating_members() {
            // Its members are read by the reader of rows, so they are named here.
            let paths = if path == "scouting/gossip" {
                [
                    "enabled",
                    "multihop",
                    "target",
                    "autoconnect",
                    "autoconnect_strategy",
                ]
                .map(|key| format!("{path}/{key}"))
                .to_vec()
            } else {
                vec![path]
            };
            for path in paths {
                // Stated of the listen list and kept with it, which a test of its own reads.
                if path == "zext/listen-entries" {
                    continue;
                }
                let Some([one, other]) = two_values(&path) else {
                    continue;
                };
                stated += 1;
                let of_zext = path.starts_with("zext/");
                let nothing = held(&Config::new());
                for second in ["{ zext: { version: 1 } }", "{ metadata: {} }", "{}"] {
                    let mut config = Config::new();
                    assert_eq!(config.document(&stating(&path, &one)), Z_OK, "{path}");
                    let first = held(&config);
                    if path != "zext/version" {
                        assert_ne!(first, nothing, "CONTROL: {path} states something");
                    }
                    assert_eq!(config.document(second), Z_OK, "{path}, then {second}");
                    let kept = if of_zext { &nothing } else { &first };
                    assert_eq!(&held(&config), kept, "{path}, then {second}");
                }
                if !of_zext {
                    let mut config = Config::new();
                    assert_eq!(config.document(&stating(&path, &one)), Z_OK, "{path}");
                    let first = held(&config);
                    assert_eq!(config.document(&stating(&path, &other)), Z_OK, "{path}");
                    assert_ne!(held(&config), first, "{path} is stated again");
                }
            }
        }
        assert!(stated > 0, "no member was read");
    }

    /// The door reads `zext/owned-address` as the tree reader does: the address of a node is kept
    /// for the open and states no policy, and text that is no IPv4 address of a node, a value that
    /// is not a string and the member stated twice are refused with the config left as it was. A
    /// runtime's document states no address, which is a session's.
    #[cfg(feature = "config-document")]
    #[test]
    fn the_document_door_reads_the_owned_address_as_the_tree_reader_does() {
        let text = r#"{ mode: "client", zext: { "owned-address": "127.0.0.1" } }"#;
        let tree = policy_document::statements_from_json5(&ext_members(text).expect("an object"))
            .expect("well formed")
            .owned_address;
        assert_eq!(
            tree,
            Some([127, 0, 0, 1]),
            "CONTROL: the tree reader reads it"
        );
        let mut config = Config::new();
        assert_eq!(config.state().policies.document_owned_address(), None);
        assert_eq!(config.document(text), Z_OK);
        assert_eq!(config.state().policies.document_owned_address(), tree);
        assert_eq!(
            config.resolved(),
            stating_nothing(),
            "the address states no policy"
        );
        for refused in [
            r#"{ zext: { "owned-address": "127.0.0" } }"#,
            r#"{ zext: { "owned-address": "127.0.0.1.1" } }"#,
            r#"{ zext: { "owned-address": "255.255.255.255.255" } }"#,
            r#"{ zext: { "owned-address": "0.0.0.0" } }"#,
            r#"{ zext: { "owned-address": "239.1.2.3" } }"#,
            r#"{ zext: { "owned-address": 2130706433 } }"#,
            r#"{ zext: { "owned-address": "10.0.0.1", "owned-address": "10.0.0.2" } }"#,
        ] {
            assert!(
                policy_document::statements_from_json5(&ext_members(refused).expect("an object"))
                    .is_err(),
                "CONTROL: the tree reader refuses {refused}"
            );
            assert_eq!(
                config.document(refused),
                Z_ERR_CONFIG_INVALID_VALUE,
                "{refused}"
            );
            assert_eq!(
                config.state().policies.document_owned_address(),
                tree,
                "a refused document keeps the address the config held: {refused}"
            );
        }
        assert_eq!(
            config.document(r#"{ mode: "client" }"#),
            Z_OK,
            "a document that states no address"
        );
        assert_eq!(
            config.state().policies.document_owned_address(),
            None,
            "replaces the one that stated it"
        );
        assert_eq!(
            runtime_limits_of(r#"{ zext: { "owned-address": "127.0.0.1" } }"#).err(),
            Some(Z_ERR_CONFIG_INVALID_VALUE),
            "a runtime's document states no address of a session"
        );
    }

    /// A document that states no table leaves the config none, one that states an empty table too,
    /// and one that states a set makes them, until the next document replaces it. The one answer
    /// costs the rows no byte beside the tables. Turned red by a reader that makes the tables for a
    /// member that states nothing, or a document whose tables outlive it.
    #[cfg(all(feature = "config-document", feature = "entity-link-table"))]
    #[test]
    fn a_document_holds_tables_only_where_it_states_one() {
        let mut config = Config::new();
        let held = |config: &Config| config.state().policies.document.tables.is_some();
        for (text, tables) in [
            (r#"{ mode: "peer" }"#, false),
            (r#"{ zext: { "link-sets": [] } }"#, false),
            (r#"{ zext: { "link-sets": [ { links: [1] } ] } }"#, true),
            (r#"{ mode: "client" }"#, false),
        ] {
            assert_eq!(config.document(text), Z_OK, "{text}");
            assert_eq!(held(&config), tables, "{text}");
            #[cfg(any(
                feature = "key-wire-forms",
                feature = "link-settings",
                feature = "session-groups"
            ))]
            assert_eq!(config.state().states_tables(), tables, "{text}");
            let sets = config.state().policies.document_link_sets();
            assert_eq!(sets.len(), usize::from(tables), "{text}");
        }
        assert_eq!(
            size_of::<Option<DocumentTables>>(),
            size_of::<DocumentTables>()
        );
    }

    /// The door reads `zext/link-sets` into the sets `zext_config_set_link_sets` is lent, in the
    /// document's order, judged as that door judges them; the sets state no policy, a list of no
    /// set states none, and each refused shape or set refuses the document with the config left as
    /// it was. A runtime's document states no set, which is a session's. Turned red by a door that
    /// drops the member (`read_link_sets`), takes a set of no slot, a slot twice or past the last
    /// (`RowValue::Set`), more sets than a number names, or keeps what a refused document stated.
    #[cfg(all(feature = "config-document", feature = "entity-link-table"))]
    #[test]
    fn the_document_door_reads_link_sets_as_the_lent_sets_are_judged() {
        use crate::link_table::{LinkSets, StatedSet, MOST_SETS};
        use wz_session_core::link_restriction::LinkRestriction;
        let text = r#"{ mode: "peer", zext: { "link-sets": [
            { links: [1] },
            { links: [0, 2] },
        ] } }"#;
        let only = |slots: &[u8]| LinkRestriction::only(slots.iter().copied()).expect("a set");
        let stated_of = |slots: u64| StatedSet {
            slots,
            #[cfg(feature = "named-link-sets")]
            groups: Vec::new(),
        };
        let stated = [stated_of(1 << 1), stated_of(1 | 1 << 2)];
        let mut config = Config::new();
        assert!(config.state().policies.document_link_sets().is_empty());
        assert_eq!(config.document(text), Z_OK);
        assert_eq!(config.state().policies.document_link_sets(), &stated[..]);
        assert_eq!(
            config.resolved(),
            stating_nothing(),
            "the sets state no policy"
        );
        let table = LinkSets::of_config(
            config.state(),
            #[cfg(feature = "named-link-sets")]
            None,
        )
        .expect("the heap has room");
        assert_eq!(table.set(1), Some(only(&[1])));
        assert_eq!(table.set(2), Some(only(&[0, 2])));
        assert_eq!(table.set(3), None);
        let most = |count: usize| {
            let sets = vec!["{ links: [0] }"; count].join(", ");
            format!(r#"{{ zext: {{ "link-sets": [ {sets} ] }} }}"#)
        };
        let past_the_most = most(MOST_SETS + 1);
        for refused in [
            r#"{ zext: { "link-sets": [ { links: [] } ] } }"#,
            r#"{ zext: { "link-sets": [ { links: [64] } ] } }"#,
            r#"{ zext: { "link-sets": [ { links: [1, 1] } ] } }"#,
            r#"{ zext: { "link-sets": [ { links: [-1] } ] } }"#,
            r#"{ zext: { "link-sets": [ { links: [1.5] } ] } }"#,
            r#"{ zext: { "link-sets": [ { links: ["1"] } ] } }"#,
            r#"{ zext: { "link-sets": [ { links: 1 } ] } }"#,
            r#"{ zext: { "link-sets": [ {} ] } }"#,
            r#"{ zext: { "link-sets": [ { key: "lab/**", links: [0] } ] } }"#,
            r#"{ zext: { "link-sets": [ { links: [0], links: [1] } ] } }"#,
            r#"{ zext: { "link-sets": { links: [0] } } }"#,
            r#"{ zext: { "link-sets": [], "link-sets": [] } }"#,
            past_the_most.as_str(),
            // A set's name and its group rows are members only a build with `named-link-sets` has.
            #[cfg(not(feature = "named-link-sets"))]
            r#"{ zext: { "link-sets": [ { name: "a", links: [0] } ] } }"#,
            #[cfg(not(feature = "named-link-sets"))]
            r#"{ zext: { "link-sets": [ { links: [0], groups: ["cell"] } ] } }"#,
        ] {
            assert_eq!(
                config.document(refused),
                Z_ERR_CONFIG_INVALID_VALUE,
                "{refused}"
            );
            assert_eq!(
                config.state().policies.document_link_sets(),
                &stated[..],
                "a refused document keeps the sets the config held: {refused}"
            );
        }
        assert_eq!(
            config.document(&most(MOST_SETS)),
            Z_OK,
            "the most sets a number names"
        );
        assert_eq!(
            config.state().policies.document_link_sets().len(),
            MOST_SETS
        );
        assert_eq!(config.document(r#"{ zext: { "link-sets": [] } }"#), Z_OK);
        assert!(
            config.state().policies.document_link_sets().is_empty(),
            "a list of no set states none, in place of the sets stated before"
        );
        assert_eq!(
            runtime_limits_of(r#"{ zext: { "link-sets": [ { links: [0] } ] } }"#).err(),
            Some(Z_ERR_CONFIG_INVALID_VALUE),
            "a runtime's document states no set of a session"
        );
    }

    /// `zext/e2e` states the node and the deployment's catalog, which the door reads and judges
    /// once and the config keeps: it states no policy. A shape the member does not have, a node the
    /// catalog does not name and a catalog its reader refuses are `Z_ERR_CONFIG_INVALID_VALUE`; a
    /// protected message of the node whose profile states no `frame.max_bytes` is
    /// `ZEXT_ERR_UNSUPPORTED`, a shape this form does not take yet; either keeps the config as it
    /// was. A runtime's document states no member of a session. Turned red by a walker that drops
    /// the member (`read_e2e`), takes a second one or a member it does not have, or a door that
    /// keeps a refused statement or answers the form it does not take as a wrong one.
    #[cfg(feature = "config-e2e")]
    #[test]
    fn the_document_door_reads_e2e_and_answers_each_refusal_by_its_kind() {
        use crate::config_e2e::SYNTHETIC_CATALOG;
        use crate::result::ZEXT_ERR_UNSUPPORTED;
        let document = |member: &str| format!("{{ mode: \"peer\", zext: {{ e2e: {member} }} }}");
        let of = |node: &str, catalog: &str| {
            document(&format!("{{ node: '{node}', catalog: {catalog} }}"))
        };
        let mut config = Config::new();
        assert!(config.state().policies.document_e2e().is_none());
        assert_eq!(config.document(&of("dst", SYNTHETIC_CATALOG)), Z_OK);
        assert!(config.state().policies.document_e2e().is_some());
        assert_eq!(
            config.resolved(),
            stating_nothing(),
            "the member states no policy"
        );
        for refused in [
            document(&format!("{{ catalog: {SYNTHETIC_CATALOG} }}")),
            document("{ node: 'dst' }"),
            document(&format!("{{ node: 5, catalog: {SYNTHETIC_CATALOG} }}")),
            document("{ node: 'dst', catalog: [] }"),
            document(&format!(
                "{{ node: 'dst', catalog: {SYNTHETIC_CATALOG}, colour: 1 }}"
            )),
            document(&format!(
                "{{ node: 'dst', node: 'src', catalog: {SYNTHETIC_CATALOG} }}"
            )),
            document("[]"),
            of("nowhere", SYNTHETIC_CATALOG),
            of("dst", "{ nodes: 1 }"),
            format!(
                "{{ zext: {{ e2e: {{ node: 'dst', catalog: {SYNTHETIC_CATALOG} }}, \
                 e2e: {{ node: 'dst', catalog: {SYNTHETIC_CATALOG} }} }} }}"
            ),
        ] {
            assert_eq!(
                config.document(&refused),
                Z_ERR_CONFIG_INVALID_VALUE,
                "{refused}"
            );
            assert!(
                config.state().policies.document_e2e().is_some(),
                "a refused document keeps the statement the config held: {refused}"
            );
        }
        let unbounded =
            SYNTHETIC_CATALOG.replace("frame: {max_bytes: 16}", "frame: {min_bytes: 3}");
        assert_ne!(unbounded, SYNTHETIC_CATALOG);
        assert_eq!(
            config.document(&of("dst", &unbounded)),
            ZEXT_ERR_UNSUPPORTED
        );
        assert!(config.state().policies.document_e2e().is_some());
        assert_eq!(config.document("{ mode: \"peer\" }"), Z_OK);
        assert!(
            config.state().policies.document_e2e().is_none(),
            "a document without the member keeps no protection the one before stated"
        );
        assert_eq!(
            runtime_limits_of(&of("dst", SYNTHETIC_CATALOG)).err(),
            Some(Z_ERR_CONFIG_INVALID_VALUE),
            "a runtime's document states no member of a session"
        );
    }

    /// A build without `config-e2e` refuses a document that states `zext/e2e`, by name, and
    /// keeps the config as it was.
    #[cfg(all(feature = "config-document", not(feature = "config-e2e")))]
    #[test]
    fn the_document_door_refuses_e2e_without_the_capability() {
        let mut config = Config::new();
        assert_eq!(
            config.document(r#"{ zext: { e2e: { node: "a", catalog: {} } } }"#),
            Z_ERR_CONFIG_INVALID_VALUE
        );
        assert_eq!(config.resolved(), stating_nothing());
    }

    /// A build without the doors that give an entity its set refuses a document that states
    /// `zext/link-sets`, by name, and keeps the config as it was.
    #[cfg(all(feature = "config-document", not(feature = "entity-link-table")))]
    #[test]
    fn the_document_door_refuses_link_sets_without_the_doors() {
        let mut config = Config::new();
        assert_eq!(
            config.document(r#"{ zext: { "link-sets": [ { links: [0] } ] } }"#),
            Z_ERR_CONFIG_INVALID_VALUE
        );
        assert_eq!(config.resolved(), stating_nothing());
    }

    /// The door reads `zext/groups` into rows judged as `zext_config_group` judges its arguments,
    /// in the document's order. Of the listen list for the session's mode, the listen key takes
    /// the one unicast locator, else the first group, and each other group is an unnamed row, in
    /// the list's order: together the list's one value, which a document that states no listen list
    /// leaves whole and one that states it, or a value inserted for the key, replaces whole. The
    /// rows state no policy. Each refused shape or row refuses the document
    /// with the config left as it was, a list of no row states none, and a runtime's document
    /// states no row, which is a session's, while its listen list is stepped over. Turned red by a
    /// door that drops `zext/groups` (`read_groups`) or the groups beside the key's
    /// (`listened_beside`), takes a row the C door refuses (`GroupRow::judged`), hands the key a
    /// group where the list names a unicast locator (`listen_kept`), keeps what a refused
    /// document stated, or keeps the list's groups apart from its key.
    #[cfg(all(feature = "config-document", feature = "session-groups"))]
    #[test]
    fn the_document_door_reads_group_rows_and_the_groups_of_the_listen_list() {
        use crate::session_groups::{GroupOptions, GroupRow};
        use wz_session_core::policy::MulticastLoopback;
        type Seen = (Option<String>, String, GroupOptions);
        fn seen(rows: &[GroupRow]) -> Vec<Seen> {
            rows.iter()
                .map(|row| {
                    let id = row.id.map(|id| String::from(id.as_str()));
                    (id, row.endpoint.clone(), row.options)
                })
                .collect()
        }
        fn listed(config: &Config) -> &[GroupRow] {
            let beside = config.state().beside();
            beside.map_or(&[], |beside| beside.listed_groups.rows())
        }
        let text = r#"{ mode: "peer",
            listen: { endpoints: ["udp/239.10.0.1:7450#iface=lo", "tcp/192.0.2.1:7447",
                                  "udp/239.10.0.2:7451#iface=lo"], timeout_ms: 0 },
            zext: { groups: [
                { id: "cell", endpoint: "udp/239.10.0.3:7452#iface=lo", loopback: "off",
                  members: 8, batch_bytes: 1024 },
                { loopback: "session", endpoint: 'udp/239.10.0.4:7453#iface=lo' },
            ] } }"#;
        let groups = [
            (
                Some(String::from("cell")),
                String::from("udp/239.10.0.3:7452#iface=lo"),
                GroupOptions {
                    loopback: Some(MulticastLoopback::Off),
                    members: Some(8),
                    batch_bytes: Some(1024),
                },
            ),
            (
                None,
                String::from("udp/239.10.0.4:7453#iface=lo"),
                GroupOptions::default(),
            ),
        ];
        let listened = [
            (
                None,
                String::from("udp/239.10.0.1:7450#iface=lo"),
                GroupOptions::default(),
            ),
            (
                None,
                String::from("udp/239.10.0.2:7451#iface=lo"),
                GroupOptions::default(),
            ),
        ];
        let mut config = Config::new();
        assert!(config.state().policies.document_groups().is_empty());
        assert_eq!(config.document(text), Z_OK);
        assert_eq!(
            config.state().get(crate::config::Z_CONFIG_LISTEN_KEY),
            Some("tcp/192.0.2.1:7447"),
            "the key takes the list's unicast locator"
        );
        assert_eq!(seen(config.state().policies.document_groups()), groups);
        assert_eq!(seen(listed(&config)), listened);
        assert_eq!(
            config.resolved(),
            stating_nothing(),
            "the rows state no policy"
        );
        let row = |members: &str| {
            alloc::format!(
                r#"{{ zext: {{ groups: [ {{ endpoint: "udp/239.10.0.3:7452#iface=lo"{members} }} ] }} }}"#
            )
        };
        for refused in [
            String::from(r#"{ zext: { groups: [ { endpoint: "tcp/192.0.2.1:7447" } ] } }"#),
            String::from(r#"{ zext: { groups: [ { endpoint: "udp/239.10.0.3:7452" } ] } }"#),
            String::from(r#"{ zext: { groups: [ { id: "cell" } ] } }"#),
            String::from(r#"{ zext: { groups: [ { endpoint: 5 } ] } }"#),
            row(", colour: 1"),
            row(r#", endpoint: "udp/239.10.0.5:7454#iface=lo""#),
            row(r#", loopback: "maybe""#),
            row(", loopback: 1"),
            row(r#", loopback: "off", loopback: "on""#),
            row(", members: 0"),
            row(", members: 70000"),
            row(", members: -1"),
            row(", batch_bytes: 63"),
            row(r#", id: "1cell""#),
            String::from(
                r#"{ zext: { groups: [ { id: "a", endpoint: "udp/239.10.0.3:7452#iface=lo" },
                                       { id: "a", endpoint: "udp/239.10.0.4:7453#iface=lo" } ] } }"#,
            ),
            String::from(r#"{ zext: { groups: { endpoint: "udp/239.10.0.3:7452#iface=lo" } } }"#),
            String::from(r#"{ zext: { groups: [], groups: [] } }"#),
            String::from(
                r#"{ listen: { endpoints: ["udp/239.10.0.1:7450#iface=lo",
                                           "udp/239.10.0.9:7459#iface=lo;join=192.0.2.1"] } }"#,
            ),
            #[cfg(not(feature = "listen-set"))]
            String::from(
                r#"{ listen: { endpoints: ["tcp/192.0.2.1:7447", "udp/239.10.0.1:7450#iface=lo",
                                           "tcp/192.0.2.2:7447"] } }"#,
            ),
            String::from(r#"{ listen: { endpoints: [] }, listen: { endpoints: [] } }"#),
        ] {
            assert_eq!(
                config.document(&refused),
                Z_ERR_CONFIG_INVALID_VALUE,
                "{refused}"
            );
            assert_eq!(
                seen(config.state().policies.document_groups()),
                groups,
                "a refused document keeps the rows the config held: {refused}"
            );
            assert_eq!(
                seen(listed(&config)),
                listened,
                "and the listen list's: {refused}"
            );
        }
        let by_mode = r#"{ mode: "peer",
            listen: { endpoints: { peer: ["udp/239.10.0.5:7454#iface=lo",
                                          "udp/239.10.0.6:7455#iface=lo"],
                                   client: ["tcp/192.0.2.1:7447"] } },
            zext: { groups: [] } }"#;
        assert_eq!(config.document(by_mode), Z_OK);
        assert!(
            config.state().policies.document_groups().is_empty(),
            "a list of no row states none, in place of the rows stated before"
        );
        assert_eq!(
            config.state().get(crate::config::Z_CONFIG_LISTEN_KEY),
            Some("udp/239.10.0.5:7454#iface=lo"),
            "with no unicast locator the key takes the mode's first group"
        );
        assert_eq!(
            seen(listed(&config)),
            [(
                None,
                String::from("udp/239.10.0.6:7455#iface=lo"),
                GroupOptions::default()
            )],
            "a list by mode is read for the session's mode"
        );
        let whole = |config: &Config| {
            let key = config.state().get(crate::config::Z_CONFIG_LISTEN_KEY);
            (key.map(String::from), listed(config).len())
        };
        let list = (Some(String::from("udp/239.10.0.5:7454#iface=lo")), 1);
        for of_no_listen in [r#"{ mode: "peer" }"#, "{}", r#"{ zext: { groups: [] } }"#] {
            assert_eq!(config.document(of_no_listen), Z_OK);
            assert_eq!(
                whole(&config),
                list,
                "a document that states no listen list leaves the whole of it: {of_no_listen}"
            );
        }
        let one = r#"{ mode: "peer", listen: { endpoints: ["udp/239.10.0.7:7456#iface=lo"] } }"#;
        assert_eq!(config.document(one), Z_OK);
        assert_eq!(
            whole(&config),
            (Some(String::from("udp/239.10.0.7:7456#iface=lo")), 0),
            "a list stated again is the whole of it"
        );
        assert_eq!(config.document(by_mode), Z_OK);
        assert_eq!(whole(&config), list);
        assert_eq!(
            config.insert(
                crate::config::Z_CONFIG_LISTEN_KEY,
                "udp/239.10.0.8:7457#iface=lo"
            ),
            Z_OK
        );
        assert_eq!(
            whole(&config),
            (Some(String::from("udp/239.10.0.8:7457#iface=lo")), 0),
            "a value inserted for the key is the whole of it too"
        );
        assert_eq!(
            runtime_limits_of(
                r#"{ zext: { groups: [ { endpoint: "udp/239.10.0.3:7452#iface=lo" } ] } }"#
            )
            .err(),
            Some(Z_ERR_CONFIG_INVALID_VALUE),
            "a runtime's document states no row of a session"
        );
        assert!(
            runtime_limits_of(r#"{ listen: { endpoints: ["udp/239.10.0.1:7450#iface=lo"] } }"#)
                .is_ok(),
            "and steps over the session's listen list"
        );
    }

    /// A locator of a document's lists and the address of its scouting group are read as the open
    /// reads them, whatever the mode they are stated for: one that reading refuses refuses the
    /// document, and the config keeps what it held, a scheme the build has no link for and a port no
    /// link takes among them; what the session decides, a listener on port 0, stays the open's.
    /// Turned red by a list or an address taken unread, or by a judgement other than the open's.
    #[cfg(feature = "config-document")]
    #[test]
    fn a_document_of_a_locator_the_open_does_not_read_is_refused_and_the_config_kept() {
        use crate::config::{MULTICAST_LOCATOR_KEY, Z_CONFIG_CONNECT_KEY, Z_CONFIG_LISTEN_KEY};
        let control = r#"{ connect: { endpoints: ["tcp/192.0.2.1:7447"] },
            listen: { endpoints: ["tcp/192.0.2.2:7447"] },
            scouting: { multicast: { address: "224.0.0.9:7449" } } }"#;
        let held = [
            (Z_CONFIG_CONNECT_KEY, "tcp/192.0.2.1:7447"),
            (Z_CONFIG_LISTEN_KEY, "tcp/192.0.2.2:7447"),
            (MULTICAST_LOCATOR_KEY, "udp/224.0.0.9:7449"),
        ];
        let mut config = Config::new();
        assert_eq!(config.document(control), Z_OK, "the CONTROL");
        let endpoints = [
            "nowhere",
            "tcp/",
            "/192.0.2.1:7447",
            "",
            "unheard/192.0.2.1:7447",
            "tcp/192.0.2.1:70000",
            "tcp/192.0.2.3:7447#=lo",
        ]
        .map(|locator| alloc::format!(r#"["{locator}"]"#));
        let lists = endpoints.iter().flat_map(|list| {
            [
                alloc::format!("{{ connect: {{ endpoints: {list} }} }}"),
                alloc::format!("{{ listen: {{ endpoints: {list} }} }}"),
                alloc::format!("{{ connect: {{ endpoints: {{ router: {list} }} }} }}"),
            ]
        });
        let addresses = [
            "224.0.0.1",
            "udp/224.0.0.1:7446",
            "224.0.0.1:70000",
            "nowhere:7446",
            "",
        ]
        .map(|address| {
            alloc::format!(r#"{{ scouting: {{ multicast: {{ address: "{address}" }} }} }}"#)
        });
        for refused in lists.chain(addresses) {
            assert_eq!(
                config.document(&refused),
                Z_ERR_CONFIG_INVALID_VALUE,
                "{refused}"
            );
            for (key, value) in held {
                assert_eq!(config.state().get(key), Some(value), "{refused}");
            }
        }
        for taken in [
            r#"{ listen: { endpoints: ["tcp/192.0.2.3:0"] } }"#,
            // A config of no pair is read as none, as zenoh-pico's open reads it.
            r#"{ connect: { endpoints: ["tcp/192.0.2.3:7447#"] } }"#,
            r#"{ connect: { endpoints: ["tcp/192.0.2.3:7447#iface=lo", "tcp/\u0031.0.2.4:7447"] } }"#,
            r#"{ connect: { endpoints: ["udp/239.10.0.1:7450#iface=lo"] } }"#,
        ] {
            assert_eq!(config.document(taken), Z_OK, "{taken}");
        }
    }

    /// An endpoint a document dials out of an interface is the key's: the document takes it, a unicast
    /// one or a group's address, the config holds the same text, and the open's reading answers it as
    /// the same endpoint inserted by its key, a name no interface may have among them. The CONTROL is
    /// the same unicast text to listen on, which is a group's join and names no group. Turned red by
    /// a connect list judged as a listen list is, or by a judgement of the document's own.
    #[cfg(all(feature = "config-document", feature = "link-udp"))]
    #[test]
    fn a_document_dials_out_of_an_interface_as_its_key_does() {
        use crate::config::{Z_CONFIG_CONNECT_KEY, Z_CONFIG_LISTEN_KEY};
        let read = |config: &Config| {
            read_open_of(config)
                .err()
                .map(crate::session::OpenRefused::code)
        };
        for (endpoint, impossible) in [
            ("udp/192.0.2.1:7447#iface=lo", false),
            ("udp/[2001:db8::1]:7447#iface=lo", false),
            ("udp/192.0.2.1:7447#tout=5;iface=lo", false),
            ("udp/239.10.0.1:7450#iface=lo", false),
            ("udp/192.0.2.1:7447#iface=.", true),
            ("udp/192.0.2.1:7447#iface=aaaaaaaaaaaaaaaaaaaaaaaa", true),
        ] {
            let mut by_key = Config::new();
            assert_eq!(
                by_key.state_mut().insert(Z_CONFIG_CONNECT_KEY, endpoint),
                Z_OK
            );
            let mut config = Config::new();
            let text = alloc::format!(r#"{{ connect: {{ endpoints: ["{endpoint}"] }} }}"#);
            assert_eq!(config.document(&text), Z_OK, "{endpoint}");
            assert_eq!(config.state().get(Z_CONFIG_CONNECT_KEY), Some(endpoint));
            assert_eq!(read(&config), read(&by_key), "{endpoint}");
            let refused =
                (impossible && cfg!(unix)).then_some(crate::result::Z_ERR_TRANSPORT_OPEN_FAILED);
            assert_eq!(read(&config), refused, "{endpoint}");
        }
        let mut config = Config::new();
        assert_eq!(
            config.document(r#"{ listen: { endpoints: ["udp/192.0.2.1:7447#iface=lo"] } }"#),
            Z_ERR_CONFIG_INVALID_VALUE,
            "CONTROL"
        );
        assert_eq!(config.state().get(Z_CONFIG_LISTEN_KEY), None);
    }

    // A document known by its text and stated again unread.
    #[cfg(all(feature = "config-document", feature = "shared-key-ids"))]
    mod kept_documents;

    // A document of no dictionary, known by the place of the config that read it.
    #[cfg(feature = "config-document")]
    mod plain_documents;

    // What a document asks its session to be protected by.
    #[cfg(feature = "config-document")]
    mod protections;

    // The listen list of a build with `listen-set` and its `zext/listen-entries`.
    #[cfg(all(feature = "config-document", feature = "listen-set"))]
    mod listen_entries;

    /// A build without `listen-set` refuses `zext/listen-entries` by its name and a listen
    /// list of two unicast locators, as the key holds one. CONTROL: one locator is the key's.
    /// Turned red by a reader that takes the member or the list in a build without the
    /// capability.
    #[cfg(all(feature = "config-document", not(feature = "listen-set")))]
    #[test]
    fn the_document_door_refuses_listen_entries_without_the_capability() {
        let mut config = Config::new();
        assert_eq!(
            config.document(
                r#"{ listen: { endpoints: ["tcp/192.0.2.1:7447"] }, zext: { "listen-entries": [] } }"#
            ),
            Z_ERR_CONFIG_INVALID_VALUE
        );
        assert_eq!(
            config.document(
                r#"{ listen: { endpoints: ["tcp/192.0.2.1:7447", "tcp/192.0.2.1:7448"] } }"#
            ),
            Z_ERR_CONFIG_INVALID_VALUE
        );
        assert_eq!(
            config.document(r#"{ listen: { endpoints: ["tcp/192.0.2.1:7447"] } }"#),
            Z_OK,
            "the CONTROL"
        );
    }

    /// A build without the capability refuses a document that states `zext/groups`, by name,
    /// and keeps the config as it was; its listen list names one locator, the key's, however many
    /// of them are groups, as the key holds one.
    #[cfg(all(feature = "config-document", not(feature = "session-groups")))]
    #[test]
    fn the_document_door_refuses_group_rows_without_the_capability() {
        let mut config = Config::new();
        assert_eq!(
            config.document(
                r#"{ zext: { groups: [ { endpoint: "udp/239.10.0.3:7452#iface=lo" } ] } }"#
            ),
            Z_ERR_CONFIG_INVALID_VALUE
        );
        assert_eq!(config.resolved(), stating_nothing());
        assert_eq!(
            config.document(
                r#"{ listen: { endpoints: ["udp/239.10.0.1:7450#iface=lo",
                                           "udp/239.10.0.2:7451#iface=lo"] } }"#
            ),
            Z_ERR_CONFIG_INVALID_VALUE
        );
        assert_eq!(
            config.document(r#"{ listen: { endpoints: ["udp/239.10.0.1:7450#iface=lo"] } }"#),
            Z_OK,
            "the CONTROL: one group is the key's"
        );
    }

    /// A document with no `zext` member, or a `zext: null`, states no layer: the config resolves as
    /// one handed no document, over the limits a session of this ABI opens under, and the
    /// document's `mode` is the config's key. Turned red by a door that keeps such a document as a
    /// layer, resolves it over the build's limits, or steps over its mode.
    #[cfg(feature = "config-document")]
    #[test]
    fn a_document_without_a_wz_member_states_nothing() {
        for text in ["{ mode: \"peer\" }", "{ mode: \"peer\", zext: null }"] {
            let mut config = Config::new();
            assert_eq!(config.document(text), Z_OK, "{text}");
            assert_eq!(config.resolved(), stating_nothing(), "{text}");
            assert_eq!(config.key(0x40).as_deref(), Some("peer"), "{text}");
        }
    }

    /// The door keeps what a document's `zext` member states as rows of the build's own ids and no
    /// tree: the policy's and the limit's ids are the build's, not the document's text, and a limit
    /// stated twice is refused with the config kept as it was. Turned red by a door that keeps the
    /// document, or copies its text.
    #[cfg(feature = "config-document")]
    #[test]
    fn the_document_is_kept_as_the_builds_own_ids() {
        let (entry, value) = one_allowed();
        let mut config = Config::new();
        let text = format!(
            "{{ mode: \"peer\", connect: {{ endpoints: [\"tcp/10.0.0.1:7447\"] }}, \
             zext: {{ policies: {{ \"{}\": \"{value}\" }}, limits: {{ MAX_SUBSCRIPTIONS: 1 }} }} }}",
            entry.id()
        );
        assert_eq!(config.document(&text), Z_OK);
        let document = &config.state().policies.document;
        let statement = config
            .state()
            .policies
            .stated
            .of_document()
            .value_of(entry.id())
            .expect("a statement kept");
        assert!(entry
            .values()
            .iter()
            .any(|known| core::ptr::eq(known, statement)));
        assert_eq!(
            document.limits.value_of("MAX_SUBSCRIPTIONS"),
            Some(LimitValue::Integer(1))
        );
        assert_eq!(
            config.document("{ zext: { limits: { MAX_SUBSCRIPTIONS: 1, MAX_SUBSCRIPTIONS: 1 } } }"),
            Z_ERR_CONFIG_INVALID_VALUE
        );
        let kept = &config.state().policies.document;
        assert_eq!(
            config.state().policies.stated.of_document().len(),
            1,
            "the config keeps what it held"
        );
        assert_eq!(
            kept.limits.value_of("MAX_SUBSCRIPTIONS"),
            Some(LimitValue::Integer(1))
        );
    }

    /// Every name, id and value the document's reader matches a text against fits the room the
    /// text is decoded into, so none is refused for its length. Turned red by a name, an id or a
    /// value of the build longer than `KNOWN_TEXT_MAX`.
    #[cfg(feature = "config-document")]
    #[test]
    fn every_text_the_reader_matches_fits_the_room_it_is_decoded_into() {
        let members = [
            "version",
            "transport",
            "profile",
            "policies",
            "limits",
            "key-ids",
            "owned-address",
            EXT_MEMBER,
            UNBOUNDED,
        ];
        let policies = POLICIES
            .iter()
            .flat_map(|entry| core::iter::once(entry.id()).chain(entry.values()));
        let known = members
            .into_iter()
            .chain(DocumentTransport::IDS)
            .chain(
                wz_session_core::policy::PROFILES
                    .iter()
                    .map(wz_session_core::policy_document::Profile::id),
            )
            .chain(policies)
            .chain(SESSION_LIMITS.iter().map(|entry| entry.id()))
            .chain(RUNTIME_LIMITS.iter().map(|entry| entry.id()));
        for text in known {
            assert!(text.len() <= KNOWN_TEXT_MAX, "{text}");
        }
    }

    /// A name or a value written with escapes is the one it decodes to: each is decoded once and
    /// matched as decoded, a member of `zext`, a policy and a limit alike, and an escaped name that
    /// decodes to no member is refused. Turned red by a match against the source's bytes, escapes
    /// unresolved.
    #[cfg(feature = "config-document")]
    #[test]
    fn a_name_written_with_escapes_is_the_one_it_decodes_to() {
        let (entry, value) = one_allowed();
        let mut config = Config::new();
        let text = format!(
            "{{ \"z\\u0065xt\": {{ \"p\\u006flicies\": {{ \"{}\": \"{value}\" }}, \
             limits: {{ \"MAX_SUBSCRIPTION\\u0053\": 1 }} }} }}",
            entry.id()
        );
        assert_eq!(config.document(&text), Z_OK, "{text}");
        let document = &config.state().policies.document;
        let stated = config.state().policies.stated.of_document();
        assert!(stated.value_of(entry.id()).is_some());
        assert_eq!(
            document.limits.value_of("MAX_SUBSCRIPTIONS"),
            Some(LimitValue::Integer(1))
        );
        assert_eq!(
            config.document("{ zext: { \"limit\\u0073x\": { MAX_SUBSCRIPTIONS: 1 } } }"),
            Z_ERR_CONFIG_INVALID_VALUE
        );
    }

    /// A document nested `CONFIG_DOCUMENT_DEPTH` deep is read, and one a level deeper is refused
    /// with the config kept as it was, though the nesting is in a member of zenoh's the door steps
    /// over (`plugins`, whose content zenoh leaves to each plugin). Turned red by a reader that
    /// steps over a member with no bound, or with another.
    #[cfg(feature = "config-document")]
    #[test]
    fn a_document_past_its_depth_is_refused() {
        // The outermost object is 1, and each `{ a: .. }` in the member's value one more.
        let nested = |depth: usize| {
            format!(
                "{{ mode: \"peer\", plugins: {}{{}}{} }}",
                "{ a: ".repeat(depth - 2),
                " }".repeat(depth - 2)
            )
        };
        let mut config = Config::new();
        assert_eq!(config.document(&nested(caps::CONFIG_DOCUMENT_DEPTH)), Z_OK);
        let (entry, value) = one_allowed();
        assert_eq!(
            config.document(&policies_document(&[(entry.id(), value)])),
            Z_OK
        );
        assert_eq!(
            config.document(&nested(caps::CONFIG_DOCUMENT_DEPTH + 1)),
            Z_ERR_CONFIG_INVALID_VALUE
        );
        assert_eq!(
            config.state().policies.stated.of_document().len(),
            1,
            "the config keeps what it held"
        );
    }

    /// The door's statement wins over the document's, the document's over the profile's, whatever
    /// order the doors were called in, and each value records the layer it came from.
    #[cfg(feature = "config-document")]
    #[test]
    fn the_door_overrides_the_document_which_overrides_the_profile() {
        let (entry, in_document, in_door) = two_allowed();
        let standard = standard_allowed();
        let (other, other_value) = decidable()
            .filter(|candidate| candidate.id() != entry.id())
            .find_map(|candidate| Some((candidate, candidate.domain().iter().next()?)))
            .expect("a second policy a document may state");
        let mut config = Config::new();
        assert_eq!(config.policy(entry.id(), in_door), Z_OK);
        assert_eq!(
            config.document(&policies_document(&[
                (entry.id(), in_document),
                (other.id(), other_value)
            ])),
            Z_OK
        );
        assert_eq!(
            config.profile("standard"),
            match standard {
                Some(_) => Z_OK,
                // The build leaves a value the profile states out of a domain.
                None => Z_ERR_CONFIG_INVALID_VALUE,
            }
        );
        let resolved = config.resolved();
        assert_eq!(entry.value_in(&resolved.policy), in_door);
        assert_eq!(other.value_in(&resolved.policy), other_value);
        for (policy, origin) in resolved.provenance.iter() {
            let expected = if policy.id() == entry.id() {
                Origin::Api
            } else if policy.id() == other.id() {
                Origin::Document
            } else if standard.is_some() {
                origin_under_profile(policy, "standard")
            } else {
                Origin::BuildDefault
            };
            assert_eq!(origin, expected, "{}", policy.id());
        }
    }

    /// A document handed in place of an earlier one replaces the document layer alone: the door's
    /// statement stays on top, a policy only the earlier document stated falls back to the build
    /// default, and the result is the one of the same layers stated in the other order. Turned red
    /// by a document door that clears the door's statements, or keeps the earlier document's.
    #[cfg(feature = "config-document")]
    #[test]
    fn a_replaced_document_leaves_the_doors_statement_on_top() {
        let (entry, in_document, in_door) = two_allowed();
        let (other, other_value) = decidable()
            .filter(|candidate| candidate.id() != entry.id())
            .find_map(|candidate| Some((candidate, candidate.domain().iter().next()?)))
            .expect("a second policy a document may state");
        let replacing = policies_document(&[(entry.id(), in_document)]);
        let mut config = Config::new();
        assert_eq!(config.policy(entry.id(), in_door), Z_OK);
        assert_eq!(
            config.document(&policies_document(&[
                (entry.id(), in_document),
                (other.id(), other_value)
            ])),
            Z_OK
        );
        assert_eq!(
            config.resolved().provenance.origin(other.id()),
            Some(Origin::Document),
            "CONTROL: the earlier document is a layer"
        );
        assert_eq!(config.document(&replacing), Z_OK);
        let resolved = config.resolved();
        assert_eq!(entry.value_in(&resolved.policy), in_door);
        assert_eq!(resolved.provenance.origin(entry.id()), Some(Origin::Api));
        assert_eq!(
            resolved.provenance.origin(other.id()),
            Some(Origin::BuildDefault)
        );
        assert_eq!(
            other.value_in(&resolved.policy),
            other.value_in(&crate::session::opening_policy())
        );
        let mut reversed = Config::new();
        assert_eq!(reversed.document(&replacing), Z_OK);
        assert_eq!(reversed.policy(entry.id(), in_door), Z_OK);
        let again = reversed.resolved();
        assert_eq!(again.policy, resolved.policy);
        let origins = |resolved: &Resolved| {
            resolved
                .provenance
                .iter()
                .map(|(_, origin)| origin)
                .collect::<Vec<_>>()
        };
        assert_eq!(origins(&again), origins(&resolved));
    }

    /// With no profile door, the profile the document names is the layer below its policies.
    #[cfg(feature = "config-document")]
    #[test]
    fn the_documents_profile_stands_when_the_door_names_none() {
        if standard_allowed().is_none() {
            assert_eq!(
                Config::new().document("{ zext: { profile: \"standard\" } }"),
                Z_ERR_CONFIG_INVALID_VALUE
            );
            return;
        }
        let mut config = Config::new();
        assert_eq!(config.document("{ zext: { profile: \"standard\" } }"), Z_OK);
        assert!(config
            .resolved()
            .provenance
            .iter()
            .all(|(entry, origin)| origin == origin_under_profile(entry, "standard")));
    }

    /// One document, through this door and through the reader of the zenoh document over the
    /// limits a session of this ABI opens under, resolves to one snapshot with one provenance; the
    /// zenoh-c ABI's reader of the same document gives the same policies from the same layers, each
    /// ABI keeping the limits it opens under. Turned red by a door that resolves over other limits
    /// than the open's, or reads the policies apart from the zenoh reader.
    #[cfg(feature = "config-document")]
    #[test]
    fn one_document_resolves_as_the_zenoh_reader_resolves_it() {
        let (entry, _, value) = two_allowed();
        let profile = if standard_allowed().is_some() {
            "profile: \"standard\", "
        } else {
            ""
        };
        let text = format!(
            "{{ mode: \"peer\", zext: {{ {profile}policies: {{ \"{}\": \"{value}\" }} }} }}",
            entry.id()
        );
        let mut config = Config::new();
        assert_eq!(config.document(&text), Z_OK);
        let through_door = config.resolved();
        let tree = json5::parse(&text).expect("JSON5");
        assert_eq!(
            Ok(through_door),
            policy_document::resolve_document(opening_base(), &tree)
        );
        assert_eq!(entry.value_in(&through_door.policy), value);
    }

    /// The document door reads each member of the corpus every door is held to as the reader of a
    /// document does for a creator that holds a session's limits: the open composes the limits a
    /// taken member selects over the limits a session of this ABI opens under, and a refused member
    /// is refused with the doors' code and leaves the config as it was. Turned red by a door that
    /// selects a limit the member does not state, or resolves over the build's limits.
    #[cfg(feature = "config-document")]
    #[test]
    fn the_document_door_reads_each_limits_member_of_the_corpus_as_a_session_does() {
        use wz_session_core::limit_corpus::{cases, Expected};

        for case in cases() {
            let text = format!("{{ mode: \"peer\", zext: {} }}", case.ext_member());
            let mut config = Config::new();
            let code = config.document(&text);
            match &case.session {
                Expected::Selected(selected) => {
                    assert_eq!(code, Z_OK, "{}", case.name);
                    let resolved = config.resolved();
                    if let Err(why) = case.session.check_session_over(
                        &crate::session::opening_limits(),
                        &resolved.limits.session,
                    ) {
                        panic!("{}: {why}", case.name);
                    }
                    for (limit, _) in selected {
                        assert_eq!(
                            resolved.limits.provenance.origin(limit),
                            Some(Origin::Document),
                            "{}: {limit}",
                            case.name
                        );
                    }
                    let tree = json5::parse(&text).expect("JSON5");
                    assert_eq!(
                        Ok(resolved),
                        policy_document::resolve_document(opening_base(), &tree),
                        "{}",
                        case.name
                    );
                }
                Expected::Refused(_) => {
                    assert_eq!(code, Z_ERR_CONFIG_INVALID_VALUE, "{}", case.name);
                    assert_eq!(config.resolved(), stating_nothing(), "{}", case.name);
                }
            }
        }
    }

    /// The runtime's document states the process's runtime alone: a session's limit, a policy, a
    /// profile, text that is no document and no text are refused, before the process is asked,
    /// so whatever the process holds the refusal is the same and changes nothing.
    #[cfg(feature = "config-document")]
    #[test]
    fn the_runtime_document_refuses_what_a_session_states() {
        let door = |text: &str| {
            let text = CString::new(text).unwrap();
            // SAFETY: a live string.
            unsafe { zext_runtime_limits_apply_document(text.as_ptr()) }
        };
        let held = wz_session_core::process_limits::snapshot::held();
        for text in [
            "{ zext: { limits: { MAX_SUBSCRIPTIONS: 1 } } }",
            "{ zext: { profile: \"standard\" } }",
            "not a document",
            "{ zext: { limits: { NO_SUCH_LIMIT: 1 } } }",
        ] {
            assert_eq!(door(text), Z_ERR_CONFIG_INVALID_VALUE, "{text}");
        }
        let (entry, value) = one_allowed();
        assert_eq!(
            door(&policies_document(&[(entry.id(), value)])),
            Z_ERR_CONFIG_INVALID_VALUE
        );
        // SAFETY: a null pointer, which the door refuses.
        assert_eq!(
            unsafe { zext_runtime_limits_apply_document(core::ptr::null()) },
            Z_ERR_NULL
        );
        assert_eq!(wz_session_core::process_limits::snapshot::held(), held);
    }

    /// The runtime's door reads its document by the rules of the tree reader of a node's document:
    /// each member of the corpus every door is held to, and each shape of the `zext` member,
    /// answers what the tree answers, and the shapes below are taken or refused as listed. Turned
    /// red by a walker that takes a limit of a session, a profile, a policy or key ids, that
    /// refuses an empty `zext/policies` or `zext/key-ids` the tree takes, or that takes a runtime's
    /// limit stated twice.
    #[cfg(feature = "config-document")]
    #[test]
    fn the_runtime_document_is_read_as_the_tree_reader_reads_it() {
        use wz_session_core::limit_corpus::{cases, json5_value};

        for case in cases() {
            let text = case.document();
            assert_eq!(
                runtime_limits_of(&text),
                runtime_limits_by_tree(&text),
                "{}",
                case.name
            );
        }

        let mut taken: Vec<String> = [
            "{ mode: \"peer\" }",
            "{ zext: null }",
            "{ zext: {} }",
            "{ zext: { policies: {} } }",
            "{ zext: { limits: {} } }",
            "{ zext: { limits: {} }, zext: null }",
            "{ zext: { version: 1 } }",
        ]
        .into_iter()
        .map(String::from)
        .collect();
        let mut refused: Vec<String> = [
            "{ zext: {}, zext: {} }",
            "{ zext: true }",
            "{ zext: { limits: {}, limits: {} } }",
            "{ zext: { policies: {}, policies: {} } }",
            "{ zext: { other: 1 } }",
            "{ zext: {} } {}",
            "{ zext: { transport: \"system\" } }",
            "{ zext: { version: 2 } }",
            "{ zext: { \"key-ids\": { dictionary: [ { id: 1, key: \"lab/a\" } ] } } }",
        ]
        .into_iter()
        .map(String::from)
        .collect();
        #[cfg(feature = "key-wire-forms")]
        taken.push(String::from("{ zext: { \"key-ids\": {} } }"));
        #[cfg(not(feature = "key-wire-forms"))]
        refused.push(String::from("{ zext: { \"key-ids\": {} } }"));
        // A dictionary, empty or not, is the dictionary's capability's to read.
        let dictionary = String::from("{ zext: { \"key-ids\": { dictionary: [], links: [] } } }");
        #[cfg(feature = "shared-key-ids")]
        taken.push(dictionary);
        #[cfg(not(feature = "shared-key-ids"))]
        refused.push(dictionary);
        let runtime = RuntimeLimits::defaults();
        if let Some(entry) = RUNTIME_LIMITS
            .iter()
            .find(|entry| entry.read_from_snapshot())
        {
            let (limit, value) = (entry.id(), json5_value(entry.value_in(&runtime)));
            taken.push(format!("{{ zext: {{ limits: {{ {limit}: {value} }} }} }}"));
            refused.push(format!(
                "{{ zext: {{ limits: {{ {limit}: {value}, {limit}: {value} }} }} }}"
            ));
            refused.push(format!("{{ zext: {{ limits: {{ {limit}: \"many\" }} }} }}"));
        }
        for text in &taken {
            assert!(runtime_limits_of(text).is_ok(), "{text}");
            assert_eq!(
                runtime_limits_of(text),
                runtime_limits_by_tree(text),
                "{text}"
            );
        }
        for text in &refused {
            assert_eq!(
                runtime_limits_of(text),
                Err(Z_ERR_CONFIG_INVALID_VALUE),
                "{text}"
            );
            assert_eq!(
                runtime_limits_by_tree(text),
                Err(Z_ERR_CONFIG_INVALID_VALUE),
                "{text}"
            );
        }
    }

    /// The runtime's document is held to the depth a config's is: nested `CONFIG_DOCUMENT_DEPTH`
    /// deep it is read, and a level deeper it is refused, though the nesting is in a member neither
    /// door reads. Turned red by a runtime's door that reads its document with no bound, as the
    /// tree reader does.
    #[cfg(feature = "config-document")]
    #[test]
    fn a_runtime_document_past_its_depth_is_refused() {
        // The outermost object is 1, and each `{ a: .. }` in the member's value one more.
        let nested = |depth: usize| {
            format!(
                "{{ mode: \"peer\", deep: {}{{}}{} }}",
                "{ a: ".repeat(depth - 2),
                " }".repeat(depth - 2)
            )
        };
        assert_eq!(
            runtime_limits_of(&nested(caps::CONFIG_DOCUMENT_DEPTH)),
            Ok(RuntimeLimits::defaults())
        );
        assert_eq!(
            runtime_limits_of(&nested(caps::CONFIG_DOCUMENT_DEPTH + 1)),
            Err(Z_ERR_CONFIG_INVALID_VALUE)
        );
    }

    /// A value over the build's of each limit the process's machines read is refused, by the
    /// limit's name where the build's domain holds the value and by the domain where it does not.
    #[cfg(feature = "config-document")]
    #[test]
    fn a_runtime_limit_over_the_builds_value_is_refused_by_name() {
        use wz_session_core::caps;
        use wz_session_core::process_limits::ProcessRows;

        let held = wz_session_core::process_limits::snapshot::held();
        for (limit, build) in [
            ("SUPERVISION_CHECKPOINTS", caps::SUPERVISION_CHECKPOINTS),
            ("MESSAGE_CATALOG_ENTRIES", caps::MESSAGE_CATALOG_ENTRIES),
            ("CATALOG_REPLAY_DEPTH_MAX", caps::CATALOG_REPLAY_DEPTH_MAX),
            ("E2E_SUPERVISED_STREAMS", caps::E2E_SUPERVISED_STREAMS),
            ("E2E_SENDER_SLOTS", caps::E2E_SENDER_SLOTS),
            ("INSTANCE_KEY_FIELDS", caps::INSTANCE_KEY_FIELDS),
            ("INSTANCES_PER_MESSAGE", caps::INSTANCES_PER_MESSAGE),
            #[cfg(feature = "event-ring")]
            ("EVENT_RING_SLOTS", caps::EVENT_RING_SLOTS),
            #[cfg(feature = "clock-source")]
            ("CLOCK_SOURCES", caps::CLOCK_SOURCES),
        ] {
            let text = format!("{{ zext: {{ limits: {{ {limit}: {} }} }} }}", build + 1);
            match runtime_limits_of(&text) {
                Ok(limits) => assert_eq!(
                    ProcessRows::of(&limits).map_err(|refused| refused.limit),
                    Err(limit)
                ),
                Err(code) => assert_eq!(code, Z_ERR_CONFIG_INVALID_VALUE, "{limit}"),
            }
            let text = CString::new(text).unwrap();
            // SAFETY: a live string.
            let code = unsafe { zext_runtime_limits_apply_document(text.as_ptr()) };
            assert_eq!(code, Z_ERR_CONFIG_INVALID_VALUE, "{limit}");
        }
        assert_eq!(wz_session_core::process_limits::snapshot::held(), held);
    }

    /// A runtime's document that lowers each limit gives each machine the lowered rows, and each
    /// machine refuses the one past them.
    #[cfg(feature = "config-document")]
    #[test]
    fn a_runtime_document_that_lowers_each_limit_is_honoured_by_its_machines() {
        use wz_session_core::limit_binding::LimitSpec;
        use wz_session_core::limits::{
            CatalogReplayDepthMax, E2eSenderSlots, E2eSupervisedStreams, InstanceKeyFields,
            InstancesPerMessage, MessageCatalogEntries, SupervisionCheckpoints,
        };
        use wz_session_core::process_limits::ProcessRows;

        // A limit a capability's machines alone read is stated only in a build with them, and
        // refused by name in one without.
        let judges = cfg!(feature = "e2e-sender-demux");
        let keyers = cfg!(feature = "instance-key");
        let refused = |limit: &str| {
            let mut text = alloc::string::String::from("{ zext: { limits: { ");
            text.push_str(limit);
            text.push_str(": 1 } } }");
            runtime_limits_of(&text).is_err()
        };
        assert_eq!(refused("E2E_SENDER_SLOTS"), !judges);
        assert_eq!(refused("INSTANCE_KEY_FIELDS"), !keyers);
        assert_eq!(refused("INSTANCES_PER_MESSAGE"), !keyers);
        // A build whose domain keeps the build's value alone of a limit refuses any other.
        if SupervisionCheckpoints::DOMAIN.is_singleton()
            || MessageCatalogEntries::DOMAIN.is_singleton()
            || CatalogReplayDepthMax::DOMAIN.is_singleton()
            || E2eSupervisedStreams::DOMAIN.is_singleton()
            || (judges && E2eSenderSlots::DOMAIN.is_singleton())
            || (keyers
                && (InstanceKeyFields::DOMAIN.is_singleton()
                    || InstancesPerMessage::DOMAIN.is_singleton()))
        {
            return;
        }
        let mut text = alloc::string::String::from(
            "{ zext: { limits: { SUPERVISION_CHECKPOINTS: 1, MESSAGE_CATALOG_ENTRIES: 1, \
             CATALOG_REPLAY_DEPTH_MAX: 1, E2E_SUPERVISED_STREAMS: 1",
        );
        if judges {
            text.push_str(", E2E_SENDER_SLOTS: 1");
        }
        if keyers {
            text.push_str(", INSTANCE_KEY_FIELDS: 1, INSTANCES_PER_MESSAGE: 1");
        }
        text.push_str(" } } }");
        let limits = runtime_limits_of(&text).expect("one is inside every domain");
        let rows = ProcessRows::of(&limits).expect("one is under every build's value");
        assert_eq!(
            rows,
            ProcessRows {
                supervision_checkpoints: 1,
                message_catalog_entries: 1,
                catalog_replay_depth_max: 1,
                e2e_supervised_streams: 1,
                #[cfg(feature = "e2e-sender-demux")]
                e2e_sender_slots: 1,
                #[cfg(feature = "instance-key")]
                instance_key_fields: 1,
                #[cfg(feature = "instance-key")]
                instances_per_message: 1,
                ..ProcessRows::BUILD
            }
        );
        #[cfg(feature = "supervision")]
        {
            use wz_session_core::supervisor::{BuildSupervisor, StartRefused};
            let mut supervisor = BuildSupervisor::of_snapshots(&SessionPolicy::defaults(), &rows);
            assert_eq!(supervisor.start(0, 0, 5), Ok(()));
            assert_eq!(
                supervisor.start(1, 0, 5),
                Err(StartRefused::NoSuchCheckpoint)
            );
        }
        #[cfg(feature = "e2e-supervision")]
        {
            use wz_session_core::stream_supervisor::{
                AddRefused, CreateRefused, Notify, StreamSlot, StreamSupervisor,
            };
            let lent = rows.e2e_supervised_streams;
            let mut slots = [StreamSlot::EMPTY; 2];
            let long =
                StreamSupervisor::new(&mut slots, &mut [], 0, 0, Notify::StatusOnly, lent).err();
            assert_eq!(long, Some(CreateRefused::TooManySlots));
            let mut supervisor =
                StreamSupervisor::new(&mut slots[..1], &mut [], 0, 0, Notify::StatusOnly, lent)
                    .expect("one slot for the one stream lent");
            assert_eq!(supervisor.add(10, 1, 1, false), Ok(0));
            assert_eq!(supervisor.add(10, 1, 1, false), Err(AddRefused::Full));
        }
        #[cfg(feature = "message-catalog")]
        {
            use wz_app_frame::message_catalog::{limits_lent, Catalog, LentRows, RefusalKind};
            let two = "{nodes: [{name: 'a'}], messages: [\
                       {key_expr: 'k/one', id: 1, publishers: ['a'], subscribers: []}, \
                       {key_expr: 'k/two', id: 2, publishers: ['a'], subscribers: []}]}";
            match Catalog::parse(two, limits_lent(LentRows::of(&rows))) {
                Ok(_) => panic!("two messages are read where one is lent"),
                Err(refused) => assert_eq!(refused.kind, RefusalKind::TooManyMessages),
            }
            let deep = "{nodes: [{name: 'a'}], messages: [\
                        {key_expr: 'k/one', id: 1, publishers: ['a'], subscribers: [], \
                        replay_depth: 2}]}";
            match Catalog::parse(deep, limits_lent(LentRows::of(&rows))) {
                Ok(_) => panic!("a replay of two frames is read where one is lent"),
                Err(refused) => assert_eq!(refused.kind, RefusalKind::ReplayDepthOutOfRange),
            }
        }
    }

    /// The `scouting/gossip` keys of the document a config is handed (`crate::gossip`).
    #[cfg(all(feature = "config-document", feature = "gossip"))]
    mod gossip {
        use super::*;
        use crate::config::Z_CONFIG_MODE_KEY;
        use crate::gossip::{policy_at_open, ByMode, DocumentGossip};
        use crate::session::OpenRefused;
        use wz_router_core::gossip::{
            AutoConnectStrategies, AutoConnectStrategy, GossipPolicy, WhatAmIMatcher,
        };
        use wz_session_core::WhatAmI;

        const NONE: WhatAmIMatcher = WhatAmIMatcher::empty();

        fn gossip_of(config: &Config) -> DocumentGossip {
            config.state().policies.document_gossip()
        }

        /// Each key as zenoh's document spells it: a list for every role, a table of roles whose
        /// rows a role it does not name leaves unset, a strategy per role and per target, and the
        /// two flags. Turned red by a reader that drops a key or reads a row into another role.
        #[test]
        fn each_key_of_scouting_gossip_is_read_for_the_roles_it_names() {
            let mut config = Config::new();
            assert_eq!(
                config.document(
                    r#"{
                        mode: "peer",
                        scouting: {
                            multicast: { enabled: false, autoconnect: { peer: ["router"] } },
                            gossip: {
                                enabled: true,
                                multihop: true,
                                target: { router: ["router", "peer"], peer: ["peer"] },
                                autoconnect: ["router"],
                                autoconnect_strategy: {
                                    peer: { to_peer: "greater-zid" },
                                    router: "always",
                                },
                            },
                        },
                    }"#
                ),
                Z_OK
            );
            let mut target = ByMode::default();
            *target.row_mut(WhatAmI::Router) = Some(NONE.router().peer());
            *target.row_mut(WhatAmI::Peer) = Some(NONE.peer());
            let mut strategy = ByMode::default();
            *strategy.row_mut(WhatAmI::Peer) = Some(AutoConnectStrategies::PerTarget {
                to_router: None,
                to_peer: Some(AutoConnectStrategy::GreaterZid),
                to_client: None,
            });
            *strategy.row_mut(WhatAmI::Router) =
                Some(AutoConnectStrategies::Unique(AutoConnectStrategy::Always));
            assert_eq!(
                gossip_of(&config),
                DocumentGossip {
                    enabled: Some(true),
                    multihop: Some(true),
                    target,
                    autoconnect: ByMode::every(NONE.router()),
                    autoconnect_strategy: strategy,
                }
            );
        }

        /// `null` states nothing, for a key, for a row and for `gossip` itself; a target table of no
        /// `to_` member gives every target the default; an empty list names no role. Turned red by a
        /// reader that takes `null` for a value or refuses it.
        #[test]
        fn null_states_nothing_and_an_empty_list_names_no_role() {
            let mut config = Config::new();
            assert_eq!(
                config.document(
                    r#"{ scouting: { gossip: {
                        enabled: null,
                        target: { peer: null, router: ["peer"] },
                        autoconnect: [],
                        autoconnect_strategy: {},
                    } } }"#
                ),
                Z_OK
            );
            let mut target = ByMode::default();
            *target.row_mut(WhatAmI::Router) = Some(NONE.peer());
            assert_eq!(
                gossip_of(&config),
                DocumentGossip {
                    target,
                    autoconnect: ByMode::every(NONE),
                    autoconnect_strategy: ByMode::every(AutoConnectStrategies::PerTarget {
                        to_router: None,
                        to_peer: None,
                        to_client: None,
                    }),
                    ..DocumentGossip::default()
                }
            );
            let mut silent = Config::new();
            assert_eq!(silent.document(r#"{ scouting: { gossip: null } }"#), Z_OK);
            assert_eq!(gossip_of(&silent), DocumentGossip::default());
        }

        /// A shape zenoh does not read, a role or a strategy it has no name for, a member the
        /// reader does not know and a member stated twice are refused, and the config keeps what
        /// it held. Turned red by any of them read as a setting.
        #[test]
        fn a_gossip_key_of_a_shape_zenoh_does_not_read_is_refused_and_changes_nothing() {
            let held = r#"{ scouting: { gossip: { enabled: false } } }"#;
            for refused in [
                r#"{ scouting: { gossip: { enable: true } } }"#,
                r#"{ scouting: { gossip: { enabled: "yes" } } }"#,
                r#"{ scouting: { gossip: { target: ["rooter"] } } }"#,
                r#"{ scouting: { gossip: { target: "router|peer" } } }"#,
                r#"{ scouting: { gossip: { target: {} } } }"#,
                r#"{ scouting: { gossip: { target: { router: ["peer"], to_peer: ["peer"] } } } }"#,
                r#"{ scouting: { gossip: { target: { peer: ["peer"], peer: [] } } } }"#,
                r#"{ scouting: { gossip: { autoconnect_strategy: "sometimes" } } }"#,
                r#"{ scouting: { gossip: { autoconnect_strategy: { to_peer: "always", peer: "always" } } } }"#,
                r#"{ scouting: { gossip: { autoconnect_strategy: { to_peer: "always", to_peer: "always" } } } }"#,
                r#"{ scouting: { gossip: { multihop: true, multihop: false } } }"#,
                r#"{ scouting: { gossip: {}, gossip: {} } }"#,
                r#"{ scouting: {}, scouting: {} }"#,
                r#"{ scouting: { gossip: 1 } }"#,
                r#"{ scouting: [] }"#,
            ] {
                let mut config = Config::new();
                assert_eq!(config.document(held), Z_OK);
                assert_eq!(
                    config.document(refused),
                    Z_ERR_CONFIG_INVALID_VALUE,
                    "{refused}"
                );
                assert_eq!(
                    gossip_of(&config).enabled,
                    Some(false),
                    "{refused} left the config as it was"
                );
            }
        }

        /// A second document replaces the keys of the first it states, each role's apart, and leaves
        /// the others. Turned red by a reader that lets go of the keys of the document before, or
        /// that keeps one stated again.
        #[test]
        fn a_second_document_replaces_the_gossip_keys_of_the_first() {
            let mut config = Config::new();
            assert_eq!(
                config.document(r#"{ scouting: { gossip: { enabled: false } } }"#),
                Z_OK
            );
            let target =
                r#"{ scouting: { gossip: { target: { router: ["peer"], peer: ["peer"] } } } }"#;
            assert_eq!(config.document(target), Z_OK);
            assert_eq!(config.document(r#"{ zext: {} }"#), Z_OK);
            let mut held = DocumentGossip {
                enabled: Some(false),
                ..DocumentGossip::default()
            };
            *held.target.row_mut(WhatAmI::Router) = Some(NONE.peer());
            *held.target.row_mut(WhatAmI::Peer) = Some(NONE.peer());
            assert_eq!(gossip_of(&config), held);
            let again =
                r#"{ scouting: { gossip: { enabled: true, target: { peer: ["router"] } } } }"#;
            assert_eq!(config.document(again), Z_OK);
            held.enabled = Some(true);
            *held.target.row_mut(WhatAmI::Peer) = Some(NONE.router());
            assert_eq!(gossip_of(&config), held);
        }

        /// A document's `scouting` states its gossip and pico's scouting keys at once, each read by
        /// its own reader from the one member. Turned red by a walker that hands the member to one
        /// reader alone.
        #[test]
        fn the_scouting_keys_are_written_beside_its_gossip() {
            let mut config = Config::new();
            assert_eq!(
                config.document(
                    r#"{ scouting: { timeout: 1500, multicast: { enabled: false },
                        gossip: { enabled: false } } }"#
                ),
                Z_OK
            );
            assert_eq!(gossip_of(&config).enabled, Some(false));
            assert_eq!(config.key(0x47).as_deref(), Some("1500"));
            assert_eq!(config.key(0x45).as_deref(), Some("false"));
        }

        /// A runtime's document states no session, so its `scouting` is stepped over, whatever its
        /// shape. Turned red by a runtime's reader that reads or refuses it.
        #[test]
        fn a_runtimes_document_steps_over_scouting() {
            assert!(runtime_limits_of(r#"{ scouting: { gossip: { enabled: false } } }"#).is_ok());
            assert!(runtime_limits_of(r#"{ scouting: { gossip: { bogus: 1 } } }"#).is_ok());
        }

        /// The open resolves the keys for the session's role: a peer whose target names `client`
        /// is refused, by the open's reading and with `Z_ERR_CONFIG_INVALID_VALUE`; a client, whose
        /// keys are not read, and a peer whose row is silent are not; a peer under a document that
        /// states nothing gossips as zenoh ships. Turned red by an open that reads another role's
        /// row or does not judge the target.
        #[test]
        fn the_open_resolves_the_document_for_the_sessions_role() {
            let names_client =
                r#"{ scouting: { gossip: { target: { peer: ["peer", "client"] } } } }"#;
            let mut peer = Config::new();
            assert_eq!(peer.state_mut().insert(Z_CONFIG_MODE_KEY, "peer"), Z_OK);
            assert_eq!(peer.document(names_client), Z_OK);
            assert_eq!(read_open_of(&peer), Err(OpenRefused::GossipTarget));
            assert_eq!(OpenRefused::GossipTarget.code(), Z_ERR_CONFIG_INVALID_VALUE);

            let mut client = Config::new();
            assert_eq!(client.state_mut().insert(Z_CONFIG_MODE_KEY, "client"), Z_OK);
            assert_eq!(client.document(names_client), Z_OK);
            assert_ne!(read_open_of(&client), Err(OpenRefused::GossipTarget));
            assert_eq!(
                policy_at_open(&gossip_of(&client), WhatAmI::Client),
                Ok(None)
            );

            let mut router_row = Config::new();
            assert_eq!(
                router_row.state_mut().insert(Z_CONFIG_MODE_KEY, "peer"),
                Z_OK
            );
            assert_eq!(
                router_row
                    .document(r#"{ scouting: { gossip: { target: { router: ["client"] } } } }"#),
                Z_OK
            );
            assert_ne!(read_open_of(&router_row), Err(OpenRefused::GossipTarget));
            assert_eq!(
                policy_at_open(&gossip_of(&router_row), WhatAmI::Peer),
                Ok(Some(GossipPolicy::shipped(WhatAmI::Peer)))
            );
        }
    }

    impl Config {
        /// The text the config holds under `key`.
        #[cfg(feature = "config-document")]
        fn key(&self, key: u8) -> Option<String> {
            self.state().get(key).map(String::from)
        }

        /// `zp_config_insert` of `value` under `key`.
        #[cfg(feature = "config-document")]
        fn insert(&mut self, key: u8, value: &str) -> ZResult {
            let value = CString::new(value).unwrap();
            // SAFETY: a live config and a live string.
            unsafe { crate::config::zp_config_insert(self.loaned(), key, value.as_ptr()) }
        }

        /// Where the config lends the value of `key` from.
        #[cfg(feature = "config-document")]
        fn lent(&mut self, key: u8) -> *const core::ffi::c_char {
            // SAFETY: a live config.
            unsafe { crate::config::zp_config_get(self.loaned(), key) }
        }

        /// Every endpoint the config holds to connect to, in the order the open dials them.
        #[cfg(feature = "config-document")]
        fn connect(&self) -> Vec<String> {
            self.state()
                .values(crate::config::Z_CONFIG_CONNECT_KEY)
                .iter()
                .map(String::from)
                .collect()
        }

        /// The keys a document may write, as the config holds them.
        #[cfg(feature = "config-document")]
        fn keys(&self) -> Vec<(u8, Option<String>)> {
            DOCUMENT_KEYS
                .iter()
                .map(|&key| (key, self.key(key)))
                .collect()
        }
    }

    /// The numbered keys the members of a document other than `zext` are written to.
    #[cfg(feature = "config-document")]
    const DOCUMENT_KEYS: [u8; 11] = [
        0x40, 0x41, 0x42, 0x45, 0x46, 0x47, 0x4A, 0x57, 0x58, 0x59, 0x5A,
    ];

    /// A document that states each member the table maps, members zenoh has that are stepped
    /// over (with names below them the reader does not walk), and the two members taken only as
    /// `null`.
    #[cfg(feature = "config-document")]
    const EVERY_MEMBER: &str = r#"{
        mode: "peer",
        connect: { endpoints: ["tcp/192.0.2.1:7447"], timeout_ms: -1, exit_on_failure: false,
                   retry: { period_init_ms: 1000 } },
        listen: { endpoints: ["tcp/127.0.0.1:7448"], timeout_ms: 2500, exit_on_failure: true },
        scouting: { timeout: 3000, delay: 500, gossip: { enabled: true },
                    multicast: { enabled: false, address: "224.0.0.224:7446", interface: "auto", ttl: 1 } },
        timestamping: { enabled: true, drop_future_timestamp: false },
        routing: { router: { linkstate: { transport_weights: [] } }, a_name_zenoh_lacks: 1 },
        plugins: { storage_manager: { volumes: { fs: {} } } },
        id: null,
        namespace: null,
    }"#;

    /// What [`EVERY_MEMBER`] writes, key by key.
    #[cfg(feature = "config-document")]
    fn every_member_written() -> Vec<(u8, Option<String>)> {
        [
            (0x40, "peer"),
            (0x41, "tcp/192.0.2.1:7447"),
            (0x42, "tcp/127.0.0.1:7448"),
            (0x45, "false"),
            (0x46, "udp/224.0.0.224:7446"),
            (0x47, "3000"),
            (0x4A, "true"),
            (0x57, "-1"),
            (0x58, "false"),
            (0x59, "2500"),
            (0x5A, "true"),
        ]
        .into_iter()
        .map(|(key, value)| (key, Some(String::from(value))))
        .collect()
    }

    /// Each member the table maps is written to pico's key for it, in the form pico reads, and the
    /// members zenoh has that a pico session has no counterpart of are stepped over. Turned red by
    /// a row of the table that names another key or writes another form.
    #[cfg(feature = "config-document")]
    #[test]
    fn the_document_writes_each_member_it_maps_to_its_key() {
        let mut config = Config::new();
        assert_eq!(config.document(EVERY_MEMBER), Z_OK);
        assert_eq!(config.keys(), every_member_written());
        assert_eq!(
            config.resolved(),
            stating_nothing(),
            "no zext member, no layer"
        );
    }

    /// zenoh's mode-dependent form is read for the session's mode: the document's, else the one
    /// the config holds, else `client`, pico's default; a list of several locators of another
    /// mode is not the session's and is not refused, and a form without the session's mode states
    /// nothing. Turned red by a resolution that reads another mode first.
    #[cfg(feature = "config-document")]
    #[test]
    fn a_mode_dependent_value_is_read_for_the_sessions_mode() {
        let per_mode = r#"{ listen: { endpoints: { router: ["tcp/192.0.2.1:1", "tcp/192.0.2.2:2"],
            peer: ["tcp/127.0.0.1:1"], client: ["tcp/127.0.0.1:2"] } } }"#;
        let mut config = Config::new();
        assert_eq!(config.document(per_mode), Z_OK);
        assert_eq!(
            config.key(0x42).as_deref(),
            Some("tcp/127.0.0.1:2"),
            "pico's default"
        );

        let mut config = Config::new();
        assert_eq!(config.insert(0x40, "peer"), Z_OK);
        assert_eq!(config.document(per_mode), Z_OK);
        assert_eq!(
            config.key(0x42).as_deref(),
            Some("tcp/127.0.0.1:1"),
            "the held mode"
        );

        let mut config = Config::new();
        assert_eq!(config.insert(0x40, "peer"), Z_OK);
        let stated = per_mode.replacen("{ listen", "{ mode: \"client\", listen", 1);
        assert_eq!(config.document(&stated), Z_OK);
        assert_eq!(
            config.key(0x42).as_deref(),
            Some("tcp/127.0.0.1:2"),
            "the document's mode"
        );
        assert_eq!(config.key(0x40).as_deref(), Some("client"));

        let mut config = Config::new();
        assert_eq!(
            config.document("{ connect: { timeout_ms: { router: -1, peer: -1 } } }"),
            Z_OK
        );
        assert_eq!(config.key(0x57), None, "no value for the session's mode");
    }

    /// Each document the reader refuses is refused with the doors' code and leaves the config as
    /// it was, its keys and its documents' layer: a name zenoh's config does not have at any level
    /// the reader walks, a member stated twice, a value of a refused form, a value the session
    /// could not honour, a refused `zext` member beside members that would have been written, and
    /// a second byte order mark. Turned red by a door that writes the keys before it has read the
    /// whole document, or steps over a name it does not know.
    #[cfg(feature = "config-document")]
    #[test]
    fn a_refused_document_leaves_the_keys_and_the_layer_as_they_were() {
        let (entry, value) = one_allowed();
        let mut config = Config::new();
        assert_eq!(
            config.document(&policies_document(&[(entry.id(), value)])),
            Z_OK
        );
        assert_eq!(config.insert(0x42, "tcp/127.0.0.1:9"), Z_OK);
        let (keys, resolved) = (config.keys(), config.resolved());
        assert_eq!(config.key(0x40).as_deref(), Some("peer"));
        for refused in [
            r#"{ mode: "router" }"#,
            r#"{ mode: "Peer" }"#,
            r#"{ mode: { peer: "peer" } }"#,
            // A build with `listen-set` takes several addresses (`listen_entries`'s tests).
            #[cfg(not(feature = "listen-set"))]
            r#"{ listen: { endpoints: ["tcp/127.0.0.1:1", "tcp/127.0.0.1:2"] } }"#,
            #[cfg(not(feature = "listen-set"))]
            r#"{ mode: "client", listen: { endpoints: { client: ["tcp/127.0.0.1:1", "tcp/127.0.0.1:2"] } } }"#,
            r#"{ connect: { endpoints: ["tcp/192.0.2.1:1", 7447] } }"#,
            r#"{ connect: { endpoints: [7447] } }"#,
            r#"{ connect: { endpoints: "tcp/192.0.2.1:1" } }"#,
            r#"{ connect: { timeout_ms: 2147483648 } }"#,
            r#"{ connect: { timeout_ms: 1.5 } }"#,
            r#"{ connect: { timeout_ms: { server: 1 } } }"#,
            r#"{ connect: { timeout_ms: { peer: 1, peer: 2 } } }"#,
            r#"{ connect: { exit_on_failure: "true" } }"#,
            r#"{ connect: null }"#,
            r#"{ scouting: null }"#,
            r#"{ timestamping: null }"#,
            r#"{ scouting: { timeout: -1 } }"#,
            r#"{ scouting: { multicast: { interface: "eth0" } } }"#,
            r#"{ scouting: { multicast: { address: 7446 } } }"#,
            r#"{ id: "1234567890abcdef" }"#,
            r#"{ namespace: "site/a" }"#,
            r#"{ no_such_member: 1 }"#,
            r#"{ connect: { endpointz: [] } }"#,
            r#"{ scouting: { multicast: { enable: true } } }"#,
            r#"{ mode: "client", mode: "client" }"#,
            r#"{ connect: { timeout_ms: 1, timeout_ms: 2 } }"#,
            r#"{ routing: {}, routing: {} }"#,
            r#"{ mode: "client", listen: { endpoints: ["tcp/127.0.0.1:1"] }, zext: { profile: "no-such-profile" } }"#,
        ] {
            assert_eq!(
                config.document(refused),
                Z_ERR_CONFIG_INVALID_VALUE,
                "{refused}"
            );
            assert_eq!(config.keys(), keys, "{refused}");
            assert_eq!(config.resolved(), resolved, "{refused}");
        }
    }

    /// A document refused after it stated something leaves a config that was handed none as it was,
    /// what no resolution reads among it, and the config takes a later document. Turned red by a
    /// refusal that leaves the rows as far as they were read.
    #[cfg(feature = "config-document")]
    #[test]
    fn a_refused_first_document_leaves_no_row_behind() {
        let (entry, value) = one_allowed();
        let policy = format!("policies: {{ \"{}\": \"{value}\" }}", entry.id());
        let mut config = Config::new();
        for refused in [
            format!("{{ zext: {{ {policy}, no_such_member: 1 }} }}"),
            format!("{{ zext: {{ {policy}, limits: {{ MAX_SUBSCRIPTIONS: 1, NO_SUCH_LIMIT: 1 }} }} }}"),
            format!("{{ zext: {{ limits: {{ MAX_SUBSCRIPTIONS: 1, MAX_SUBSCRIPTIONS: 1 }}, {policy} }} }}"),
            format!("{{ zext: {{ {policy}, limits: {{ MAX_SUBSCRIPTIONS: 0 }} }} }}"),
            format!("{{ zext: {{ {policy} }}, mode: \"router\" }}"),
            #[cfg(feature = "gossip")]
            "{ scouting: { gossip: { enabled: true } }, no_such_member: 1 }".to_string(),
        ] {
            assert_eq!(
                config.document(&refused),
                Z_ERR_CONFIG_INVALID_VALUE,
                "{refused}"
            );
            assert!(config.state().policies.holds_no_document(), "{refused}");
            assert_eq!(config.resolved(), stating_nothing(), "{refused}");
        }
        assert_eq!(
            config.document(&format!("{{ zext: {{ {policy} }} }}")),
            Z_OK
        );
        assert!(!config.state().policies.holds_no_document());
        let document = &config.state().policies.document;
        let stated = config.state().policies.stated.of_document();
        assert_eq!(stated.value_of(entry.id()), Some(value));
        assert!(document.limits.is_empty(), "nothing of a refused one");
    }

    /// The door takes a policy's value and a limit's where the open composes a document that states
    /// it alone, and refuses every other with the open's code: each value of each policy of the
    /// build, and each limit of a session at `0`, `1` and `unbounded`. Turned red by a reader that
    /// holds what the open refuses, or refuses what it composes.
    #[cfg(feature = "config-document")]
    #[test]
    fn the_document_door_takes_what_the_open_composes_and_no_more() {
        let base = || policy_document::Base {
            policy: SessionPolicy::defaults(),
            session_limits: crate::session::opening_limits(),
            runtime_limits: None,
        };
        let (mut taken, mut refused) = (0, 0);
        let mut judged = |document: &str, layers: DocumentLayers<'_, 'static>| {
            let composes =
                policy_document::resolve_layers_under(base(), layers, Overrides::default()).is_ok();
            let mut config = Config::new();
            let code = config.document(document);
            let expected = if composes {
                Z_OK
            } else {
                Z_ERR_CONFIG_INVALID_VALUE
            };
            assert_eq!(code, expected, "{document}");
            taken += usize::from(composes);
            refused += usize::from(!composes);
        };
        for entry in &POLICIES {
            for value in entry.values() {
                judged(
                    &policies_document(&[(entry.id(), value)]),
                    DocumentLayers {
                        statements: Stated::Read(&[Statement::new(entry.id(), value)]),
                        ..DocumentLayers::default()
                    },
                );
            }
        }
        for entry in &wz_session_core::limits::SESSION_LIMITS {
            for (text, value) in [
                ("0", LimitValue::Integer(0)),
                ("1", LimitValue::Integer(1)),
                ("\"unbounded\"", LimitValue::Unbounded),
            ] {
                judged(
                    &format!("{{ zext: {{ limits: {{ {}: {text} }} }} }}", entry.id()),
                    DocumentLayers {
                        limits: StatedLimits::Read(&[LimitStatement::new(entry.id(), value)]),
                        ..DocumentLayers::default()
                    },
                );
            }
        }
        assert!(taken > 0 && refused > 0, "CONTROL: both answers");
    }

    /// A document whose values the config's text has no room for is refused with pico's code for
    /// an insert it could not make, and keeps neither its keys nor its `zext` member. Turned red by
    /// a door that keeps the statements before the keys are written.
    #[cfg(feature = "config-document")]
    #[test]
    fn a_document_whose_values_find_no_room_keeps_nothing() {
        let (entry, value) = one_allowed();
        let mut config = Config::new();
        let rest = "c".repeat(wz_session_core::caps::CONFIG_TEXT_BYTES - "peer".len() - 2);
        assert_eq!(config.insert(0x49, &rest), Z_OK);
        let document = format!(
            "{{ mode: \"peer\", listen: {{ endpoints: [\"tcp/127.0.0.1:1\"] }}, zext: {{ policies: {{ \"{}\": \"{value}\" }} }} }}",
            entry.id()
        );
        assert_eq!(
            config.document(&document),
            crate::result::Z_ERR_CONFIG_FAILED_INSERT
        );
        assert_eq!(config.key(0x40), None);
        assert_eq!(config.key(0x42), None);
        assert_eq!(config.resolved(), stating_nothing());
        assert_eq!(
            config.document("{ mode: \"peer\" }"),
            Z_OK,
            "what fits is taken"
        );
        assert_eq!(config.key(0x40).as_deref(), Some("peer"));
    }

    /// A document the config holds stands after one whose values find no room, as it stands after
    /// one refused as it is read. Turned red by a door that leaves the rows of the refused document
    /// where the held one's were (`apply_document` putting nothing back).
    #[cfg(feature = "config-document")]
    #[test]
    fn a_held_document_outlives_one_whose_values_find_no_room() {
        let (entry, value) = one_allowed();
        let mut config = Config::new();
        assert_eq!(
            config.document(&format!(
                "{{ zext: {{ policies: {{ \"{}\": \"{value}\" }} }} }}",
                entry.id()
            )),
            Z_OK
        );
        let resolved = config.resolved();
        assert_eq!(
            resolved.provenance.origin(entry.id()),
            Some(Origin::Document),
            "CONTROL: the document's statement is held"
        );
        let rest = "c".repeat(wz_session_core::caps::CONFIG_TEXT_BYTES - "peer".len() - 2);
        assert_eq!(config.insert(0x49, &rest), Z_OK);
        assert_eq!(
            config.document("{ mode: \"peer\", listen: { endpoints: [\"tcp/127.0.0.1:1\"] } }"),
            crate::result::Z_ERR_CONFIG_FAILED_INSERT
        );
        assert_eq!(config.resolved(), resolved);
    }

    /// A connect list of as many locators as the config has rows is taken whole, in its order, and
    /// one of a locator more is refused with pico's code for an insert it could not make, the
    /// config keeping what it held. Turned red by a door that lists a document's values in fewer
    /// places than the config's rows, or that writes part of a list past them.
    #[cfg(feature = "config-document")]
    #[test]
    fn a_connect_list_is_taken_up_to_the_configs_rows() {
        let locators = |count: usize| -> Vec<String> {
            (1..=count)
                .map(|port| format!("tcp/192.0.2.1:{port}"))
                .collect()
        };
        let document = |list: &[String]| {
            let quoted: Vec<String> = list
                .iter()
                .map(|locator| format!("\"{locator}\""))
                .collect();
            format!("{{ connect: {{ endpoints: [{}] }} }}", quoted.join(", "))
        };
        let mut config = Config::new();
        let whole = locators(wz_session_core::caps::CONFIG_ENTRIES);
        assert_eq!(config.document(&document(&whole)), Z_OK);
        assert_eq!(config.connect(), whole);
        let past = locators(wz_session_core::caps::CONFIG_ENTRIES + 1);
        assert_eq!(
            config.document(&document(&past)),
            crate::result::Z_ERR_CONFIG_FAILED_INSERT
        );
        assert_eq!(config.connect(), whole, "the config keeps what it held");
    }

    /// The keys follow the order of the calls: an insert after a document replaces its value, a
    /// document after an insert replaces the keys it states and no other, and a key only an
    /// earlier document stated keeps its value. Turned red by a door that writes a key only when the
    /// config holds none, or clears the keys a document does not state.
    #[cfg(feature = "config-document")]
    #[test]
    fn the_keys_hold_the_last_value_either_door_wrote() {
        let mut config = Config::new();
        assert_eq!(config.insert(0x41, "tcp/192.0.2.9:9"), Z_OK);
        let first = r#"{ mode: "peer", listen: { endpoints: ["tcp/127.0.0.1:1"] } }"#;
        assert_eq!(config.document(first), Z_OK);
        assert_eq!(config.insert(0x42, "tcp/127.0.0.1:2"), Z_OK);
        assert_eq!(config.key(0x42).as_deref(), Some("tcp/127.0.0.1:2"));
        assert_eq!(config.document(first), Z_OK);
        assert_eq!(config.key(0x42).as_deref(), Some("tcp/127.0.0.1:1"));
        assert_eq!(config.document(r#"{ scouting: { timeout: 10 } }"#), Z_OK);
        assert_eq!(config.key(0x40).as_deref(), Some("peer"));
        assert_eq!(config.key(0x42).as_deref(), Some("tcp/127.0.0.1:1"));
        assert_eq!(config.key(0x41).as_deref(), Some("tcp/192.0.2.9:9"));
        assert_eq!(config.key(0x47).as_deref(), Some("10"));
    }

    /// Each locator of `connect/endpoints` is a value of the connect key, in place of those the
    /// config held, read in the order the list names them, the order the open dials them in; the
    /// same list handed again writes nothing, and the list of the session's mode is the one
    /// written. Turned red by a door that keeps the first locator alone, keeps an endpoint inserted
    /// before, or holds the list so its last locator is read first.
    #[cfg(feature = "config-document")]
    #[test]
    fn every_connect_locator_is_written_in_the_order_named() {
        let mut config = Config::new();
        assert_eq!(config.insert(0x41, "tcp/192.0.2.9:9"), Z_OK);
        let listed = r#"{ connect: { endpoints: ["tcp/192.0.2.1:1", "udp/192.0.2.2:2", "tcp/192.0.2.3:3"] } }"#;
        assert_eq!(config.document(listed), Z_OK);
        assert_eq!(
            config.connect(),
            ["tcp/192.0.2.1:1", "udp/192.0.2.2:2", "tcp/192.0.2.3:3"]
        );
        assert_eq!(config.key(0x41).as_deref(), Some("tcp/192.0.2.1:1"));
        let lent = config.lent(0x41);
        assert_eq!(config.document(listed), Z_OK);
        assert_eq!(config.lent(0x41), lent, "the same list writes nothing");
        let per_mode = r#"{ mode: "peer", connect: { endpoints: {
            peer: ["tcp/192.0.2.4:4", "tcp/192.0.2.5:5"], client: ["tcp/192.0.2.6:6"] } } }"#;
        assert_eq!(config.document(per_mode), Z_OK);
        assert_eq!(config.connect(), ["tcp/192.0.2.4:4", "tcp/192.0.2.5:5"]);
    }

    /// A document handed again writes no key it holds already: the place a borrow of a value reads
    /// stays, and the second call takes no text. Turned red by a door that writes every key again.
    #[cfg(feature = "config-document")]
    #[test]
    fn a_document_handed_twice_writes_its_keys_once() {
        let mut config = Config::new();
        assert_eq!(config.document(EVERY_MEMBER), Z_OK);
        let lent = config.lent(0x41);
        assert_eq!(config.document(EVERY_MEMBER), Z_OK);
        assert_eq!(config.lent(0x41), lent);
        assert_eq!(config.keys(), every_member_written());
    }

    /// A document that states no key leaves each key the config holds, where a borrow of it reads
    /// too, and is taken all the same: its policy and its limit stand in place of the document
    /// before it. Turned red by a door that ends without the document, or that writes a key.
    #[cfg(feature = "config-document")]
    #[test]
    fn a_document_of_no_key_is_taken_and_leaves_the_keys() {
        let (entry, value) = one_allowed();
        let mut config = Config::new();
        assert_eq!(config.document(EVERY_MEMBER), Z_OK);
        let lent = config.lent(0x41);
        let text = format!(
            "{{ zext: {{ policies: {{ \"{}\": \"{value}\" }}, limits: {{ MAX_SUBSCRIPTIONS: 1 }} }} }}",
            entry.id()
        );
        assert_eq!(config.document(&text), Z_OK);
        assert_eq!(config.keys(), every_member_written());
        assert_eq!(config.lent(0x41), lent);
        let document = &config.state().policies.document;
        let stated = config.state().policies.stated.of_document();
        assert_eq!(stated.value_of(entry.id()), Some(value));
        assert_eq!(
            document.limits.value_of("MAX_SUBSCRIPTIONS"),
            Some(LimitValue::Integer(1))
        );
        assert_eq!(config.document("{}"), Z_OK);
        assert_eq!(config.keys(), every_member_written());
        let statements = &config.state().policies;
        assert!(statements.document.limits.is_empty() && !statements.stated.document_states());
        let mut alone = Config::new();
        assert_eq!(alone.document(EVERY_MEMBER), Z_OK);
        assert_eq!(
            statements.document_waits(),
            alone.state().policies.document_waits(),
            "what no key holds stands as the keys do"
        );
    }

    /// A byte order mark, which an editor on Windows writes first, is white space of JSON5's.
    #[cfg(feature = "config-document")]
    #[test]
    fn a_leading_byte_order_mark_is_taken() {
        for marked in [
            "\u{feff}{ mode: \"peer\" }",
            "\u{feff}\u{feff}{ mode: \"peer\" }",
        ] {
            let mut config = Config::new();
            assert_eq!(config.document(marked), Z_OK);
            assert_eq!(config.key(0x40).as_deref(), Some("peer"));
        }
    }

    /// zenoh's own reference document is read whole, every name it states being one of zenoh's,
    /// and the values of a peer written. Turned red by a name of zenoh's the table lacks.
    #[cfg(feature = "config-document")]
    #[test]
    fn zenohs_reference_document_is_read() {
        let mut config = Config::new();
        assert_eq!(
            config.document(include_str!("../../wz-zenoh/DEFAULT_CONFIG.json5")),
            Z_OK
        );
        let written: Vec<(u8, Option<String>)> = [
            (0x40, Some("peer")),
            (0x41, None),
            (0x42, Some("tcp/[::]:0")),
            (0x45, Some("true")),
            (0x46, Some("udp/224.0.0.224:7446")),
            (0x47, Some("3000")),
            (0x4A, Some("false")),
            (0x57, Some("-1")),
            (0x58, Some("false")),
            (0x59, Some("0")),
            (0x5A, Some("true")),
        ]
        .into_iter()
        .map(|(key, value)| (key, value.map(String::from)))
        .collect();
        assert_eq!(config.keys(), written);
    }

    /// The sample documents beside the C example are taken: the one over the system's sockets in
    /// a build whose policies hold the standard profile's values, the one naming the program's
    /// transport only in a build that carries one.
    #[cfg(feature = "config-document")]
    #[test]
    fn the_sample_documents_are_taken() {
        let mut config = Config::new();
        let standard = config.document(include_str!("../examples/c/config_file.json5"));
        if standard_allowed().is_some() {
            assert_eq!(standard, Z_OK);
            assert_eq!(config.key(0x40).as_deref(), Some("peer"));
        } else {
            assert_eq!(standard, Z_ERR_CONFIG_INVALID_VALUE);
        }
        let mut config = Config::new();
        let application =
            config.document(include_str!("../examples/c/config_file_application.json5"));
        if cfg!(feature = "app-transport") && standard_allowed().is_some() {
            assert_eq!(application, Z_OK);
            assert_eq!(config.key(0x41).as_deref(), Some("tcp/192.0.2.1:7447"));
        } else {
            assert_eq!(application, Z_ERR_CONFIG_INVALID_VALUE);
        }
    }

    /// A file the tests write in the system's temporary directory and remove when dropped.
    #[cfg(all(feature = "config-document", feature = "os-host", any(unix, windows)))]
    pub(crate) struct TestFile(std::path::PathBuf);

    #[cfg(all(feature = "config-document", feature = "os-host", any(unix, windows)))]
    impl TestFile {
        pub(crate) fn new(name: &str, bytes: &[u8]) -> Self {
            let path =
                std::env::temp_dir().join(format!("wz-config-file-{}-{name}", std::process::id()));
            std::fs::write(&path, bytes).expect("the test file is written");
            Self(path)
        }

        pub(crate) fn path(&self) -> &str {
            self.0.to_str().expect("a UTF-8 path")
        }
    }

    #[cfg(all(feature = "config-document", feature = "os-host", any(unix, windows)))]
    impl Drop for TestFile {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.0);
        }
    }

    #[cfg(all(feature = "config-document", feature = "os-host", any(unix, windows)))]
    impl Config {
        pub(crate) fn hand_file(&mut self, path: &[u8]) -> ZResult {
            let path = CString::new(path).unwrap();
            // SAFETY: a live config and a live string.
            unsafe { zext_config_apply_file(self.loaned(), path.as_ptr()) }
        }
    }

    /// A file is read as the same text handed to the document door is, a byte order mark before
    /// it and a name outside ASCII included. Turned red by a file door with a reader of its own.
    #[cfg(all(feature = "config-document", feature = "os-host", any(unix, windows)))]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test writes and reads files in the host's temporary directory, which the interpreter keeps from its run"
    )]
    fn a_file_is_read_as_its_text_is() {
        let file = TestFile::new("every.json5", EVERY_MEMBER.as_bytes());
        let mut config = Config::new();
        assert_eq!(config.hand_file(file.path().as_bytes()), Z_OK);
        assert_eq!(config.keys(), every_member_written());

        let marked = TestFile::new(
            "\u{c124}\u{c815}-\u{e9}.json",
            "\u{feff}{ mode: \"peer\" }".as_bytes(),
        );
        let mut config = Config::new();
        assert_eq!(config.hand_file(marked.path().as_bytes()), Z_OK);
        assert_eq!(config.key(0x40).as_deref(), Some("peer"));
    }

    /// Each file the door refuses answers its code and leaves the config as it was: a missing file,
    /// a name that is no document's, a path that is not UTF-8, a file past the bound, text that is
    /// not UTF-8, an empty file and a refused document; a file of exactly the bound is read. A null
    /// argument is refused before anything is read. Turned red by a door that reads a file past
    /// its bound, or a name zenoh would refuse.
    #[cfg(all(feature = "config-document", feature = "os-host", any(unix, windows)))]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test writes and reads files in the host's temporary directory, which \
                  the interpreter keeps from its run"
    )]
    fn the_file_door_refuses_each_file_it_cannot_take() {
        use crate::result::{Z_EINVAL, Z_ERR_SYSTEM_GENERIC};
        let mut config = Config::new();
        assert_eq!(config.document("{ mode: \"peer\" }"), Z_OK);
        let keys = config.keys();
        let missing = std::env::temp_dir().join("wz-config-file-no-such-file.json5");
        let past = {
            let mut text = vec![b' '; ZEXT_CONFIG_FILE_MOST_BYTES - 2];
            text.extend_from_slice(b"{}");
            text.push(b' ');
            text
        };
        let files = [
            (
                TestFile::new("past.json5", &past),
                Z_ERR_CONFIG_INVALID_VALUE,
            ),
            (
                TestFile::new("bytes.json5", b"{ mode: \"\xff\" }"),
                Z_ERR_CONFIG_INVALID_VALUE,
            ),
            (
                TestFile::new("empty.json5", b""),
                Z_ERR_CONFIG_INVALID_VALUE,
            ),
            (
                TestFile::new("router.json5", b"{ mode: \"router\" }"),
                Z_ERR_CONFIG_INVALID_VALUE,
            ),
            (TestFile::new("text.txt", b"{ mode: \"client\" }"), Z_EINVAL),
        ];
        for (file, code) in &files {
            assert_eq!(
                config.hand_file(file.path().as_bytes()),
                *code,
                "{}",
                file.path()
            );
            assert_eq!(config.keys(), keys, "{}", file.path());
        }
        let missing = missing.to_str().expect("a UTF-8 path").as_bytes();
        assert_eq!(config.hand_file(missing), Z_ERR_SYSTEM_GENERIC);
        assert_eq!(config.hand_file(b"\xff.json5"), Z_EINVAL);
        assert_eq!(config.keys(), keys);
        // SAFETY: null arguments are refused before they are read.
        unsafe {
            assert_eq!(
                zext_config_apply_file(core::ptr::null_mut(), c"a.json5".as_ptr()),
                Z_ERR_NULL
            );
            assert_eq!(
                zext_config_apply_file(config.loaned(), core::ptr::null()),
                Z_ERR_NULL
            );
        }
        let mut whole = vec![b' '; ZEXT_CONFIG_FILE_MOST_BYTES - "{ mode: \"client\" }".len()];
        whole.extend_from_slice(b"{ mode: \"client\" }");
        let whole = TestFile::new("whole.json5", &whole);
        assert_eq!(
            config.hand_file(whole.path().as_bytes()),
            Z_OK,
            "a file of the bound"
        );
        assert_eq!(config.key(0x40).as_deref(), Some("client"));
    }

    /// A path names a document by zenoh's rule: its file name's extension, read as Rust's
    /// `Path::extension` reads it. Turned red by a reading of the whole path's last dot.
    #[cfg(all(feature = "config-document", feature = "os-host", any(unix, windows)))]
    #[test]
    fn a_path_names_a_document_by_its_extension() {
        for taken in ["a.json5", "a.json", "dir.d/a.b.json5", "/abs/path/x.json"] {
            assert!(names_a_document(taken), "{taken}");
        }
        for refused in [
            "a",
            "a.txt",
            ".json5",
            "dir/.json",
            "a.json5/",
            "dir.json5/a",
            "a.JSON5",
        ] {
            assert!(!names_a_document(refused), "{refused}");
        }
    }
}

#[cfg(test)]
mod build_default_tests {
    use super::PolicyStatements;
    use wz_session_core::policy::{
        ConcurrentReads, HandshakeCookie, HeldPublishDrop, KeepAlivePace, LeaseBesideRead,
        Original, RedeclaredKeyAnnounce, SessionPolicy, TokenEndOnLinkLoss, TxExpiryKeepsSession,
        TxHeldWait, ORIGINAL_DEFAULTS, ORIGINAL_PROFILES, POLICIES,
    };
    use wz_session_core::policy_binding::PolicyValue;
    use wz_session_core::policy_document::{resolve_under, Overrides, Profile};

    /// A caller that names the profile of zenoh-pico opens at the policies a config that states
    /// nothing opens at, whatever snapshot it starts from: this ABI's build holds the profile, and
    /// the profile states zenoh-pico's own value of every policy a document may state. The five
    /// policies whose default is not zenoh-pico's, `held-publish-drop`, `keep-alive-pace`,
    /// `lease-beside-read`, `tx-held-wait` and `token-end-on-link-loss`, are at zenoh-pico's under
    /// the profile and at the default where nothing is stated.
    #[test]
    fn naming_zenoh_picos_profile_opens_as_a_config_that_states_nothing() {
        let held = ORIGINAL_PROFILES
            .iter()
            .find(|one| one.original == Original::ZenohPico)
            .expect("a profile of each original");
        assert_eq!(held.departure, None);
        let opened = SessionPolicy::of_original(Original::ZenohPico);
        assert_eq!(opened.held_publish_drop(), HeldPublishDrop::DEFAULT);
        assert_eq!(opened.keep_alive_pace(), KeepAlivePace::DEFAULT);
        let mut own = opened;
        own.select_held_publish_drop(HeldPublishDrop::EveryFace)
            .expect("a build that holds zenoh-pico's profile holds its drop");
        own.select_keep_alive_pace(KeepAlivePace::Tick)
            .expect("a build that holds zenoh-pico's profile holds its pace");
        assert_eq!(opened.lease_beside_read(), LeaseBesideRead::DEFAULT.is_on());
        own.select_lease_beside_read(LeaseBesideRead::Off)
            .expect("a build that holds zenoh-pico's profile holds its one executor");
        assert_eq!(opened.tx_held_wait(), TxHeldWait::DEFAULT.is_on());
        own.select_tx_held_wait(TxHeldWait::Off)
            .expect("a build that holds zenoh-pico's profile holds its drop at once");
        assert_eq!(opened.token_end_on_link_loss(), TokenEndOnLinkLoss::DEFAULT);
        own.select_token_end_on_link_loss(TokenEndOnLinkLoss::AtOnce)
            .expect("a build that holds zenoh-pico's profile ends its tokens with the link");
        for base in [SessionPolicy::defaults(), opened] {
            let overrides = Overrides {
                profile: Some(Profile::find("zenoh-pico").expect("held by this ABI's build")),
                ..Overrides::default()
            };
            let resolved = match resolve_under(base, overrides) {
                Ok(resolved) => resolved,
                Err(refusals) => panic!("{refusals:?}"),
            };
            assert_eq!(resolved.policy, own);
        }
    }

    /// A config that states nothing opens at each default the owner ruled apart from zenoh-pico's, in the
    /// builds of the package's profiles as in one that states no policy: a put is dropped for the held
    /// faces alone, a link's keep-alive follows its last send, and the session has a lease task of its
    /// own, each where the build carries the policy's code. Turned red by a profile of the package that
    /// keeps the zenoh-pico defconfig's `WZ_POLICIES_ZENOH_PICO`, whose build states zenoh-pico's own
    /// value of each.
    #[test]
    fn a_config_that_states_nothing_opens_at_the_defaults_the_owner_ruled() {
        let statements = PolicyStatements::none();
        let opened = statements.policy();
        let opened = opened.get();
        assert_eq!(opened.held_publish_drop(), HeldPublishDrop::HeldFaces);
        let pace = if cfg!(feature = "keep-alive-after-send") {
            KeepAlivePace::AfterLastSend
        } else {
            KeepAlivePace::Tick
        };
        assert_eq!(opened.keep_alive_pace(), pace);
        assert_eq!(
            opened.lease_beside_read(),
            cfg!(feature = "lease-beside-read")
        );
        // Off by name in the package, which keeps zenoh-pico's own value of this one.
        assert_eq!(
            opened.tx_held_wait(),
            cfg!(feature = "tx-held-wait") && !TxHeldWait::STATED
        );
    }

    /// A config that states nothing opens under the policies and the limits a session of this ABI
    /// opens under: through the resolver in a build with the doors, and with no resolver in one
    /// without them, so the two builds open such a config alike. Each policy is zenoh-pico's own
    /// where the build states none and its domain holds it, the build's otherwise.
    #[test]
    fn a_config_that_states_nothing_opens_under_the_builds_policies_and_limits() {
        let opened = SessionPolicy::of_original(Original::ZenohPico);
        assert_eq!(
            crate::session::resolve_snapshots(&PolicyStatements::none()),
            (opened, crate::session::opening_limits())
        );
        // Each policy zenoh-pico gives a value of its own stands where the snapshot opened it, a
        // value the build's domain holds; every other is the build's.
        let mut build = SessionPolicy::defaults();
        for (policy, original, _) in ORIGINAL_DEFAULTS {
            if *original != Original::ZenohPico {
                continue;
            }
            // A policy whose capability the build does not carry has no row, and holds its
            // default in both snapshots.
            let Some(entry) = POLICIES.iter().find(|entry| entry.id() == *policy) else {
                continue;
            };
            entry
                .select(&mut build, entry.value_in(&opened))
                .expect("the value a session opened at is inside the build's domain");
        }
        if RedeclaredKeyAnnounce::DOMAIN.contains(RedeclaredKeyAnnounce::Again)
            && !RedeclaredKeyAnnounce::STATED
        {
            assert_eq!(
                opened.redeclared_key_announce(),
                RedeclaredKeyAnnounce::Again,
                "zenoh-pico sends a key's declaration whenever its program declares the key"
            );
        }
        assert_eq!(opened, build, "every other policy is the build's");
        if HandshakeCookie::DOMAIN.contains(HandshakeCookie::Drawn) && !HandshakeCookie::STATED {
            assert_eq!(opened.handshake_cookie(), HandshakeCookie::Drawn);
        }
        if TxExpiryKeepsSession::DOMAIN.contains(TxExpiryKeepsSession::On)
            && !TxExpiryKeepsSession::STATED
        {
            assert!(
                opened.tx_expiry_keeps_session(),
                "zenoh-pico keeps its session through an expiry"
            );
        }
        // zenoh-pico runs one read task a session, so its preset keeps one reader in a build that
        // carries the reads that lead and follow each other.
        if !ConcurrentReads::STATED {
            assert!(!opened.concurrent_reads(), "zenoh-pico has one reader");
        }
    }

    /// Whether a session opened through the C ABI, its config as `state` leaves it, has one reader.
    #[cfg(all(feature = "peer", feature = "link-tcp"))]
    fn opened_has_one_reader(
        state: impl FnMut(*mut crate::abi::z_loaned_config_t),
    ) -> Option<bool> {
        use crate::session::{
            listening_on_loopback_with, session_handle, z_session_drop, z_session_loan,
            z_session_move,
        };
        let mut session = listening_on_loopback_with(state);
        // SAFETY: the session is open and live until its drop, once, below.
        unsafe {
            let one = session_handle(z_session_loan(&session))
                .map(|handle| handle.drive.engine_ref().has_one_reader());
            z_session_drop(z_session_move(&mut session));
            one
        }
    }

    /// A program that states nothing opens a session with one reader, zenoh-pico's read task, in a
    /// build that carries the reads that lead and follow each other as in one that does not: what
    /// the receive path of such a program is measured as. The session of one that states
    /// `concurrent-reads` on reads as it asks, which is the CONTROL. Turned red by an open whose
    /// session does not read as its policy says.
    #[cfg(all(feature = "peer", feature = "link-tcp"))]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
    fn a_session_that_states_nothing_is_opened_with_one_reader() {
        if !ConcurrentReads::STATED {
            assert_eq!(opened_has_one_reader(|_| {}), Some(true));
        }
        #[cfg(all(
            feature = "config-policy",
            feature = "concurrent-reads",
            feature = "face-send-places"
        ))]
        assert_eq!(
            opened_has_one_reader(|config| {
                // SAFETY: the config is live, and the texts are static.
                let stated = unsafe {
                    super::zext_config_set_policy(
                        config,
                        c"concurrent-reads".as_ptr(),
                        c"on".as_ptr(),
                    )
                };
                assert_eq!(stated, crate::result::Z_OK, "the build's domain holds it");
            }),
            Some(false),
            "CONTROL: a session asked for more has more"
        );
    }

    /// Without the doors a config holds nothing of its policies.
    #[cfg(not(feature = "config-policy"))]
    #[test]
    fn without_the_doors_a_config_holds_no_statement() {
        assert_eq!(core::mem::size_of::<PolicyStatements>(), 0);
    }
}
