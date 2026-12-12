// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The `0xF` KEY-TABLE establishment extension: the digest of the key ids a node was built with
//! (`crate::static_key_ids`), announced on both Init messages, so that each end of a link knows
//! whether the other holds the same table before either names a key by an id of it.
//!
//! # Why the handshake
//!
//! An id of the table names its key only to a node that holds the same table. Nothing else a link
//! knows of its peer says so: a stock zenoh peer, a router, or a wz node built with another list
//! reads an id no declaration names as nothing, or as another key. So the table is a capability
//! negotiated as the other optional capabilities of a link are (low latency, compression, the
//! patch level): each end announces its own, and each reads the same answer off the two
//! announcements, since the two digests are equal or they are not. Where they are, a key of the
//! table is named by its id with nothing declared, and an id of it no declaration names is read in
//! the table. Where the peer announced another digest, or none, the link names its keys by the
//! declarations it sends and reads no undeclared id in the table, as a build without one does.
//!
//! # Wire form
//!
//! A z64 entry, not mandatory, so a peer that does not know the id reads past it: zenoh's Init
//! decoder skips an unknown entry that is not mandatory
//! (`commons/zenoh-codec/src/transport/init.rs` @ `has_ext = extension::skip(reader, "InitSyn", ext)?;`),
//! and zenoh-pico's likewise
//! (`vendor/zenoh-pico/src/protocol/codec/ext.c` @ `z_result_t _z_msg_ext_skip_non_mandatory(_z_msg_ext_t *extension, void *ctx) {`).
//! The id is wz's own ([`crate::ext_header::establishment_ext_id::KEY_TABLE`]). A session stages
//! the entry on each Init it sends, after its patch level and before the region name the encoder
//! writes (`session_actions::init_ext_chain`, `handshake_encode::encode_init_patch_into`).

use crate::transport_profile::{ExtEntryOwned, ExtEntryOwnedVariant};

/// The extension's id in the establishment space.
pub const KEY_TABLE_EXT_ID: u8 = crate::ext_header::establishment_ext_id::KEY_TABLE;

/// The entry's header: the id, the z64 encoding, and no mandatory bit.
pub const KEY_TABLE_EXT_HEADER: u8 = KEY_TABLE_EXT_ID | crate::ext_header::EXT_ENC_Z64;

/// What this build announces: its table's digest, `None` for a build made with no key in its
/// table, which announces nothing and agrees with no peer.
pub const OWN_DIGEST: Option<u64> = crate::static_key_ids::DIGEST;

/// The entry announcing `digest`.
pub fn encode_key_table_ext(digest: u64) -> ExtEntryOwned {
    ExtEntryOwned {
        header: KEY_TABLE_EXT_HEADER,
        body: ExtEntryOwnedVariant::CodecZenohExtZint(wz_codecs::ext_zint::ExtZint {
            value: digest,
        }),
    }
}

/// The entry this build's Init carries as the parts the encoder writes, `None` where it announces
/// nothing ([`OWN_DIGEST`]).
#[cfg(feature = "codec-init-body")]
pub fn own_entry_parts() -> Option<wz_codecs::ext_entry::ExtEntryParts<'static>> {
    OWN_DIGEST.map(|digest| wz_codecs::ext_entry::ExtEntryParts {
        header: KEY_TABLE_EXT_HEADER,
        body: wz_codecs::ext_entry::ExtEntryPartsBody::CodecZenohExtZint(
            wz_codecs::ext_zint::ExtZintParts { value: digest },
        ),
    })
}

/// The digest `ext` announces when it is this extension with its z64 body, `None` otherwise.
/// Matched on the identity, the id with the encoding, so an entry of another encoding parked on
/// the id is another extension.
pub fn digest_of_entry<E: crate::ext_view::ExtEntryView>(ext: &E) -> Option<u64> {
    if ext.eid() != crate::ext_header::ext_eid(KEY_TABLE_EXT_HEADER) {
        return None;
    }
    ext.zint()
}

/// The digest an Init's chain announces, `None` where it announces none. A chain that carries
/// the extension twice announces its last entry's, as a chain's patch level is read.
pub fn peer_digest_in<E: crate::ext_view::ExtEntryView>(
    extensions: impl IntoIterator<Item = E>,
) -> Option<u64> {
    extensions
        .into_iter()
        .filter_map(|ext| digest_of_entry(&ext))
        .last()
}

/// Whether a peer that announced `peer` holds this build's table: both announced, and the same.
pub const fn agrees(peer: Option<u64>) -> bool {
    matches!((OWN_DIGEST, peer), (Some(own), Some(peer)) if own == peer)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The build's own entry is read back as the digest it announces, by its identity alone: an
    /// entry of the id in another encoding, and the entries of other ids, announce nothing, and
    /// the last of two announces. Turned red by a header with the mandatory bit, which a peer that
    /// does not know the id refuses the Init for, or by a match on the id alone.
    #[test]
    fn the_announced_digest_is_read_back_by_the_extensions_identity() {
        let own = OWN_DIGEST.expect("the crate's tests are built with the fixture's keys");
        let entry = encode_key_table_ext(own);
        assert_eq!(entry.header & crate::ext_header::EXT_FLAG_M, 0);
        assert_eq!(peer_digest_in(core::slice::from_ref(&entry)), Some(own));
        let unit = ExtEntryOwned {
            header: KEY_TABLE_EXT_ID,
            body: ExtEntryOwnedVariant::CodecZenohExtUnit(wz_codecs::ext_unit::ExtUnit {}),
        };
        let patch = crate::extpatch::encode_patch_ext();
        assert_eq!(peer_digest_in(&[unit, patch.clone()]), None);
        assert_eq!(
            peer_digest_in(&[encode_key_table_ext(own ^ 1), patch, entry]),
            Some(own)
        );
        #[cfg(feature = "codec-init-body")]
        assert_eq!(
            own_entry_parts().map(|parts| parts.header),
            Some(KEY_TABLE_EXT_HEADER)
        );
    }

    /// A peer agrees only where it announced this build's digest: another digest, and no
    /// announcement at all (a stock peer, or a wz build without the table), do not. Turned red by
    /// an agreement read off the announcement's presence alone.
    #[test]
    fn a_peer_agrees_only_by_announcing_the_same_digest() {
        let own = OWN_DIGEST.expect("the crate's tests are built with the fixture's keys");
        assert!(agrees(Some(own)), "the same table");
        assert!(!agrees(Some(own.wrapping_add(1))), "another table");
        assert!(!agrees(None), "no announcement");
    }
}
