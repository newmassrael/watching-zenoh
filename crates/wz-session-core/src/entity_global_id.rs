// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//! The identity of one entity of a session, in every build: what a sample names its source by and
//! what a subscriber's machine asks a source's get on ([`crate::column_out::AskOn`]), which a
//! build with no session tier keeps too.

use crate::credential_identity::canonical_zid;

/// The global identity of one zenoh entity: its session's zid plus the
/// entity id that session allocated.
///
/// Mirror of zenoh's `EntityGlobalId` (`commons/zenoh-config/src/wrappers.rs`
/// @ `pub struct EntityGlobalId(EntityGlobalIdProto);`) and of zenoh-pico's
/// `_z_entity_global_id_t`: the pair a sample's `SourceInfo` names its source
/// by, and the key upstream's advanced subscriber orders each source under.
///
/// ONE VALUE RATHER THAN TWO FIELDS, which is the point of the type. Upstream
/// hands its consumers the source as a single opaque, hashable key
/// (`Miss::source()`, `AdvancedPublisher::id()`); a consumer given the zid and
/// the eid separately has to rebuild that key itself, and two consumers that
/// rebuild it differently (one keeping the padded buffer, one the prefix) then
/// disagree about whether two sources are the same.
///
/// Stored as a 16-byte right-zero-padded buffer plus the effective length, so it is `Copy` and allocation-free, and
/// equality and hashing read only the meaningful prefix: a 4-byte zid and an
/// 8-byte zid that happen to share a prefix are different identities, and two
/// spellings of one zid, with its trailing zeros and without, are one
/// ([`canonical_zid`](crate::credential_identity::canonical_zid)).
#[derive(Clone, Copy)]
pub struct EntityGlobalId {
    zid: [u8; 16],
    zid_len: u8,
    eid: u32,
}

impl EntityGlobalId {
    /// Build an identity from a zid prefix and an entity id. `None` when the
    /// zid is outside `1..=16` bytes, the range every zid on the wire has
    /// (zenoh-pico `_Z_ID_LENGTH`, and the `(zidlen - 1)` header nibble).
    pub fn new(zid: &[u8], eid: u32) -> Option<Self> {
        (1..=16)
            .contains(&zid.len())
            .then(|| Self::of_zid(zid, eid))
    }

    /// The identity a source info names its source by, whose zid and entity id these are. Cannot be
    /// refused: a source's zid is in the range [`Self::new`] checks.
    #[cfg(feature = "storage-profile")]
    pub(crate) fn of_source(zid: &[u8], eid: u32) -> Self {
        Self::of_zid(zid, eid)
    }

    /// The identity of entity `eid` of the session whose zid is `zid`, 1 to 16 bytes.
    fn of_zid(zid: &[u8], eid: u32) -> Self {
        let mut padded = [0u8; 16];
        if let Some(into) = padded.get_mut(..zid.len()) {
            into.copy_from_slice(zid);
        }
        Self {
            zid: padded,
            zid_len: zid.len() as u8,
            eid,
        }
    }

    /// The identity of entity `eid` of the session whose zid is the first `len` bytes of `zid`,
    /// which alone are read; `None` for a length outside `1..=16`, as [`Self::new`]'s.
    #[cfg(feature = "storage-profile")]
    pub(crate) fn of_padded(zid: [u8; 16], len: u8, eid: u32) -> Option<Self> {
        (1..=16).contains(&len).then_some(Self {
            zid,
            zid_len: len,
            eid,
        })
    }

    /// The identity of entity `eid` of the session whose zid is `zid`. Cannot be
    /// refused: a [`SessionZid`](crate::session_zid::SessionZid) is already in
    /// the range [`Self::new`] checks.
    pub fn of_session(zid: crate::session_zid::SessionZid, eid: u32) -> Self {
        Self {
            zid: zid.to_padded(),
            zid_len: zid.len() as u8,
            eid,
        }
    }

    /// The entity's session zid — the meaningful prefix only.
    pub fn zid(&self) -> &[u8] {
        // `zid_len` is 1 to 16, set where the identity was made; read clamped, the lookup has no
        // other arm to link.
        let len = usize::from(self.zid_len).min(self.zid.len());
        self.zid.get(..len).unwrap_or(&[])
    }

    /// The entity id within that session.
    pub fn eid(&self) -> u32 {
        self.eid
    }
}

impl PartialEq for EntityGlobalId {
    fn eq(&self, other: &Self) -> bool {
        canonical_zid(self.zid()) == canonical_zid(other.zid()) && self.eid == other.eid
    }
}

impl Eq for EntityGlobalId {}

impl core::hash::Hash for EntityGlobalId {
    fn hash<H: core::hash::Hasher>(&self, state: &mut H) {
        canonical_zid(self.zid()).hash(state);
        self.eid.hash(state);
    }
}

impl core::fmt::Debug for EntityGlobalId {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("EntityGlobalId")
            .field("zid", &self.zid())
            .field("eid", &self.eid)
            .finish()
    }
}
