// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What the program states of a config's session in tables of the config's own, through doors no
//! numbered key carries: the shared key ids (`crate::key_ids`), what a link states apart from the
//! session (`crate::link_settings`) and the groups joined beside the keys'
//! (`crate::session_groups`), and beside them the part of a document's listen list the listen key's
//! rows do not hold. Most configs state none of them, so the config holds one answer for
//! all: the open that reads it and the config that is made, copied and dropped ask it once, and look
//! at a table only where a door stated one.

use crate::config::ConfigState;

/// The tables the doors write.
#[derive(Default)]
pub(crate) struct Beside {
    /// The key ids every node of the deployment shares (`zext_config_set_key_ids`) and the
    /// endpoints whose key-wire form is stated apart (`zext_config_set_key_wire_form`), which
    /// the open hands the engine.
    #[cfg(feature = "key-wire-forms")]
    pub(crate) key_ids: wz_session_core::shared_key_ids::KeyIdsAtOpen,
    /// What each link the session opens states apart from the session's, by its endpoint
    /// (`zext_config_set_link_settings`), which the open hands the engine.
    #[cfg(feature = "link-settings")]
    pub(crate) link_settings: wz_session_core::link_settings::LinkStatements,
    /// The groups the session joins beside what the keys open, in the order the program added
    /// them (`zext_config_group`), which the open composes with the document's.
    #[cfg(feature = "session-groups")]
    pub(crate) groups: crate::session_groups::StatedGroups,
    /// The groups the listen list names beside the locators the listen key's rows hold, each an
    /// unnamed row, in the list's order. They are the rest of that key's value, so whatever writes
    /// the key writes them with it ([`ConfigState::list_groups`]), and nothing else does.
    #[cfg(all(feature = "config-document", feature = "session-groups"))]
    pub(crate) listed_groups: crate::session_groups::StatedGroups,
}

/// The tables of a config, or none for one no door stated a table of. Its inside is this module's, so
/// [`ConfigState::beside_mut`] alone makes them.
#[derive(Default)]
pub(crate) struct BesideStated(Option<Beside>);

impl BesideStated {
    /// These tables again, or `None` where the heap has no room for them.
    pub(crate) fn try_copy(&self) -> Option<Self> {
        let Some(held) = &self.0 else {
            return Some(Self(None));
        };
        Some(Self(Some(Beside {
            #[cfg(feature = "key-wire-forms")]
            key_ids: held.key_ids.try_copy().ok()?,
            #[cfg(feature = "link-settings")]
            link_settings: held.link_settings.try_copy()?,
            #[cfg(feature = "session-groups")]
            groups: held.groups.try_copy()?,
            #[cfg(all(feature = "config-document", feature = "session-groups"))]
            listed_groups: held.listed_groups.try_copy()?,
        })))
    }
}

impl ConfigState {
    /// The tables the doors wrote, or none where the config states nothing beside its keys and
    /// its policies.
    #[inline]
    pub(crate) fn beside(&self) -> Option<&Beside> {
        self.beside.0.as_ref()
    }

    /// Whether a door or the document stated a table the open admits
    /// (`crate::session::TablesAtOpen`): asked once by the open, which reads no table where none
    /// was stated.
    #[inline]
    pub(crate) fn states_tables(&self) -> bool {
        self.beside.0.is_some() || self.policies.document_states_tables()
    }

    /// The tables for a door to write, made on the first call. A door that takes a statement back
    /// asks [`Self::beside`] first, so it makes none.
    pub(crate) fn beside_mut(&mut self) -> &mut Beside {
        self.beside.0.get_or_insert_default()
    }

    /// The groups the listen list names beside its key's rows are `groups`, in place of those the
    /// list before named.
    #[cfg(all(feature = "config-document", feature = "session-groups"))]
    pub(crate) fn list_groups(&mut self, groups: crate::session_groups::StatedGroups) {
        if !groups.is_empty() || self.beside.0.is_some() {
            self.beside_mut().listed_groups = groups;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A config states nothing beside its keys until a door asks for the tables, a copy of it says
    /// what it says, and the one answer costs the config no byte beside the tables. Turned red by a
    /// config made with its tables, a copy that drops or makes them, or an answer kept in a word of
    /// its own.
    #[test]
    fn a_config_has_no_tables_until_a_door_writes_one() {
        let copied = |cfg: &ConfigState| cfg.beside.try_copy().expect("the heap has room");
        let mut cfg = ConfigState::default();
        assert_eq!(cfg.insert(crate::config::Z_CONFIG_MODE_KEY, "client"), 0);
        assert!(cfg.beside().is_none(), "a key is no table");
        assert!(!cfg.states_tables());
        assert!(copied(&cfg).0.is_none());
        let _ = cfg.beside_mut();
        assert!(cfg.beside().is_some());
        assert!(cfg.states_tables());
        assert!(copied(&cfg).0.is_some());
        assert_eq!(
            core::mem::size_of::<BesideStated>(),
            core::mem::size_of::<Beside>()
        );
    }
}
