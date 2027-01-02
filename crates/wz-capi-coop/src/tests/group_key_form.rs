// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The keys of a group named by the numbers of the list its members share (`group-key-form` =
//! `shared`): while every member has shown that it holds the list, what a member says on the group
//! carries the number of a listed key and never its text, and members of that list read it back, one
//! that joins late among them. While one has not, a member of another list or of none among them, and
//! until the session has met who stood before it, each key goes in full and every member reads it. Every member is stepped by the test's turns on the
//! simulated world's clock and entropy, so each test runs in a build with a read task and in one with
//! none. The keys and numbers are synthetic.

use std::sync::{Arc, Mutex};

use wz_capi_port::group::GroupDeclarations;
use wz_capi_port::{
    EntityRow, ListenerAsk, LivelinessSink, PeerLists, PortCallbacks, ReplyCallback, SessionApi,
    SessionDrive, SubscriberSink, WireKey,
};
use wz_session_core::declare::liveliness_sample::{LivelinessSample, LivelinessSampleKind};
use wz_session_core::locality::Locality;
use wz_session_core::multicast_join::{encode_join_saying, JoinSays, JOIN_MAX_BYTES};
use wz_session_core::policy::{
    DeclarationSyncFinalInBurst, DeclarationSyncPacing, GroupKeyForm, KeyWireForm, SessionPolicy,
};
use wz_session_core::publish_options::PublishOptions;
use wz_session_core::push_build::{build_push_aliased, build_push_literal};
use wz_session_core::query_options::QueryOptions;
use wz_session_core::reply_sink::ReplyRef;
use wz_session_core::shared_key_ids::{KeyIds, KeyIdsAtOpen, ListHolders};
use wz_session_core::sink::SampleRef;
use wz_session_core::sn::{mask_from_res, MulticastTxConduits};
use wz_session_core::wire_id::ExprId;

use super::declaration_pace::snapshots;
use super::group_stack::{member_config, Network, Turns, WorldMember, GROUP};
use super::group_wire::{hand_in, hand_in_from, params, walk_datagram};
use super::sim::each_seed;
use crate::{BuiltCallback, EngineHold, KeyWireFormRefused, OpenError, OpenKeyIds};

#[cfg(all(
    feature = "connectivity",
    feature = "filter-listeners",
    feature = "liveliness",
    feature = "push"
))]
mod keyed_ask;
#[cfg(feature = "session-counts")]
mod silent_member;

/// A key of the list, the key beside it no list names, and the key another list numbers as this one
/// numbers [`KEY`].
const KEY: &str = "lab/listed/key";
const OUTSIDE: &str = "lab/outside/key";
const ELSE: &str = "lab/else/key";

/// The number both lists give a key: [`KEY`] in the group's, [`ELSE`] in the other.
const NUMBER: ExprId = 1;

/// What a member of the group holds and says of its keys.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Holds {
    /// The group's list, which its keys are named by.
    Same,
    /// A list of its own, which its keys are named by.
    Other,
    /// None: its keys are named whole, as an upstream node names them.
    Nothing,
}

impl Holds {
    fn ids(self) -> Option<KeyIds> {
        let key = match self {
            Self::Same => KEY,
            Self::Other => ELSE,
            Self::Nothing => return None,
        };
        Some(KeyIds::new([(NUMBER, key)]).expect("a valid list"))
    }

    fn form(self) -> GroupKeyForm {
        match self {
            Self::Nothing => GroupKeyForm::Whole,
            Self::Same | Self::Other => GroupKeyForm::Shared,
        }
    }
}

/// The group and the world its members are stepped in.
struct World {
    turns: Turns,
    network: Arc<Network>,
    /// Whether each member tells what it declared, and answers an Interest, one declaration a turn.
    paced: bool,
    /// The nodes the deployment states to hold the list.
    holders: ListHolders,
}

type Member = EngineHold<WorldMember>;

/// Each key a member was handed something on, with the payload.
type Heard = Arc<Mutex<Vec<(String, Vec<u8>)>>>;

/// Each token a member was told of.
type Tokens = Arc<Mutex<Vec<(LivelinessSampleKind, String)>>>;

impl World {
    fn new(seed: u64) -> Self {
        Self {
            turns: Turns::new(seed),
            network: Arc::default(),
            paced: false,
            holders: ListHolders::NONE,
        }
    }

    /// Open member `member`, whose group is told what `declarations` says.
    fn open_telling(&self, member: u8, holds: Holds, declarations: GroupDeclarations) -> Member {
        self.try_open(member, holds.form(), holds.ids(), Vec::new(), declarations)
            .expect("the member joins")
    }

    fn open(&self, member: u8, holds: Holds) -> Member {
        self.open_telling(member, holds, GroupDeclarations::Entities)
    }

    fn try_open(
        &self,
        member: u8,
        form: GroupKeyForm,
        ids: Option<KeyIds>,
        links: Vec<(String, KeyWireForm)>,
        declarations: GroupDeclarations,
    ) -> Result<Member, OpenError> {
        let mut config = member_config(member, GROUP);
        config.groups[0].declarations = declarations;
        let mut policy = crate::engine::resolve_policy(&config);
        select(&mut policy, form);
        if self.paced {
            policy
                .select_declaration_sync_pacing(DeclarationSyncPacing::On)
                .expect("a test build keeps each value of the pacing");
            let off = DeclarationSyncFinalInBurst::Off;
            config = config.under(snapshots(DeclarationSyncPacing::On, off).1);
        }
        self.turns.open_holding_under(
            &self.network,
            member,
            config,
            policy,
            OpenKeyIds::new(KeyIdsAtOpen {
                ids,
                links,
                holders: self.holders.clone(),
            }),
        )
    }

    /// Turn until each of `members` lists every other.
    fn meet(&self, members: &[&Member]) {
        self.turns.until("each member to list the others", || {
            members
                .iter()
                .all(|member| member.group_member_zids().len() == members.len() - 1)
        });
        self.turns.for_ms(200);
    }

    /// Let the opening of each member that stands pass, through which it names every key in full
    /// (`peer_list::GroupNaming`), and forget what was said until then.
    fn opened(&self) {
        self.turns.passes(5_500);
        self.turns.for_ms(200);
        self.forget();
    }

    fn forget(&self) {
        self.network.datagrams.lock().unwrap().clear();
    }

    /// Whether `member`, the one opened as `nth`, names [`KEY`] to the group by its number now: in
    /// each datagram of a put of its, whose value is looked for as the CONTROL.
    fn by_number(&self, member: &Member, nth: u8) -> bool {
        self.forget();
        put(member, KEY, b"probed");
        self.turns.for_ms(20);
        let datagrams = self.network.datagrams.lock().unwrap();
        let said = |text: &[u8]| {
            let of_member = datagrams.iter().filter(|(by, _)| *by == nth);
            let mut datagrams = of_member.map(|(_, datagram)| datagram);
            datagrams.any(|datagram| datagram.windows(text.len()).any(|at| at == text))
        };
        assert!(said(b"probed"), "CONTROL: the put left");
        !said(KEY.as_bytes())
    }

    /// What the members said on the group with `text` in it: each such datagram, as it reads.
    fn said_with(&self, text: &str) -> Vec<String> {
        let datagrams = self.network.datagrams.lock().unwrap();
        let mut said = Vec::new();
        for (member, datagram) in datagrams.iter() {
            if text.is_empty() || datagram.windows(text.len()).any(|at| at == text.as_bytes()) {
                walk_datagram(datagram, |message| {
                    said.push(format!("{member}: {message:?}"));
                });
            }
        }
        said
    }

    /// Whether a member said `text` on the group.
    fn said(&self, text: &str) -> bool {
        !self.said_with(text).is_empty()
    }
}

fn select(policy: &mut SessionPolicy, form: GroupKeyForm) {
    policy
        .select_group_key_form(form)
        .expect("the test build's domain holds both");
}

/// Declare a subscriber of `member` on `key`, of what its peers put.
fn hear(member: &Member, key: &str) -> Heard {
    let heard = Heard::default();
    let into = Arc::clone(&heard);
    let sink = SubscriberSink::shared(move |sample: &SampleRef<'_>| {
        let of = (sample.keyexpr.to_owned(), sample.payload.to_vec());
        into.lock().unwrap().push(of);
    });
    declare(member, key, ListenerAsk::subscriber(Locality::Remote, sink));
    heard
}

/// Declare a liveliness subscriber of `member` on `key`, of the tokens that stand too.
fn hear_tokens(member: &Member, key: &str) -> Tokens {
    let heard = Tokens::default();
    let into = Arc::clone(&heard);
    let sink = LivelinessSink::shared(move |sample: LivelinessSample<'_>| {
        let of = (sample.kind, sample.keyexpr.to_owned());
        into.lock().unwrap().push(of);
    });
    let history = true;
    declare(
        member,
        key,
        ListenerAsk::liveliness_subscriber(history, sink),
    );
    heard
}

