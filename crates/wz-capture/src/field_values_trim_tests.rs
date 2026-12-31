// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The values door at the ceiling: a list that lets go of its oldest message for
//! every one that arrives. A call still folds what arrived and nothing else, a key
//! declared in a row that is gone is still known, and what went before a cursor or
//! a walk reached it is told and not left out in silence.

use alloc::string::String;
use alloc::vec::Vec;

use crate::agg::tests::{multilink_session_in, undeclare_kexpr};
use crate::agg::{absorb_every_declaration, KeyexprSpaces, UnresolvedCause};
use crate::datagram_tests::{frame_carrying, push, sender_space, tcp_packet, udp_packet};
use crate::exchange::tests::declare_kexpr;
use crate::field_values::{field_values_since, of_every_message, ValuesAsk, ValuesMemory};
use crate::field_values_tests::{declarations, pose};
use crate::fields_json::RowCoordinates;
use crate::filter::Filter;
use crate::link::{FlowKey, LINKTYPE_ETHERNET};
use crate::segment_row_tests::piece;
use crate::selection_since_tests::framed;
use crate::taken_ids::TakenIds;
use crate::{Dissection, DissectionLimits, E2eMemory};

/// How many messages the list keeps.
const KEPT: usize = 6;

/// The one list's rows numbered as a live handle numbers them: from 1 in the order
/// produced, and a row the list let go of has a number no more.
struct Handle {
    first_held: u64,
    produced: u64,
}

impl Handle {
    fn of(d: &Dissection) -> Self {
        let (_, list) = d.message_lists().next().expect("the flow's list");
        Self {
            first_held: list.produced() - list.len() as u64,
            produced: list.produced(),
        }
    }
}

impl RowCoordinates for Handle {
    fn list_id(&self, _list: usize) -> Option<u64> {
        Some(1)
    }

    fn scouting_list_id(&self, _flow: &FlowKey) -> Option<u64> {
        None
    }

    fn row_seq(&self, _list: usize, produced: u64) -> Option<u64> {
        (self.first_held..self.produced)
            .contains(&produced)
            .then_some(produced + 1)
    }

    fn held_seq_ranges(&self) -> Option<Vec<(u64, u64)>> {
        Some(Vec::from([(self.first_held + 1, self.produced)]))
    }
}

/// One flow under a ceiling, and the values door asked of it.
struct Tap {
    d: Dissection,
    /// Where the next segment begins, for a flow that is a TCP stream.
    stream: Option<u32>,
    packets: usize,
    values: ValuesMemory,
    judge: E2eMemory,
}

impl Tap {
    fn new() -> Self {
        Self::under(DissectionLimits {
            frames_per_flow: Some(KEPT),
            ..DissectionLimits::default()
        })
    }

    fn under(limits: DissectionLimits) -> Self {
        Self {
            d: Dissection::with_limits(limits),
            stream: None,
            packets: 0,
            values: ValuesMemory::new(),
            judge: E2eMemory::new(),
        }
    }

    /// One record alone in a Frame, from the low end.
    fn send(&mut self, record: &[u8]) {
        let message = frame_carrying(record);
        let packet = match &mut self.stream {
            Some(seq) => {
                let unit = framed(&message);
                let at = *seq;
                *seq += unit.len() as u32;
                tcp_packet(at, &unit)
            }
            None => udp_packet([10, 0, 0, 1], 43210, [10, 0, 0, 2], 7447, &message),
        };
        self.d.push_packet_at(
            LINKTYPE_ETHERNET,
            self.packets,
            Some(self.packets as u64),
            &packet,
        );
        self.packets += 1;
    }

    /// A pose under the key id 7.
    fn pose(&mut self, x: i64) {
        self.send(&push(sender_space(7, None), &pose(x, 0.5)));
    }

    /// The values of path `paths` in the window `after..=through`.
    fn ask(&mut self, text: &str, paths: &str, after_seq: u64, through_seq: u64) -> String {
        self.ask_of(text, "", paths, (after_seq, through_seq))
    }

    /// [`Self::ask`] of the records `selector` picks.
    fn ask_of(
        &mut self,
        text: &str,
        selector: &str,
        paths: &str,
        (after_seq, through_seq): (u64, u64),
    ) -> String {
        let filter = match selector {
            "" => Filter::any(),
            text => Filter::parse(text).expect("parses"),
        };
        field_values_since(
            &self.d,
            &Handle::of(&self.d),
            ValuesAsk {
                declarations: text,
                selector,
                filter: &filter,
                asked: &of_every_message(paths),
                limit: crate::value_limit::ValueLimit::NONE,
                after_seq,
                through_seq,
            },
            &mut self.values,
            &mut self.judge,
            None,
        )
        .expect("a document")
    }
}

