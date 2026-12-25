// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! zenoh-ext's group membership (atom 5.25) as its hosts share it: the priority and locality a
//! group's events are published with (`group-events`), and, with `group-membership`, the union a
//! C session reads one group as (`GroupAggregate`) and the group a host joins over the engine's
//! port (`HostedGroup`). The keys, the ids, the table of leases and what an event does to it are
//! the session core's (`wz_session_core::group_view`), and the wire is its `group_membership`.

use wz_session_core::locality::Locality;
use wz_session_core::publish_options::PublishOptions;
use wz_session_core::qos::Priority;

#[cfg(feature = "group-membership")]
mod aggregate;
#[cfg(feature = "group-membership")]
mod host;

#[cfg(feature = "group-membership")]
pub use aggregate::{GroupAggregate, GroupEventSink, SubscribeRefused, Via};
#[cfg(feature = "group-membership")]
pub use host::{HostedGroup, HostedGroupError};

/// The publish options of every group EVENT (join, leave, keep-alive) at `priority`, destined
/// for `locality`.
///
/// One function for every host and every event, because upstream has one declared publisher for
/// them (`zenoh-ext/src/group.rs` @ `.declare_publisher(event_expr)`) and so cannot have them
/// drift apart; wz publishes each event separately, so the single derivation stands in for that
/// single publisher.
///
/// The priority is attached only when it DEPARTS from the wire default, so a group that was never
/// configured publishes exactly the bytes it published before the field existed: writing the
/// default explicitly is not a no-op on the wire, it adds an extension every default publisher
/// would suddenly emit. Without `pubsub-qos` the setter does not exist and the default is sent.
pub fn event_publish_options(priority: Priority, locality: Locality) -> PublishOptions<'static> {
    let opts = PublishOptions::put().with_locality(locality);
    #[cfg(feature = "pubsub-qos")]
    let opts = if priority != Priority::DEFAULT {
        opts.with_qos(wz_session_core::sample::QosLevel::default().with_priority(priority))
    } else {
        opts
    };
    #[cfg(not(feature = "pubsub-qos"))]
    let _ = priority;
    opts
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A group's events carry the priority it states only where that departs from the default: a
    /// group of the default publishes a put's own options, with no extension a default publisher
    /// does not send, and every group publishes to the locality it is handed. Turned red by a
    /// default written out, a stated priority dropped, or a locality left at the put's.
    #[test]
    fn an_events_options_carry_the_priority_only_where_it_departs_from_the_default() {
        let plain = PublishOptions::put();
        let default = event_publish_options(Priority::DEFAULT, Locality::Any);
        assert_eq!(default.allowed_destination, Locality::Any);
        assert_eq!(default.reliability, plain.reliability);
        let stated = event_publish_options(Priority::InteractiveHigh, Locality::Remote);
        assert_eq!(stated.allowed_destination, Locality::Remote);
        #[cfg(feature = "pubsub-qos")]
        {
            assert!(plain.qos.is_none(), "CONTROL: a put states no qos");
            assert!(default.qos.is_none(), "the default is not written out");
            let qos = stated.qos.expect("a stated priority is carried");
            assert_eq!(qos.priority(), Priority::InteractiveHigh);
        }
    }
}
