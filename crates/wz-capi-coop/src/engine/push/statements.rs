// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a publish states beyond its key and payload: the set of links it goes to, a retry, the
//! all-or-none form and a target, and which of them this engine refuses by name.

use super::*;
use wz_capi_port::StatementNotHonoured;
use wz_session_core::link_restriction::{LinkRestriction, RowLinks};

/// The links a put goes to: the set it states itself, else the set its publisher's write filter
/// keeps (`WriteFilterRow::links`), every link for a publisher limited to none.
pub(in crate::engine) fn of_put(stated: RowLinks, publisher: RowLinks) -> RowLinks {
    if link_sets::states_no_set(stated) {
        publisher
    } else {
        stated
    }
}

/// The set of links `opts` limits a publish to; every link in a build that reads none.
pub(in crate::engine) fn of_publish(opts: &PublishOptions<'_>) -> LinkRestriction {
    #[cfg(feature = "link-sets")]
    {
        opts.links
    }
    #[cfg(not(feature = "link-sets"))]
    {
        let _ = opts;
        LinkRestriction::Any
    }
}

/// What this engine refuses of a publish's statements, by name: a set of links where
/// `refuses_links` says the session does not honour one (a build without `link-sets`, or a
/// session whose `entity-link-restriction` is off), a retry where `refuses_retry` says the
/// session does not carry one out (a build or an arm that cannot, or a session whose
/// `publisher-admission-retry` is off), the all-or-none form where `refuses_atomic` says the
/// session does not carry it out (a build or an arm that cannot, a session whose
/// `multi-route-atomic-tx` is off or that joins a group), each asked only of a publish that
/// states it, a target node in a build without `publish-target`, and a set of nodes in a build
/// without `publish-targets`, whose options can hold one where another crate of the graph builds
/// the session core's `publish-targets`. The first statement refused, in
/// the order [`StatementNotHonoured::of_publish`] names them. A build that reads none of the
/// statements refuses every statement by that order.
pub(in crate::engine) fn refused_of_publish(
    opts: &PublishOptions<'_>,
    refuses_links: impl FnOnce() -> bool,
    refuses_retry: impl FnOnce() -> bool,
    refuses_atomic: impl FnOnce() -> bool,
) -> Result<(), StatementNotHonoured> {
    #[cfg(any(
        feature = "link-sets",
        feature = "admission-retry",
        feature = "publish-target",
        feature = "atomic-tx"
    ))]
    {
        #[cfg(feature = "link-sets")]
        let links_refused = opts.links.is_restricted() && refuses_links();
        #[cfg(not(feature = "link-sets"))]
        let links_refused = {
            let _ = refuses_links;
            opts.links.is_restricted()
        };
        if links_refused {
            return Err(StatementNotHonoured::Links);
        }
        if opts.admission_retry.is_some() && refuses_retry() {
            return Err(StatementNotHonoured::AdmissionRetry);
        }
        if opts.atomic_tx && refuses_atomic() {
            return Err(StatementNotHonoured::AtomicTx);
        }
        #[cfg(not(feature = "publish-target"))]
        if opts.target_peer().is_some() {
            return Err(StatementNotHonoured::TargetPeer);
        }
        #[cfg(not(feature = "publish-targets"))]
        StatementNotHonoured::of_nodes(opts)?;
        Ok(())
    }
    #[cfg(not(any(
        feature = "link-sets",
        feature = "admission-retry",
        feature = "publish-target",
        feature = "atomic-tx"
    )))]
    {
        let _ = (refuses_links, refuses_retry, refuses_atomic);
        StatementNotHonoured::of_publish(opts)
    }
}

#[cfg(all(test, feature = "link-sets"))]
mod tests {
    use super::super::super::link_sets::{of_set, states_no_set};
    use super::*;

    /// A put that states a set goes by it, and one that states none by its publisher's set; no set
    /// on either side is every link. Turned red by a publisher's set that overrides the put's own,
    /// or one dropped for a put that states none.
    #[test]
    fn a_put_goes_by_its_own_set_else_by_its_publishers() {
        let dial = of_set(LinkRestriction::only([0]).expect("one slot"));
        let port = of_set(LinkRestriction::only([1]).expect("one slot"));
        let any = of_set(LinkRestriction::Any);
        assert_eq!(of_put(any, port), port, "the publisher's set");
        assert_eq!(of_put(dial, port), dial, "the put's own set");
        assert_eq!(of_put(dial, any), dial);
        assert!(states_no_set(of_put(any, any)));
        assert!(!states_no_set(dial));
    }
}