/// Declare a queryable of `member` on `key` that answers `payload` on `on`.
fn serve(member: &Member, key: &str, on: &'static str, payload: &'static [u8]) {
    let answers = crate::tests::answering(member, move |_query, out| {
        out.send(wz_session_core::query_sink::AnswerParts::keyed(on, payload))
            .expect("a reply the query accepts");
    });
    let ask = ListenerAsk::queryable(Locality::Remote, false, false, answers);
    declare(member, key, ask);
}

fn declare(
    member: &Member,
    key: &str,
    ask: ListenerAsk<BuiltCallback<PortCallbacks>>,
) -> EntityRow {
    member
        .declare_entity_on_wire(key, WireKey::literal(), None, ask)
        .expect("a session with ids left declares")
        .id
}

/// Put `payload` on `key` from `member` for its peers, named to the call as `wire`.
fn put_as(member: &Member, key: &str, wire: &WireKey, payload: &[u8]) {
    let options = PublishOptions::put().with_locality(Locality::Remote);
    member
        .publish_on_wire_all(key, wire, payload, &options)
        .expect("a put the group carries");
}

fn put(member: &Member, key: &str, payload: &[u8]) {
    put_as(member, key, &WireKey::literal(), payload);
}

/// Ask the peers of `member` on `key`: the replies it is handed.
fn ask(member: &Member, key: &str) -> Heard {
    let replies = Heard::default();
    let into = Arc::clone(&replies);
    let callback = ReplyCallback::shared(move |view: &ReplyRef<'_>| {
        let of = (view.keyexpr.to_owned(), view.payload.to_vec());
        into.lock().unwrap().push(of);
    });
    let mut options = QueryOptions::get();
    options.allowed_destination = Locality::Remote;
    // The group's members alone end the get, long before this.
    options.timeout_ms = 60_000;
    let of = wz_capi_port::GetOf::Query(options.ask());
    let wire = WireKey::literal();
    let order = wz_capi_port::GetOrder::plain(key, &wire, of);
    member
        .issue_get(&order, None, callback)
        .expect("the group is asked");
    replies
}

/// What `key` and `payload` are as a member hears them.
fn of(key: &str, payload: &[u8]) -> (String, Vec<u8>) {
    (key.to_owned(), payload.to_vec())
}

fn close(members: &[&Member]) {
    for member in members {
        SessionDrive::close(&***member);
    }
}

/// Three members that hold what `holds` says do on [`KEY`] everything a session names a key for once
/// their opening passed, the third joining once the others declared: a subscriber, a queryable, a
/// token, a put by the key and by the key expression declared for it, a get and its reply, and the
/// retraction of the token. Each is heard under the key; the answer is whether the group ever carried
/// the key's text.
fn a_group_says_its_keys(seed: u64, holds: Holds, declarations: GroupDeclarations) -> bool {
    let world = World::new(seed);
    let first = world.open_telling(1, holds, declarations);
    let second = world.open_telling(2, holds, declarations);
    world.meet(&[&first, &second]);
    world.opened();
    let seen = hear_tokens(&first, "lab/**");
    let at_second = hear(&second, KEY);
    serve(&second, KEY, KEY, b"answer");
    let token = declare(&second, KEY, ListenerAsk::token(()));

    let third = world.open_telling(3, holds, declarations);
    world.meet(&[&first, &second, &third]);
    let seen_late = hear_tokens(&third, "lab/**");
    world.turns.until("the late member to hear the token", || {
        !seen_late.lock().unwrap().is_empty()
    });
    let told_late = world.said(KEY);
    world.opened();
    let at_third = hear(&third, KEY);

    let hold = first.acquire_keyexpr(KEY).expect("a declaration");
    let by_hold = WireKey::aliased(crate::tests::held_mapping(&hold), None).at_row(hold.row());
    put(&first, KEY, b"by the key");
    put_as(&first, KEY, &by_hold, b"by the declaration");
    put(&first, OUTSIDE, b"beside");
    let replies = ask(&third, KEY);
    world
        .turns
        .until("the reply", || !replies.lock().unwrap().is_empty());
    let puts = [of(KEY, b"by the key"), of(KEY, b"by the declaration")];
    assert_eq!(*at_second.lock().unwrap(), puts, "seed {seed:#x}");
    assert_eq!(*at_third.lock().unwrap(), puts, "seed {seed:#x}");
    assert_eq!(*replies.lock().unwrap(), [of(KEY, b"answer")]);
    #[cfg(feature = "key-matching-listener")]
    assert_eq!(
        third.matching_status(
            wz_capi_port::FilterPlane::Subscribers,
            KEY,
            Locality::Remote
        ),
        Some(true),
        "the late member reads the subscriber as matched"
    );

    second.undeclare_entity(token);
    let told = [LivelinessSampleKind::Put, LivelinessSampleKind::Delete]
        .map(|kind| (kind, KEY.to_owned()));
    world.turns.until("both to hear the token gone", || {
        [&seen, &seen_late].map(|heard| heard.lock().unwrap().len() == 2) == [true; 2]
    });
    assert_eq!(*seen.lock().unwrap(), told, "seed {seed:#x}");
    assert_eq!(*seen_late.lock().unwrap(), told, "seed {seed:#x}");
    assert!(world.said(OUTSIDE), "a key outside the list goes whole");
    hold.release(&*first);
    world.turns.for_ms(50);
    close(&[&first, &second, &third]);
    told_late || world.said(KEY)
}

/// Everything a member names a key of the list for goes to the group by the key's number, whatever the
/// group is told of the session's own key expressions, and every other member, one that joined late
/// among them, hears it under the key. The CONTROL is the same group whose members hold no list, which
/// carries the text. Turned red by any one of them named whole (`GroupTx::names`,
/// `MulticastReply::encoded_by`, `LentDeclaration::answer_by`), by a group told the declaration of a
/// key expression (`GroupTx::naming`), or by a member whose numbers are read by no list
/// (`PeerList::is_read`).
#[test]
fn a_group_of_one_list_is_told_its_keys_by_their_numbers() {
    each_seed(|seed| {
        for told in [GroupDeclarations::Entities, GroupDeclarations::Mapped] {
            assert!(!a_group_says_its_keys(seed, Holds::Same, told), "{told:?}");
            assert!(a_group_says_its_keys(seed, Holds::Nothing, told), "CONTROL");
        }
    });
}

/// A key no entry names is said in full whatever the group's members hold, by the key and by the
/// key expression declared for it, and no key expression is declared to the group: a member that joins
/// between two puts, and asked for nothing yet, reads the second. The CONTROL is a group whose keys go
/// whole and that is told the session's key expressions, which declares it and names it by its number.
/// Turned red by a number of the session's own said to a group named by the list (`GroupList::name`).
#[test]
fn a_key_outside_the_list_is_said_in_full() {
    each_seed(|seed| {
        for holds in [Holds::Same, Holds::Nothing] {
            let told = GroupDeclarations::Mapped;
            let world = World::new(seed);
            let says = world.open_telling(1, holds, told);
            let hears = world.open_telling(2, holds, told);
            world.meet(&[&says, &hears]);
            world.opened();
            let hold = says.acquire_keyexpr(OUTSIDE).expect("a declaration");
            let by_hold =
                WireKey::aliased(crate::tests::held_mapping(&hold), None).at_row(hold.row());
            let puts = || {
                put_as(&says, OUTSIDE, &by_hold, b"first");
                world.turns.for_ms(20);
                world.forget();
                let late = world.open_telling(3, holds, told);
                let heard = hear(&late, "lab/**");
                world.turns.until("the member to be met", || {
                    says.group_member_zids().len() == 2
                });
                put_as(&says, OUTSIDE, &by_hold, b"second");
                world.turns.for_ms(200);
                (late, heard)
            };
            let (late, heard) = puts();
            let second: Vec<String> = (world.said_with("second").into_iter())
                .filter(|said| said.contains("second") || said.contains("Push"))
                .collect();
            assert!(!second.is_empty(), "CONTROL: the put left");
            if holds == Holds::Same {
                assert_eq!(*heard.lock().unwrap(), [of(OUTSIDE, b"second")]);
                let declared = world.said_with("");
                // But the one an ask for what stands names, which is taken back behind it.
                let of_keys = |said: &&String| said.contains("DeclKexpr") && !said.contains("**");
                let keyexprs = declared.iter().filter(of_keys);
                assert_eq!(keyexprs.count(), 0, "seed {seed:#x}");
            }
            let in_full = second.iter().all(|said| said.contains(OUTSIDE));
            assert_eq!(in_full, holds == Holds::Same, "{holds:?}: {second:?}");
            hold.release(&*says);
            close(&[&says, &hears, &late]);
        }
    });
}