#[test]
fn a_call_at_the_ceiling_folds_what_arrived_and_knows_the_key_a_gone_row_declared() {
    let text = declarations();
    let mut tap = Tap::new();
    tap.send(&declare_kexpr(7, "demo/pose"));
    let mut cursor = 0;
    let mut settled = 0;
    for step in 1..=40i64 {
        for part in 0..2 {
            tap.pose(step * 10 + part);
        }
        let through = tap.packets as u64;
        let doc = tap.ask(&text, "1", cursor, through);
        for part in 0..2 {
            let value = alloc::format!("\"typed_value\":{},", step * 10 + part);
            assert!(doc.contains(&value), "step {step}: {doc}");
        }
        assert_eq!(doc.matches("\"keyexpr\":\"demo/pose\"").count(), 2, "{doc}");
        assert_eq!(
            tap.values.stats().messages_folded,
            through,
            "step {step}: each message is folded once"
        );
        cursor = through;
        // What the memory keeps follows what the list holds, not what passed it.
        match step {
            10 => settled = tap.values.memory(),
            11.. => assert_eq!(tap.values.memory(), settled, "step {step}"),
            _ => {}
        }
    }
    let (walk, nodes) = (tap.values.stats(), tap.values.node_stats());
    assert_eq!(
        (walk.restarts, nodes.restarts),
        (1, 1),
        "{walk:?} {nodes:?}"
    );
    assert_eq!(nodes.messages_folded, tap.packets as u64);
}

#[test]
fn a_window_says_how_many_of_its_rows_went_before_the_cursor_reached_them() {
    let text = declarations();
    let mut tap = Tap::new();
    tap.send(&declare_kexpr(7, "demo/pose"));
    for x in 0..5 {
        tap.pose(x);
    }
    // Walked and not passed: the window ends at the second row of six.
    let first = tap.ask(&text, "1", 0, 2);
    assert!(first.contains("\"rows_trimmed\":0,"), "{first}");
    assert_eq!(first.matches("\"seq\":").count(), 1, "{first}");
    // Four more take rows 1 to 4: 3 and 4 were walked, and are in the next window.
    for x in 5..9 {
        tap.pose(x);
    }
    let next = tap.ask(&text, "1", 2, 7);
    assert!(
        next.contains(
            "\"window\":{\"after_seq\":2,\"through_seq\":7,\"rows_trimmed\":2,\"continued\":true}"
        ),
        "{next}"
    );
    assert_eq!(next.matches("\"seq\":").count(), 3, "{next}");
    assert_eq!(tap.values.held(), KEPT, "the payloads of gone rows go too");
    // Ten more: rows no walk took are counted alike.
    for x in 9..19 {
        tap.pose(x);
    }
    let last = tap.ask(&text, "1", 7, 20);
    assert!(last.contains("\"rows_trimmed\":7,"), "{last}");
    assert_eq!(last.matches("\"seq\":").count(), KEPT, "{last}");
    assert_eq!(tap.values.stats().restarts, 1);
}

#[test]
fn a_message_whose_first_piece_went_is_joined_when_a_walk_took_it_and_told_when_none_did() {
    let text = crate::segment_row_tests::declarations("demo/**=json");
    let large = |range| push(sender_space(0, Some("demo/large")), &piece(1, 1, range));
    let other = push(sender_space(0, Some("demo/other")), b"{}");
    for walked in [true, false] {
        let mut tap = Tap::new();
        tap.send(&large(0..4));
        if walked {
            let first = tap.ask(&text, "$.temp", 0, 1);
            assert!(first.contains("\"front_trimmed\":false"), "{first}");
        }
        for _ in 0..KEPT {
            tap.send(&other);
        }
        tap.send(&large(4..11));
        let seq = tap.packets as u64;
        let doc = tap.ask(&text, "$.temp", seq - 1, seq);
        assert_eq!(doc.contains("\"state\":\"decoded\""), walked, "{doc}");
        let said = alloc::format!("\"front_trimmed\":{},", !walked);
        assert!(doc.contains(&said), "walked {walked}: {doc}");
    }
}

