// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The registry of a session whose tables take their memory at their first row
//! (`tables-on-use`): made by value at the open, each table counted from the limits the open
//! resolved and holding no row, every key counted against the session's key budget. It keeps no
//! table of sets: each face's set is built where the face's record lies as the face is made,
//! counted as the plan counts a face's (`sets::SetSource`), so a face's coming takes nothing but
//! its tables' first rows, and its going gives them back.

use wz_session_core::limits::SessionLimits;
use wz_session_core::on_use::BudgetKeys;
use wz_session_core::session_tables::TableRows;

#[cfg(any(
    feature = "remote-declaration-watch",
    feature = "declarations-synced-event"
))]
use super::DeclWatches;
#[cfg(feature = "query")]
use super::Legs;
use super::{App, AppHold, Registry};
use crate::arena::{ArenaRefused, FacePeers, GetTables};
use crate::engine::RoundDelivery;

impl AppHold {
    /// The application's half of a session that holds nothing and has been told nothing, made by
    /// value: its tables of the rows `tables` counts, each holding no row until its first and held
    /// to `limits`, every key counted against `keys`, the session's key budget. Refused when
    /// `limits` admit more declaration watchers than the build.
    pub(in crate::engine) fn counted(
        keys: BudgetKeys,
        tables: TableRows,
        limits: &SessionLimits,
    ) -> Result<Self, ArenaRefused> {
        App::counted(keys, tables, limits)
            .map(Self::new)
            .map_err(ArenaRefused::Lend)
    }
}

impl Registry {
    /// A session's registry that holds nothing and has been told nothing, made by value: what
    /// builds each face's set of `peers`' rows of its peer's tables as the face is made, and the
    /// legs of the session's gets, `gets` counting them where it asks them, every table holding no
    /// row until its first and held to `limits`, every key counted against `keys`, the session's
    /// key budget. What the application's subscribers match goes to `delivery`. Refused when
    /// `limits` admit more declaration watches than the build.
    pub(in crate::engine) fn counted(
        limits: &SessionLimits,
        keys: BudgetKeys,
        gets: GetTables,
        peers: FacePeers,
        delivery: RoundDelivery,
    ) -> Result<Self, ArenaRefused> {
        let sets = super::sets::SetSource::counted(keys, &peers, *limits);
        #[cfg(not(feature = "query"))]
        let _ = gets;
        // The watches' events wait in the session's round where the build keeps one; a read that
        // hands each record out as it reads it hands them out itself.
        #[cfg(all(
            any(
                feature = "remote-declaration-watch",
                feature = "declarations-synced-event"
            ),
            wz_round
        ))]
        let decl_watches =
            DeclWatches::under(limits, &delivery.round).map_err(ArenaRefused::Lend)?;
        #[cfg(all(
            any(
                feature = "remote-declaration-watch",
                feature = "declarations-synced-event"
            ),
            not(wz_round)
        ))]
        let decl_watches = DeclWatches::under(limits).map_err(ArenaRefused::Lend)?;
        Ok(Self {
            delivery,
            sets,
            #[cfg(all(feature = "liveliness", any(feature = "listen", feature = "group")))]
            owed: super::owed::Owed::counted(&peers, limits),
            #[cfg(feature = "query")]
            legs: Legs::counted(gets.legs()),
            #[cfg(feature = "local-queryable")]
            local_replies: wz_session_core::reply::ReplyReceive::default(),
            #[cfg(any(
                feature = "remote-declaration-watch",
                feature = "declarations-synced-event"
            ))]
            decl_watches,
            faces_written: 0,
            #[cfg(all(
                feature = "liveliness",
                not(wz_round),
                feature = "threads",
                any(feature = "listen", feature = "group")
            ))]
            retractions_moved: 0,
            #[cfg(all(test, feature = "std"))]
            face_lookups: 0,
            #[cfg(test)]
            peer_looks: core::cell::Cell::new(0),
            #[cfg(all(test, feature = "std"))]
            pushes: (0, 0, 0),
            #[cfg(all(test, feature = "std", feature = "query"))]
            replies_alone: 0,
            #[cfg(all(test, feature = "std", feature = "queryable"))]
            drains_within_frames: 0,
            #[cfg(all(test, feature = "std", feature = "query"))]
            settles: 0,
        })
    }
}

