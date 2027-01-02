// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a session that holds the list hears of a member whose JOIN says none, whatever is lost of what
//! it sends: one that names keys by the numbers of the list and declares none of them, and one of
//! zenoh-pico, which declares each number of its own ahead of its first use. The one goes unheard for a
//! while and comes to be heard again; no value of the other is handed on under a key of the list; and
//! each value that arrived is handed on or counted. A group whose form vouches that its nodes share the
//! list hears the first from its JOIN on, through every loss. The member is written by hand.

use super::*;
use wz_session_core::frame_encode as frames;
use wz_session_core_test_support as fx;

const NODE: u8 = 9;

/// The list, and the keys a member that holds none gives the same numbers.
const LISTED: [&str; 3] = [KEY, "lab/listed/two", "lab/listed/three"];
const OWN: [&str; 3] = ["lab/own/one", "lab/own/two", "lab/own/three"];

/// The number of the `nth` key of either.
fn number(nth: usize) -> ExprId {
    nth as ExprId + 1
}

/// What the member is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    /// It holds the list and declares nothing. It ends an answer to an ask for tokens on a key alone.
    Listed,
    /// It holds the list and declares a subscriber by a number of it, unasked and at an ask for those on
    /// every key. It ends an answer to an ask for the keys members number on every key alone.
    ListedDeclares,
    /// It numbers its keys itself, and says each that stands ahead of the end of an answer to an ask for
    /// them.
    Stock,
}

impl Kind {
    const LISTS: [Self; 2] = [Self::Listed, Self::ListedDeclares];
}

/// Which of its two channels it sends on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Channel {
    Reliable,
    BestEffort,
}

/// The member, and what became of what it sent.
struct Silent<'w> {
    world: &'w World,
    session: Member,
    heard: Heard,
    kind: Kind,
    /// How many messages it sent on its reliable channel, and on the other.
    sent: [u64; 2],
    /// The numbers of [`OWN`] it holds a key by.
    holds: [bool; 3],
    /// Whether the session heard its JOIN.
    met: bool,
    /// How many values of it arrived, how many frames did before its JOIN, and how many declarations that
    /// name a key by its number.
    values: usize,
    early: usize,
    named: usize,
    /// How many asks for tokens it was made.
    for_tokens: usize,
}

impl<'w> Silent<'w> {
    /// A session that names its own keys as `names` says and hears the group's tokens or not, and a
    /// member of the kind `kind` that sent `sent` messages on each channel before.
    fn beside(world: &'w World, names: GroupKeyForm, tokens: bool, kind: Kind, sent: u64) -> Self {
        let listed = LISTED.iter().enumerate();
        let ids = KeyIds::new(listed.map(|(nth, key)| (number(nth), *key)));
        let told = GroupDeclarations::Entities;
        let session = world
            .try_open(1, names, Some(ids.expect("a list")), Vec::new(), told)
            .expect("the member joins");
        let heard = hear(&session, "lab/**");
        if tokens {
            let _ = hear_tokens(&session, "lab/**");
        }
        world.turns.for_ms(20);
        world.forget();
        Self {
            world,
            session,
            heard,
            kind,
            sent: [sent; 2],
            holds: [false; 3],
            met: false,
            values: 0,
            early: 0,
            named: 0,
            for_tokens: 0,
        }
    }

    fn joins(&mut self) {
        hand_in(
            &self.world.network,
            1,
            NODE,
            &beacon_past(NODE, None, self.sent),
        );
        self.met = true;
        self.world.turns.for_ms(20);
    }

    /// It sends what `frame` makes of its next number on `channel`, which arrives or not.
    fn sends(&mut self, channel: Channel, arrives: bool, frame: impl FnOnce(u64, bool) -> Vec<u8>) {
        let reliable = channel == Channel::Reliable;
        let sent = &mut self.sent[usize::from(!reliable)];
        let sn = *sent;
        *sent += 1;
        if arrives {
            hand_in(&self.world.network, 1, NODE, &frame(sn, reliable));
            self.early += usize::from(!self.met);
            self.world.turns.for_ms(10);
        }
    }