/// A walk begun again (another selector, a cursor behind the last) reads what is
/// held, and knows the ids the rows no longer held declared, as of where each
/// declaration stood: the id is bound to one key and then to another.
#[test]
fn a_walk_begun_again_knows_the_keys_the_one_before_it_read() {
    let text = declarations();
    let mut tap = Tap::new();
    tap.send(&declare_kexpr(7, "demo/pose"));
    tap.pose(1);
    let first = tap.ask(&text, "1", 0, 2);
    assert_eq!(first.matches("\"typed_value\":").count(), 1, "{first}");
    for x in 2..9 {
        tap.pose(x);
    }
    let through = tap.packets as u64;
    let _ = tap.ask(&text, "1", 2, through);
    let want = tap.ask(&text, "1", 0, through);
    assert_eq!(want.matches("\"typed_value\":").count(), KEPT, "{want}");
    let other = tap.ask_of(&text, "key == demo/pose", "1", (0, through));
    assert_eq!(
        other, want,
        "the key of every record picked is the declared one"
    );
    assert_eq!(tap.values.stats().restarts, 3, "one for each walk begun");

    // The rows of a new binding are held and read again: said once, in force
    // from where it was made, and the older one before it.
    tap.send(&declare_kexpr(7, "demo/other"));
    tap.pose(9);
    let through = tap.packets as u64;
    let _ = tap.ask(&text, "1", through, through);
    let again = tap.ask_of(&text, "key == demo/pose", "1", (0, through));
    assert_eq!(
        again.matches("\"typed_value\":").count(),
        KEPT - 2,
        "{again}"
    );
}

/// The keys the records of `doc` were read under, in their order.
fn keys(doc: &str) -> Vec<&str> {
    doc.split("\"keyexpr\":")
        .skip(1)
        .map(|rest| rest.split(',').next().expect("a value"))
        .collect()
}

/// A sender that declares its one id anew for every message: a walk begun at any
/// moment reads every row still held under the key it was sent under, the oldest
/// one's declaration being gone with the ceiling and the next one's not, and the
/// keys nobody can read any more are let go of.
#[test]
fn an_id_declared_again_and_again_names_the_key_of_each_row_held_and_no_more_is_kept() {
    const NAMES: [&str; 3] = ["demo/a", "demo/b", "demo/c"];
    let text = declarations().replace("\ndemo/pose=", "\ndemo/*=");
    let mut tap = Tap::new();
    // The key each row was sent under, none for a declaration.
    let mut sent: Vec<Option<&str>> = Vec::new();
    let mut edges = [0, 0];
    let mut most = 0;
    for step in 0..1_200usize {
        let name = NAMES[step % 3];
        tap.send(&declare_kexpr(7, name));
        sent.push(None);
        // One message to three, so that the ceiling falls now before a declaration
        // and now after it.
        for _ in 0..1 + step % 3 {
            // Never the zero a writer leaves out.
            tap.pose(step as i64 + 1);
            sent.push(Some(name));
        }
        // Another selector than the last call's, so every call begins its walk.
        let selector = ["", "kind == put"][step % 2];
        let doc = tap.ask_of(&text, selector, "1", (0, tap.packets as u64));
        assert!(doc.contains("\"continued\":false}"), "{doc}");
        let held = &sent[sent.len().saturating_sub(KEPT)..];
        let read: Vec<String> = held
            .iter()
            .flatten()
            .map(|name| alloc::format!("\"{name}\""))
            .collect();
        assert_eq!(keys(&doc), read, "step {step}");
        edges[usize::from(held[0].is_some())] += 1;
        most = most.max(tap.values.superseded_key_ids());
    }
    assert!(edges[0] > 100 && edges[1] > 100, "{edges:?}");
    assert!((200..=300).contains(&most), "{most} bindings were kept");
}

/// The selection and the census doors, asked under a selector they were not asked
/// under before, know the id a gone row declared.
#[test]
fn a_new_selector_of_the_other_doors_knows_the_key_a_gone_row_declared() {
    let mut tap = Tap::new();
    tap.send(&declare_kexpr(7, "demo/pose"));
    let mut census = crate::CensusMemory::new();
    let mut said = crate::selection_json::SelectionMemories::default();
    let selectors = ["key == demo/pose", "key == demo/**", "", "kind == put"];
    for (step, selector) in selectors.iter().cycle().take(40).enumerate() {
        tap.pose(step as i64);
        let filter = match *selector {
            "" => Filter::any(),
            text => Filter::parse(text).expect("parses"),
        };
        let doc = crate::census_json::census_json_where_resumable(&tap.d, &filter, &mut census);
        assert!(doc.contains("\"unresolved\":[]"), "step {step}: {doc}");
        assert!(doc.contains("\"demo/pose\""), "step {step}: {doc}");
        let doc = crate::selection_json::selection_since_json_coordinated(
            &tap.d,
            &filter,
            None,
            &Handle::of(&tap.d),
            crate::selection_json::SelectionWindow {
                after_seq: 0,
                through_seq: tap.packets as u64,
            },
            said.for_selector(selector, None),
        );
        let poses = (step + 1).min(KEPT);
        let named = doc.matches("\"selected\":\"yes\"").count();
        assert_eq!(
            named,
            if selector.is_empty() { 0 } else { poses },
            "step {step}: {doc}"
        );
    }
}