/// Members of the group's list, of another and of none stand in one group: each key is said in full, by
/// both that name keys by a list, and every member hears every put, token and reply under it. Turned
/// red by a number said while a member has not shown that it holds the list
/// (`peer_list::GroupNaming::step`).
#[test]
fn a_group_of_unlike_members_hears_every_key() {
    each_seed(|seed| {
        let world = World::new(seed);
        let says = world.open(1, Holds::Same);
        let same = world.open(2, Holds::Same);
        let other = world.open(3, Holds::Other);
        let silent = world.open(4, Holds::Nothing);
        let every = [&says, &same, &other, &silent];
        let heard = every.map(|member| hear(member, "lab/**"));
        let tokens = every.map(|member| hear_tokens(member, "lab/**"));
        // Each on a key of its own, as a get keeps the last reply of a key.
        serve(&same, "lab/**", KEY, b"same");
        serve(&other, "lab/**", ELSE, b"other");
        serve(&silent, "lab/**", OUTSIDE, b"silent");
        world.meet(&every);
        world.opened();

        put(&says, KEY, b"of the list");
        put(&other, ELSE, b"of the other");
        put(&silent, KEY, b"of none");
        declare(&says, KEY, ListenerAsk::token(()));
        declare(&other, ELSE, ListenerAsk::token(()));
        let replies = ask(&says, "lab/**");
        world.turns.for_ms(500);

        let puts = [
            of(KEY, b"of the list"),
            of(ELSE, b"of the other"),
            of(KEY, b"of none"),
        ];
        let sorted = |of: &Heard| {
            let mut heard = of.lock().unwrap().clone();
            heard.sort();
            heard
        };
        for (at, own) in [Some(0), None, Some(1), Some(2)].into_iter().enumerate() {
            let others = puts.iter().enumerate().filter(|(put, _)| Some(*put) != own);
            let mut expected: Vec<_> = others.map(|(_, put)| put.clone()).collect();
            expected.sort();
            assert_eq!(sorted(&heard[at]), expected, "member {}", at + 1);
        }
        let token = |key: &str| (LivelinessSampleKind::Put, key.to_owned());
        for at in [1, 3] {
            let mut told = tokens[at].lock().unwrap().clone();
            told.sort_by(|a, b| a.1.cmp(&b.1));
            assert_eq!(told, [token(ELSE), token(KEY)], "member {}", at + 1);
        }
        assert_eq!(
            sorted(&replies),
            [of(ELSE, b"other"), of(KEY, b"same"), of(OUTSIDE, b"silent")]
        );
        close(&every);
    });
}

/// How a member names a listed key as the group about it changes: in full alone, through its own
/// opening, from the JOIN of a member of no list or of another to its leaving, and by number whenever
/// each member there is has shown that it holds the list. A member of no list is told a token that
/// stood under its key as it comes. One that says no list and names a key by the number shows it, and
/// one that then declares a key of its own shows that it does not. The CONTROL is the member that was
/// there all along. Turned red by a word raised or lowered by none of these (`RowCells::naming`),
/// and by an opening counted from the session's own JOIN interval, a hundred milliseconds here
/// (`GroupNaming::opening_ms`).
#[test]
fn a_listed_key_goes_by_number_while_every_member_holds_the_list() {
    use wz_session_core::frame_encode::{encode_frame_with_declare, encode_frame_with_push};
    use wz_session_core_test_support as fx;
    each_seed(|seed| {
        let world = World::new(seed);
        let says = world.open(1, Holds::Same);
        world.turns.for_ms(200);
        world.opened();
        assert!(!world.by_number(&says, 1), "alone");
        let same = world.open(2, Holds::Same);
        world.meet(&[&says, &same]);
        assert!(world.by_number(&says, 1), "one that says the list came");
        assert!(!world.by_number(&same, 2), "its own opening");
        world.turns.passes(4_500);
        world.turns.for_ms(200);
        assert!(!world.by_number(&same, 2), "its own opening still");
        world.opened();
        assert!(world.by_number(&same, 2));
        declare(&says, KEY, ListenerAsk::token(()));

        for (nth, holds) in [(3, Holds::Nothing), (4, Holds::Other)] {
            let comes = world.open(nth, holds);
            let heard = hear(&comes, "lab/**");
            let tokens = hear_tokens(&comes, "lab/**");
            world.meet(&[&says, &same, &comes]);
            assert_eq!(
                *tokens.lock().unwrap(),
                [(LivelinessSampleKind::Put, KEY.to_owned())],
                "{holds:?}"
            );
            for (member, nth) in [(&says, 1), (&same, 2)] {
                assert!(!world.by_number(member, nth), "{holds:?} stands");
            }
            assert_eq!(*heard.lock().unwrap(), vec![of(KEY, b"probed"); 2]);
            close(&[&comes]);
            world.turns.until("both to let it go", || {
                [&says, &same].map(|member| member.group_member_zids().len()) == [1; 2]
            });
            world.turns.for_ms(50);
            assert!(world.by_number(&says, 1), "{holds:?} left");
        }

        // One written by hand, which says no list as a node pinned to one does.
        hand_in(&world.network, 1, 9, &beacon_of(9, None));
        world.turns.for_ms(20);
        assert!(!world.by_number(&says, 1), "it has shown nothing");
        assert!(world.by_number(&same, 2), "CONTROL: it met no such member");
        let numbered = build_push_aliased(NUMBER, None, b"number").expect("a put");
        hand_in(
            &world.network,
            1,
            9,
            &encode_frame_with_push(0, numbered, true),
        );
        world.turns.for_ms(20);
        assert!(world.by_number(&says, 1), "it named a key by the number");
        let own = fx::declare_envelope_decl_token(fx::decl_token(1, 0, Some(KEY)));
        let own = encode_frame_with_declare(1, fx::stamped(own), true);
        hand_in(&world.network, 1, 9, &own);
        world.turns.for_ms(20);
        assert!(
            !world.by_number(&says, 1),
            "it declared the listed key whole"
        );
        close(&[&says, &same]);
    });
}

/// Among members that each showed they hold the group's list a declaration by its number has no node
/// open its transport anew, and a value put behind one goes alone. The CONTROL is that the declaration
/// leaves by the number. Turned red by a member that takes a JOIN along there
/// (`GroupNotes::hear_numbered`).
#[test]
fn a_value_behind_a_number_every_member_holds_takes_no_join_along() {
    use wz_session_core::join_decode::read_join;
    each_seed(|seed| {
        let world = World::new(seed);
        let [says, declares] = [1, 2].map(|member| world.open(member, Holds::Same));
        world.meet(&[&says, &declares]);
        world.opened();
        let _heard = hear(&declares, KEY);
        world.turns.for_ms(20);
        assert!(!world.said(KEY), "CONTROL: by its number");
        let declared = world
            .said_with("")
            .iter()
            .any(|said| said.contains("Subscriber"));
        assert!(declared, "CONTROL: it left");
        world.forget();
        put(&says, KEY, b"probed");
        let sent = world.network.datagrams.lock().unwrap().clone();
        let joins = |datagram: &[u8]| read_join(datagram).map_or(0, |(_, len)| len);
        let says_more = |datagram: &&(u8, Vec<u8>)| joins(&datagram.1) < datagram.1.len();
        let values: Vec<_> = sent.iter().filter(says_more).collect();
        assert_eq!(values.len(), 1, "CONTROL: one datagram of the value");
        assert_eq!(joins(&values[0].1), 0, "seed {seed:#x}");
        close(&[&says, &declares]);
    });
}

/// What a member that named a key by the list's number says against it, a listed key declared in full
/// or another key declared under the number, holds from the next thing said on: a put made as what
/// came with it is handed out names the key in full, no step of the group between. It stays so for as
/// long as the member lives, however quiet it is after. The CONTROL is the put ahead of it. Turned red
/// by a naming that waits for the group's next step (`MulticastDispatcher::hear_shown`).
#[test]
fn what_a_member_says_against_the_list_holds_before_the_next_put() {
    use wz_session_core::frame_encode::{encode_frame_with_declare, encode_frame_with_push};
    use wz_session_core_test_support as fx;
    const SPEAKS: u8 = 9;
    let token = |sn, key| {
        let token = fx::declare_envelope_decl_token(fx::decl_token(1, 0, Some(key)));
        encode_frame_with_declare(sn, fx::stamped(token), true)
    };
    let another = fx::declare_envelope_decl_kexpr(fx::decl_kexpr(NUMBER.into(), ELSE));
    let mut another = encode_frame_with_declare(1, fx::stamped(another), true);
    another.extend(token(2, OUTSIDE));
    let against = [(token(1, KEY), 2), (another, 3)];
    each_seed(|seed| {
        for (against, next) in &against {
            let world = World::new(seed);
            let says = world.open(1, Holds::Same);
            world.turns.for_ms(200);
            world.opened();
            let beacon = |sent: u32| {
                let params = params(SPEAKS);
                let mut conduits = MulticastTxConduits::new(mask_from_res(params.seq_num_res));
                for _ in 0..sent {
                    conduits.mint(wz_session_core::qos::Priority::DEFAULT, true);
                }
                let mut out = [0; JOIN_MAX_BYTES];
                let len = encode_join_saying(&params, &conduits, &JoinSays::default(), &mut out)
                    .expect("the beacon fits");
                hand_in(&world.network, 1, SPEAKS, &out[..len]);
            };
            beacon(0);
            let numbered = build_push_aliased(NUMBER, None, b"number").expect("a put");
            let numbered = encode_frame_with_push(0, numbered, true);
            hand_in(&world.network, 1, SPEAKS, &numbered);
            world.turns.for_ms(20);
            assert!(world.by_number(&says, 1), "CONTROL: it named a key by it");

            let speaker = Arc::new(Mutex::new(Some(says.clone())));
            let puts = Arc::clone(&speaker);
            let sink = LivelinessSink::shared(move |_: LivelinessSample<'_>| {
                let member = puts.lock().unwrap().take();
                put(&member.expect("one token"), KEY, b"at once");
            });
            declare(
                &says,
                "lab/**",
                ListenerAsk::liveliness_subscriber(false, sink),
            );
            world.turns.for_ms(20);
            world.forget();
            hand_in(&world.network, 1, SPEAKS, against);
            world.turns.for_ms(20);
            assert!(speaker.lock().unwrap().is_none(), "the token was told");
            let named = world.said_with("at once");
            assert!(!named.is_empty(), "CONTROL: the put left");
            assert_eq!(world.said_with(KEY).len(), named.len(), "{named:?}");
            for _ in 0..7 {
                beacon(*next);
                world.turns.passes(2_500);
                world.turns.for_ms(20);
                assert!(!world.by_number(&says, 1), "while it lives");
            }
            assert_eq!(says.group_member_zids().len(), 1, "CONTROL: it stands");
            close(&[&says]);
        }
    });
}

