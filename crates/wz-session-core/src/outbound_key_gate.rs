// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a session holds a key it declares to before any face is told it: a judgement of a key,
//! read by the tables' own declaration step in every build and stated by a session's open, so it
//! lives apart from the open's parameters, which only a storage profile compiles.

/// What a session holds a key it declares to before any face is told it, in a build with the
/// outbound key gate (the session core's `outbound-key-canon`). A build without the gate sends
/// every key as it is held, whatever a session states.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OutboundKeyGate {
    /// A key not in canon form is refused, as zenoh refuses one where a key is made, and so is a
    /// canon key a zenoh-pico peer's canonizer aborts on
    /// (`crate::keyexpr_canon::check_outbound_keyexpr_pico_safe`).
    Canon,
    /// Every key is sent as the program holds it, as zenoh-pico sends the text its key holds.
    AsHeld,
}

impl OutboundKeyGate {
    /// Whether a session under this gate judges the keys it declares, in this build. The check is
    /// compiled with a storage profile, so a build without one judges no key, as a build without
    /// the gate does.
    pub const fn judges(self) -> bool {
        cfg!(all(
            feature = "outbound-key-canon",
            feature = "storage-profile"
        )) && matches!(self, Self::Canon)
    }

    /// The judgement of `key`, a key's whole text or the suffix a keyexpr declaration names, under
    /// this gate: what [`crate::keyexpr_canon::check_outbound_keyexpr_pico_safe`] answers where
    /// the session judges keys ([`Self::judges`]), and every key admitted elsewhere.
    #[cfg(feature = "storage-profile")]
    pub fn judge(self, key: &str) -> Result<(), crate::keyexpr_canon::OutboundKeyexprError> {
        if self.judges() {
            crate::keyexpr_canon::check_outbound_keyexpr_pico_safe(key)
        } else {
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::OutboundKeyGate;

    /// The canon gate refuses a key a zenoh-pico peer's canonizer aborts on exactly where the
    /// build judges keys, and admits a plain key and every key held as it is in every build.
    /// Turned red by a build that judges with no check compiled (`judges` without the storage
    /// profile).
    #[test]
    fn the_gate_refuses_a_key_only_where_the_build_judges_one() {
        let judging = cfg!(all(
            feature = "outbound-key-canon",
            feature = "storage-profile"
        ));
        assert_eq!(OutboundKeyGate::Canon.judges(), judging);
        assert!(!OutboundKeyGate::AsHeld.judges());
        #[cfg(feature = "storage-profile")]
        {
            assert_eq!(OutboundKeyGate::Canon.judge("**/c/*").is_err(), judging);
            assert_eq!(OutboundKeyGate::Canon.judge("home/temp"), Ok(()));
            assert_eq!(OutboundKeyGate::AsHeld.judge("**/c/*"), Ok(()));
        }
    }
}
