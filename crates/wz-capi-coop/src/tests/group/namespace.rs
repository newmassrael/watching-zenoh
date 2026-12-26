// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A session under a routing namespace (`CoopConfig::namespace`) that joins a group: what it sends
//! the group goes out under the namespace and what a member sends outside it is dropped, the keys
//! the program names and reads left bare, as on a link (`tests/namespace.rs`). Two members share
//! the namespace `myns`, and a third, under none, names and reads the keys as the wire carries them.
//! Each test runs under each seed of `SEEDS`, every member stepped by the test's turns; the one of a
//! buffer of shared memory runs on the host's clock, each member stepped by its read task.

use std::sync::{Arc, Mutex};

use wz_capi_port::{PeerLists, SessionDrive, SubscriberSink, WireKey};
use wz_session_core::keyexpr_prefix::OwnedNonWildKeyExpr;
use wz_session_core::locality::Locality;
use wz_session_core::sink::SampleRef;

use super::super::group_stack::WorldMember;
use super::{each_seed, member_config, world_put, Network, Turns, GROUP};
use crate::tests::Stated;
use crate::{CoopConfig, EngineHold};

/// `config`, under the namespace `myns`.
pub(super) fn within(config: Stated) -> Stated {
    config.with(|config| CoopConfig {
        namespace: Some(OwnedNonWildKeyExpr::new("myns").expect("a namespace")),
        ..config
    })
}

/// What a subscriber was handed: the key and the payload of each sample.
type Heard = Arc<Mutex<Vec<(String, Vec<u8>)>>>;

/// Declare a subscriber on `keyexpr` of `member`, and what it is handed.
fn hear(member: &WorldMember, keyexpr: &str) -> Heard {
    let heard = Heard::default();
    let into = heard.clone();
    member
        .declare_entity_on_wire(
            keyexpr,
            WireKey::literal(),
            None,
            wz_capi_port::ListenerAsk::subscriber(
                Locality::Any,
                SubscriberSink::shared(move |sample: &SampleRef<'_>| {
                    into.lock()
                        .unwrap()
                        .push((sample.keyexpr.to_owned(), sample.payload.to_vec()));
                }),
            ),
        )
        .expect("a session with ids left declares");
    heard
}

/// The keys of `heard`, in the order they were heard.
fn keys(heard: &Heard) -> Vec<String> {
    heard
        .lock()
        .unwrap()
        .iter()
        .map(|(k, _)| k.clone())
        .collect()
}

/// Two members of one group under `myns` and one under no namespace, which know each other.
struct Members {
    turns: Turns,
    network: Arc<Network>,
    first: EngineHold<WorldMember>,
    second: EngineHold<WorldMember>,
    outside: EngineHold<WorldMember>,
}

impl Members {
    /// The members of the world of `seed`, each of the config `stated` makes of its own.
    fn open(seed: u64, stated: impl Fn(Stated) -> Stated) -> Self {
        Self::open_under(
            seed,
            stated,
            wz_session_core::policy::SessionPolicy::defaults,
        )
    }

    /// [`Self::open`], each member under the policies `policy` makes.
    fn open_under(
        seed: u64,
        stated: impl Fn(Stated) -> Stated,
        policy: impl Fn() -> wz_session_core::policy::SessionPolicy,
    ) -> Self {
        let turns = Turns::new(seed);
        let network = Arc::new(Network::default());
        let open = |member: u8, namespaced: bool| {
            let config = stated(member_config(member, GROUP));
            let config = if namespaced { within(config) } else { config };
            turns
                .open_under(&network, member, config, policy())
                .expect("the member joins")
        };
        let (first, second, outside) = (open(1, true), open(2, true), open(3, false));
        let members = Self {
            turns,
            network,
            first,
            second,
            outside,
        };
        members.know_each_other();
        members
    }

    fn each(&self) -> [&EngineHold<WorldMember>; 3] {
        [&self.first, &self.second, &self.outside]
    }

    /// Turn until each member lists the two others.
    fn know_each_other(&self) {
        self.turns.until("each member to list the others", || {
            self.each()
                .iter()
                .all(|member| member.group_member_zids().len() == 2)
        });
    }

