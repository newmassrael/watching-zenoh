// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The parts of the state of a session whose tables take their memory at their first row
//! (`tables-on-use`): the application's half counted where the image the open took zero holds it,
//! and what builds the faces' sets made by value, each table counted from the limits the open
//! resolved and holding no row, every key counted against the session's key budget. It keeps no
//! table of sets: each face's set is built where the face's record lies as the face is made,
//! counted as the plan counts a face's (`sets::SetSource`), so a face's coming takes nothing but
//! its tables' first rows, and its going gives them back.

use core::ptr::{addr_of_mut, NonNull};
use wz_capi_port::EngineCallbacks;

use wz_session_core::limits::SessionLimits;
use wz_session_core::on_use::BudgetKeys;
use wz_session_core::session_tables::TableRows;

use super::{App, AppHold, FacePlaceStore, FaceTable};
use crate::arena::{ArenaRefused, FacePeers};

impl<Abi: EngineCallbacks> AppHold<Abi> {
    /// The application's half of a session that holds nothing and has been told nothing, counted
    /// at `at`, where the image the open took zero holds it: its tables of the rows `tables`
    /// counts, each holding no row until its first and held to `limits`, every key counted against
    /// `keys`, the session's key budget ([`App::count_at`]). Refused, nothing written, when
    /// `limits` admit more declaration watchers than the build.
    ///
    /// # Safety
    /// `at` is valid for writes of a hold and aligned for it, its bytes are all zero, and nothing
    /// else reaches it. On `Ok` it holds a whole hold.
    pub(in crate::engine) unsafe fn count_at(
        at: NonNull<Self>,
        keys: BudgetKeys,
        tables: TableRows,
        limits: &SessionLimits,
    ) -> Result<(), ArenaRefused> {
        // SAFETY: the caller's; the hold's one field is a `ManuallyDrop<App>`, an `App`'s bytes
        // (`repr(transparent)`), inside the hold and so not null.
        unsafe {
            App::<Abi>::count_at(
                NonNull::new_unchecked(addr_of_mut!((*at.as_ptr()).app)).cast(),
                keys,
                tables,
                limits,
            )
        }
        .map_err(ArenaRefused::Lend)
    }

    /// The hold [`Self::count_at`] counts, made by value.
    #[cfg(all(test, feature = "std"))]
    fn counted(
        keys: BudgetKeys,
        tables: TableRows,
        limits: &SessionLimits,
    ) -> Result<Self, ArenaRefused> {
        let mut hold = core::mem::MaybeUninit::<Self>::zeroed();
        // SAFETY: the place is this frame's alone, valid for writes of a hold, aligned for it and
        // of all zero bytes; `count_at` wrote a whole hold there when it answers `Ok`.
        unsafe {
            Self::count_at(NonNull::from(&mut hold).cast(), keys, tables, limits)?;
            Ok(hold.assume_init())
        }
    }
}

impl super::Sets {
    /// What builds each face's set of `peers`' rows of its peer's tables as the face is made, made
    /// by value: every table holding no row until its first and held to `limits`, every key
    /// counted against `keys`, the session's key budget.
    pub(in crate::engine) fn counted(
        keys: BudgetKeys,
        peers: &FacePeers,
        limits: &SessionLimits,
    ) -> Self {
        Self::of(super::sets::SetSource::counted(keys, peers, *limits))
    }