#[cfg(all(test, feature = "std"))]
mod tests {
    use super::super::test_faces::TestFaces;
    #[cfg(any(feature = "listen", feature = "group"))]
    use super::super::FaceRow;
    use super::super::DIAL_FACE;
    use super::*;
    use crate::arena::{ArenaPlan, PlanShape};
    use wz_session_core::on_use::KeyBudget;
    #[cfg(any(feature = "listen", feature = "group"))]
    use wz_session_core::peer_tables::PeerRows;
    use wz_session_core::policy::SessionPolicy;
    use wz_session_core::reply_stage::FinalStaging;
    #[cfg(any(feature = "listen", feature = "group"))]
    use wz_session_core::slot_observer::RequesterRows;

    /// Where a registry no session holds hands what its tables match.
    fn delivery() -> RoundDelivery {
        RoundDelivery {
            #[cfg(wz_round)]
            round: crate::round::leaked(4),
            #[cfg(feature = "queryable")]
            plane: wz_session_core::placed::PlacedRef::of_static(alloc::boxed::Box::leak(
                crate::engine::query::leaked_plane(1),
            )),
        }
    }

    /// A registry of the on-use form, counted at the open, holds the application's tables at the
    /// rows the plan of the build's client counts and its dial face's one set, counted from the
    /// plan's rows of a face; no table of the application's has taken a row, and no key is counted
    /// against the budget.
    /// Turned red by an application's table made of the build's bound rather than counted
    /// (`SlotMap::new` in place of `SlotMap::counted`), by a table that takes its rows when it is
    /// made, by a registry with no set, or, in a build without `queryable`, by a set whose peer's
    /// tables are not counted (`count_rows` not called: its Finals keep the build's bound and have
    /// room).
    #[test]
    fn an_on_use_registry_holds_the_plans_rows_and_has_taken_none() {
        let limits = SessionLimits::BUILD;
        let shape = PlanShape::dial_only(0, 1024, &SessionPolicy::defaults());
        let plan = ArenaPlan::planned(shape, &limits).expect("the build's client");
        let budget = KeyBudget::new(limits.key_arena_bytes(), limits.max_keyexpr_bytes_held());
        // SAFETY: the budget outlives the registry, which is dropped first, and every key of it.
        let keys = unsafe { budget.keys() };
        let rows = plan.tables();
        let app = AppHold::counted(keys, rows, &limits).expect("the build's limits admit its own");
        let mut registry = Registry::counted(&limits, keys, plan.gets(), plan.peers(), delivery())
            .expect("the build's limits admit the build's watches");
        let tables = &app.tables;
        assert_eq!(tables.keyexprs().capacity(), rows.keyexprs);
        // The one table of entities holds the liveliness subscribers', the tokens' and the
        // queryables' rows too.
        let liveliness = if cfg!(feature = "liveliness") {
            rows.liveliness_subscribers + rows.tokens
        } else {
            0
        };
        let queryables = if cfg!(feature = "queryable") {
            rows.queryables
        } else {
            0
        };
        assert_eq!(
            tables.subscribers().capacity(),
            rows.subscribers + liveliness + queryables
        );
        assert!(
            !tables.keyexprs().holds_rows() && !tables.subscribers().holds_rows(),
            "no table of the application's took a row"
        );
        assert_eq!(registry.face_places(), 1, "the dial face's place alone");
        let mut faces = TestFaces::with_dial(&mut registry);
        let set = faces.of(DIAL_FACE);
        assert_eq!(set.peer.finals.owed(), 0);
        assert_eq!(
            set.peer.finals.has_room(),
            cfg!(feature = "queryable"),
            "the Finals are counted rows only where the build answers queries"
        );
        assert_eq!(budget.counts().used, 0, "no key is counted yet");
        drop(faces);
        drop(app);
        drop(registry);
    }