    fn declares(
        &mut self,
        arrives: bool,
        declare: wz_session_core::transport_profile::owned::DeclareOwned,
    ) {
        self.sends(Channel::Reliable, arrives, |sn, reliable| {
            frames::encode_frame_with_declare(sn, fx::stamped(declare), reliable)
        });
    }

    /// The `nth` key its numbers name.
    fn key(&self, nth: usize) -> &'static str {
        match self.kind {
            Kind::Stock => OWN[nth],
            Kind::Listed | Kind::ListedDeclares => LISTED[nth],
        }
    }

    /// It puts on its `nth` key, by its number, the text of that key.
    fn puts(&mut self, nth: usize, channel: Channel, arrives: bool) {
        self.values += usize::from(arrives);
        let push = build_push_aliased(number(nth), None, self.key(nth).as_bytes());
        self.sends(channel, arrives, |sn, reliable| {
            frames::encode_frame_with_push(sn, push.expect("a put"), reliable)
        });
    }

    /// The same put, reliably and in two fragments.
    fn puts_in_parts(&mut self, nth: usize) {
        self.values += 1;
        let push = build_push_aliased(number(nth), None, self.key(nth).as_bytes());
        let frame = frames::encode_frame_with_push(0, push.expect("a put"), true);
        // Past the head of the frame and its number, a byte each.
        let (first, rest) = frame[2..].split_at(4);
        for (part, first) in [(first, true), (rest, false)] {
            self.sends(Channel::Reliable, true, |sn, reliable| {
                frames::build_fragment_wire(sn, part, reliable, first, first, false, None)
            });
        }
    }

    /// It answers what it was asked since the last look, each of its messages arriving where `arrives`
    /// says so: how many asks it answered.
    fn answers(&mut self, mut arrives: impl FnMut() -> bool) -> usize {
        let mut answered = 0;
        for ask in asked_for(self.world) {
            self.for_tokens += usize::from(ask.tokens);
            let hears = match self.kind {
                Kind::Listed => ask.tokens && !ask.every,
                Kind::ListedDeclares => ask.keys && ask.every,
                Kind::Stock => true,
            };
            if !hears {
                continue;
            }
            answered += 1;
            if self.kind == Kind::ListedDeclares && ask.entities {
                let subscriber = fx::declare(fx::decl_subscriber(1, number(1), None));
                let arrives = arrives();
                self.named += usize::from(arrives);
                self.declares(arrives, fx::answering(subscriber, ask.id));
            }
            for (nth, key) in OWN.iter().enumerate() {
                if ask.keys && self.holds[nth] {
                    let own = fx::declare(fx::decl_kexpr(number(nth).into(), key));
                    self.declares(arrives(), fx::answering(own, ask.id));
                }
            }
            let end = fx::declare(fx::decl_final());
            self.declares(arrives(), fx::answering(end, ask.id));
        }
        answered
    }

    /// Turn until it was asked by the group, and answer.
    fn answers_next(&mut self, arrives: bool) {
        for turn in 1..500 {
            if self.answers(|| arrives) != 0 {
                return;
            }
            self.world.turns.for_ms(50);
            // It beacons within its lease.
            if turn % 50 == 0 {
                self.joins();
            }
        }
        panic!("{:?} is asked", self.kind);
    }

    /// It holds its `nth` key by a number of its own from here on, and says so.
    fn holds_key(&mut self, nth: usize, arrives: bool) {
        self.holds[nth] = true;
        let own = fx::declare(fx::decl_kexpr(number(nth).into(), OWN[nth]));
        self.declares(arrives, own);
    }

    /// How many of its values were handed on so far.
    fn heard(&self) -> usize {
        self.heard.lock().unwrap().len()
    }

    /// Each value handed on is under the key it was put on, and each that arrived was handed on or
    /// counted, beside such of its declarations as went unread.
    fn accounts(&self, case: &str) {
        for (key, put_on) in self.heard.lock().unwrap().iter() {
            assert_eq!(key.as_bytes(), put_on, "{case}: read under another key");
        }
        let counts = SessionApi::session_counts(&*self.session).expect("the session is open");
        let early = usize::try_from(counts.frames_refused).expect("a count");
        let unread = usize::try_from(counts.unread_key_dropped).expect("a count");
        assert_eq!(early, self.early, "{case}: the frames ahead of its JOIN");
        assert_eq!(counts.messages_dropped, 0, "{case}");
        let lost = self.values - self.heard();
        let counted = lost..=lost + self.named;
        assert!(counted.contains(&unread), "{case}: {unread} of {counted:?}");
    }
}