/// The node of member `member` as the deployment states one that holds the list.
fn stated(member: u8) -> ListHolders {
    ListHolders::new(vec![u128::from_le_bytes(params(member).zid.to_padded())])
        .expect("the heap has room")
}

/// A node that holds the list, says none and only listens leaves the group named by number where the
/// deployment states it by its zid: from its first JOIN on, in a session that names keys by the list.
/// What it says against the statement, a key expression of its own, the listed key in full or another
/// list, has the group named in full for as long as it lives, and the log says which node it was,
/// once. The CONTROL is the same node with nothing stated of it, and another node stated. Turned red
/// by a statement read by no JOIN (`MulticastDispatcher::hear_list`), or by one that outlives what the
/// node said (`MulticastDispatcher::hear_shown`).
#[test]
fn a_listening_member_stated_to_hold_the_list_leaves_the_group_by_number() {
    use crate::tests::warnings;
    use wz_session_core::frame_encode::encode_frame_with_declare;
    use wz_session_core_test_support as fx;
    const LISTENS: u8 = 9;
    let own = |declares| encode_frame_with_declare(0, fx::stamped(declares), true);
    let against = [
        own(fx::declare_envelope_decl_kexpr(fx::decl_kexpr(1, ELSE))),
        own(fx::declare_envelope_decl_token(fx::decl_token(
            1,
            0,
            Some(KEY),
        ))),
        beacon_of(LISTENS, Holds::Other.ids().expect("a list").digest()),
    ];
    each_seed(|seed| {
        for (holders, holds) in [
            (ListHolders::NONE, false),
            (stated(LISTENS + 1), false),
            (stated(LISTENS), true),
        ] {
            for says_against in against.iter().take(if holds { 3 } else { 1 }) {
                let mut world = World::new(seed);
                world.holders = holders.clone();
                let says = world.open(1, Holds::Same);
                world.turns.for_ms(200);
                world.opened();
                hand_in(&world.network, 1, LISTENS, &beacon_of(LISTENS, None));
                world.turns.for_ms(20);
                assert_eq!(world.by_number(&says, 1), holds, "{holders:?}");
                warnings::keep();
                drop(warnings::take());
                hand_in(&world.network, 1, LISTENS, says_against);
                world.turns.for_ms(20);
                assert!(!world.by_number(&says, 1), "it showed otherwise");
                world.turns.for_ms(200);
                assert!(!world.by_number(&says, 1), "while it lives");
                let told = warnings::take();
                let of_node = |line: &&String| line.contains("node 9090909 is stated to hold");
                assert_eq!(
                    told.iter().filter(of_node).count(),
                    usize::from(holds),
                    "{told:?}"
                );
                close(&[&says]);
            }
        }
    });
}

/// A session that names its group whole reads the numbers of a member that says no list and whose first
/// message was lost where the deployment states that it holds this one, past an entity it declares on a
/// listed key in full too. The CONTROL is the member with nothing stated of it, read so where no message
/// was lost. Turned red by a statement no reader asks for (`PeerList::is_read`),
/// or by a member not listened to in a group named whole (`MulticastDispatcher::awaits_shown`).
#[test]
fn a_member_stated_to_hold_the_list_is_read_where_the_group_is_named_whole() {
    use wz_session_core::frame_encode::{encode_frame_with_declare, encode_frame_with_push};
    use wz_session_core_test_support as fx;
    each_seed(|seed| {
        for (holders, reads) in [(ListHolders::NONE, false), (stated(9), true)] {
            let mut world = World::new(seed);
            world.holders = holders;
            let told = GroupDeclarations::Entities;
            let session = world
                .try_open(1, GroupKeyForm::Whole, Holds::Same.ids(), Vec::new(), told)
                .expect("the member joins");
            let heard = hear(&session, "lab/**");
            hand_in(&world.network, 1, 9, &beacon_of(9, None));
            let says = |sn| {
                let by_number = build_push_aliased(NUMBER, None, b"number").expect("a put");
                let frame = encode_frame_with_push(sn, by_number, true);
                hand_in(&world.network, 1, 9, &frame);
                world.turns.for_ms(20);
                core::mem::take(&mut *heard.lock().unwrap())
            };
            let own = |sn| {
                let own = fx::declare_envelope_decl_token(fx::decl_token(1, 0, Some(KEY)));
                encode_frame_with_declare(sn, fx::stamped(own), true)
            };
            let expected = if reads {
                vec![of(KEY, b"number")]
            } else {
                vec![]
            };
            assert_eq!(says(1), expected, "past a loss");
            hand_in(&world.network, 1, 9, &own(2));
            assert_eq!(says(3), expected, "it declared a listed key in full");
            close(&[&session]);

            let session = world
                .try_open(2, GroupKeyForm::Whole, Holds::Same.ids(), Vec::new(), told)
                .expect("the member joins");
            let heard = hear(&session, "lab/**");
            hand_in(&world.network, 2, 9, &beacon_of(9, None));
            hand_in(&world.network, 2, 9, &own(0));
            let by_number = build_push_aliased(NUMBER, None, b"number").expect("a put");
            hand_in(
                &world.network,
                2,
                9,
                &encode_frame_with_push(1, by_number, true),
            );
            world.turns.for_ms(20);
            assert_eq!(
                *heard.lock().unwrap(),
                [of(KEY, b"number")],
                "it declared a listed key in full, and nothing it said was lost"
            );
            close(&[&session]);
        }
    });
}

/// An open is refused, by name and with nothing joined, for a node stated to hold the list that is of
/// zid 0 or stated twice. The CONTROL is one stated once. Turned red by an open that goes on
/// (`KeyIdsAtOpen::forms_under`).
#[test]
fn a_holder_that_names_no_node_or_one_twice_opens_nothing() {
    each_seed(|seed| {
        for (zids, refused) in [(vec![0], true), (vec![7, 7], true), (vec![7], false)] {
            let mut world = World::new(seed);
            world.holders = ListHolders::new(zids.clone()).expect("the heap has room");
            let told = GroupDeclarations::Entities;
            let opened = world
                .try_open(1, GroupKeyForm::Shared, Holds::Same.ids(), Vec::new(), told)
                .map(|member| close(&[&member]));
            let expected = match refused {
                true => Err(OpenError::KeyWireForm(KeyWireFormRefused::Holders)),
                false => Ok(()),
            };
            assert_eq!(opened, expected, "{zids:?}");
            assert_eq!(world.network.joins_of(1) == 0, refused, "{zids:?}");
        }
    });
}

/// A session whose group's socket went and is joined again names keys in full until it has met anew who
/// stands there. Turned red by an opening not begun again (`RowCells::renew`, the dispatcher's
/// `GroupNaming`).
#[test]
fn a_group_joined_again_opens_again() {
    each_seed(|seed| {
        let world = World::new(seed);
        let says = world.open(1, Holds::Same);
        let same = world.open(2, Holds::Same);
        world.meet(&[&says, &same]);
        world.opened();
        assert!(world.by_number(&says, 1), "CONTROL");
        let joins = world.network.joins_of(1);
        world.network.cut(1);
        world.turns.until("the group to be joined again", || {
            world.network.joins_of(1) > joins && says.group_member_zids().len() == 1
        });
        world.turns.for_ms(200);
        assert!(!world.by_number(&says, 1), "it just joined");
        world.opened();
        assert!(world.by_number(&says, 1));
        close(&[&says, &same]);
    });
}

/// The beacon of member `member`, which says the digest `list` of its list, or none.
fn beacon_of(member: u8, list: Option<u64>) -> Vec<u8> {
    beacon_past(member, list, [0, 0])
}

/// [`beacon_of`] a member that sent as many messages as `sent` says on its reliable channel and on the
/// other.
fn beacon_past(member: u8, list: Option<u64>, sent: [u64; 2]) -> Vec<u8> {
    let params = params(member);
    let mut tx = MulticastTxConduits::new(mask_from_res(params.seq_num_res));
    for (sent, reliable) in sent.into_iter().zip([true, false]) {
        for _ in 0..sent {
            tx.mint(wz_session_core::qos::Priority::DEFAULT, reliable);
        }
    }
    let mut out = [0; JOIN_MAX_BYTES];
    let len = encode_join_saying(
        &params,
        &tx,
        &JoinSays {
            list,
            ..JoinSays::default()
        },
        &mut out,
    )
    .expect("the beacon fits");
    out[..len].to_vec()
}

