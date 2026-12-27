// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! How an endpoint's text sizes and sends the datagrams of its connections: the three keys of a
//! `#config` span upstream's QUIC links read into quinn's transport config
//! (`io/zenoh-link-commons/src/quic/utils.rs` @ `fn apply_to_transport(`).

use std::fmt::Display;
use std::str::FromStr;
use std::time::Duration;

use quinn_proto::{MtuDiscoveryConfig, TransportConfig};
use wz_session_core::locator_grammar::{endpoint_config, pairs};

/// The longest wait between two path discoveries: past any link's life, and short enough that the
/// instant it ends at is one the host's clock names, which quinn's own sum does not check.
const LONGEST_INTERVAL_SECS: u64 = u32::MAX as u64;

/// What an endpoint states of its connections' datagrams, each `None` for quinn's own choice.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct QuicTuning {
    /// The payload quinn assumes the path takes before it discovers it.
    initial_mtu: Option<u16>,
    /// The wait after one discovery of the path before the next.
    mtu_discovery_interval: Option<Duration>,
    /// Whether datagrams may leave as segments of one send. A connection here hands its socket
    /// each datagram apart, whatever it is told.
    segmentation_offload: Option<bool>,
}

impl QuicTuning {
    /// What `endpoint`'s `#config` states, or why a value of it is refused, in upstream's words
    /// (`io/zenoh-link-commons/src/quic/utils.rs` @
    /// `zerror!("could not parse QUIC endpoint's {QUIC_INITIAL_MTU} value `{v}`: {err}")`).
    pub fn of(endpoint: &str) -> Result<Self, String> {
        let config = endpoint_config(endpoint);
        let initial_mtu = value(config, "initial_mtu")?;
        let interval: Option<u64> = value(config, "mtu_discovery_interval_secs")?;
        let segmentation_offload = value(config, "segmentation_offload")?;
        Ok(Self {
            initial_mtu,
            mtu_discovery_interval: interval
                .map(|secs| Duration::from_secs(secs.min(LONGEST_INTERVAL_SECS))),
            segmentation_offload,
        })
    }

    /// Write what the endpoint states over `transport`.
    pub(crate) fn apply(self, transport: &mut TransportConfig) {
        if let Some(mtu) = self.initial_mtu {
            transport.initial_mtu(mtu);
        }
        if let Some(interval) = self.mtu_discovery_interval {
            let mut discovery = MtuDiscoveryConfig::default();
            discovery.interval(interval);
            transport.mtu_discovery_config(Some(discovery));
        }
        if let Some(enabled) = self.segmentation_offload {
            transport.enable_segmentation_offload(enabled);
        }
    }
}

/// The value `config` gives `key`, read as upstream reads it: the first pair of the key's, one with
/// no `=` an empty value (`commons/zenoh-protocol/src/core/parameters.rs` @
/// `iter(s).find(|(key, _)| *key == k).map(|(_, value)| value)`), which is how a document writes a
/// pair of one back.
fn value<T: FromStr<Err: Display>>(config: &str, key: &str) -> Result<Option<T>, String> {
    let stated = pairs(config)
        .map(|pair| pair.unwrap_or_else(|bare| (bare, "")))
        .find(|(name, _)| *name == key);
    let read = stated.map(|(_, text)| {
        text.parse().map_err(|refused| {
            format!("could not parse QUIC endpoint's {key} value `{text}`: {refused}")
        })
    });
    read.transpose()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What quinn's config says of `field` once `endpoint`'s tuning is written over its defaults.
    fn applied(endpoint: &str, field: &str) -> String {
        let mut transport = TransportConfig::default();
        QuicTuning::of(endpoint)
            .expect("the endpoint's values are read")
            .apply(&mut transport);
        let said = format!("{transport:?}");
        let from = said.find(field).expect("quinn names the field");
        let end = said[from..].find([',', '}']).expect("the field ends");
        said[from..from + end].to_owned()
    }

    /// Each key an endpoint states moves its own field of quinn's config, and an endpoint that
    /// states none leaves quinn's own choices (the CONTROL): the assumed payload is quinn's floor
    /// where the endpoint asks for less, and a wait past what a clock can name is one no link
    /// outlives. Turned red by a key not applied (`QuicTuning::apply`), or a wait handed to quinn as
    /// written.
    #[test]
    fn each_key_an_endpoint_states_moves_its_field() {
        const NONE: &str = "quic/127.0.0.1:7447?rel=0";
        for (key, field, was, now) in [
            ("initial_mtu=1400", "initial_mtu", "1200", "1400"),
            ("initial_mtu=1", "initial_mtu", "1200", "1200"),
            ("mtu_discovery_interval_secs=5", " interval", "600s", "5s"),
            (
                "mtu_discovery_interval_secs=18446744073709551615",
                " interval",
                "600s",
                "4294967295s",
            ),
            (
                "segmentation_offload=false",
                "enable_segmentation_offload",
                "true",
                "false",
            ),
        ] {
            assert_eq!(applied(NONE, field), format!("{field}: {was}"), "CONTROL");
            assert_eq!(
                applied(&format!("{NONE}#batch_size=9;{key}"), field),
                format!("{field}: {now}"),
                "{key}"
            );
        }
    }

    /// A value upstream's link cannot read is refused in its words, the first key it reads first, a
    /// key with no value as an empty one. Turned red by a value passed over, or words of another key.
    #[test]
    fn a_value_upstream_refuses_is_refused_in_its_words() {
        for (config, why) in [
            (
                "segmentation_offload=1",
                "segmentation_offload value `1`: provided string was not `true` or `false`",
            ),
            (
                "mtu_discovery_interval_secs=-1",
                "mtu_discovery_interval_secs value `-1`: invalid digit found in string",
            ),
            (
                "batching;initial_mtu",
                "initial_mtu value ``: cannot parse integer from empty string",
            ),
            (
                "segmentation_offload=1;initial_mtu=65536",
                "initial_mtu value `65536`: number too large to fit in target type",
            ),
        ] {
            assert_eq!(
                QuicTuning::of(&format!("quic/127.0.0.1:7447#{config}")),
                Err(format!("could not parse QUIC endpoint's {why}"))
            );
        }
    }
}