/// A member that names keys by the list is heard past the loss of its first value, or where it stood
/// before the session joined, once one answer of it to an ask for keys arrived whole, whether it ends one
/// kind of those asks or the other, and however many of its answers were lost; its best-effort values from
/// its next reliable one on, and through any loss after that. Until then each value is counted, for good
/// where every answer is lost. Turned red by an ask that such a node ends no answer to
/// (`MulticastDispatcher::asks_keys_of_all`), by a value read ahead of the answer (`PeerList::is_read`),
/// or by one that is neither handed on nor counted.
#[test]
fn a_member_that_names_by_the_list_is_heard_past_an_answer_with_no_key() {
    each_seed(|seed| {
        for (kind, sent, lost) in Kind::LISTS.into_iter().flat_map(|kind| {
            [(0, 0), (0, 1), (0, 2), (0, 7), (40, 0), (40, 1), (0, 9)]
                .map(|(sent, lost)| (kind, sent, lost))
        }) {
            let case = format!("{kind:?}, {sent} before, {lost} answers lost (seed {seed:#x})");
            let world = World::new(seed);
            let whole = GroupKeyForm::Whole;
            let mut member = Silent::beside(&world, whole, lost % 2 == 0, kind, sent);
            member.joins();
            if sent == 0 {
                member.puts(0, Channel::Reliable, false);
            }
            for _ in 0..lost {
                member.puts(0, Channel::Reliable, true);
                member.puts(1, Channel::BestEffort, true);
                member.answers_next(false);
                member.joins();
                assert_eq!(member.heard(), 0, "{case}");
            }
            if lost < 9 {
                member.puts(0, Channel::Reliable, true);
                member.answers_next(true);
                while member.answers(|| true) != 0 {}
                member.puts(0, Channel::BestEffort, true);
                assert_eq!(member.heard(), 0, "{case}: it may have overtaken a loss");
                member.puts(1, Channel::Reliable, true);
                member.puts(2, Channel::BestEffort, true);
                assert_eq!(member.heard(), 2, "{case}");
                member.puts(2, Channel::Reliable, false);
                member.puts(2, Channel::Reliable, true);
                member.puts(0, Channel::BestEffort, true);
                assert_eq!(member.heard(), 4, "{case}: a loss past that");
            }
            member.accounts(&case);
            close(&[&member.session]);
        }
    });
}

/// A value in fragments is what shows the list as one in a frame does: behind the member's answer it is
/// handed on, and the best-effort value after it too. Turned red by a rejoined message whose number is
/// read for nobody (`hear_what_shows`).
#[test]
fn a_value_in_fragments_shows_the_list_too() {
    each_seed(|seed| {
        let world = World::new(seed);
        let mut member = Silent::beside(&world, GroupKeyForm::Whole, true, Kind::Listed, 40);
        member.joins();
        member.puts_in_parts(0);
        assert_eq!(member.heard(), 0, "(seed {seed:#x})");
        member.answers_next(true);
        while member.answers(|| true) != 0 {}
        member.puts_in_parts(0);
        member.puts(1, Channel::BestEffort, true);
        assert_eq!(member.heard(), 2, "(seed {seed:#x})");
        member.accounts("in fragments");
        close(&[&member.session]);
    });
}