/// An id declared anew in a row the ceiling takes before any door reads it: the
/// rows after it are read under the new key by the doors that go on, by the ones
/// that begin, and never under the key those that go on had read. The ceiling
/// falls right before the declaration, right after it, and further on; it is a
/// flow's own or the capture's, and the flow is of datagrams or a stream.
#[test]
fn a_declaration_a_ceiling_took_unread_names_the_rows_after_it() {
    let text = declarations().replace("\ndemo/pose=", "\ndemo/*=");
    let of_the_flow = DissectionLimits {
        frames_per_flow: Some(KEPT),
        ..DissectionLimits::default()
    };
    let of_the_capture = DissectionLimits {
        frames_total: Some(KEPT),
        ..DissectionLimits::default()
    };
    let taps = [
        (of_the_flow, None),
        (of_the_flow, Some(1000)),
        (of_the_capture, None),
        (of_the_capture, Some(1000)),
    ];
    for (poses, (limits, stream)) in (KEPT - 1..KEPT + 3).flat_map(|n| taps.map(|tap| (n, tap))) {
        let mut tap = Tap {
            stream,
            ..Tap::under(limits)
        };
        let mut census = crate::CensusMemory::new();
        let mut said = crate::selection_json::SelectionMemories::default();
        let picks = Filter::parse("key == demo/b").expect("parses");
        // The rows the values door reads under `name` and all it writes, and those
        // a selection of the second key picks. The censuses are asserted here.
        let mut read = |tap: &mut Tap, name: &str, census: &mut crate::CensusMemory| {
            let through = tap.packets as u64;
            let values = tap.ask(&text, "1", 0, through);
            let selection = crate::selection_json::selection_since_json_coordinated(
                &tap.d,
                &picks,
                None,
                &Handle::of(&tap.d),
                crate::selection_json::SelectionWindow {
                    after_seq: 0,
                    through_seq: through,
                },
                said.for_selector("key == demo/b", None),
            );
            let went_on =
                crate::census_json::census_json_where_resumable(&tap.d, &Filter::any(), census);
            let begun = crate::census_json::census_json_where(&tap.d, &Filter::any());
            for doc in [&went_on, &begun] {
                assert!(doc.contains("\"unresolved\":[]"), "{poses} poses: {doc}");
                assert!(
                    doc.contains(&alloc::format!("\"{name}\"")),
                    "{poses} poses: {doc}"
                );
            }
            assert!(!values.contains("keyexpr_unresolved"), "{values}");
            (
                keys(&values)
                    .iter()
                    .filter(|key| key.trim_matches('"') == name)
                    .count(),
                keys(&values).len(),
                selection.matches("\"selected\":\"yes\"").count(),
            )
        };
        tap.send(&declare_kexpr(7, "demo/a"));
        tap.pose(1);
        assert_eq!(read(&mut tap, "demo/a", &mut census), (1, 1, 0));
        tap.send(&declare_kexpr(7, "demo/b"));
        for x in 0..poses {
            tap.pose(x as i64 + 2);
        }
        let held = poses.min(KEPT);
        assert_eq!(
            read(&mut tap, "demo/b", &mut census),
            (held, held, held),
            "{poses} poses after the declaration"
        );
    }
}

/// `DeclKexpr`: bind `id` to `suffix` after what the id `base` names.
fn declare_alias(id: u64, base: u16, suffix: &'static str) -> Vec<u8> {
    wz_codecs::lent::Declare {
        body: wz_codecs::lent::DeclareVariant::CodecZenohDeclKexpr(wz_codecs::lent::DeclKexpr {
            header: wz_session_core::wire_const::D_MID_KEXPR
                | wz_session_core::wire_const::FLAG_D_N,
            id,
            keyexpr: sender_space(base, Some(suffix)),
            extensions: Default::default(),
        }),
        ..Default::default()
    }
    .encode_to_vec()
}