    /// The application's half and the registry of a session that adds faces beside its dial
    /// role's, its faces' sets counted for `faces` faces, the first the dial face's when `dial`,
    /// every table of one row, and a row for a liveliness subscriber, which the tests of
    /// retractions declare.
    #[cfg(any(feature = "listen", feature = "group"))]
    fn many(
        limits: &SessionLimits,
        keys: BudgetKeys,
        faces: usize,
        dial: bool,
    ) -> (AppHold, Registry) {
        let gets = GetTables {
            rows: RequesterRows {
                queries: 1,
                liveliness_gets: 0,
            },
            tables: faces + usize::from(cfg!(feature = "local-queryable")),
        };
        let peers = FacePeers {
            rows: PeerRows {
                pending_declares: 1,
                replies: 1,
                reply_bytes: 64,
                finals: 1,
            },
            tables: faces,
            pools: wz_session_core::peer_tables::PeerPoolRows::default(),
            dial,
        };
        let app = AppHold::counted(
            keys,
            TableRows {
                liveliness_subscribers: 1,
                ..Default::default()
            },
            limits,
        )
        .expect("the limits admit the build's watchers");
        let registry = Registry::counted(limits, keys, gets, peers, delivery())
            .expect("the limits admit the build's watches");
        (app, registry)
    }

    /// Whether a subscriber the peer declares on `key` is held in `set`, a face's set, once its
    /// declaration is dispatched against the application's half `app`.
    #[cfg(any(feature = "listen", feature = "group"))]
    fn declares_on(app: &mut App, set: &mut FaceRow, key: &str) -> bool {
        use wz_session_core::declare_build::build_declare_subscriber;
        let peer = &mut set.peer;
        let declare = build_declare_subscriber(1, 0, Some(key)).expect("a declaration");
        app.remote_subscribers.dispatch_declare(
            &mut peer.remote_subscribers,
            &declare.body,
            peer.subscribers.mapping_spaces(),
        );
        peer.remote_subscribers.has_matching(key)
    }

    /// A face added to an on-use session takes the first free place, its set built where its
    /// record lies and counted as the dial face's is, its peer's keys counted against the
    /// session's budget; a face that goes gives every key back with its record, and the next face
    /// at its place is built a set of its own. Turned red by a set built of rows that are not
    /// counted (`SetSource::build` with no `count_rows`, whose peer then holds no key), or by a
    /// record that keeps its keys after it went.
    #[cfg(any(feature = "listen", feature = "group"))]
    #[test]
    fn an_on_use_face_is_built_its_set_where_it_lies_and_gives_it_back_as_it_goes() {
        use wz_session_core::key_arena::block_bytes;

        let limits = SessionLimits::defaults();
        let budget = KeyBudget::new(4096, limits.max_keyexpr_bytes_held());
        // SAFETY: the budget outlives the registry, which is dropped first, and every key of it.
        let keys = unsafe { budget.keys() };
        let (mut app, mut registry) = many(&limits, keys, 3, true);
        assert_eq!(registry.face_places(), 3);
        let mut faces = TestFaces::with_dial(&mut registry);
        let face = faces.add(&mut registry, 5).expect("a place is free");
        assert_eq!(face.at(), 1);
        let key = "demo/declared/k";
        assert!(
            declares_on(&mut app, faces.of(5), key),
            "the set built for it holds what its peer declares"
        );
        assert_eq!(
            budget.counts().used,
            block_bytes(key.len()).expect("a short key"),
            "its peer's key counted against the session's budget"
        );
        faces.remove(&mut registry, face);
        assert_eq!(budget.counts().used, 0, "its key went with its record");
        let next = faces
            .add(&mut registry, 6)
            .expect("the place is free again");
        assert_eq!(next.at(), 1);
        assert!(
            !faces.of(6).peer.remote_subscribers.has_matching(key),
            "the next face's set holds nothing of the last's"
        );
        assert!(declares_on(&mut app, faces.of(6), key));
        faces.add(&mut registry, 7).expect("the last place");
        assert!(faces.add(&mut registry, 8).is_none(), "past every place");
        drop(faces);
        drop(app);
        drop(registry);
    }