/// What a publish's statements are refused by, in every build: the test build states each one
/// (`wz-session-core`'s `publish-statements`), and a build that reads none refuses each.
#[cfg(test)]
mod publish_refusals {
    use super::*;

    /// A publish's set is refused only where the session does not honour one, and only when it
    /// states one; the all-or-none form is refused where the session carries none out. The
    /// CONTROL is the publish that states nothing, never refused.
    #[test]
    fn a_publishs_set_is_refused_only_where_the_session_honours_none() {
        let one = LinkRestriction::only([1]).expect("one slot");
        let plain = PublishOptions::put();
        assert_eq!(
            refused_of_publish(&plain, || true, || true, || true),
            Ok(()),
            "CONTROL"
        );
        let limited = PublishOptions::put().with_links(one);
        #[cfg(feature = "link-sets")]
        assert_eq!(of_publish(&limited), one);
        assert_eq!(
            refused_of_publish(&limited, || true, || false, || false),
            Err(StatementNotHonoured::Links)
        );
        assert_eq!(
            refused_of_publish(
                &PublishOptions::put().with_atomic_tx(),
                || false,
                || false,
                || true
            ),
            Err(StatementNotHonoured::AtomicTx)
        );
    }

    /// The all-or-none form passes where the session carries it out, in a build that reads it;
    /// a build that reads none of the statements refuses it whatever the session says. Turned red
    /// by the form refused where the session carries it out.
    #[cfg(feature = "atomic-tx")]
    #[test]
    fn the_all_or_none_form_passes_where_the_session_carries_it_out() {
        let atomic = PublishOptions::put().with_atomic_tx();
        assert_eq!(
            refused_of_publish(&atomic, || true, || true, || false),
            Ok(())
        );
    }

    /// The set a session honours passes, as the retry a session carries out does, in a build that
    /// reads either statement; a build that reads neither refuses both whatever the session
    /// says. Turned red by a set or a retry refused where the session honours it.
    #[cfg(any(feature = "link-sets", feature = "admission-retry"))]
    #[test]
    fn a_statement_the_session_honours_passes() {
        // A build without `link-sets` refuses a set whatever the session says.
        #[cfg(feature = "link-sets")]
        {
            let one = LinkRestriction::only([1]).expect("one slot");
            let limited = PublishOptions::put().with_links(one);
            assert_eq!(
                refused_of_publish(&limited, || false, || true, || true),
                Ok(())
            );
        }
        let retried = PublishOptions::put().with_admission_retry(RETRY);
        assert_eq!(
            refused_of_publish(&retried, || true, || false, || true),
            Ok(())
        );
    }

    /// A retry is refused where the session does not carry one out, and a set of links the
    /// session refuses is named before it, in the order the statements are named. Turned red by a
    /// retry passed where the session refuses it, or by the order turned round.
    #[test]
    fn a_retry_is_refused_where_the_session_carries_none_out() {
        let retried = PublishOptions::put().with_admission_retry(RETRY);
        assert_eq!(
            refused_of_publish(&retried, || false, || true, || true),
            Err(StatementNotHonoured::AdmissionRetry)
        );
        let both = PublishOptions::put()
            .with_links(LinkRestriction::only([1]).expect("one slot"))
            .with_admission_retry(RETRY);
        assert_eq!(
            refused_of_publish(&both, || true, || true, || true),
            Err(StatementNotHonoured::Links)
        );
    }

    /// A bounded retry, as a publish states one.
    const RETRY: wz_session_core::admission_retry::AdmissionRetry =
        wz_session_core::admission_retry::AdmissionRetry {
            attempts: 2,
            delay_ms: 5,
        };
}

/// A publish addressed to one node, in every build that holds a publish's statements.
#[cfg(all(test, any(feature = "link-sets", feature = "publish-target")))]
mod target_tests {
    use super::*;

    /// A target is sent where the build carries one (`publish-target`) and refused by name where
    /// it does not; a publish that states nothing is refused nowhere. Turned red by a target a
    /// build without `publish-target` lets through to be sent to every face, or one a build with
    /// it refuses.
    #[test]
    fn a_target_is_refused_only_where_the_build_does_not_send_one() {
        let node = wz_session_core::session_zid::SessionZid::new(&[0xc7]).expect("a zid");
        let addressed = PublishOptions::put().with_target_peer(node);
        let answer = refused_of_publish(&addressed, || false, || false, || false);
        if cfg!(feature = "publish-target") {
            assert_eq!(answer, Ok(()));
        } else {
            assert_eq!(answer, Err(StatementNotHonoured::TargetPeer));
        }
        assert_eq!(
            refused_of_publish(&PublishOptions::put(), || true, || true, || true),
            Ok(()),
            "CONTROL"
        );
    }
}
