// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What the router reads of a face's link to resolve the keys its peer sends: the key ids every
//! node of the deployment shares, as the link holds them (`docs/design/router-face-key-form.md`).
//!
//! It is read once, when the face registers, and kept on the face's runtime, which every version
//! of the tables and every route that holds the face share: the engine installs a link's key ids
//! before the link carries anything, so they do not change while the face is up.

use wz_session_core::shared_key_ids::{KeyIds, LinkKeys, SharedKeyIds};

/// The key ids of one face's link, fixed while the face is up.
pub(super) struct FaceKeyForm {
    /// The dictionary the link holds: an id the peer sends that its own declarations on the link
    /// do not hold is read in it, whatever the link's key-wire form.
    ids: Option<SharedKeyIds>,
}

impl FaceKeyForm {
    /// The form of a face whose link knows `keys`, `None` for a face that holds no link.
    pub(super) fn of(keys: Option<LinkKeys>) -> Self {
        Self {
            ids: keys.and_then(|keys| keys.shared_ids().cloned()),
        }
    }

    /// The dictionary, when the face's link holds one.
    pub(super) fn ids(&self) -> Option<&KeyIds> {
        self.ids.as_deref()
    }
}