/// What makes an id name another key, or none, does so for the rows after it,
/// whether its row is held or a ceiling took it unread: another id's key and more,
/// an id nothing declared, and a withdrawal.
#[test]
fn an_id_a_ceiling_took_unread_names_what_it_was_made_to_and_never_what_it_had() {
    let text = declarations().replace("\ndemo/pose=", "\ndemo/*=");
    let cases: [(&[Vec<u8>], Option<&str>); 3] = [
        (
            &[declare_kexpr(5, "demo"), declare_alias(7, 5, "/b")],
            Some("\"demo/b\""),
        ),
        (&[declare_alias(7, 99, "/b")], None),
        (&[undeclare_kexpr(7)], None),
    ];
    for (case, (made, name)) in cases.into_iter().enumerate() {
        for poses in [2, KEPT, KEPT + 3] {
            let mut tap = Tap::new();
            tap.send(&declare_kexpr(7, "demo/a"));
            tap.pose(1);
            let first = tap.ask(&text, "1", 0, 2);
            assert_eq!(keys(&first), ["\"demo/a\""], "{first}");
            for record in made {
                tap.send(record);
            }
            let from = tap.packets as u64;
            for x in 0..poses {
                tap.pose(x as i64 + 2);
            }
            let through = tap.packets as u64;
            let held = poses.min(KEPT);
            // Going on, and begun by another selector.
            for selector in ["", "kind == put"] {
                let doc = tap.ask_of(&text, selector, "1", (from, through));
                let unknown = doc.matches("keyexpr_unresolved").count();
                match name {
                    Some(name) => {
                        assert_eq!(keys(&doc), alloc::vec![name; held], "case {case}: {doc}");
                        assert_eq!(unknown, 0, "case {case}: {doc}");
                    }
                    None => assert_eq!(unknown, held, "case {case}, {poses} poses: {doc}"),
                }
                assert!(!doc.contains("demo/a"), "case {case}: {doc}");
            }
        }
    }
}

/// How many declarations of gone rows the lists keep.
fn declarations_kept(d: &Dissection) -> usize {
    d.taken_ids()
        .map(|taken| taken.declarations_from(0).len())
        .sum()
}

/// An id declared again and again while no door reads: what is kept of the gone
/// rows does not grow with them. A reader that stopped before an id was withdrawn
/// does not read it under the key it had, though that word is kept no more.
#[test]
fn a_reader_left_far_behind_reads_an_id_withdrawn_since_as_unknown() {
    let text = declarations().replace("\ndemo/pose=", "\ndemo/*=");
    let mut tap = Tap::new();
    tap.send(&declare_kexpr(7, "demo/a"));
    tap.pose(1);
    assert_eq!(keys(&tap.ask(&text, "1", 0, 2)), ["\"demo/a\""]);
    tap.send(&undeclare_kexpr(7));
    let mut most = 0;
    for step in 0..1_000 {
        tap.send(&declare_kexpr(8, ["demo/b", "demo/c"][step % 2]));
        most = most.max(declarations_kept(&tap.d));
    }
    assert!((200..=300).contains(&most), "{most} declarations were kept");
    let withdrawn = tap.d.taken_ids().any(|taken| taken.left_out().produced > 2);
    assert!(withdrawn, "the withdrawal is kept no more");
    for x in 0..KEPT {
        tap.pose(x as i64 + 2);
    }
    let after = tap.packets as u64;
    let doc = tap.ask(&text, "1", after - KEPT as u64, after);
    assert_eq!(doc.matches("keyexpr_unresolved").count(), KEPT, "{doc}");
    assert!(!doc.contains("demo/a"), "{doc}");
    tap.send(&declare_kexpr(7, "demo/d"));
    tap.pose(9);
    let doc = tap.ask(&text, "1", after, after + 2);
    assert_eq!(keys(&doc), ["\"demo/d\""], "{doc}");
}

/// What the id `id` of the first list's sender names after everything `tap` was sent,
/// to a reader that begins there, or why it names no key.
fn named_now(tap: &Tap, id: u64) -> Result<String, UnresolvedCause> {
    named_after(
        &tap.d,
        &crate::node::session_grouping(&tap.d),
        tap.packets,
        id,
    )
}

/// [`named_now`] of a capture of `packets` packets whose sessions `grouping` names.
fn named_after(
    d: &Dissection,
    grouping: &crate::node::SessionGrouping,
    packets: usize,
    id: u64,
) -> Result<String, UnresolvedCause> {
    let mut spaces = KeyexprSpaces::new();
    absorb_every_declaration(d, grouping, &mut spaces);
    spaces.enter_flow(grouping.owners(0));
    spaces.at_packet(packets);
    let here = spaces.here();
    spaces
        .resolve_parts(here, crate::Direction::A, id, None)
        .map_err(|_| spaces.cause(here, crate::Direction::A, id))
}