/// A member's number is a key only once its JOIN said the list: one whose JOIN was lost is no member
/// and nothing of it is read, one that says another list is read by none, one that says none is held to
/// share it, and a member that says the list again is read again. The CONTROL is the key said whole,
/// read of every member. So it is whatever form the session names its group's keys in. Turned red by a list
/// read before its member said it, kept past the JOIN that says another
/// (`MulticastDispatcher::hear_list`), or left unread for a member that says none
/// (`PeerList::is_read`).
#[test]
fn a_member_is_read_by_the_list_its_last_join_said() {
    use wz_session_core::frame_encode::encode_frame_with_push;
    each_seed(|seed| {
        for (names, form) in [
            (GroupKeyForm::Shared, KeyWireForm::Declared),
            (GroupKeyForm::Whole, KeyWireForm::Shared),
            (GroupKeyForm::Whole, KeyWireForm::Declared),
        ] {
            let world = World::new(seed);
            let links = vec![(GROUP.to_owned(), form)];
            let told = GroupDeclarations::Entities;
            let session = world
                .try_open(1, names, Holds::Same.ids(), links, told)
                .expect("the member joins");
            let heard = hear(&session, "lab/**");
            let digest = |holds: Holds| holds.ids().expect("a list").digest();
            assert_ne!(digest(Holds::Same), digest(Holds::Other), "CONTROL");
            let says = |heard: &Heard| {
                let by_number = build_push_aliased(NUMBER, None, b"number").expect("a put");
                let whole = build_push_literal(OUTSIDE, b"whole").expect("a put");
                // Each JOIN says that the member begins, its next number 0.
                for (sn, push) in (0..).zip([by_number, whole]) {
                    let frame = encode_frame_with_push(sn, push, true);
                    hand_in(&world.network, 1, 9, &frame);
                }
                world.turns.for_ms(20);
                core::mem::take(&mut *heard.lock().unwrap())
            };
            let (number, whole) = (of(KEY, b"number"), of(OUTSIDE, b"whole"));
            assert_eq!(says(&heard), [], "its JOIN was lost");
            let joins = |list: Option<u64>| {
                hand_in(&world.network, 1, 9, &beacon_of(9, list));
                says(&heard)
            };
            assert_eq!(joins(digest(Holds::Same)), [number.clone(), whole.clone()]);
            assert_eq!(joins(digest(Holds::Other)), core::slice::from_ref(&whole));
            assert_eq!(joins(digest(Holds::Same)), [number.clone(), whole.clone()]);
            assert_eq!(joins(digest(Holds::Other)), core::slice::from_ref(&whole));
            let silent = [number, whole.clone()];
            assert_eq!(joins(None), silent, "none said, {names:?}");
            assert_eq!(joins(digest(Holds::Other)), [whole], "{names:?}");
            close(&[&session]);
        }
    });
}

