// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a session holds a key it declares to before any face is told it: a judgement of a key,
//! read by the tables' own declaration step in every build and stated by a session's open, so it
//! lives apart from the open's parameters, which only a storage profile compiles.

use crate::policy::SessionPolicy;

/// What a session holds a key it declares to before any face is told it, in a build with the
/// outbound key gate (the session core's `outbound-key-canon`). A build without the gate sends
/// every key as it is held, whatever a session states.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OutboundKeyGate {
    /// A key not in canon form is refused, as zenoh refuses one where a key is made, and so is a
    /// canon key a zenoh-pico peer's canonizer aborts on
    /// ([`crate::keyexpr_canon::check_outbound_keyexpr_pico_safe`]).
    Canon,
    /// Every key is sent as the program holds it, as zenoh-pico sends the text its key holds.
    AsHeld,
}

impl OutboundKeyGate {
    /// The gate of a session whose ABI leaves it to the session's `outbound-key-canon` policy, as
    /// the zenoh-pico ABI does on either engine: [`Self::Canon`] where the policy is on,
    /// [`Self::AsHeld`], zenoh-pico's behaviour, where it is off.
    pub const fn of_policy(policy: &SessionPolicy) -> Self {
        if policy.outbound_key_canon() {
            Self::Canon
        } else {
            Self::AsHeld
        }
    }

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

    /// Whether this gate refuses `key` ([`Self::judge`]), in every build: the tables' own
    /// declaration step reads it whatever profile they are compiled under.
    #[cfg(feature = "storage-profile")]
    pub fn refuses(self, key: &str) -> bool {
        self.judges() && !crate::keyexpr_canon::is_outbound_pico_safe(key)
    }

    /// Whether this gate refuses `key`: never, in a build that judges no key ([`Self::judges`]).
    #[cfg(not(feature = "storage-profile"))]
    pub fn refuses(self, _key: &str) -> bool {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::OutboundKeyGate;
    use crate::policy::{OutboundKeyCanon, SessionPolicy};

    /// A session whose ABI leaves the gate to its policy holds keys to it only where the policy
    /// is on: the defaults state zenoh-pico's `off`, and each value the build's domain admits
    /// gives its own gate.
    #[test]
    fn a_policy_gives_the_canon_gate_only_where_it_is_on() {
        let mut policy = SessionPolicy::defaults();
        assert!(
            !policy.outbound_key_canon(),
            "upstream's off is the default"
        );
        assert_eq!(OutboundKeyGate::of_policy(&policy), OutboundKeyGate::AsHeld);
        let mut stated = 0;
        for value in [OutboundKeyCanon::Off, OutboundKeyCanon::On] {
            if policy.select_outbound_key_canon(value).is_ok() {
                stated += 1;
                let canon = matches!(value, OutboundKeyCanon::On);
                assert_eq!(
                    OutboundKeyGate::of_policy(&policy),
                    if canon {
                        OutboundKeyGate::Canon
                    } else {
                        OutboundKeyGate::AsHeld
                    },
                    "{value:?}"
                );
            }
        }
        assert!(stated >= 1, "the default is in the domain");
    }

    /// The canon gate refuses a key a zenoh-pico peer's canonizer aborts on exactly where the
    /// build judges keys, and admits a plain key and every key held as it is in every build.
    /// Turned red by a build that judges with no check compiled (`judges` without the storage
    /// profile), or a `refuses` that answers apart from `judge`.
    #[test]
    fn the_gate_refuses_a_key_only_where_the_build_judges_one() {
        let judging = cfg!(all(
            feature = "outbound-key-canon",
            feature = "storage-profile"
        ));
        assert_eq!(OutboundKeyGate::Canon.judges(), judging);
        assert!(!OutboundKeyGate::AsHeld.judges());
        assert_eq!(OutboundKeyGate::Canon.refuses("**/c/*"), judging);
        assert!(!OutboundKeyGate::Canon.refuses("home/temp"));
        assert!(!OutboundKeyGate::AsHeld.refuses("**/c/*"));
    }
}