/// A key written after an id that the session's other link declared, or declared
/// again, once the row that wrote it is gone: it is the key that id named there, by
/// what every link said up to there, and never the word the alias's own link had for
/// that id, or one that came after.
#[test]
fn an_alias_of_a_gone_row_is_read_off_every_link_where_it_stood() {
    const OTHER: bool = true;
    let key = |id, name| declare_kexpr(id, name);
    let alias = || declare_alias(9, 5, "/x");
    let read = |records: &[(bool, bool, Vec<u8>)], more: &[bool]| {
        let mut all = records.to_vec();
        // A row more on a link, past which a list of one holds nothing before it.
        for &link in more {
            all.push((
                link,
                true,
                push(sender_space(0, Some("demo/z")), &pose(1, 0.5)),
            ));
        }
        let limits = DissectionLimits {
            frames_per_flow: Some(1),
            ..DissectionLimits::default()
        };
        let d = multilink_session_in(Dissection::with_limits(limits), &all);
        // The handshakes are gone too: the session is known from before, as a handle
        // that read them knows it.
        let whole = multilink_session_in(Dissection::new(), &all);
        let grouping = crate::node::session_grouping(&whole);
        // A flow's own list has the one of its QUIC datagrams after it.
        assert_eq!(grouping.owners(0), grouping.owners(2), "one session");
        let packets = 4 + all.len();
        let kept = [5, 9].map(|id| named_after(&d, &grouping, packets, id));
        // What no row went from says the same.
        let of_all = [5, 9].map(|id| named_after(&whole, &grouping, packets, id));
        assert_eq!(kept, of_all);
        kept
    };
    let known = |name: &str| Ok(String::from(name));
    const BOTH: &[bool] = &[false, OTHER];
    let again = [
        (false, true, key(5, "demo/old")),
        (OTHER, true, key(5, "demo/new")),
        (false, true, alias()),
    ];
    assert_eq!(read(&again, BOTH), [known("demo/new"), known("demo/new/x")]);
    let peers = [
        (false, false, key(5, "demo/peer")),
        (OTHER, true, key(5, "demo/own")),
        (false, true, alias()),
    ];
    // The two sides name two keys by it, and a declaration does not say whose it means.
    let undeclared = || Err(UnresolvedCause::NoDeclaration);
    assert_eq!(read(&peers, BOTH), [known("demo/own"), undeclared()]);
    // The row that says what it is written after is held still, or gone too.
    let elsewhere = [(OTHER, true, key(5, "demo/own")), (false, true, alias())];
    for more in [&[false], BOTH] {
        assert_eq!(
            read(&elsewhere, more),
            [known("demo/own"), known("demo/own/x")]
        );
    }
    let none = [(OTHER, true, undeclare_kexpr(5)), (false, true, alias())];
    assert_eq!(read(&none, BOTH), [undeclared(), undeclared()]);
    // Declared again and again since, past where what no row reads is given up.
    let mut since = elsewhere.to_vec();
    for step in 0..1_000 {
        since.push((OTHER, true, key(5, ["demo/b", "demo/c"][step % 2])));
    }
    assert_eq!(read(&since, BOTH), [known("demo/c"), known("demo/own/x")]);

    let mut tap = Tap::new();
    tap.send(&key(5, "demo/a"));
    tap.send(&alias());
    for x in 0..=KEPT {
        tap.pose(x as i64);
    }
    assert_eq!(named_now(&tap, 9), known("demo/a/x"));
}