/// What member 9, whose JOIN says no list, did before it named keys by the numbers of the list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Before {
    /// Nothing: its first message is heard.
    Nothing,
    /// It sent five messages before the session met it.
    Stood,
    /// It did, and one it sent since was lost.
    StoodThenLost,
    /// Its first message was lost, and it ends no answer.
    Lost,
    /// It was, and the member ended its answer to the session's next ask, having declared this key in it.
    LostThenAnswered(Option<(ExprId, &'static str)>),
    /// It named a key by a number, and the next message was lost.
    NumberedThenLost,
    /// It declared a subscriber, a queryable and a token by a number of the list, and no key.
    DeclaredByNumber,
    /// It declared a subscriber on a key of the list in full.
    DeclaredInFull,
    /// It did, and the next message was lost.
    DeclaredInFullThenLost,
    /// It declared a key of its own.
    Declared,
    /// It declared a key outside the list by a number outside it.
    DeclaredOutside,
    /// It declared a key of the list by a number of its own.
    DeclaredListed,
}

/// An ask member 1 made its group for what stands.
#[derive(Clone, Copy, Debug)]
struct Asked {
    id: u64,
    /// Whether for the key expressions.
    keys: bool,
    /// Whether for the subscribers, as [`silent_member`] reads.
    #[cfg(feature = "session-counts")]
    entities: bool,
    /// Whether for the tokens, as [`silent_member`] reads.
    #[cfg(feature = "session-counts")]
    tokens: bool,
    /// Whether on every key and not on one it names, as [`silent_member`] reads.
    #[cfg(feature = "session-counts")]
    every: bool,
}

/// The asks member 1 of `world` made its group for what stands since the last look, in the order they
/// were made.
fn asked_for(world: &World) -> Vec<Asked> {
    let mut datagrams = world.network.datagrams.lock().unwrap();
    let mut asks = Vec::new();
    for (_, datagram) in datagrams.drain(..).filter(|(by, _)| *by == 1) {
        walk_datagram(&datagram, |message| {
            let Some(wz_session_core::network_message::NetworkMessage::Interest(ask)) = message
            else {
                return;
            };
            let body = wz_session_core::interest_build::interest_body(&ask.header_c_or_f);
            if let Some(body) = body.filter(|_| ask.c()) {
                asks.push(Asked {
                    id: ask.interest_id,
                    keys: body.ke(),
                    #[cfg(feature = "session-counts")]
                    entities: body.su(),
                    #[cfg(feature = "session-counts")]
                    tokens: body.to(),
                    #[cfg(feature = "session-counts")]
                    every: body.keyexpr.as_option().is_none(),
                });
            }
        });
    }
    asks
}

/// What a session that holds the list and states no form of its keys heard of [`KEY`] from member 9,
/// which put on it, declared a token on it and asked on it by its number, having done `before`. Each of
/// the three it did not hear it counted, and the log said so of the member once.
fn heard_unstated(seed: u64, before: Before) -> Vec<(&'static str, String)> {
    use wz_session_core::frame_encode as frames;
    use wz_session_core::request_build::build_request_query;
    use wz_session_core_test_support as fx;
    const NODE: u8 = 9;
    let world = World::new(seed);
    let told = GroupDeclarations::Entities;
    let session = world
        .try_open(1, GroupKeyForm::Whole, Holds::Same.ids(), Vec::new(), told)
        .expect("the member joins");
    let puts = hear(&session, "lab/**");
    let tokens = hear_tokens(&session, "lab/**");
    let asked = Arc::new(Mutex::new(Vec::new()));
    let into = Arc::clone(&asked);
    let answers = crate::tests::answering(&session, move |query, _| {
        into.lock().unwrap().push(query.keyexpr.to_owned());
    });
    let ask = ListenerAsk::queryable(Locality::Remote, false, false, answers);
    declare(&session, "lab/**", ask);
    world.turns.for_ms(20);

    let says = |datagram: &[u8]| {
        hand_in(&world.network, 1, NODE, datagram);
        world.turns.for_ms(20);
    };
    let put = |sn| {
        let push = build_push_aliased(NUMBER, None, b"number").expect("a put");
        frames::encode_frame_with_push(sn, push, true)
    };
    let declares = |sn, declare| {
        says(&frames::encode_frame_with_declare(
            sn,
            fx::stamped(declare),
            true,
        ));
    };
    let stood = matches!(before, Before::Stood | Before::StoodThenLost);
    let mut sn = if stood { 5 } else { 0 };
    says(&super::group_wire::beacon_at(
        NODE,
        if stood { 5 } else { 0 },
    ));
    match before {
        Before::Nothing | Before::Stood => {}
        Before::Lost | Before::StoodThenLost => sn += 1,
        Before::LostThenAnswered(key) => {
            let _ = asked_for(&world);
            // The member's next JOIN says that it sent one the session did not hear.
            says(&super::group_wire::beacon_at(NODE, 1));
            sn = 1;
            let mut asks = Vec::new();
            world.turns.until("the group to be asked", || {
                asks = asked_for(&world);
                !asks.is_empty()
            });
            let keys = asks.iter().any(|ask| ask.keys);
            assert!(keys, "for the keys too (seed {seed:#x})");
            for ask in asks {
                if let Some((number, key)) = key.filter(|_| ask.keys) {
                    let own = fx::declare(fx::decl_kexpr(number.into(), key));
                    declares(sn, fx::answering(own, ask.id));
                    sn += 1;
                }
                declares(sn, fx::answering(fx::declare(fx::decl_final()), ask.id));
                sn += 1;
            }
        }
        Before::NumberedThenLost => {
            says(&put(sn));
            sn += 2;
        }
        Before::DeclaredByNumber => {
            // As in answer to no Interest at all, and each as it is told unasked.
            for unasked in [false, true] {
                for (declare, asked_alone) in [
                    (fx::declare(fx::decl_subscriber(11, NUMBER, None)), false),
                    (fx::declare(fx::decl_queryable(12, NUMBER, None)), false),
                    (fx::declare(fx::decl_token(13, NUMBER, None)), false),
                    (fx::declare(fx::decl_final()), true),
                ] {
                    match unasked {
                        true if asked_alone => continue,
                        true => declares(sn, declare),
                        false => declares(sn, fx::answering(declare, 0)),
                    }
                    sn += 1;
                }
            }
        }
        Before::DeclaredInFull | Before::DeclaredInFullThenLost => {
            declares(sn, fx::declare(fx::decl_subscriber(11, 0, Some(KEY))));
            sn += 1;
            if before == Before::DeclaredInFullThenLost {
                sn += 1;
            }
        }
        Before::Declared => {
            declares(sn, fx::declare(fx::decl_kexpr(NUMBER.into(), ELSE)));
            sn += 1;
        }
        Before::DeclaredOutside | Before::DeclaredListed => {
            let listed = matches!(before, Before::DeclaredListed);
            let key = if listed { KEY } else { ELSE };
            declares(sn, fx::declare(fx::decl_kexpr(2, key)));
            sn += 1;
        }
    }
    puts.lock().unwrap().clear();
    tokens.lock().unwrap().clear();
    asked.lock().unwrap().clear();
    #[cfg(feature = "session-counts")]
    let unread = || {
        let counts = SessionApi::session_counts(&*session).expect("the session is open");
        counts.unread_key_dropped
    };
    #[cfg(feature = "session-counts")]
    let unread_before = unread();
    super::warnings::keep();
    drop(super::warnings::take());
    says(&put(sn));
    let token = fx::declare(fx::decl_token(1, NUMBER, None));
    declares(sn + 1, token);
    let key = wz_session_core::wire_key::WireKey::from_parts(NUMBER, None).expect("a key");
    let query = build_request_query(5, key).expect("a query");
    says(&frames::encode_frame_with_request(sn + 2, query, true));

    let mut heard = Vec::new();
    {
        let puts = puts.lock().unwrap();
        heard.extend(puts.iter().map(|(key, _)| ("put", key.clone())));
        let tokens = tokens.lock().unwrap();
        heard.extend(tokens.iter().map(|(_, key)| ("token", key.clone())));
        let asked = asked.lock().unwrap();
        heard.extend(asked.iter().map(|key| ("query", key.clone())));
    }
    let lost = 3 - heard.len();
    #[cfg(feature = "session-counts")]
    assert_eq!(
        unread() - unread_before,
        lost as u64,
        "{before:?} (seed {seed:#x})"
    );
    let told = super::warnings::take();
    let told: Vec<_> = (told.iter())
        .filter(|line| line.contains("a number it names a key by"))
        .collect();
    let lines = usize::from(lost != 0 && wz_session_core::dropped::DroppedLog::WRITES);
    assert_eq!(told.len(), lines, "{before:?} (seed {seed:#x}): {told:?}");
    close(&[&session]);
    heard
}

/// A session that was handed the list and states no form of its keys hears a member that says no list by
/// the numbers of it, a put, a token and a query, from its first message on, and whether or not it
/// declared an entity, by a number or in full: how a node names what it sends says nothing of how it
/// reads. A key outside the list declared by a number outside it takes nothing back either: a node that
/// holds the list names such a key so too, as it does to ask its group for tokens
/// (`wz_session_core::group_ask`). One that declared the number itself is heard on the key it declared, and
/// a number the member may have declared so names nothing: of one that declared a key of the list by a
/// number of its own, of one that stood before the session joined, and of one whose message was lost
/// before it named any, while a loss after that takes nothing back. The latter two are asked for their
/// keys with the rest, and read once they ended their answer, by the keys they said in it; until then what
/// they say is counted. Turned red by a reading that asks for the form
/// (`MulticastDispatcher::member_sender`), by one that goes on past the declaration or the loss or ends at
/// an entity (`PeerList::is_read`), by any key declared read as one that shows no list (`Evidence::of`),
/// by an ask for anything but the keys (`MulticastDispatcher::asks_keys`), by its answer taken for nothing
/// (`PeerList::heard_whole`), or by a member told of more than once (`PeerList::drops_number`).
#[test]
fn a_session_that_states_no_form_reads_a_member_by_the_list_it_holds() {
    each_seed(|seed| {
        for (before, reads) in [
            (Before::Nothing, Some(KEY)),
            (Before::Stood, None),
            (Before::StoodThenLost, None),
            (Before::NumberedThenLost, Some(KEY)),
            (Before::DeclaredByNumber, Some(KEY)),
            (Before::DeclaredInFull, Some(KEY)),
            (Before::DeclaredInFullThenLost, None),
            (Before::Lost, None),
            (Before::LostThenAnswered(None), Some(KEY)),
            (
                Before::LostThenAnswered(Some((NUMBER + 1, OUTSIDE))),
                Some(KEY),
            ),
            (Before::LostThenAnswered(Some((NUMBER, ELSE))), Some(ELSE)),
            (Before::Declared, Some(ELSE)),
            (Before::DeclaredOutside, Some(KEY)),
            (Before::DeclaredListed, None),
        ] {
            let expected = match reads {
                Some(key) => ["put", "token", "query"]
                    .map(|kind| (kind, key.to_owned()))
                    .to_vec(),
                None => Vec::new(),
            };
            let heard = heard_unstated(seed, before);
            assert_eq!(heard, expected, "{before:?} (seed {seed:#x})");
        }
    });
}

/// What a member of another list says by its numbers is counted at the member that cannot read it, one a
/// message, a put, a delete, a query, a reply and a declaration each, in no other count of what it let
/// go of, and none of it as lost on its way out. The member is written by hand, as one of this build
/// says no number to a member of another list. Its query is answered an Err before its Final. The
/// CONTROLs are its key said whole and what a member of the same list says by its number. Turned red by a count past the turn a group's member takes in
/// `Session::number_unread`.
#[cfg(feature = "session-counts")]
#[test]
fn what_a_member_of_another_list_says_by_number_is_counted_unread() {
    use wz_session_core::frame_encode as frames;
    use wz_session_core::network_message::NetworkMessage;
    use wz_session_core::push_build::build_push_del_aliased;
    use wz_session_core::request_build::build_request_query;
    use wz_session_core::response_build::build_response_reply;
    use wz_session_core::wire::ResponseOwnedVariant;
    use wz_session_core_test_support as fx;
    const OTHER: u8 = 9;
    let counts = |member: &Member| {
        let counts = SessionApi::session_counts(&**member).expect("the session is open");
        assert_eq!(counts.messages_dropped, 0, "{counts:?}");
        (counts.unread_key_dropped, counts.messages_lost)
    };
    let numbered = || wz_session_core::wire_key::WireKey::from_parts(NUMBER, None).expect("a key");
    each_seed(|seed| {
        let world = World::new(seed);
        let reads = world.open(1, Holds::Same);
        let same = world.open(2, Holds::Same);
        world.meet(&[&reads, &same]);
        world.opened();
        assert!(world.by_number(&same, 2), "CONTROL: named by the list");
        let digest = Holds::Other.ids().expect("a list").digest();
        hand_in(&world.network, 1, OTHER, &beacon_of(OTHER, digest));
        let says = |what: &str, frame: Vec<u8>, unread: u64| {
            hand_in(&world.network, 1, OTHER, &frame);
            world.turns.for_ms(50);
            assert_eq!(counts(&reads), (unread, 0), "{what} (seed {seed:#x})");
        };
        let whole = build_push_literal(OUTSIDE, b"whole").expect("a put");
        let put = build_push_aliased(NUMBER, None, b"number").expect("a put");
        let del = build_push_del_aliased(NUMBER, None).expect("a delete");
        let query = build_request_query(5, numbered()).expect("a query");
        let token = fx::declare_envelope_decl_token(fx::decl_token(1, NUMBER, None));
        says("CONTROL", frames::encode_frame_with_push(0, whole, true), 0);
        says("a put", frames::encode_frame_with_push(1, put, true), 1);
        says("a delete", frames::encode_frame_with_push(2, del, true), 2);
        world.forget();
        says(
            "a query",
            frames::encode_frame_with_request(3, query, true),
            3,
        );
        // A group may have lost the declaration of a number, so its asker is told that nobody was asked.
        let mut answered = Vec::new();
        for (_, datagram) in world.network.datagrams.lock().unwrap().iter() {
            walk_datagram(datagram, |message| match message {
                Some(NetworkMessage::Response(response)) => {
                    let err = matches!(response.body, ResponseOwnedVariant::CodecZenohErr(_));
                    answered.push((response.request_id, if err { "err" } else { "reply" }));
                }
                Some(NetworkMessage::ResponseFinal(end)) => {
                    answered.push((end.request_id, "final"))
                }
                _ => {}
            });
        }
        assert_eq!(answered, [(5, "err"), (5, "final")], "(seed {seed:#x})");
        let token = frames::encode_frame_with_declare(4, fx::stamped(token), true);
        says("a declaration", token, 4);
        world.forget();
        let replies = ask(&reads, "lab/**");
        world.turns.for_ms(20);
        let mut asked = None;
        for (_, datagram) in world.network.datagrams.lock().unwrap().iter() {
            walk_datagram(datagram, |message| {
                if let Some(NetworkMessage::Request(request)) = message {
                    asked = Some(request.rid);
                }
            });
        }
        let asked = asked.expect("the query left");
        let reply = build_response_reply(asked, numbered(), b"number").expect("a reply");
        let reply = frames::encode_frame_with_response(5, reply, true);
        says("a reply", reply, 5);
        let end = frames::encode_frame_with_response_final(
            6,
            wz_session_core::query::response_final_for(asked),
            true,
        );
        says("its end", end, 5);
        let lost = of("", b"Reply lost");
        assert_eq!(*replies.lock().unwrap(), [lost], "(seed {seed:#x})");
        close(&[&reads, &same]);
    });
}

/// The values a cache answers a member with in one datagram name their listed key whole where a member
/// has not shown that it holds the list, as each reply sent alone does: a node of no list reads none
/// under a number, and a zenoh-pico opens its transport anew at one. The CONTROL is a group of the list
/// alone, whose replies go by the number. Turned red by replies that leave together named by the list
/// whoever stands in the group (`GroupTx::replies`, `GroupList::naming`).
#[cfg(all(wz_replies_together, feature = "push", wz_owes_answers))]
#[test]
fn replies_that_leave_together_name_a_listed_key_as_one_alone_does() {
    use super::group_start::Next;
    use wz_session_core::query_sink::{AnswerParts, ReplyMeta};
    use wz_session_core::sample::QosLevel;
    const PAST: [&[u8]; 3] = [b"past 0", b"past 1", b"past 2"];
    each_seed(|seed| {
        for holds in [Holds::Nothing, Holds::Same] {
            let world = World::new(seed);
            let answers = world.open(1, Holds::Same);
            let asks = world.open(2, holds);
            let gives = crate::tests::answering(&answers, move |_query, out| {
                let [first, rest @ ..] = PAST.map(|past| {
                    let meta = ReplyMeta::new().with_qos(Some(QosLevel::DEFAULT));
                    AnswerParts::keyed_meta(KEY, past, meta)
                });
                let after = Next {
                    answers: rest.to_vec(),
                    went: std::cell::Cell::new(0),
                };
                out.send(first.before(&after))
                    .expect("a reply the query accepts");
                assert_eq!(after.went.get(), 2, "CONTROL: they left with the first");
            });
            let ask_of = ListenerAsk::queryable(Locality::Remote, false, false, gives);
            declare(&answers, "lab/**", ask_of);
            world.meet(&[&answers, &asks]);
            world.opened();
            let heard = ask(&asks, "lab/**");
            world.turns.for_ms(500);
            let replies = world.said_with("past");
            assert_eq!(replies.len(), PAST.len(), "{holds:?}, seed {seed:#x}");
            let whole = replies.iter().filter(|said| said.contains(KEY)).count();
            let expected = if holds == Holds::Same { 0 } else { PAST.len() };
            assert_eq!(whole, expected, "{holds:?}, seed {seed:#x}: {replies:?}");
            // A get keeps the last reply of a key.
            let heard = heard.lock().unwrap().clone();
            assert!(!heard.is_empty(), "{holds:?}, seed {seed:#x}");
            assert!(
                heard.iter().all(|(key, _)| key == KEY),
                "{holds:?}, seed {seed:#x}: {heard:?}"
            );
            close(&[&answers, &asks]);
        }
    });
}

/// A value put before a member joined, kept by the publisher's cache, reaches the late member's
/// subscriber: its reply names the listed key by its number, and the cache's own declarations, on a
/// key below it, by the number and what follows. The late member asks on a key with a wildcard, which
/// goes whole: the CONTROL. Turned red by a reply, or by a key under a listed one, named whole
/// (`MulticastReply::encoded_by`, `GroupList::name`).
#[cfg(feature = "advanced")]
#[test]
fn a_late_members_past_values_are_answered_by_number() {
    use wz_ext_pubsub::advanced_contract::AdvancedContract;
    use wz_ext_pubsub::advanced_ke::publisher_adv_ke;
    use wz_ext_pubsub::advanced_subscriber::{
        AdvancedSubscriberOptions, EngineSubscriber, HistoryConfig,
    };
    use wz_session_core::query_sink::{AnswerParts, ReplyMeta};
    use wz_session_core::sample::SourceInfo;
    each_seed(|seed| {
        let world = World::new(seed);
        let publishes = world.open(1, Holds::Same);
        let mut node = String::new();
        AdvancedContract::default().write_zid(&[1; 4], &mut node);
        let cache = publisher_adv_ke(KEY, &node, "7", None);
        let answers = crate::tests::answering(&publishes, move |_query, out| {
            let source = SourceInfo::new(&[1; 4], 7, 0);
            let meta = ReplyMeta::new().with_source_info(Some(&source));
            out.send(AnswerParts::keyed_meta(KEY, b"past", meta))
                .expect("a reply the query accepts");
        });
        let ask = ListenerAsk::queryable(Locality::Remote, false, false, answers);
        declare(&publishes, &cache, ask);
        declare(&publishes, &cache, ListenerAsk::token(()));
        let late = world.open(2, Holds::Same);
        world.meet(&[&publishes, &late]);
        world.opened();
        let heard: Arc<wz_host_sync::Mutex<Vec<Vec<u8>>>> = Arc::default();
        let into = Arc::clone(&heard);
        let options = AdvancedSubscriberOptions::default()
            .with_history(HistoryConfig::new().detect_late_publishers());
        let _subscriber = EngineSubscriber::declare(&late, KEY, options, move |sample| {
            into.lock()
                .push(sample.with_view(|view| view.payload.to_vec()));
        })
        .expect("the subscriber declares on the cooperative engine");
        world
            .turns
            .until("the past value", || !heard.lock().is_empty());
        assert_eq!(*heard.lock(), [b"past".to_vec()]);
        // A key with a wildcard is named by no entry it lies below (`KeyIds::shared_wire`).
        let whole = (world.said_with(KEY).into_iter()).filter(|said| said.contains(KEY));
        let (asks, others): (Vec<_>, Vec<_>) =
            whole.partition(|said| said.contains("/@adv/") && said.contains("**"));
        assert!(!asks.is_empty(), "CONTROL: what the late member asked on");
        assert_eq!(others, [""; 0], "seed {seed:#x}");
        close(&[&publishes, &late]);
    });
}

/// A session told to name its group's keys by the list, and given none, opens nothing and names the
/// reason. The CONTROLs are the same open with a list, and with the keys named whole. Turned red by an
/// open that goes on with a group whose keys it names whole (`shared_key_ids::check_groups`).
#[test]
fn a_group_told_of_a_list_with_none_held_is_refused_by_name() {
    each_seed(|seed| {
        let world = World::new(seed);
        let open = |form, ids| {
            let opened = world.try_open(1, form, ids, Vec::new(), GroupDeclarations::Entities);
            opened.map(|member| close(&[&member]))
        };
        assert_eq!(
            open(GroupKeyForm::Shared, None),
            Err(OpenError::KeyWireForm(
                KeyWireFormRefused::NoDictionaryForGroups
            ))
        );
        assert_eq!(world.network.joins_of(1), 0, "nothing was joined");
        assert_eq!(open(GroupKeyForm::Shared, Holds::Same.ids()), Ok(()));
        assert_eq!(open(GroupKeyForm::Whole, None), Ok(()), "CONTROL");
    });
}

/// A node in a group whose keys go by the list, and at the end of a link whose other end numbers its
/// own key expressions from the same first number, reads each way's number by that way: the link's as
/// the key declared on it, the group's as the list's. The CONTROL is the one number both ways say.
/// Turned red by a link's number read by the group's list, or a member's by what a link declared.
#[cfg(all(wz_two_ways, feature = "listen"))]
#[test]
fn a_links_number_and_a_groups_are_each_read_their_own_way() {
    use std::net::{IpAddr, Ipv4Addr, SocketAddr};

    use super::sim::{Sim, SESSION_HOST};
    use super::world_group::{open_member_holding, MemberEngine};

    const LINK_AT: SocketAddr = SocketAddr::new(SESSION_HOST, 7447);
    let host = |last| IpAddr::V4(Ipv4Addr::new(10, 0, 0, last));
    let list = || OpenKeyIds::shared(Holds::Same.ids().expect("the list"));
    let shared = |policy: &mut SessionPolicy| select(policy, GroupKeyForm::Shared);
    let put = |engine: &MemberEngine, key: &str, wire: &WireKey, value: &[u8]| {
        let options = PublishOptions::put()
            .with_locality(Locality::Remote)
            .with_congestion_control(wz_session_core::qos::CongestionControl::Block);
        (engine.publish_on_wire_all(key, wire, value, &options)).expect("a put the way carries");
    };
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let listens = |config: &mut crate::tests::Stated| {
            config.set_listen([format!("tcp/{LINK_AT}")]);
        };
        let hears = open_member_holding(&sim, SESSION_HOST, 1, listens, shared, list());
        let _hears_turned = sim.beside(&hears);
        let no_link = |config: &mut crate::tests::Stated| config.max_faces = 0;
        let member = open_member_holding(&sim, host(5), 2, no_link, shared, list());
        let _member_turned = sim.beside(&member);
        let link_alone = |config: &mut crate::tests::Stated| {
            config.set_dial([format!("tcp/{LINK_AT}")]);
            config.groups.clear();
        };
        let linked = open_member_holding(&sim, host(6), 3, link_alone, |_| {}, OpenKeyIds::none());
        let _linked_turned = sim.beside(&linked);
        sim.turns_with_time(5, "the node to know both", || {
            hears.faces_up() == 1
                && linked.faces_up() == 1
                && hears.group_member_zids() == [vec![2u8; 4]]
                && member.group_member_zids() == [vec![1u8; 4]]
        });
        // The member names the group's keys by number once its opening passed.
        for _ in 0..12 {
            sim.advance_ms(500);
            sim.turns_to_rest();
        }
        let heard = Heard::default();
        let into = Arc::clone(&heard);
        let sink = SubscriberSink::shared(move |sample: &SampleRef<'_>| {
            let of = (sample.keyexpr.to_owned(), sample.payload.to_vec());
            into.lock().unwrap().push(of);
        });
        hears
            .declare_entity_on_wire(
                "lab/**",
                WireKey::literal(),
                None,
                ListenerAsk::subscriber(Locality::Remote, sink),
            )
            .expect("a session with ids left declares");
        sim.turns_to_rest();

        let hold = linked.acquire_keyexpr(ELSE).expect("a declaration");
        let number = crate::tests::held_mapping(&hold);
        assert_eq!(number, NUMBER, "CONTROL: one number, two keys");
        let by_link = WireKey::aliased(number, None).at_row(hold.row());
        for _ in 0..2 {
            put(&linked, ELSE, &by_link, b"link");
            sim.turns_to_rest();
            put(&member, KEY, &WireKey::literal(), b"group");
            sim.turns_to_rest();
        }
        let pair = [of(ELSE, b"link"), of(KEY, b"group")];
        assert_eq!(*heard.lock().unwrap(), [pair.clone(), pair].concat());
        hold.release(&*linked);
        for engine in [&linked, &member, &hears] {
            SessionDrive::close(&**engine);
        }
    });
}