    /// A group's face on an on-use session holds every member's aliases: its alias table, which
    /// holds none yet, is counted to `GROUP_FACE_ALIASES` (`FaceRow::hold_aliases_for`), and the
    /// face that takes its place after it is counted as one peer's, its set built anew. Turned red
    /// by a `limit_aliases_to` that recounts nothing on use, whose table then keeps a peer's
    /// `MAX_PEER_KEYEXPR_ALIASES` rows.
    #[cfg(feature = "multicast-declarations")]
    #[test]
    fn an_on_use_groups_face_counts_its_aliases_to_every_members() {
        use crate::arena::GROUP_FACE_ALIASES;
        use wz_session_core::limit_binding::Quota;
        use wz_session_core::limits::MaxPeerKeyexprAliasesHeld;

        let limits = SessionLimits::defaults();
        let budget = KeyBudget::new(4096, limits.max_keyexpr_bytes_held());
        // SAFETY: the budget outlives the registry, which is dropped first, and every key of it.
        let keys = unsafe { budget.keys() };
        let (app, mut registry) = many(&limits, keys, 2, true);
        let mut faces = TestFaces::with_dial(&mut registry);
        let face = faces.add(&mut registry, 5).expect("a place is free");
        let peer_rows = faces.of(5).peer.subscribers.alias_rows();
        faces.of(5).hold_aliases_for(GROUP_FACE_ALIASES);
        let held = faces.of(5).peer.subscribers.alias_rows();
        if MaxPeerKeyexprAliasesHeld::select(Quota::at_most(GROUP_FACE_ALIASES)).is_err() {
            // A domain that states no such quota leaves the face at a peer's rows.
            assert_eq!(held, peer_rows);
            return;
        }
        assert!(
            held >= GROUP_FACE_ALIASES,
            "the group's face has a row for every member's aliases"
        );
        faces.remove(&mut registry, face);
        faces
            .add(&mut registry, 6)
            .expect("the place is free again");
        assert_eq!(
            faces.of(6).peer.subscribers.alias_rows(),
            peer_rows,
            "the place's next face is counted as a peer's"
        );
        drop(faces);
        drop(app);
        drop(registry);
    }

    /// An on-use session that dials nothing builds its dial face a set of no rows, and the first
    /// face that comes a counted one at the next place. Turned red by a dial face's set counted
    /// rows in a session that dials nothing, or by a place count that leaves the face that comes
    /// no place.
    #[cfg(any(feature = "listen", feature = "group"))]
    #[test]
    fn an_on_use_session_that_dials_nothing_builds_a_rowless_set_for_its_dial_face() {
        let limits = SessionLimits::defaults();
        let budget = KeyBudget::new(4096, limits.max_keyexpr_bytes_held());
        // SAFETY: the budget outlives the registry, which is dropped first, and every key of it.
        let keys = unsafe { budget.keys() };
        let (mut app, mut registry) = many(&limits, keys, 1, false);
        assert_eq!(
            registry.face_places(),
            2,
            "the dial face's place and the face to come"
        );
        let mut faces = TestFaces::with_dial(&mut registry);
        assert!(
            !faces.of(DIAL_FACE).peer.finals.has_room(),
            "the dial face's set has no rows"
        );
        let face = faces
            .add(&mut registry, 5)
            .expect("the place kept for the face that comes");
        assert_eq!(face.at(), 1);
        assert!(
            declares_on(&mut app, faces.of(5), "demo/declared/one"),
            "the face that comes takes a counted set"
        );
        drop(faces);
        drop(app);
        drop(registry);
    }

