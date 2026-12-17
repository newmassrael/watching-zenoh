// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The identity a document states for its session (`id`), checked once, in the two forms a session
//! holds it in. Every engine opens on this value; none re-reads the text.

use wz_session_core::session_zid::{SessionZid, WireZid};

/// The length of the state form of an id: pico's `Z_ZID_LENGTH`
/// (`~/zenoh-pico/include/zenoh-pico/config.h.in:184`; `ZENOH_ID_SIZE` = 16,
/// `protocol/core.h:59-62`).
pub const ZID_LENGTH: usize = 16;

/// The zid a config STATES for its session, checked and in the form zenoh puts
/// on the wire.
///
/// A value of this type cannot be built from text zenoh refuses, so a caller that
/// holds one has nothing left to validate and an engine's open has no invalid
/// length to report. The reading of the text is `zid_hex::zenoh_hex_to_zid`
/// and nothing here restates it: a lowercase hex `u128`, the id's little-endian
/// bytes with the trailing zeros trimmed, no leading `0`, at most sixteen bytes.
/// That rule was measured against the pinned zenohd and is the one the command
/// line and the `--zid` parse already use, so a config's `id` and a flag's value
/// name the same node.
///
/// # Two forms of one id
///
/// The WIRE form is what an INIT carries: one to sixteen bytes, trailing zeros
/// trimmed, so `c11e47c11e49` is six bytes. The STATE form is what `z_info_zid`
/// reports: sixteen bytes, the same id zero-padded. Both come from this one
/// value, so the session cannot say one identity on the wire and another to its
/// own caller, which is the property the random path gets from minting once.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfiguredZid {
    wire: WireZid,
}

impl ConfiguredZid {
    /// The id a config's text names, or `None` for text zenoh refuses.
    pub fn from_zenoh_text(text: &str) -> Option<Self> {
        let wire = wz_session_core::zid_hex::zenoh_hex_to_zid(text)?;
        // `zenoh_hex_to_zid` answers one to sixteen bytes, the last not zero, for
        // every text it accepts, and the `WireZid` is the one place that is relied on.
        Some(Self {
            wire: WireZid::new(&wire)?,
        })
    }

    /// The id whose INIT form is `wire`: one to sixteen bytes, the last of them not zero (zenoh
    /// writes an id up to its last non-zero byte, and refuses one of no bytes), or `None`.
    ///
    /// For an ABI whose config names the id in a form of its own: zenoh-pico's key is a UUID
    /// (`wz-capi-pico`), where [`Self::from_zenoh_text`] reads zenoh's `u128` text.
    pub fn from_wire(wire: &[u8]) -> Option<Self> {
        Some(Self {
            wire: WireZid::new(wire)?,
        })
    }

    /// The form an INIT carries.
    pub fn wire(&self) -> &[u8] {
        &self.wire
    }

    /// The form `z_info_zid` reports: sixteen bytes, zero-padded.
    pub fn padded(&self) -> [u8; ZID_LENGTH] {
        let mut zid = [0u8; ZID_LENGTH];
        zid[..self.wire.len()].copy_from_slice(&self.wire);
        zid
    }

    /// The form an INIT carries, as the session holds it.
    pub fn into_wire(self) -> SessionZid {
        self.wire.zid()
    }

    /// The form an INIT carries, as an engine's config states it.
    pub fn wire_zid(&self) -> WireZid {
        self.wire
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A configured id is read the way zenoh reads it, in both forms it takes.
    ///
    /// The expected bytes come from the documented reading and from nothing in
    /// this crate: the text is a `u128` in big-endian hex, the id's little-endian
    /// bytes are what `z_id_t` holds, and the INIT carries them with the trailing
    /// zeros trimmed. A parser that read the text per byte in written order
    /// would give `c1 1e 47 c1 1e 49` for the first case and fail here.
    ///
    /// The refused list is the one `libzenohc.so` 1.10.0 refused when the same
    /// text was inserted as the config's `id`, and the accepted list includes the
    /// two that look wrong and are taken (an odd number of digits, a leading `+`).
    #[test]
    fn a_configured_id_is_read_as_zenoh_reads_it() {
        let expected = |text: &str| -> ([u8; ZID_LENGTH], Vec<u8>) {
            let bytes = u128::from_str_radix(text, 16).expect("hex").to_le_bytes();
            let mut trimmed = bytes.to_vec();
            while trimmed.last() == Some(&0) {
                trimmed.pop();
            }
            (bytes, trimmed)
        };
        for text in [
            "1",
            "c11e47c11e49",
            "abc",
            "ffffffffffffffffffffffffffffffff",
            "+1",
        ] {
            let configured = ConfiguredZid::from_zenoh_text(text)
                .unwrap_or_else(|| panic!("zenoh accepts `{text}`"));
            let (padded, wire) = expected(text);
            assert_eq!(configured.padded(), padded, "state form of `{text}`");
            assert_eq!(configured.wire(), wire.as_slice(), "wire form of `{text}`");
        }
        // The two forms of the id the probe configures.
        let six = ConfiguredZid::from_zenoh_text("c11e47c11e49").expect("accepted");
        assert_eq!(six.wire(), &[0x49, 0x1e, 0xc1, 0x47, 0x1e, 0xc1]);
        assert_eq!(
            &six.padded()[6..],
            &[0u8; 10],
            "zero padding is part of the state form"
        );

        for text in [
            "",
            "0",
            "01",
            "0a0b",
            "ABC",
            "zz",
            "1ffffffffffffffffffffffffffffffff",
        ] {
            assert!(
                ConfiguredZid::from_zenoh_text(text).is_none(),
                "zenoh refuses `{text}`, so no configured id can be built from it"
            );
        }
    }
}