    /// Write at `at` the session's table of its faces, none held, of `places` places, each an
    /// allocation of its own made as a face first takes it, these sets building each face's set as
    /// the face takes a place, the groups' members in `members` rows taken at the first member
    /// (`group`): written where it lies, never in a frame.
    ///
    /// # Safety
    /// `at` is aligned and valid for writes of a table, which nothing else reaches during the call;
    /// what it held is overwritten without a drop.
    pub(in crate::engine) unsafe fn write_face_table<Rec>(
        self,
        at: NonNull<FaceTable<Rec>>,
        places: usize,
        #[cfg(feature = "group")] members: usize,
    ) {
        let store = FacePlaceStore::<Rec>::counted(places);
        #[cfg(feature = "group")]
        let members = super::FacePeerRows::counted(members);
        #[cfg(not(feature = "group"))]
        let members = wz_session_core::face_table::NoPeers;
        // SAFETY: the caller's contract.
        unsafe { FaceTable::write_in(at, store, self, members) };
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
        // SAFETY: the budget outlives the session's parts, which are dropped first, and every
        // key of them.
        let keys = unsafe { budget.keys() };
        let rows = plan.tables();
        let app = AppHold::<wz_capi_port::PortCallbacks>::counted(keys, rows, &limits)
            .expect("the build's limits admit its own");
        let mut sets = super::super::Sets::counted(keys, &plan.peers(), &limits);
        let tables = &app.tables;
        assert_eq!(tables.keyexprs_table().capacity(), rows.keyexprs);
        // The one table of entities holds the liveliness subscribers', the tokens', the
        // queryables' and the matching listeners' rows too.
        let liveliness = if cfg!(feature = "liveliness") {
            rows.liveliness_subscribers + rows.tokens
        } else {
            0
        };
        let queryables = if cfg!(feature = "queryable") {
            rows.queryable_rows()
        } else {
            0
        };
        assert_eq!(
            tables.subscribers_table().capacity(),
            rows.subscribers + liveliness + queryables + rows.matching_listeners
        );
        assert!(
            !tables.keyexprs_table().holds_rows() && !tables.subscribers_table().holds_rows(),
            "no table of the application's took a row"
        );
        assert_eq!(sets.face_places(), 1, "the dial face's place alone");
        let mut faces = TestFaces::with_dial(&mut sets);
        let set = faces.of(DIAL_FACE);
        assert_eq!(set.peer.finals.len(), 0);
        assert!(
            !set.peer.finals.has_room(),
            "a face's tables count no row of Finals: the plane's rows hold them"
        );
        assert_eq!(budget.counts().used, 0, "no key is counted yet");
        drop(faces);
        drop(app);
    }

    /// The on-use table of faces written where it lies holds a place for each set the plan counts,
    /// none of them held. Turned red by a table written over a store of another count, or by one
    /// whose kinds are not written where it lies (a place read as held).
    #[test]
    fn an_on_use_face_table_written_where_it_lies_holds_the_plans_places() {
        use core::mem::MaybeUninit;

        let limits = SessionLimits::BUILD;
        let shape = PlanShape::dial_only(0, 1024, &SessionPolicy::defaults());
        let plan = ArenaPlan::planned(shape, &limits).expect("the build's client");
        let budget = KeyBudget::new(limits.key_arena_bytes(), limits.max_keyexpr_bytes_held());
        // SAFETY: the budget outlives the table, which is dropped first, and every key of it.
        let keys = unsafe { budget.keys() };
        let sets = super::super::Sets::counted(keys, &plan.peers(), &limits);
        let mut table = MaybeUninit::<FaceTable<()>>::uninit();
        // SAFETY: the place is this frame's alone, a whole table's and aligned for one; written
        // whole, it is read out once.
        let table = unsafe {
            sets.write_face_table(
                NonNull::from(&mut table).cast::<FaceTable<()>>(),
                plan.peers().sets(),
                #[cfg(feature = "group")]
                plan.face_peer_rows(),
            );
            table.assume_init()
        };
        assert_eq!(table.places(), plan.peers().sets());
        assert_eq!(table.taken().count(), 0, "no place is held");
        drop(table);
    }