    /// Turn for long enough that what was sent is heard: a test reads what is absent after it.
    fn rest(&self) {
        self.turns.for_ms(300);
    }

    fn close(self) {
        for member in self.each() {
            SessionDrive::close(&**member);
        }
    }
}

/// A put on the group goes out under the namespace, whole or cut into fragments, and is read bare
/// by the member that shares it; a member's sample outside the namespace, which the subscriber's
/// bare key would match, is dropped. Turned red by a group's link made in no namespace
/// (`direct::made_in`), a message sent as the session named it (`GroupTx::send`), or a member
/// table told no namespace (`GroupPlace::open`).
#[test]
fn a_put_on_the_group_is_under_the_namespace_and_read_bare_within_it() {
    // One payload fits a datagram of the group's batch, and one is a chain of two fragments, which
    // the storage of every form rejoins.
    for len in [3usize, 3_000] {
        each_seed(|seed| {
            let members = Members::open(seed, |config| config);
            let inside = hear(&members.second, "demo/**");
            let wire = hear(&members.outside, "**");
            let payload = vec![0x5a; len];

            world_put(&members.first, "demo/a", &payload);
            world_put(&members.outside, "demo/out", b"outside");
            world_put(&members.outside, "myns/demo/in", b"inside");
            members.turns.until("the two samples within", || {
                inside.lock().unwrap().len() >= 2
            });
            members.rest();
            let mut heard = inside.lock().unwrap().clone();
            heard.sort();
            assert_eq!(
                heard,
                [
                    ("demo/a".to_owned(), payload.clone()),
                    ("demo/in".to_owned(), b"inside".to_vec()),
                ],
                "the keys bare, and the sample outside the namespace dropped"
            );
            assert_eq!(
                *wire.lock().unwrap(),
                [("myns/demo/a".to_owned(), payload)],
                "the put under the namespace"
            );
            members.close();
        });
    }
}

/// A group joined again after its link was lost is under the namespace still, what it sends and
/// what it reads. The CONTROL is the second join the stack was asked. Turned red by a member table
/// that is told the namespace at the group's first session alone (`GroupPlace::open`).
#[test]
fn a_group_joined_again_is_under_the_namespace_still() {
    each_seed(|seed| {
        let members = Members::open(seed, |config| {
            config.under(crate::tests::rejoined_after(100))
        });
        let inside = hear(&members.second, "demo/**");
        let wire = hear(&members.outside, "**");
        members.network.cut(2);
        members.turns.until("the second member to join again", || {
            members.network.joins_of(2) == 2
        });
        members.know_each_other();
        members.rest();

        world_put(&members.outside, "demo/out", b"outside");
        world_put(&members.first, "demo/a", b"inside");
        world_put(&members.second, "demo/b", b"back");
        members.turns.until("each put to be heard", || {
            !inside.lock().unwrap().is_empty() && wire.lock().unwrap().len() >= 2
        });
        members.rest();
        assert_eq!(keys(&inside), ["demo/a"]);
        let mut named = keys(&wire);
        named.sort();
        assert_eq!(named, ["myns/demo/a", "myns/demo/b"]);
        members.close();
    });
}

/// A get asks the group under the namespace, and is answered by the member that shares it and by
/// one that names the namespace whole, each reply read bare; a queryable of the bare key, outside
/// the namespace, is not asked, and one outside is answered under it. Turned red by a query, a
/// reply or a Final of the group sent as the session named it.
#[cfg(all(feature = "query", feature = "queryable"))]
#[test]
fn a_get_of_the_group_asks_and_is_answered_under_the_namespace() {
    use super::asked::{ask, serve};
    use wz_session_core::reply_sink::ReplyKind;

    each_seed(|seed| {
        let members = Members::open(seed, |config| config);
        serve(&members.second, "demo/q/**", b"within");
        serve(&members.outside, "demo/q/**", b"outside");
        serve(&members.outside, "myns/demo/whole/**", b"whole");
        members.rest();

        let replies = |asker: &EngineHold<WorldMember>, key: &str| {
            let (issued, seen) = ask(asker, key);
            assert_eq!(issued, Ok(1), "one leg: the group");
            members
                .turns
                .until("the leg to end", || seen.lock().unwrap().ended);
            let replies = seen.lock().unwrap().replies.clone();
            replies
        };
        assert_eq!(
            replies(&members.first, "demo/q/a"),
            [(ReplyKind::Put, "demo/q/a".to_owned(), b"within".to_vec())]
        );
        assert_eq!(
            replies(&members.first, "demo/whole/a"),
            [(ReplyKind::Put, "demo/whole/a".to_owned(), b"whole".to_vec())]
        );
        assert_eq!(
            replies(&members.outside, "myns/demo/q/a"),
            [(
                ReplyKind::Put,
                "myns/demo/q/a".to_owned(),
                b"within".to_vec()
            )]
        );
        members.close();
    });
}

