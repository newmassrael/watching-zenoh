// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Which upstream's advanced publisher and subscriber a host keeps: zenoh's (the Rust and zenoh-c
//! hosts) or zenoh-pico's (the zenoh-pico C ABI). The two agree on the wire's grammar and differ
//! in a few rules; each rule reads this, so the one body keeps both and a door hands the one its
//! preset is.

use wz_session_core::text_out::TextOut;
use wz_session_core::zid_hex::{write_wide_hex, write_zenoh_hex};

/// The upstream whose rules an advanced entity follows where zenoh and zenoh-pico differ.
///
/// A door hands its value; which values an image can hand is set by the door crates it links,
/// each turning on the feature of its contract (`contract-zenoh`, `contract-zenoh-pico`). Every
/// rule reads the value through [`Self::linked`], so an image that links one contract alone
/// keeps that contract's arm of each rule and no other.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AdvancedContract {
    /// zenoh's (`zenoh-ext`).
    Zenoh,
    /// zenoh-pico's (`vendor/zenoh-pico/src/api/advanced_publisher.c` @
    /// `z_result_t ze_declare_advanced_publisher(` and
    /// `vendor/zenoh-pico/src/api/advanced_subscriber.c` @
    /// `z_result_t ze_declare_advanced_subscriber(`).
    ZenohPico,
}

/// The one contract the image links, when its door crates turn on one contract's feature alone;
/// `None` with both on or neither, where each rule reads the value the door handed.
const LINKED: Option<AdvancedContract> = match (
    cfg!(feature = "contract-zenoh"),
    cfg!(feature = "contract-zenoh-pico"),
) {
    (true, false) => Some(AdvancedContract::Zenoh),
    (false, true) => Some(AdvancedContract::ZenohPico),
    _ => None,
};

impl Default for AdvancedContract {
    /// The contract the image links, zenoh's where it links both or neither.
    fn default() -> Self {
        match LINKED {
            Some(only) => only,
            None => Self::Zenoh,
        }
    }
}

impl AdvancedContract {
    /// The contract a rule reads: the one the image links where it links one alone, a constant
    /// the other contract's arms fold away behind, and otherwise this value. A value of a
    /// contract no door of the image hands is unreachable, refused by a debug build.
    #[inline(always)]
    pub fn linked(self) -> Self {
        match LINKED {
            Some(only) => {
                debug_assert!(
                    self == only,
                    "no door of this image hands this advanced contract"
                );
                only
            }
            None => self,
        }
    }

    /// Write `zid` as this upstream writes a zid in an `@adv` key: zenoh's `Display`, which
    /// drops the leading zeros, or zenoh-pico's 32 digits
    /// (`vendor/zenoh-pico/src/api/advanced_publisher.c` @
    /// `_Z_CLEAN_RETURN_IF_ERR(z_id_to_string(&zid, &zid_str), z_keyexpr_drop(z_keyexpr_move(suffix)));`).
    /// The two name one id with different keys, so a key is matched only by its own upstream's.
    pub fn write_zid(self, zid: &[u8], out: &mut dyn TextOut) {
        match self.linked() {
            Self::Zenoh => write_zenoh_hex(zid, out),
            Self::ZenohPico => write_wide_hex(zid, out),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::AdvancedContract::{Zenoh, ZenohPico};
    use super::*;

    /// The contract each value is read as, in the form the test is built in. With both features on
    /// or neither, each value as the door handed it and the default zenoh's, as before the
    /// features; with one alone, that contract, which is the default too. Turned red by a rule
    /// that reads another value than the one handed where both are linked, or by a build of one
    /// contract whose default is the other.
    #[test]
    fn a_contract_is_read_as_handed_unless_the_image_links_one_alone() {
        match (
            cfg!(feature = "contract-zenoh"),
            cfg!(feature = "contract-zenoh-pico"),
        ) {
            (true, false) => {
                assert_eq!(Zenoh.linked(), Zenoh);
                assert_eq!(AdvancedContract::default(), Zenoh);
            }
            (false, true) => {
                assert_eq!(ZenohPico.linked(), ZenohPico);
                assert_eq!(AdvancedContract::default(), ZenohPico);
            }
            _ => {
                assert_eq!(Zenoh.linked(), Zenoh);
                assert_eq!(ZenohPico.linked(), ZenohPico);
                assert_eq!(AdvancedContract::default(), Zenoh);
            }
        }
    }

    /// An image of zenoh-pico's contract alone refuses, in a debug build, a value of zenoh's: no
    /// door of it hands one, and a rule given one would read it as zenoh-pico's. Turned red by
    /// `linked` reading such a value as handed.
    #[cfg(all(
        feature = "contract-zenoh-pico",
        not(feature = "contract-zenoh"),
        debug_assertions
    ))]
    #[test]
    #[should_panic(expected = "no door of this image hands this advanced contract")]
    fn an_image_of_zenoh_picos_contract_refuses_zenohs() {
        let _ = Zenoh.linked();
    }

    /// An image of zenoh's contract alone refuses, in a debug build, a value of zenoh-pico's.
    /// Turned red by `linked` reading such a value as handed.
    #[cfg(all(
        feature = "contract-zenoh",
        not(feature = "contract-zenoh-pico"),
        debug_assertions
    ))]
    #[test]
    #[should_panic(expected = "no door of this image hands this advanced contract")]
    fn an_image_of_zenohs_contract_refuses_zenoh_picos() {
        let _ = ZenohPico.linked();
    }
}