/// The values of a member whose first JOIN was lost are counted, and it is heard once the next was: at
/// once in a group whose form vouches for it, and in any other once it answered. Turned red by a frame
/// ahead of its sender's JOIN that is passed over in silence (`MulticastDispatcher::turned_away_head`).
#[test]
fn the_values_ahead_of_a_members_first_join_are_counted() {
    each_seed(|seed| {
        for names in [GroupKeyForm::Whole, GroupKeyForm::Shared] {
            let world = World::new(seed);
            let mut member = Silent::beside(&world, names, false, Kind::Listed, 0);
            for nth in 0..3 {
                hand_in(
                    &world.network,
                    1,
                    NODE,
                    &frames::encode_frame_with_push(
                        nth,
                        build_push_aliased(NUMBER, None, b"early").expect("a put"),
                        true,
                    ),
                );
                world.turns.for_ms(10);
            }
            (member.sent[0], member.early) = (3, 3);
            member.joins();
            member.puts(0, Channel::Reliable, true);
            let at_once = usize::from(names == GroupKeyForm::Shared);
            assert_eq!(member.heard(), at_once, "{names:?} (seed {seed:#x})");
            if names == GroupKeyForm::Whole {
                member.answers_next(true);
                while member.answers(|| true) != 0 {}
            }
            member.puts(0, Channel::Reliable, true);
            assert_eq!(member.heard(), at_once + 1, "{names:?} (seed {seed:#x})");
            member.accounts("ahead of its JOIN");
            close(&[&member.session]);
        }
    });
}

/// A member that had declared nothing yet ends an answer with no key, and shows by it nothing of a number
/// it declares later: where that declaration is lost, neither a value past the gap nor a best-effort one
/// that shows none is read by the list, and a value sent before the end of its answer shows nothing
/// either. The CONTROL is the same key once its declaration is heard. Turned red by any of the three taken
/// for the word of a node that holds the list (`PeerList::missed`, `PeerList::hears`).
#[test]
fn a_number_a_member_declares_past_its_answer_is_its_own() {
    each_seed(|seed| {
        for tokens in [false, true] {
            let world = World::new(seed);
            let whole = GroupKeyForm::Whole;
            let mut member = Silent::beside(&world, whole, tokens, Kind::Stock, 40);
            member.joins();
            // Its key stood, went, and its end is said once the answer was: no key is in the answer.
            member.puts(0, Channel::Reliable, true);
            member.answers_next(true);
            member.puts(1, Channel::BestEffort, true);
            while member.answers(|| true) != 0 {}
            let gone = fx::declare_envelope_undecl_kexpr(fx::undecl_kexpr(number(0).into()));
            member.declares(true, gone);
            assert_eq!(member.heard(), 0, "(seed {seed:#x})");

            member.holds_key(1, false);
            member.puts(1, Channel::BestEffort, true);
            member.puts(1, Channel::Reliable, true);
            member.puts(1, Channel::BestEffort, true);
            assert_eq!(member.heard(), 0, "(seed {seed:#x})");
            member.holds_key(2, true);
            member.puts(2, Channel::Reliable, true);
            assert_eq!(member.heard(), 1, "CONTROL (seed {seed:#x})");
            member.accounts("a member that numbers its keys");
            close(&[&member.session]);
        }
    });
}