/// Ids that never come again: the keys of the rows that are gone keep to a quarter of
/// the byte ceiling, the oldest go, and an id among them is said to be one that may
/// have been let go of. What is left is gone over once for each quarter of that share
/// that arrives, and not for each declaration.
#[test]
fn the_keys_gone_rows_declared_are_held_to_their_share_of_the_byte_ceiling() {
    const CEILING: usize = 64 * 1024;
    const IDS: u64 = 3_000;
    let name = |id: u64| alloc::format!("demo/{id:05}");
    let mut tap = Tap::under(DissectionLimits {
        frames_per_flow: Some(KEPT),
        stream_bytes_total: Some(CEILING),
        ..DissectionLimits::default()
    });
    let (mut times, mut last) = (0, None);
    for id in 1..=IDS {
        tap.send(&declare_kexpr(id, &name(id)));
        let held = tap.d.key_name_bytes();
        assert!(held <= CEILING / 4, "{held} bytes at {id}");
        let beside_bodies = tap.d.rest_bytes() + held;
        assert!(
            beside_bodies <= CEILING / 2,
            "{beside_bodies} bytes at {id}"
        );
        let through = tap.d.taken_ids().find_map(TakenIds::let_go);
        times += u64::from(through != last);
        last = through;
    }
    assert!((2..=IDS / 40).contains(&times), "{times} times");
    let kept = declarations_kept(&tap.d) as u64;
    assert!(kept > 50, "{kept} of them are kept");
    let from = IDS - KEPT as u64 - kept;
    for id in 1..=IDS {
        let said = match id > from {
            true => Ok(name(id)),
            false => Err(UnresolvedCause::LetGo),
        };
        assert_eq!(named_now(&tap, id), said, "{id}, {kept} kept");
    }
    // A key declared once more is known again, and a document says the word.
    tap.send(&declare_kexpr(1, "demo/again"));
    tap.send(&push(sender_space(1, None), &pose(1, 0.5)));
    tap.send(&push(sender_space(2, None), &pose(2, 0.5)));
    assert_eq!(named_now(&tap, 1), Ok(String::from("demo/again")));
    let grouping = crate::node::session_grouping(&tap.d);
    let table = crate::agg::aggregate_grouped(&tap.d, &Filter::any(), &grouping);
    let missed: Vec<(u64, UnresolvedCause)> = (table.unresolved().iter())
        .map(|missed| (missed.id, missed.cause))
        .collect();
    assert_eq!(missed, [(2, UnresolvedCause::LetGo)]);
    // Nor is a key a row still held writes after one let go of.
    tap.send(&declare_alias(IDS + 1, 2, "/x"));
    assert_eq!(named_now(&tap, IDS + 1), Err(UnresolvedCause::LetGo));
}

/// A handle with no ceiling on bytes lets go of no key it could still read.
#[test]
fn without_a_byte_ceiling_every_id_keeps_the_key_it_was_last_given() {
    let mut tap = Tap::new();
    for id in 1..=1_000 {
        tap.send(&declare_kexpr(id, &alloc::format!("demo/{id}")));
    }
    for id in 1..=1_000 {
        assert_eq!(named_now(&tap, id), Ok(alloc::format!("demo/{id}")));
    }
}

/// The rows a consumer lets go of with their containers say what they declared as
/// the rows of a ceiling do, and it is kept to what the rows held can read.
#[test]
fn a_declaration_let_go_of_with_its_container_names_the_rows_after_it() {
    let text = declarations().replace("\ndemo/pose=", "\ndemo/*=");
    let mut tap = Tap::under(DissectionLimits::default());
    tap.send(&declare_kexpr(7, "demo/a"));
    tap.pose(1);
    assert_eq!(keys(&tap.ask(&text, "1", 0, 2)), ["\"demo/a\""]);
    for step in 0..1_000 {
        tap.send(&declare_kexpr(8, ["demo/b", "demo/c"][step % 2]));
    }
    tap.send(&declare_kexpr(7, "demo/b"));
    let from = tap.packets;
    tap.pose(2);
    let released = tap.d.release_containers(1, from);
    assert_eq!(released.messages, from as u64);
    assert!(declarations_kept(&tap.d) <= 4, "one or two for each id");
    let doc = tap.ask(&text, "1", from as u64, from as u64 + 1);
    assert_eq!(keys(&doc), ["\"demo/b\""], "{doc}");
}

/// Two readers of one handle, each its own paths, selector and cursor, asked in
/// turn at the ceiling: each message is folded once for each, and each window is
/// what a walk of its own over everything held writes.
#[test]
fn readers_asked_in_turn_each_go_on_from_their_own_cursor() {
    let text = declarations();
    let readers = [("", "1"), ("key == demo/pose", "1\n3"), ("", "3")];
    let mut tap = Tap::new();
    assert_eq!(tap.values.set_capacity(readers.len()), 3);
    tap.send(&declare_kexpr(7, "demo/pose"));
    let mut cursors = [0u64; 3];
    for step in 1..=30i64 {
        tap.pose(step);
        let through = tap.packets as u64;
        for (at, (selector, paths)) in readers.iter().enumerate() {
            // The second reads at every third step, so the others are ahead.
            if at == 1 && step % 3 != 0 {
                continue;
            }
            let window = (cursors[at], through);
            let doc = tap.ask_of(&text, selector, paths, window);
            // The first of each selector walks; the third is given a copy.
            let went_on = cursors[at] > 0 || at == 2;
            let said = alloc::format!("\"continued\":{went_on}}}");
            assert!(doc.contains(&said), "step {step}, reader {at}: {doc}");
            let rows = through - cursors[at] - u64::from(cursors[at] == 0);
            assert_eq!(doc.matches("\"seq\":").count() as u64, rows, "{doc}");
            assert!(!doc.contains("keyexpr_unresolved"), "{doc}");
            cursors[at] = through;
        }
    }
    let work = tap.values.stats();
    assert_eq!(
        work.restarts, 2,
        "one walk begun for each selector: {work:?}"
    );
    assert_eq!(
        work.messages_folded,
        3 * tap.packets as u64 - 2,
        "each message once for each reader, but for the two the copy was given"
    );
}

