// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a publish states beyond its key and payload: the set of links it goes to, a retry, the
//! all-or-none form, a target with its fallback and a report of its sends, and which of them this
//! engine refuses by name.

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
/// `multi-route-atomic-tx` is off), each asked only of a publish that
/// states it, a target node in a build without `publish-target`, and a set of nodes in a build
/// without `publish-targets`, whose options can hold one where another crate of the graph builds
/// the session core's `publish-targets`; then a target's fallback to its groups in a build without
/// `publish-fallback` and a report of the sends link by link, each where another crate of the
/// graph builds the session core's feature of that name. The first statement refused, in
/// the order [`StatementNotHonoured::of_publish`] names them. A build that reads none of the
/// statements refuses every statement by that order; which builds read one is `build.rs`'s to say
/// (`wz_publish_statements`), from the fact that a write's legs fill its report where they do.
pub(in crate::engine) fn refused_of_publish(
    opts: &PublishOptions<'_>,
    refuses_links: impl FnOnce() -> bool,
    refuses_retry: impl FnOnce() -> bool,
    refuses_atomic: impl FnOnce() -> bool,
) -> Result<(), StatementNotHonoured> {
    #[cfg(wz_publish_statements)]
    {
        #[cfg(feature = "link-sets")]
        let links_refused = opts.states_links() && refuses_links();
        #[cfg(not(feature = "link-sets"))]
        let links_refused = {
            let _ = refuses_links;
            opts.states_links()
        };
        if links_refused {
            return Err(StatementNotHonoured::Links);
        }
        if opts.states_admission_retry() && refuses_retry() {
            return Err(StatementNotHonoured::AdmissionRetry);
        }
        if opts.states_atomic_tx() && refuses_atomic() {
            return Err(StatementNotHonoured::AtomicTx);
        }
        #[cfg(not(feature = "publish-target"))]
        if opts.target_peer().is_some() {
            return Err(StatementNotHonoured::TargetPeer);
        }
        #[cfg(not(feature = "publish-targets"))]
        StatementNotHonoured::of_nodes(opts)?;
        refused_of_fallback_or_report(opts)
    }
    #[cfg(not(wz_publish_statements))]
    {
        let _ = (refuses_links, refuses_retry, refuses_atomic);
        StatementNotHonoured::of_publish(opts)
    }
}

/// What this engine refuses of a publish's fallback to its node's groups and of its report of its
/// sends: the fallback in a build without `publish-fallback`, which sends a write to one node on
/// its face alone, refused as the address it widens, as a query's is in a build that joins no
/// group; the report where no leg of the write notes its face or its group ([`reports_sends`]). A
/// build that reads no statement refuses both with the target they state ([`refused_of_publish`]).
#[cfg(wz_publish_statements)]
fn refused_of_fallback_or_report(opts: &PublishOptions<'_>) -> Result<(), StatementNotHonoured> {
    if cfg!(not(feature = "publish-fallback"))
        && opts.node_fallback() != wz_session_core::peer_target::NodeFallback::Nothing
    {
        return Err(StatementNotHonoured::TargetPeer);
    }
    if opts.states_link_report() && !reports_sends(opts) && opts.report_refused(notes_sends(opts)) {
        return Err(StatementNotHonoured::LinkReport);
    }
    Ok(())
}

/// Whether a bare write carries out what it asks of the faces it goes to: a report of its sends,
/// or a list of nodes sent to those reached, each in a build whose faces tell what it reads of
/// them. A set of nodes sent to all or to none is sent by passes of its own, which its options
/// state.
#[cfg(feature = "push")]
pub(in crate::engine) fn carries_asks(
    asks: &wz_session_core::publish_options::WriteAsks<'_>,
) -> bool {
    (cfg!(wz_kept_reports) || !asks.states_link_report())
        && asks
            .names_nodes()
            .is_none_or(|all_or_none| cfg!(wz_kept_lists) && !all_or_none)
}