    /// The application's half, what the faces' departures count and what builds each face's set of a
    /// session that adds faces beside its dial role's, its faces' sets counted for
    /// `faces` faces, the first the dial face's when `dial`, every table of one row, and a row for
    /// a liveliness subscriber, which the tests of retractions declare.
    #[cfg(any(feature = "listen", feature = "group"))]
    fn many(
        limits: &SessionLimits,
        keys: BudgetKeys,
        faces: usize,
        dial: bool,
    ) -> (
        AppHold<wz_capi_port::PortCallbacks>,
        super::super::Departed,
        super::super::Sets,
    ) {
        let peers = FacePeers {
            rows: PeerRows { finals: 1 },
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
        let departed = super::super::Departed::new();
        let sets = super::super::Sets::counted(keys, &peers, limits);
        (app, departed, sets)
    }

    /// Whether a subscriber the peer declares on `key` is held in `set`, a face's set, once its
    /// declaration is dispatched against the application's half `app`.
    #[cfg(any(feature = "listen", feature = "group"))]
    fn declares_on(
        app: &mut App<wz_capi_port::PortCallbacks>,
        set: &mut FaceRow,
        key: &str,
    ) -> bool {
        use wz_session_core::declare_build::build_declare_subscriber;
        let peer = &mut set.peer;
        let declare = build_declare_subscriber(
            wz_session_core::policy::DeclareQosExt::Stamped,
            1,
            0,
            Some(key),
        )
        .expect("a declaration");
        let views = peer.views_mut();
        app.remote_subscribers.dispatch_declare(
            views.remote.into_subscribers(),
            &declare.body,
            views.subscribers.shared().mapping_spaces(),
        );
        peer.remote_subscribers().has_matching(key)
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
        // SAFETY: the budget outlives the session's parts, which are dropped first, and every
        // key of them.
        let keys = unsafe { budget.keys() };
        let (mut app, mut departed, mut sets) = many(&limits, keys, 3, true);
        assert_eq!(sets.face_places(), 3);
        let mut faces = TestFaces::with_dial(&mut sets);
        let face = faces.add(&mut sets, 5).expect("a place is free");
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
        faces.remove(&mut departed, face);
        assert_eq!(budget.counts().used, 0, "its key went with its record");
        let next = faces.add(&mut sets, 6).expect("the place is free again");
        assert_eq!(next.at(), 1);
        assert!(
            !faces.of(6).peer.remote_subscribers().has_matching(key),
            "the next face's set holds nothing of the last's"
        );
        assert!(declares_on(&mut app, faces.of(6), key));
        faces.add(&mut sets, 7).expect("the last place");
        assert!(faces.add(&mut sets, 8).is_none(), "past every place");
        drop(faces);
        drop(app);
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
        // SAFETY: the budget outlives the session's parts, which are dropped first, and every
        // key of them.
        let keys = unsafe { budget.keys() };
        let (app, mut departed, mut sets) = many(&limits, keys, 2, true);
        let mut faces = TestFaces::with_dial(&mut sets);
        let face = faces.add(&mut sets, 5).expect("a place is free");
        let peer_rows = faces.of(5).peer.subscribers().alias_rows();
        faces.of(5).hold_aliases_for(GROUP_FACE_ALIASES);
        let held = faces.of(5).peer.subscribers().alias_rows();
        if MaxPeerKeyexprAliasesHeld::select(Quota::at_most(GROUP_FACE_ALIASES)).is_err() {
            // A domain that states no such quota leaves the face at a peer's rows.
            assert_eq!(held, peer_rows);
            return;
        }
        assert!(
            held >= GROUP_FACE_ALIASES,
            "the group's face has a row for every member's aliases"
        );
        faces.remove(&mut departed, face);
        faces.add(&mut sets, 6).expect("the place is free again");
        assert_eq!(
            faces.of(6).peer.subscribers().alias_rows(),
            peer_rows,
            "the place's next face is counted as a peer's"
        );
        drop(faces);
        drop(app);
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
        // SAFETY: the budget outlives the session's parts, which are dropped first, and every
        // key of them.
        let keys = unsafe { budget.keys() };
        let (mut app, _departed, mut sets) = many(&limits, keys, 1, false);
        assert_eq!(
            sets.face_places(),
            2,
            "the dial face's place and the face to come"
        );
        let mut faces = TestFaces::with_dial(&mut sets);
        assert!(
            !faces.of(DIAL_FACE).peer.finals.has_room(),
            "the dial face's set has no rows"
        );
        let face = faces
            .add(&mut sets, 5)
            .expect("the place kept for the face that comes");
        assert_eq!(face.at(), 1);
        assert!(
            declares_on(&mut app, faces.of(5), "demo/declared/one"),
            "the face that comes takes a counted set"
        );
        drop(faces);
        drop(app);
    }

    /// A face that went before its lost link's tokens were retracted keeps its place, with its set
    /// and the tokens' keys still counted, and no face takes the place meanwhile: the face table's
    /// admission counts it as it counts a held face's. The tokens are retracted from the places in
    /// their order, each face's in ascending id, and the place goes once it is owed nothing, a face
    /// admitted there again. With nothing owed two faces are admitted (the CONTROL). Turned red by
    /// a set given back as its face goes rather than kept with its place, by a place let go of or
    /// taken while its tokens are owed, or by a retraction in another order.
    #[cfg(all(feature = "std", feature = "liveliness", feature = "listen"))]
    #[test]
    fn an_on_use_face_that_went_keeps_its_place_until_its_tokens_are_retracted() {
        use super::super::test_faces::{add_in, depart_in, let_go_if_spent_in, row_in};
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
        // SAFETY: the budget outlives the session's parts, which are dropped first, and every
        // key of them.
        let keys = unsafe { budget.keys() };
        let (app, departed, sets) = many(&limits, keys, 3, true);
        // The session's gets' part, by value as the open writes it: a get's legs are its row's.
        let gets = Default::default();
        let mut state = super::super::test_faces::state_of(
            app,
            departed,
            super::super::test_faces::faces_of(sets),
            keys,
            gets,
        );
        super::super::test_faces::put_in(&mut state, 0, DIAL_FACE);
        let heard: Arc<Mutex<Vec<(String, u64)>>> = Arc::default();
        let into = Arc::clone(&heard);
        state
            .app
            .tables
            .declare_liveliness_subscriber(
                "demo/**",
                false,
                KeyForm::default(),
                crate::engine::LivelinessRow::<wz_capi_port::PortCallbacks>::new(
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
                add_in(&mut state, id).is_some(),
                "CONTROL: nothing is owed, so face {id} is admitted"
            );
        }
        for (id, tokens) in [(5, [3_u64, 1]), (6, [4, 2])] {
            let peer = &mut row_in(&mut state.faces, id).peer;
            for token in tokens {
                let key = std::format!("demo/{id}/{token}");
                let declare = build_declare_token(
                    wz_session_core::policy::DeclareQosExt::Stamped,
                    token,
                    0,
                    Some(&key),
                )
                .expect("a declaration");
                let (_, mut subscribers) = state.app.tables.liveliness_mut();
                let wz_session_core::peer_tables::PeerTablesMut {
                    subscribers: aliases,
                    remote,
                    ..
                } = peer.views_mut();
                let mut tokens = remote.into_tokens();
                tokens.dispatch_declare_historical(
                    &mut subscribers,
                    &mut state.delivery,
                    &declare.body,
                    aliases.into_shared().mapping_spaces(),
                    false,
                );
            }
            assert_eq!(
                peer.tokens().count(),
                2,
                "face {id} holds its peer's tokens"
            );
        }
        let held_keys = budget.counts().used;
        let mut places = std::vec::Vec::new();
        for id in [5, 6] {
            state.departed.lose_tokens(&mut state.faces, id);
            let face = state.faces.held(id);
            places.push(face.at());
            depart_in(&mut state, face);
        }
        assert_eq!(
            budget.counts().used,
            held_keys,
            "the keys of the tokens owed stay counted, with the faces' sets"
        );
        assert!(
            add_in(&mut state, 7).is_none(),
            "the places kept for the tokens owed are taken by no face"
        );
        assert!(
            !let_go_if_spent_in(&mut state, places[0]),
            "a place is not let go of while its tokens are owed"
        );
        // The read hands each token it takes to the subscribers itself; here the test is that
        // read, and the subscriber's sink is told nothing.
        {
            let mut news = wz_session_core::declare::liveliness_subscriber::TokenNews::default();
            while state
                .departed
                .take_lost_token(&state.matching, &mut state.faces, &mut news)
                .is_some()
            {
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
            assert!(!state.faces.retracting(), "every token retracted");
        }
        assert_eq!(
            *heard.lock().unwrap(),
            [
                ("demo/5/1".to_owned(), 1),
                ("demo/5/3".to_owned(), 3),
                ("demo/6/2".to_owned(), 2),
                ("demo/6/4".to_owned(), 4),
            ],
            "in the order of the places, each face's in ascending id"
        );
        assert_eq!(
            budget.counts().used,
            subscribed,
            "every retracted key's bytes back"
        );
        for at in places {
            assert!(
                let_go_if_spent_in(&mut state, at),
                "the place at {at} is owed nothing and goes"
            );
        }
        assert!(
            add_in(&mut state, 7).is_some(),
            "with nothing owed, a face is admitted again"
        );
        drop(state);
    }
}