/// A member that joins late asks for the tokens and is answered one declaration a turn, each by the
/// number of the listed key it lies below and what follows it: it hears every token under its key, the
/// retraction of one told in a turn of its own among them, and the group carries the listed key's text
/// in none of it. The CONTROL is the same group whose members hold no list, which carries it. Turned
/// red by an answer held for a later turn named whole (`LentDeclaration::answer_by`). Another member
/// stands before it: a session alone names keys in full up to the step after the first JOIN it hears.
#[test]
fn an_answer_told_in_turns_names_its_keys_by_their_numbers() {
    const TOKENS: usize = 6;
    each_seed(|seed| {
        for holds in [Holds::Same, Holds::Nothing] {
            let mut world = World::new(seed);
            world.paced = true;
            let says = world.open(1, holds);
            let beside = world.open(3, holds);
            world.meet(&[&says, &beside]);
            world.opened();
            let keys: Vec<String> = (0..TOKENS).map(|n| format!("{KEY}/{n}")).collect();
            let declared: Vec<EntityRow> = keys
                .iter()
                .map(|key| declare(&says, key, ListenerAsk::token(())))
                .collect();
            world.turns.for_ms(200);
            world.forget();
            let late = world.open(2, holds);
            let seen = hear_tokens(&late, "lab/**");
            world.meet(&[&says, &beside, &late]);
            world
                .turns
                .until("every token", || seen.lock().unwrap().len() >= TOKENS);
            says.undeclare_entity(declared[TOKENS - 1]);
            world
                .turns
                .until("the end of one", || seen.lock().unwrap().len() > TOKENS);
            let mut heard = core::mem::take(&mut *seen.lock().unwrap());
            let gone = heard.pop();
            let last = keys[TOKENS - 1].clone();
            assert_eq!(gone, Some((LivelinessSampleKind::Delete, last)));
            heard.sort_by(|a, b| a.1.cmp(&b.1));
            let stands = |key: &String| (LivelinessSampleKind::Put, key.clone());
            assert_eq!(
                heard,
                keys.iter().map(stands).collect::<Vec<_>>(),
                "{holds:?}"
            );
            assert_eq!(world.said(KEY), holds == Holds::Nothing, "{holds:?}");
            close(&[&says, &beside, &late]);
        }
    });
}