/// Whatever is lost of what a member sends, in whatever order it declares, puts, takes back, answers and
/// beacons: each value handed on is under the key it was put on, each that arrived was handed on or
/// counted, and a member that names by the list is heard again once nothing more is lost. Turned red by
/// any number read on less than the member's whole answer and the unbroken run of its reliable numbers
/// since (`PeerList`).
#[test]
fn no_loss_has_a_member_read_under_another_key() {
    each_seed(|seed| {
        for (run, kind) in [Kind::Listed, Kind::ListedDeclares, Kind::Stock, Kind::Stock]
            .into_iter()
            .enumerate()
        {
            let case = format!("{kind:?}, run {run} (seed {seed:#x})");
            // A generator of its own (splitmix64): the world draws from the one of its seed.
            let mut state = seed ^ (run as u64) << 32;
            let mut draw = move |below: u64| {
                state = state.wrapping_add(0x9e37_79b9_7f4a_7c15);
                let mut mixed = state;
                mixed = (mixed ^ (mixed >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
                mixed = (mixed ^ (mixed >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
                (mixed ^ (mixed >> 31)) % below
            };
            let world = World::new(seed);
            // The word of a group's form is wrong of a member that numbers its keys itself.
            let shared = kind != Kind::Stock && draw(2) == 0;
            let names = [GroupKeyForm::Whole, GroupKeyForm::Shared][usize::from(shared)];
            let before = [0, 40][usize::from(draw(2) == 0)];
            let tokens = draw(2) == 0;
            let mut member = Silent::beside(&world, names, tokens, kind, before);
            // The number of a key that went is given no other, and its end is said behind what it still
            // answered.
            let mut gone = [false; 3];
            for _ in 0..60 {
                let arrives = draw(4) != 0;
                let nth = draw(3) as usize;
                let channel = [Channel::Reliable, Channel::BestEffort][usize::from(draw(3) == 0)];
                match draw(8) {
                    0 if arrives => member.joins(),
                    1 | 2 => {
                        member.answers(|| draw(4) != 0);
                    }
                    3 if kind == Kind::Stock && member.holds[nth] => {
                        (member.holds[nth], gone[nth]) = (false, true);
                        if draw(2) == 0 {
                            member.answers(|| draw(4) != 0);
                        }
                        let id = fx::undecl_kexpr(number(nth).into());
                        member.declares(arrives, fx::declare_envelope_undecl_kexpr(id));
                    }
                    _ if gone[nth] => {}
                    _ => {
                        if kind == Kind::Stock && !member.holds[nth] {
                            member.holds_key(nth, draw(4) != 0);
                        }
                        // One ahead of the JOIN counts as a frame, not as a value.
                        let values = member.values;
                        member.puts(nth, channel, arrives);
                        if !member.met {
                            member.values = values;
                        }
                    }
                }
            }
            member.accounts(&case);
            if shared {
                assert_eq!(
                    member.heard(),
                    member.values,
                    "{case}: read through every loss"
                );
            }
            if kind != Kind::Stock {
                let mut heard = member.heard();
                for turn in 0.. {
                    member.joins();
                    member.answers(|| true);
                    member.puts(0, Channel::Reliable, true);
                    if member.heard() > heard {
                        break;
                    }
                    heard = member.heard();
                    world.turns.for_ms(200);
                    assert!(turn < 100, "{case}: heard no more");
                }
                member.accounts(&case);
            }
            close(&[&member.session]);
        }
    });
}

/// A session whose keys go by the list names them to its group in full past a number of a member it met
/// late, which may be one the member declared before, until a number of it comes behind its whole answer.
/// The CONTROL is the member heard from its first message on, whose number shows the list at once. Turned
/// red by a number that shows the list of any other member (`PeerList::hears`), or by an answer that
/// leaves it unknown.
#[test]
fn a_member_met_late_is_named_in_full_past_a_number_of_its_own() {
    each_seed(|seed| {
        for (sent, answers, by_number) in [(0, false, true), (40, false, false), (40, true, true)] {
            let world = World::new(seed);
            let shared = GroupKeyForm::Shared;
            let mut member = Silent::beside(&world, shared, true, Kind::Listed, sent);
            member.joins();
            member.puts(0, Channel::Reliable, true);
            if answers {
                member.answers_next(true);
                while member.answers(|| true) != 0 {}
            }
            member.puts(0, Channel::Reliable, true);
            world.opened();
            member.joins();
            let case = format!("{sent} before, answers: {answers} (seed {seed:#x})");
            assert_eq!(world.by_number(&member.session, 1), by_number, "{case}");
            member.accounts(&case);
            close(&[&member.session]);
        }
    });
}

/// The end of a member's answer that arrives ahead of its first JOIN is no word of what it declares after
/// it: the declaration of a number is lost behind the JOIN, and the values named by it are counted, each
/// and all, under no key of the list. The CONTROL is the member whose JOIN is heard first. Turned red by
/// a member met whole whose next loss takes nothing back (`PeerList::missed`).
#[test]
fn an_answer_ahead_of_a_members_join_shows_nothing_of_a_number_lost_behind_it() {
    each_seed(|seed| {
        for ahead in [false, true] {
            let world = World::new(seed);
            let whole = GroupKeyForm::Whole;
            let mut member = Silent::beside(&world, whole, false, Kind::Stock, 0);
            if !ahead {
                member.joins();
            }
            let end = fx::declare(fx::decl_final());
            member.declares(true, fx::answering(end, 1));
            if ahead {
                member.joins();
            }
            member.holds_key(0, false);
            for _ in 0..20 {
                member.puts(0, Channel::Reliable, true);
            }
            let case = format!("answered ahead: {ahead} (seed {seed:#x})");
            assert_eq!(member.heard(), 0, "{case}");
            member.accounts(&case);
            // It says its key in answer to the ask the drops brought, and is heard on it.
            member.answers_next(true);
            while member.answers(|| true) != 0 {}
            member.puts(0, Channel::Reliable, true);
            assert_eq!(member.heard(), 1, "{case}");
            member.accounts(&case);
            close(&[&member.session]);
        }
    });
}

/// A session that hears no tokens asks its group for none while nothing is lost: not of a member met late
/// whose first value comes in the turn of its JOIN, before any ask, and not later as it beacons and puts.
/// One that numbers its keys itself is heard once it answered, and so is one that holds the list and ends
/// an answer to an ask for keys. The CONTROLs are the member that ends none of those, and one whose answer
/// is lost, each asked for tokens then. Turned red by a value dropped that brings the ask for tokens on by
/// itself (`PeerList::is_mute`): two nodes of zenoh-pico that answer it with a token by one id have a third
/// open its transport anew.
#[test]
fn a_group_nothing_is_lost_in_is_asked_for_no_tokens() {
    each_seed(|seed| {
        for (kind, sent, loses, asks) in [
            (Kind::Stock, 40, false, false),
            (Kind::Stock, 0, false, false),
            (Kind::ListedDeclares, 40, false, false),
            (Kind::Listed, 0, false, false),
            (Kind::Listed, 40, false, true),
            (Kind::Stock, 40, true, true),
        ] {
            let case = format!("{kind:?}, {sent} before, loses: {loses} (seed {seed:#x})");
            let world = World::new(seed);
            let whole = GroupKeyForm::Whole;
            let mut member = Silent::beside(&world, whole, false, kind, sent);
            // Its key stood before this session joined, but where it says each word to it.
            member.holds[0] = kind == Kind::Stock && sent != 0;
            hand_in(
                &world.network,
                1,
                NODE,
                &beacon_past(NODE, None, member.sent),
            );
            member.met = true;
            if kind == Kind::Stock && sent == 0 {
                member.holds_key(0, true);
            }
            member.puts(0, Channel::Reliable, true);
            let mut answered = false;
            for turn in 1..=200 {
                let arrives = !loses || answered;
                answered |= member.answers(|| arrives) != 0;
                world.turns.for_ms(50);
                if turn % 10 == 0 {
                    member.puts(0, Channel::Reliable, true);
                }
                if turn % 50 == 0 {
                    member.joins();
                }
            }
            assert_eq!(
                member.for_tokens != 0,
                asks,
                "{case}: {}",
                member.for_tokens
            );
            member.puts(0, Channel::Reliable, true);
            let before = member.heard();
            member.puts(0, Channel::Reliable, true);
            assert_eq!(member.heard(), before + 1, "{case}");
            member.accounts(&case);
            close(&[&member.session]);
        }
    });
}

/// The tokens a group is asked for, in the order it is: the id of each ask, whether it is for the keys its
/// members number, and the key it is for the tokens on.
fn asks_in_turn(world: &World) -> Vec<(u64, bool, Option<String>)> {
    use wz_codecs::declare::DeclareVariantIn;
    use wz_session_core::network_message::NetworkMessage;
    use wz_session_core::wireexpr_resolve::id_and_suffix;

    let mut asks = Vec::new();
    for (_, datagram) in asked_by_first(world) {
        // The key is declared ahead of the ask that names it by its number.
        let mut names = None;
        walk_datagram(&datagram, |message| match message {
            Some(NetworkMessage::Declare(declare)) => {
                if let DeclareVariantIn::CodecZenohDeclKexpr(named) = &declare.body {
                    names = id_and_suffix(&named.keyexpr.body).1.map(String::from);
                }
            }
            Some(NetworkMessage::Interest(ask)) if ask.c() => {
                let body = wz_session_core::interest_build::interest_body(&ask.header_c_or_f);
                if let Some(body) = body {
                    let on = names.clone().filter(|_| body.to());
                    asks.push((ask.interest_id, body.ke(), on));
                }
            }
            _ => {}
        });
    }
    asks
}

/// The datagrams member 1 of `world` sent since the last look.
fn asked_by_first(world: &World) -> Vec<(u8, Vec<u8>)> {
    let mut datagrams = world.network.datagrams.lock().unwrap();
    datagrams.drain(..).filter(|(by, _)| *by == 1).collect()
}

/// A token on a key with a chunk no wildcard stands for, which its member names by a number of its own said
/// before the session joined: the session asks for the numbers ahead of the tokens on that key, so the
/// answer is read where it comes first, and the token is told there once and no more. Turned red by the
/// numbers asked for with the tokens on every key alone (`Groups::ask_returned`), whose answer comes
/// behind this one.
#[test]
fn a_token_by_a_number_on_a_key_no_wildcard_meets_is_read_as_it_is_first_said() {
    const APART: &str = "lab/@apart/token";
    each_seed(|seed| {
        let world = World::new(seed);
        let whole = GroupKeyForm::Whole;
        let mut member = Silent::beside(&world, whole, false, Kind::Stock, 40);
        let told = hear_tokens(&member.session, "lab/@apart/**");
        world.turns.for_ms(20);
        world.forget();
        member.joins();
        let mut for_both = 0;
        for turn in 1..=200 {
            for (id, keys, tokens) in asks_in_turn(&world) {
                if keys {
                    let own = fx::declare(fx::decl_kexpr(number(0).into(), APART));
                    member.declares(true, fx::answering(own, id));
                }
                if tokens.is_some_and(|on| on.contains('@')) {
                    for_both += 1;
                    let token = fx::declare(fx::decl_token(1, number(0), None));
                    member.declares(true, fx::answering(token, id));
                }
                let end = fx::declare(fx::decl_final());
                member.declares(true, fx::answering(end, id));
            }
            world.turns.for_ms(50);
            if turn % 50 == 0 {
                member.joins();
            }
        }
        let case = format!("seed {seed:#x}");
        assert!(for_both != 0, "CONTROL: asked for the token, {case}");
        let there = (LivelinessSampleKind::Put, APART.to_owned());
        assert_eq!(*told.lock().unwrap(), [there], "{case}");
        let counts = SessionApi::session_counts(&*member.session).expect("the session is open");
        assert_eq!(counts.unread_key_dropped, 0, "{case}");
        close(&[&member.session]);
    });
}

/// A member that ends a current ask for tokens that asks for more beside them, on a key or for the
/// keys too, and answers no other, is heard by the numbers of the list where its first value is
/// numbered past what its JOIN said, beside a session that declares no token listener and where the
/// member says no second JOIN. Turned red by a value dropped that brings no ask
/// Have `member` say a JOIN of an hour's lease, after what it has put so far: it says no other.
fn joins_for_an_hour(world: &World, member: &mut Silent) {
    let mut params = params(NODE);
    params.lease_ms = 3_600_000;
    let mut tx = MulticastTxConduits::new(mask_from_res(params.seq_num_res));
    for (sent, reliable) in member.sent.into_iter().zip([true, false]) {
        for _ in 0..sent {
            tx.mint(wz_session_core::qos::Priority::DEFAULT, reliable);
        }
    }
    let mut out = [0; JOIN_MAX_BYTES];
    let len =
        encode_join_saying(&params, &tx, &JoinSays::default(), &mut out).expect("the JOIN fits");
    world.forget();
    hand_in(&world.network, 1, NODE, &out[..len]);
    member.met = true;
}

/// (`MulticastDispatcher::number_unread`).
#[test]
fn a_member_that_ends_only_asks_for_tokens_and_more_is_heard_by_the_list() {
    let red = Mutex::new(Vec::new());
    each_seed(|seed| {
        for (early, skip) in [0, 10]
            .into_iter()
            .flat_map(|early| [0u64, 1, 5].map(|skip| (early, skip)))
        {
            let world = World::new(seed);
            let whole = GroupKeyForm::Whole;
            let mut member = Silent::beside(&world, whole, false, Kind::Listed, 5_000);
            let mut asked = Vec::new();
            for _ in 0..early {
                member.puts(0, Channel::Reliable, true);
                world.turns.for_ms(90);
            }
            joins_for_an_hour(&world, &mut member);
            member.sent[0] += skip;
            for turn in 1..=250 {
                member.puts(0, Channel::Reliable, true);
                for ask in asked_for(&world) {
                    asked.push(format!(
                        "{turn}:{}{}{}{}",
                        if ask.keys { "k" } else { "" },
                        if ask.entities { "s" } else { "" },
                        if ask.tokens { "t" } else { "" },
                        if ask.every { "*" } else { "" }
                    ));
                    if ask.tokens && (ask.keys || !ask.every) {
                        let end = fx::declare(fx::decl_final());
                        member.declares(true, fx::answering(end, ask.id));
                    }
                }
                world.turns.for_ms(90);
            }
            if member.heard() < 200 {
                let counts =
                    SessionApi::session_counts(&*member.session).expect("the session is open");
                red.lock().unwrap().push(format!(
                    "early {early}, skip {skip}: {} heard, {} unread, asks {asked:?} (seed {seed:#x})",
                    member.heard(),
                    counts.unread_key_dropped
                ));
            }
            close(&[&member.session]);
        }
    });
    let red = red.into_inner().unwrap();
    assert!(red.is_empty(), "{}", red.join("\n"));
}

/// A member that answers no ask is asked again while its values go on being dropped, each ask
/// further from the one before up to a beat of the session's lease, and no closer from then on.
/// Turned red by an ask made for each value dropped (`MulticastDispatcher::takes_ask`), or by asks
/// that stop while values are still dropped (`MulticastDispatcher::number_unread`).
#[test]
fn a_silent_member_that_answers_no_ask_is_asked_no_closer_than_a_beat() {
    each_seed(|seed| {
        let world = World::new(seed);
        let whole = GroupKeyForm::Whole;
        let mut member = Silent::beside(&world, whole, false, Kind::Listed, 5_000);
        joins_for_an_hour(&world, &mut member);
        member.sent[0] += 1;
        let mut asked = Vec::new();
        for turn in 1..=250u32 {
            member.puts(0, Channel::Reliable, true);
            if asked_for(&world).iter().any(|ask| ask.tokens) {
                asked.push(turn);
            }
            world.turns.for_ms(90);
        }
        // Turns are near 100 ms apart, and a beat of the lease is 1250 ms.
        let settled: Vec<u32> = asked.iter().copied().filter(|turn| *turn > 40).collect();
        let apart = settled.windows(2).map(|two| two[1] - two[0]).min();
        assert!(
            apart.is_some_and(|turns| turns >= 11) && asked.last() > Some(&225),
            "asked for tokens at {asked:?} (seed {seed:#x})"
        );
        close(&[&member.session]);
    });
}