/// With fewer walks than readers the one asked longest ago is given up, and its
/// next call says it began again. The records are the same.
#[test]
fn a_reader_whose_walk_was_given_up_begins_again_and_says_so() {
    let text = declarations();
    let mut tap = Tap::new();
    tap.send(&declare_kexpr(7, "demo/pose"));
    tap.pose(1);
    let said = |doc: &str| doc.contains("\"continued\":true}");
    // One walk, the default: a reader ahead leaves nothing for the one behind.
    assert!(!said(&tap.ask_of(&text, "", "1", (0, 2))));
    tap.pose(2);
    assert!(
        said(&tap.ask_of(&text, "", "3", (3, 3))),
        "another path list"
    );
    let behind = tap.ask_of(&text, "", "1", (2, 3));
    assert!(!said(&behind), "{behind}");
    assert_eq!(behind.matches("\"typed_value\":2,").count(), 1, "{behind}");
    // Two, and a third reader takes the place of the one asked longest ago.
    tap.values.set_capacity(2);
    assert!(!said(&tap.ask_of(&text, "key == demo/pose", "1", (0, 3))));
    assert!(said(&tap.ask_of(&text, "", "1", (3, 3))));
    assert!(!said(&tap.ask_of(&text, "kind == put", "1", (0, 3))));
    assert!(said(&tap.ask_of(&text, "", "1", (3, 3))));
    let again = tap.ask_of(&text, "key == demo/pose", "1", (3, 3));
    assert!(!said(&again), "{again}");
}

/// The rule for a piece of a described transfer: its message's first piece went
/// with a row no walk took, or no ceiling took anything.
#[test]
fn a_piece_of_a_transfer_whose_first_piece_went_unread_says_so() {
    use crate::transfer_ledger_tests as sent;
    let text = crate::transfer_rule_tests::declarations();
    let part = |index: u64| {
        push(
            sender_space(0, Some("demo/ctl/part")),
            &sent::piece(7, index, false, b"0123"),
        )
    };
    let other = push(sender_space(0, Some("demo/other")), b"{}");
    for (others, trimmed) in [(1, false), (KEPT, true)] {
        let mut tap = Tap::new();
        tap.send(&part(0));
        for _ in 0..others {
            tap.send(&other);
        }
        // The one after the first is at hand only where the list kept it.
        tap.send(&part(if trimmed { 1 } else { 2 }));
        let seq = tap.packets as u64;
        let doc = tap.ask(&text, "1", seq - 1, seq);
        let said = alloc::format!("\"front_trimmed\":{trimmed},");
        assert!(doc.contains(&said), "{others} between: {doc}");
        let fault = "\"fault\":\"first_piece_missing\"";
        assert_eq!(doc.contains(fault), trimmed, "{doc}");
    }
    let mut tap = Tap::new();
    tap.send(&part(1));
    let doc = tap.ask(&text, "1", 0, 1);
    assert!(doc.contains("\"fault\":\"first_piece_missing\""), "{doc}");
    assert!(doc.contains("\"front_trimmed\":false,"), "{doc}");
}

/// A front that is missing with no row let go of unread was lost elsewhere.
#[test]
fn a_front_no_ceiling_took_is_not_said_to_be_trimmed() {
    let text = crate::segment_row_tests::declarations("demo/**=json");
    let mut tap = Tap::new();
    tap.send(&push(
        sender_space(0, Some("demo/large")),
        &piece(1, 1, 4..11),
    ));
    let doc = tap.ask(&text, "$.temp", 0, 1);
    assert!(doc.contains("\"missing_ranges\":[[0,4]]"), "{doc}");
    assert!(doc.contains("\"front_trimmed\":false,"), "{doc}");
}