/// A member that joins late is told the tokens that stand beside the subscribers and queryables where the
/// session names its group's keys by a list and the member says the same or none, as one that holds
/// the list asks for no token. The CONTROL is a member of another list and a group of no list, whose
/// member asks for the tokens it wants: neither is told one, and each is told the subscriber. Turned
/// red by tokens told by no list (`GroupNotes::owe_newcomer`), whose liveliness subscriber without
/// history would be told of what stood before it.
#[cfg(feature = "interest-answer")]
#[test]
fn a_late_member_of_the_list_is_told_the_tokens_that_stand() {
    use wz_codecs::declare::DeclareVariantIn;
    use wz_session_core::network_message::NetworkMessage;
    const LATE: u8 = 9;
    let digest = |holds: Holds| holds.ids().expect("a list").digest();
    let cases = [
        (Holds::Same, digest(Holds::Same), true),
        (Holds::Same, None, true),
        (Holds::Same, digest(Holds::Other), false),
        (Holds::Nothing, None, false),
    ];
    each_seed(|seed| {
        for (nth, (holds, says, told)) in cases.into_iter().enumerate() {
            let world = World::new(seed);
            let session = world.open(1, holds);
            let sink = SubscriberSink::shared(|_: &SampleRef<'_>| {});
            declare(&session, KEY, ListenerAsk::subscriber(Locality::Any, sink));
            declare(&session, KEY, ListenerAsk::token(()));
            world.turns.for_ms(300);
            let since = world.network.datagrams.lock().unwrap().len();
            hand_in(&world.network, 1, LATE, &beacon_of(LATE, says));
            world.turns.for_ms(300);
            let (mut subscribers, mut tokens) = (0, 0);
            for (_, datagram) in &world.network.datagrams.lock().unwrap()[since..] {
                walk_datagram(datagram, |message| {
                    if let Some(NetworkMessage::Declare(declare)) = message {
                        match &declare.body {
                            DeclareVariantIn::CodecZenohDeclSubscriber(_) => subscribers += 1,
                            DeclareVariantIn::CodecZenohDeclToken(_) => tokens += 1,
                            _ => {}
                        }
                    }
                });
            }
            assert_eq!((subscribers, tokens), (1, usize::from(told)), "case {nth}");
            close(&[&session]);
        }
    });
}

/// A node that stands at two addresses of the group says a token at each, by an id of that address, and
/// at the second another on the key, and takes back the one and the other: the token said at both is
/// told of once, and each is gone by itself, whichever list the node says it holds. The CONTROL is the node of the group's list.
/// Turned red by a member of another list whose node is not known (`RowParts::node_at`), whose token
/// is told of again at its second address, or read as another address than the one it said its tokens
/// at (`registry::name_entity`), where the last is taken for the one before it said by another id.
#[test]
fn a_member_of_another_list_keeps_each_of_its_tokens() {
    use wz_session_core::frame_encode::encode_frame_with_declare;
    use wz_session_core_test_support as fx;
    const NODE: u8 = 9;
    const FROM: [&str; 2] = ["udp/192.0.2.9:7447", "udp/198.51.100.9:7447"];
    each_seed(|seed| {
        for holds in [Holds::Same, Holds::Other] {
            let world = World::new(seed);
            let session = world.open(1, Holds::Same);
            let told = hear_tokens(&session, "lab/**");
            let list = holds.ids().expect("a list").digest();
            for from in FROM {
                hand_in_from(&world.network, 1, from, &beacon_of(NODE, list));
            }
            world.turns.for_ms(20);
            let mut sn = [0; 2];
            // Whether each thing told so far is a token's end, and all of it of the one key.
            let mut says = |at: usize, declare| {
                let frame = encode_frame_with_declare(sn[at], fx::stamped(declare), true);
                hand_in_from(&world.network, 1, FROM[at], &frame);
                sn[at] += 1;
                world.turns.for_ms(20);
                let told = told.lock().unwrap();
                assert!(told.iter().all(|(_, key)| key == OUTSIDE), "{told:?}");
                let gone = |(kind, _): &_| *kind == LivelinessSampleKind::Delete;
                told.iter().map(gone).collect::<Vec<bool>>()
            };
            let token = |id| fx::declare_envelope_decl_token(fx::decl_token(id, 0, Some(OUTSIDE)));
            let gone = |id| fx::declare_envelope_undecl_token(fx::undecl_token(id));
            assert_eq!(says(0, token(4)), [false], "{holds:?}");
            assert_eq!(says(1, token(6)), [false], "{holds:?}: said again");
            assert_eq!(says(1, token(5)), [false, false], "{holds:?}: another");
            assert_eq!(says(1, gone(5)), [false, false, true], "{holds:?}");
            assert_eq!(says(1, gone(6)), [false, false, true, true], "{holds:?}");
            close(&[&session]);
        }
    });
}