    /// The tokens of the faces that went are owed as rows of one relation, their keys still
    /// counted, and retracted in the order the faces went, each face's in ascending id; while they
    /// hold the rows a new face would need, the face is refused as one past the session's faces is,
    /// and admitted again once they are retracted. With nothing owed two faces are admitted (the
    /// CONTROL). Turned red by an admission that counts no face held (`Registry::admits_face`), by
    /// tokens dropped as their face goes rather than owed, or by a retraction in another order.
    #[cfg(all(feature = "liveliness", any(feature = "listen", feature = "group")))]
    #[test]
    fn an_on_use_registry_owes_the_tokens_of_faces_that_went_and_admits_faces_while_they_fit() {
        use super::super::FaceSets;
        use std::sync::{Arc, Mutex};
        use wz_capi_port::{LivelinessSink, WireKey};
        use wz_session_core::declare::liveliness_sample::{LivelinessSample, LivelinessSampleKind};
        use wz_session_core::declare_build::build_declare_token;
        use wz_session_core::limit_binding::Quota;
        use wz_session_core::session_tables::KeyForm;

        let mut limits = SessionLimits::defaults();
        if limits.select_max_remote_decls(Quota::at_most(2)).is_err() {
            // A build whose limits keep the build's value alone states no quota of a face.
            return;
        }
        let budget = KeyBudget::new(4096, limits.max_keyexpr_bytes_held());
        // SAFETY: the budget outlives the registry, which is dropped first, and every key of it.
        let keys = unsafe { budget.keys() };
        let (mut app, mut registry) = many(&limits, keys, 3, true);
        let mut faces = TestFaces::with_dial(&mut registry);
        let heard: Arc<Mutex<Vec<(String, u64)>>> = Arc::default();
        let into = Arc::clone(&heard);
        app.tables
            .declare_liveliness_subscriber(
                "demo/**",
                false,
                KeyForm::default(),
                crate::engine::LivelinessRow::new(
                    WireKey::literal().into_anchor(),
                    LivelinessSink::shared(move |sample: LivelinessSample<'_>| {
                        if sample.kind == LivelinessSampleKind::Delete {
                            into.lock()
                                .unwrap()
                                .push((sample.keyexpr.to_owned(), sample.token_id));
                        }
                    }),
                ),
            )
            .map_err(|refused| refused.why)
            .expect("the subscriber is declared");
        let subscribed = budget.counts().used;
        for id in [5, 6] {
            assert!(
                registry.admits_face(&faces),
                "CONTROL: nothing is owed, so the face is admitted"
            );
            faces.add(&mut registry, id).expect("a free place");
        }
        for (id, tokens) in [(5, [3_u64, 1]), (6, [4, 2])] {
            let delivery = &mut registry.delivery;
            let peer = &mut faces.of(id).peer;
            for token in tokens {
                let key = std::format!("demo/{id}/{token}");
                let declare = build_declare_token(token, 0, Some(&key)).expect("a declaration");
                let (_, subscribers) = app.tables.liveliness_mut();
                peer.tokens.dispatch_declare_historical(
                    subscribers,
                    delivery,
                    &declare.body,
                    peer.subscribers.mapping_spaces(),
                    false,
                );
            }
            assert_eq!(peer.tokens.count(), 2, "face {id} holds its peer's tokens");
        }
        // The appearances are handed out, so the round has room for the retractions.
        #[cfg(wz_round)]
        {
            // SAFETY: this thread is the round's one writer.
            unsafe { registry.delivery.round.seal() };
            assert!(registry.delivery.round.deliver(), "the appearances");
        }
        let held_keys = budget.counts().used;
        for id in [5, 6] {
            registry.lose_tokens(&mut faces, id);
            let face = faces.held(id);
            faces.remove(&mut registry, face);
        }
        assert_eq!(
            registry.owed.len(),
            4,
            "each token owed as a row of its own"
        );
        assert_eq!(
            budget.counts().used,
            held_keys,
            "the keys of the tokens owed stay counted"
        );
        assert!(
            !registry.admits_face(&faces),
            "the tokens owed hold the rows a new face would need"
        );
        #[cfg(wz_round)]
        {
            assert!(
                super::super::Dispatch::of(&mut app, &mut registry, &mut faces)
                    .retract_owed(&mut || true),
                "every token retracted"
            );
            // SAFETY: this thread is the round's one writer.
            unsafe { registry.delivery.round.seal() };
            assert!(registry.delivery.round.deliver(), "the retractions");
        }
        // The read hands each token it takes to the subscribers itself; here the test is that
        // read, and the subscriber's sink is told nothing.
        #[cfg(not(wz_round))]
        {
            let mut news = wz_session_core::declare::liveliness_subscriber::TokenNews::default();
            while registry.take_lost_token(&mut faces, &mut news) {
                let sample = news.sample();
                assert!(
                    sample.kind == LivelinessSampleKind::Delete,
                    "a lost token is retracted"
                );
                heard
                    .lock()
                    .unwrap()
                    .push((sample.keyexpr.to_owned(), sample.token_id));
            }
            assert!(!registry.retracting(&faces), "every token retracted");
        }
        assert_eq!(
            *heard.lock().unwrap(),
            [
                ("demo/5/1".to_owned(), 1),
                ("demo/5/3".to_owned(), 3),
                ("demo/6/2".to_owned(), 2),
                ("demo/6/4".to_owned(), 4),
            ],
            "in the order the faces went, each face's in ascending id"
        );
        assert!(registry.owed.is_empty(), "nothing is owed any more");
        assert_eq!(
            budget.counts().used,
            subscribed,
            "every owed key's bytes back with its row"
        );
        assert!(
            registry.admits_face(&faces),
            "with nothing owed, a face is admitted again"
        );
        drop(faces);
        drop(app);
        drop(registry);
    }
}