/// A token declared on the group is announced and retracted under the namespace, told a member
/// that shares it by its bare key, and one outside the namespace is told to none of its members.
/// The Interest a liveliness subscriber asks the group with is under it too, answered by the
/// members' tokens held before it. Turned red by a declaration or an Interest of the group sent as
/// the session named it.
#[cfg(feature = "liveliness")]
#[test]
fn a_token_on_the_group_is_announced_and_retracted_under_the_namespace() {
    use super::alive::subscribe;
    use wz_session_core::declare::liveliness_sample::LivelinessSampleKind as Kind;

    each_seed(|seed| {
        let members = Members::open(seed, |config| config);
        let declare = |member: &EngineHold<WorldMember>, key: &str| {
            member
                .declare_entity_on_wire(
                    key,
                    WireKey::literal(),
                    None,
                    wz_capi_port::ListenerAsk::token(()),
                )
                .expect("the engine has liveliness")
                .id
        };
        let (_whole, wire) = subscribe(&members.outside, "**", false);
        let token = declare(&members.first, "demo/alive/one");
        declare(&members.outside, "demo/alive/out");
        members.rest();
        assert_eq!(
            *wire.lock().unwrap(),
            [(Kind::Put, "myns/demo/alive/one".to_owned())]
        );

        // Asked once the tokens stand, so the history answers for them.
        let (_bare, inside) = subscribe(&members.second, "demo/alive/**", true);
        members.turns.until("the token held before", || {
            !inside.lock().unwrap().is_empty()
        });
        members.first.undeclare_entity(token);
        members.turns.until("the token to go", || {
            inside.lock().unwrap().len() >= 2 && wire.lock().unwrap().len() >= 2
        });
        members.rest();
        assert_eq!(
            *inside.lock().unwrap(),
            [
                (Kind::Put, "demo/alive/one".to_owned()),
                (Kind::Delete, "demo/alive/one".to_owned()),
            ]
        );
        assert_eq!(
            wire.lock().unwrap()[1..],
            [(Kind::Delete, "myns/demo/alive/one".to_owned())]
        );
        members.close();
    });
}

/// On a group told the session's keyexprs, a key is declared under the namespace and a put names
/// it by its id alone, which the member that shares the namespace reads bare and one under none
/// whole. The CONTROL is the put's datagram, which names no key. Turned red by a declaration sent
/// as the session named it, or a put by an id put under the namespace a second time.
#[cfg(feature = "multicast-declarations")]
#[test]
fn a_key_declared_on_the_group_is_under_the_namespace_and_named_by_its_id() {
    use wz_capi_port::group::GroupDeclarations;
    use wz_capi_port::SessionApi;
    use wz_session_core::publish_options::PublishOptions;

    const KEY: &str = "demo/mapped/k";
    each_seed(|seed| {
        let members = Members::open(seed, |mut config| {
            config.groups[0].declarations = GroupDeclarations::Mapped;
            config
        });
        let inside = hear(&members.second, "demo/**");
        let wire = hear(&members.outside, "**");
        let held = members.first.acquire_keyexpr(KEY).expect("a row is free");
        members.rest();
        let since = members.network.datagrams.lock().unwrap().len();
        members
            .first
            .publish_on_wire_all(
                KEY,
                &WireKey::aliased_tail(crate::tests::held_mapping(&held), 0),
                b"by-id",
                &PublishOptions::put().with_locality(Locality::Remote),
            )
            .expect("a put the group carries");
        assert!(
            members.network.datagrams.lock().unwrap()[since..]
                .iter()
                .all(|(_, sent)| !sent.windows(KEY.len()).any(|at| at == KEY.as_bytes())),
            "CONTROL: the put names its key by the id"
        );
        members.turns.until("the put on both sides", || {
            !inside.lock().unwrap().is_empty() && !wire.lock().unwrap().is_empty()
        });
        members.rest();
        assert_eq!(keys(&inside), [KEY]);
        assert_eq!(keys(&wire), ["myns/demo/mapped/k"]);
        held.release(&*members.first);
        members.close();
    });
}