/// Whether the sends of a publish made with `opts` are noted link by link: in a build that
/// reports them (`link-report`) where each face's leg is sent apart or under the send lock, which
/// the take that decides the publish notes its faces for and each leg and each group's leg
/// settles, for a publish sent by those legs. The all-or-none form and a set of nodes are each sent
/// by passes of their own that note no face, and the other forms of the engine send a publish by a
/// leg that holds the session and knows no face's place apart. A retry's passes note each face, and
/// are reported for a publish to the nodes of a list that are reached, which is answered node by
/// node; of any other publish a retry's report stays refused.
#[cfg(wz_publish_statements)]
fn reports_sends(opts: &PublishOptions<'_>) -> bool {
    #[cfg(feature = "publish-reached-targets")]
    let to_a_list = opts
        .target_nodes()
        .is_some_and(|nodes| !nodes.all_or_none());
    #[cfg(not(feature = "publish-reached-targets"))]
    let to_a_list = false;
    notes_sends(opts) && (!opts.states_admission_retry() || to_a_list)
}

/// Whether each face the publish made with `opts` is sent on is noted in the report it states, by
/// the take that decides it and by each pass of its retry: what a report that is not the caller's
/// is told of a publish whose report the caller is refused ([`reports_sends`]).
#[cfg(wz_publish_statements)]
fn notes_sends(opts: &PublishOptions<'_>) -> bool {
    #[cfg(feature = "publish-targets")]
    let to_a_set = opts.target_nodes().is_some_and(|nodes| nodes.all_or_none());
    #[cfg(not(feature = "publish-targets"))]
    let to_a_set = false;
    cfg!(wz_write_reports) && !opts.states_atomic_tx() && !to_a_set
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
        let slot = |link: Option<wz_session_core::link_restriction::LinkSlot>| {
            of_set(LinkRestriction::only([link.expect("a slot of the build").get()]).expect("one"))
        };
        let dial = slot(wz_session_core::link_restriction::LinkSlot::dial(0));
        let port = slot(wz_session_core::link_restriction::LinkSlot::listener(0));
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
            attempts: core::num::NonZeroU32::new(2).unwrap(),
            delay_us: 5_000,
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

/// A publish addressed to one node that falls back to its groups, in every test build: the test
/// build states the fallback (`wz-session-core`'s `publish-fallback`), and a build that sends none
/// refuses it.
#[cfg(test)]
mod fallback_tests {
    use super::*;
    use wz_session_core::peer_target::NodeFallback;

    /// A fallback is sent where the build carries one (`publish-fallback`) and refused by the
    /// target it widens where it does not; a fallback with no node is no statement. Turned red by
    /// a build without `publish-fallback` that lets a fallback through to be sent to the node's
    /// face alone, or by one with it that refuses it.
    #[test]
    fn a_targets_fallback_is_refused_only_where_the_build_sends_none() {
        let node = wz_session_core::session_zid::SessionZid::new(&[0xc7]).expect("a zid");
        let fallback = PublishOptions::put()
            .with_target_peer(node)
            .with_node_fallback(NodeFallback::Groups);
        let answer = refused_of_publish(&fallback, || false, || false, || false);
        if cfg!(feature = "publish-fallback") {
            assert_eq!(answer, Ok(()));
        } else {
            assert_eq!(answer, Err(StatementNotHonoured::TargetPeer));
        }
        let unnamed = PublishOptions::put().with_node_fallback(NodeFallback::Groups);
        assert_eq!(
            refused_of_publish(&unnamed, || false, || false, || false),
            Ok(()),
            "CONTROL: no node, no fallback read"
        );
    }

    /// A caller's report with room for no entry.
    #[cfg(feature = "link-report")]
    #[derive(Debug)]
    struct Nothing;

    #[cfg(feature = "link-report")]
    impl wz_session_core::link_report::LinkReport for Nothing {
        fn note(
            &self,
            _: Option<wz_session_core::link_restriction::LinkSlot>,
            _: Option<&wz_session_core::session_zid::SessionZid>,
            _: wz_session_core::link_report::LinkOutcome,
        ) -> Option<usize> {
            None
        }
        fn settle(&self, _: usize, _: wz_session_core::link_report::LinkOutcome) {}
    }

    /// A report of a publish's sends passes in exactly the builds whose legs fill one
    /// (`wz_write_reports`), whatever other statement the build reads, and is refused by its name
    /// in every other. Turned red by a door that names the builds it lets a report through in by a
    /// list of its own, or by a report let through to be left empty.
    #[cfg(feature = "link-report")]
    #[test]
    fn a_publishs_report_passes_in_exactly_the_builds_whose_legs_fill_one() {
        let stated = PublishOptions::put().with_link_report(&Nothing);
        assert_eq!(
            refused_of_publish(&stated, || true, || true, || true),
            if cfg!(wz_write_reports) {
                Ok(())
            } else {
                Err(StatementNotHonoured::LinkReport)
            }
        );
    }

    /// A report the publish goes on without is refused nowhere, and is told where the publish's sends
    /// are noted all the same: a retry's are, in a build whose legs fill a report, and the
    /// all-or-none form's are not. The CONTROL is a publish whose report is filled, which asks the
    /// report nothing. Turned red by a publish refused for a report its caller did not ask, or by one
    /// told as noted whose legs note nothing.
    #[cfg(all(feature = "link-report", wz_publish_statements))]
    #[test]
    fn a_publish_that_goes_without_its_report_is_told_whether_its_sends_are_noted() {
        #[derive(Debug, Default)]
        struct Unasked(std::sync::Mutex<Vec<bool>>);
        impl wz_session_core::link_report::LinkReport for Unasked {
            fn note(
                &self,
                _: Option<wz_session_core::link_restriction::LinkSlot>,
                _: Option<&wz_session_core::session_zid::SessionZid>,
                _: wz_session_core::link_report::LinkOutcome,
            ) -> Option<usize> {
                None
            }
            fn settle(&self, _: usize, _: wz_session_core::link_report::LinkOutcome) {}
            fn goes_without(&self, noted: bool) -> bool {
                self.0.lock().unwrap().push(noted);
                true
            }
        }
        let unasked = Unasked::default();
        let stated = PublishOptions::put().with_link_report(&unasked);
        let retried = stated.clone().with_admission_retry(
            wz_session_core::admission_retry::AdmissionRetry::new(2, 5_000)
                .expect("a further pass"),
        );
        let judged = |opts: &PublishOptions<'_>| {
            let judged = refused_of_publish(opts, || false, || false, || false);
            assert_eq!(judged, Ok(()));
            core::mem::take(&mut *unasked.0.lock().unwrap())
        };
        let fills = cfg!(wz_write_reports);
        assert_eq!(judged(&stated), if fills { vec![] } else { vec![false] });
        assert_eq!(judged(&retried), [fills], "a retry");
        assert_eq!(judged(&stated.with_atomic_tx()), [false], "all or none");
    }

    /// A report is refused by its name beside the all-or-none form, a set of nodes or a retry the
    /// session carries out, but for a retry to a list of nodes, whose passes are reported. Turned
    /// red by a report let through to be left empty beside one of them, or a list's refused where
    /// the legs fill it.
    #[cfg(all(feature = "link-report", wz_publish_statements))]
    #[test]
    fn a_publishs_report_is_refused_where_no_leg_notes_its_link() {
        let stated = PublishOptions::put().with_link_report(&Nothing);
        let retried = stated.clone().with_admission_retry(
            wz_session_core::admission_retry::AdmissionRetry::new(2, 5_000)
                .expect("a further pass"),
        );
        assert_eq!(
            refused_of_publish(&retried, || false, || false, || false),
            Err(StatementNotHonoured::LinkReport),
            "a retry's report is a list's alone"
        );
        #[cfg(feature = "publish-reached-targets")]
        {
            let ids = [[0xc7; wz_session_core::peer_target::MAX_PEER_ID_BYTES]];
            let listed = retried.with_target_nodes(
                wz_session_core::peer_target::TargetNodes::reached(&ids).expect("a list"),
            );
            assert_eq!(
                refused_of_publish(&listed, || false, || false, || false),
                if cfg!(wz_write_reports) {
                    Ok(())
                } else {
                    Err(StatementNotHonoured::LinkReport)
                },
                "a list is answered node by node, its retry's passes among them"
            );
            let set = stated.clone().with_target_nodes(
                wz_session_core::peer_target::TargetNodes::new(&ids).expect("a set"),
            );
            assert_eq!(
                refused_of_publish(&set, || false, || false, || false),
                Err(StatementNotHonoured::LinkReport),
                "a set's passes note no face"
            );
        }
        let atomic = stated.with_atomic_tx();
        assert_eq!(
            refused_of_publish(&atomic, || false, || false, || false),
            Err(StatementNotHonoured::LinkReport),
            "the all-or-none form's passes note no face"
        );
    }
}