/// A write filter that asks the group asks under the namespace: a member's subscriber of the bare
/// key outside it opens nothing, and one of a member that shares it opens the filter. Turned red by
/// an Interest sent as the session named it, or by a member's declaration read outside the
/// namespace.
#[test]
fn a_write_filter_on_the_group_is_opened_within_the_namespace_alone() {
    use wz_capi_port::group::GroupDeclarations;
    use wz_capi_port::FilterPlane;

    each_seed(|seed| {
        let members = Members::open(seed, |mut config| {
            config.groups[0].declarations = GroupDeclarations::Mapped;
            config
        });
        let filter = members
            .first
            .declare_write_filter(
                FilterPlane::Subscribers,
                "demo/filtered",
                &WireKey::literal(),
                None,
                Locality::Remote,
                None,
            )
            .expect("a session with ids left declares")
            .id;
        let _outside = hear(&members.outside, "demo/**");
        members.rest();
        assert!(
            members.first.write_filter_active(filter),
            "a subscriber outside the namespace opens nothing"
        );
        let _inside = hear(&members.second, "demo/**");
        members.turns.until("the filter to open", || {
            !members.first.write_filter_active(filter)
        });
        members.close();
    });
}

/// A buffer put on a group of shared memory by a session under the namespace goes as its descriptor
/// still, and the member that shares the namespace hears the bytes the buffer holds. Turned red by a
/// message the namespace rewrites that loses its descriptor (`GroupTx::send_under`).
#[cfg(feature = "transport-shm")]
#[test]
#[cfg_attr(
    feature = "c-library-form",
    ignore = "the C library's form receives only what it lends"
)]
fn a_buffer_put_on_the_group_under_the_namespace_goes_as_its_descriptor() {
    use super::shared_memory::{members_of, put_buffer_among, shm_member, IN_BUFFER};

    let members = members_of(|member| within(shm_member(member, true)));
    assert_eq!(put_buffer_among(members), (vec![IN_BUFFER.to_vec()], false));
}

/// A put sent to every face or none leaves the group under the namespace, as the message its
/// promise is made for. Turned red by a promise asked for the key as the session named it
/// (`LinkLeg::promise_to`), or by a message put under the namespace twice.
#[cfg(wz_atomic_tx)]
#[test]
fn a_put_to_all_or_none_reaches_the_group_under_the_namespace() {
    use wz_capi_port::SessionApi;
    use wz_session_core::policy::{MultiRouteAtomicTx, SessionPolicy};
    use wz_session_core::publish_options::PublishOptions;

    each_seed(|seed| {
        let members = Members::open_under(
            seed,
            |config| config,
            || {
                let mut policy = SessionPolicy::defaults();
                policy
                    .select_multi_route_atomic_tx(MultiRouteAtomicTx::On)
                    .expect("the test build's domain holds every value");
                policy
            },
        );
        let inside = hear(&members.second, "demo/**");
        let wire = hear(&members.outside, "**");
        members
            .first
            .publish_on_wire_all(
                "demo/all",
                &WireKey::literal(),
                b"all",
                &PublishOptions::put()
                    .with_locality(Locality::Remote)
                    .with_atomic_tx(),
            )
            .expect("a put the group carries");
        members.turns.until("the put on both sides", || {
            !inside.lock().unwrap().is_empty() && !wire.lock().unwrap().is_empty()
        });
        members.rest();
        assert_eq!(keys(&inside), ["demo/all"]);
        assert_eq!(keys(&wire), ["myns/demo/all"]);
        members.close();
    });
}
