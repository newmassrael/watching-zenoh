// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! THE VALUES OF A FEW PAYLOAD FIELDS, for the records after a cursor that a
//! selector picks: the narrow document a consumer that plots one field over
//! time reads instead of the field document.
//!
//! # Why a document of its own
//!
//! The field document writes every row whole: its tree, its carried state, its
//! session verdicts, and the decoded payload with every field. A consumer that
//! draws `x` against time keeps one number of it. Measured by
//! `benches/fields_row_cost.rs` over ten thousand pushes of one schema: the row
//! is 5,094 bytes a push and the two values a plot keeps are 75 at their
//! narrowest, 67.5 times less; and of a 168 ms call, 109 ms is writing the rows
//! with no payload in them at all. A flag on that document would make one
//! document with two shapes; this is a second document with its own revision,
//! which is how this library tells a reader which shape it holds.
//!
//! # A record and not a row
//!
//! A value belongs to a SAMPLE, and a row (a transport message) may carry
//! several: a `Frame` batches records. So an entry here is one record: the
//! `seq` of the row that carried it, as every document of a live handle
//! numbers rows, and `record`, its place in that row's batch. The time is the
//! capture's instant for the row.
//!
//! # The walk is the payload plane's
//!
//! The records are found, their keyexpr resolved and the selector judged by
//! the payload plane's own walk
//! ([`crate::payload::PayloadCensus`]'s record observation), handed the
//! payloads it says `yes` to; so the records one selector picks here are the
//! ones it counts in the census. Each payload is read by the declarations as a
//! row of the field document reads it
//! ([`crate::payload_decode::decode_payload_parts`]), so a value here is the
//! `typed_value` that document writes for the same field.
//!
//! # What a call costs, and what it keeps
//!
//! The walk is a fold in capture order kept between calls
//! (the census planes' `ordered_fold`): a call folds the messages that arrived since the
//! last. What the fold keeps of a record is its payload's bytes (under a limit
//! the first of them, the rest read from the row when a value needs it) and its
//! declared encoding, not a reading of them, and the reading is made when the record is
//! written, by the declarations of the call that writes it. So a walk is for
//! a SELECTOR: another declaration text or path list reads the same kept
//! payloads, and only another selector, a cursor below the ones the walks kept
//! were last asked at, or a capture the fold cannot continue in begins a walk,
//! which costs a first call and is never a wrong answer. The records at
//! or below the cursor a call is asked at are given up: the caller has moved
//! past them.
//!
//! And so a walk is kept for an ASKER, by its declarations, selector and paths:
//! two that read one handle in turn, each from its own cursor, would each find
//! the walk where the other left it. As many are kept as the caller says
//! ([`ValuesMemory::set_capacity`]), and `window.continued` says whether this call
//! went on with one or began.
//!
//! A ceiling that takes the oldest rows is not among what begins the walk again:
//! the walk goes on with what it learnt from them (a key id declared in one, the
//! first pieces of a message), and a walk begun for another selector is given the
//! key ids the one before it knew. What went before a walk read it is said and not
//! left out: `window.rows_trimmed` counts the window's rows no longer held, and a
//! piece's `front_trimmed` says that its message may have begun in one.
//!
//! # A message moved by a transfer
//!
//! A transfer ([`crate::transfer_ledger`]) is announced on one key and moved on
//! another, so the records this fold picks are not all of it. What a record is
//! of a transfer is read from the handle's one judge of the whole capture
//! ([`crate::E2eMemory`]), which the field documents read: a piece that
//! completed its message is read as that message, under the key it was
//! announced by, whatever the selector picked of the rest.
//!
//! # A question names its key
//!
//! A path is asked of every message the selector picks ([`Asked::Paths`]), or of
//! the messages of one key expression ([`Question`]). The key is the one the
//! payload is READ under, so a message that came in pieces is asked about by its
//! own key, which stands on the piece that completed it. A message no question
//! is of is not decoded and has no record. The two records written whatever was
//! asked are those whose key cannot say they were not asked about: one whose
//! key id nothing resolves, and a piece of a transfer that did not complete its
//! message.
//!
//! # A value under a limit
//!
//! [`ValuesAsk::limit`] is handed to the decoder
//! ([`crate::value_limit`]), and every value of such a document says how long it
//! is whole and whether it was cut. A document asked for without one is written
//! as it was before there was a limit.

use alloc::borrow::Cow;
use alloc::collections::BTreeSet;
use alloc::string::String;
use alloc::vec::Vec;
use core::cell::Cell;
use core::fmt::Write as _;

use wz_session_core::json::escape_into;

use crate::e2e_plane::E2eTable;
use crate::fields_json::RowCoordinates;
use crate::payload::formats::FormatMap;
use crate::payload::{Encoding, Slot};
use crate::payload_decode::{
    decode_payload_parts, ChosenBy, Declarations, PayloadDecoding, PayloadParts,
};
use crate::payload_run::{PayloadPieces, PayloadRun, RowEnd};

/// The longest path list a call takes, in paths. A plot draws a few fields;
/// the bound keeps a mistaken list (a whole schema's paths) from making every
/// record a full listing again, which is the document this one exists to avoid.
pub const MAX_PATHS: usize = 64;

/// Why a call's arguments were refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ValuesRefusal {
    /// The path list names no path.
    NoPaths,
    /// The path list names more than [`MAX_PATHS`].
    TooManyPaths(usize),
    /// A path is empty or carries a character no decoded path has.
    BadPath(String),
    /// A question's key is no key expression this build can match.
    BadKeyexpr(String),
}

impl core::fmt::Display for ValuesRefusal {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::NoPaths => f.write_str("the path list names no path"),
            Self::TooManyPaths(n) => write!(
                f,
                "the path list names {n} paths and a call takes at most {MAX_PATHS}"
            ),
            Self::BadPath(path) => write!(
                f,
                "`{path}` is not a payload field path (one per line, as a decoded field's \
                 `path` writes it)"
            ),
            Self::BadKeyexpr(keyexpr) => {
                write!(f, "`{keyexpr}` is not a key expression this build matches")
            }
        }
    }
}

/// One question of a value: the path, and the key it is asked about.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Question<'a> {
    /// The path, as a decoded field's `path` writes it.
    pub path: &'a str,
    /// The key expression whose messages it is asked of, or `None` for every
    /// message the selector picks.
    pub keyexpr: Option<&'a str>,
}

/// The values a call asks for.
#[derive(Debug, Clone, Copy)]
pub enum Asked<'a> {
    /// A path list's text, one path per line, each asked of every message.
    Paths(&'a str),
    /// Questions, each with the key it is asked about.
    Questions(&'a [Question<'a>]),
}

impl<'a> From<&'a str> for Asked<'a> {
    fn from(paths: &'a str) -> Self {
        Self::Paths(paths)
    }
}

/// What a call asks for, read: each path once, with the keys it is asked of.
struct Questions<'a> {
    /// Each path once, in the order first asked, which is what the document
    /// lists.
    paths: Vec<String>,
    /// The questions, a path without a key among them asked of every message.
    asked: Vec<(usize, Option<&'a str>)>,
}

impl<'a> Questions<'a> {
    fn read(asked: Asked<'a>) -> Result<Self, ValuesRefusal> {
        let questions = match asked {
            Asked::Paths(text) => {
                let paths = read_paths(text)?;
                let asked = (0..paths.len()).map(|at| (at, None)).collect();
                return Ok(Self { paths, asked });
            }
            Asked::Questions(questions) => questions,
        };
        if questions.is_empty() {
            return Err(ValuesRefusal::NoPaths);
        }
        if questions.len() > MAX_PATHS {
            return Err(ValuesRefusal::TooManyPaths(questions.len()));
        }
        let mut read = Self {
            paths: Vec::new(),
            asked: Vec::with_capacity(questions.len()),
        };
        for question in questions {
            if question.path.is_empty() || !is_a_path(question.path) {
                return Err(ValuesRefusal::BadPath(String::from(question.path)));
            }
            if let Some(keyexpr) = question.keyexpr {
                crate::payload::formats::require_keyexpr(keyexpr)
                    .map_err(|_| ValuesRefusal::BadKeyexpr(String::from(keyexpr)))?;
            }
            let at = match read.paths.iter().position(|p| p == question.path) {
                Some(at) => at,
                None => {
                    read.paths.push(String::from(question.path));
                    read.paths.len() - 1
                }
            };
            read.asked.push((at, question.keyexpr));
        }
        Ok(read)
    }

    /// Whether the field at `path` of a message under `keyexpr` was asked for.
    fn ask(&self, keyexpr: &str, path: &str) -> bool {
        self.of(keyexpr).any(|asked| asked == path)
    }

    /// Whether anything was asked of a message under `keyexpr`.
    fn any(&self, keyexpr: &str) -> bool {
        self.of(keyexpr).next().is_some()
    }

    fn of<'q>(&'q self, keyexpr: &'q str) -> impl Iterator<Item = &'q str> {
        self.asked
            .iter()
            .filter(move |(_, asked)| {
                asked.is_none_or(|pattern| {
                    wz_session_core::keyexpr_match::keyexpr_matches(pattern, keyexpr)
                })
            })
            .map(|(at, _)| self.paths[*at].as_str())
    }
}

/// Whether `path` can be one a decoder writes: no control character, and no
/// whitespace at either end.
fn is_a_path(path: &str) -> bool {
    !path.chars().any(|c| c.is_control()) && path.trim() == path
}

/// Read a path list: one path per line, as a decoded field's `path` is written
/// (`1`, `4.1`, `$.pose.x`). Blank lines are skipped; a path written twice is
/// kept once, in the order first written.
pub fn read_paths(text: &str) -> Result<Vec<String>, ValuesRefusal> {
    let mut paths: Vec<String> = Vec::new();
    for line in text.lines() {
        if line.is_empty() {
            continue;
        }
        if !is_a_path(line) {
            return Err(ValuesRefusal::BadPath(String::from(line)));
        }
        if !paths.iter().any(|p| p == line) {
            paths.push(String::from(line));
        }
    }
    if paths.is_empty() {
        return Err(ValuesRefusal::NoPaths);
    }
    if paths.len() > MAX_PATHS {
        return Err(ValuesRefusal::TooManyPaths(paths.len()));
    }
    Ok(paths)
}

/// A declared encoding held past the walk that read it.
#[derive(Debug, Clone)]
enum HeldEncoding {
    Known {
        id: u16,
        name: &'static str,
        schema: Option<Vec<u8>>,
    },
    Unknown(u16),
    Absent,
}

impl HeldEncoding {
    fn of(encoding: Encoding<'_>) -> Self {
        match encoding {
            Encoding::Known { id, name, schema } => Self::Known {
                id,
                name,
                schema: schema.map(<[u8]>::to_vec),
            },
            Encoding::Unknown { id } => Self::Unknown(id),
            Encoding::Absent => Self::Absent,
        }
    }

    fn get(&self) -> Encoding<'_> {
        match self {
            Self::Known { id, name, schema } => Encoding::Known {
                id: *id,
                name,
                schema: schema.as_deref(),
            },
            Self::Unknown(id) => Encoding::Unknown { id: *id },
            Self::Absent => Encoding::Absent,
        }
    }
}

/// One payload the selector picked, as the fold keeps it until it is written.
#[derive(Debug, Clone)]
struct Held {
    list: usize,
    produced: u64,
    record: usize,
    observed_at_ns: Option<u64>,
    /// The key it is read under: the wire's, or one a declaration fixed.
    keyexpr: Option<String>,
    /// Whether `keyexpr` is a key a declaration fixed for an id the wire did
    /// not answer.
    fixed: bool,
    /// The id and suffix of the reference when `keyexpr` is `None`, which key a
    /// stream of pieces published under it.
    missed: Option<(u64, Option<String>)>,
    /// Whether it travelled from the low end of its list.
    from_low: bool,
    /// What carried it, when a piece may ride in it: a published sample or a
    /// reply to one query, each its own stream of pieces.
    carrier: Option<crate::segment_chain::Carrier>,
    declared: HeldEncoding,
    /// The payload's first bytes, all of them where the walk read the payload
    /// whole; emptied once joining has taken it as a piece, whose bytes are in the
    /// message it joins and are never read alone.
    bytes: Vec<u8>,
    /// How many bytes the payload has. The ones past [`Self::bytes`] are read
    /// from the row, which it is the last of.
    whole_bytes: usize,
    slot: Slot,
    /// Whether the joining pass has taken it ([`ValuesFold::join`]).
    fed: bool,
    /// What joining made of it, when it is a piece of a split message.
    piece: Option<HeldPiece>,
    /// `Some(request)` for a query's `ResponseFinal` and not a payload: kept in
    /// the order taken so joining closes the query's replies where the wire
    /// did, and never written as a record.
    closes: Option<u64>,
}

/// One piece as joining judged it.
#[derive(Debug, Clone)]
struct HeldPiece {
    /// The segment profile that recognised it.
    profile: String,
    /// The transfer it belongs to, as its header numbers it.
    transfer: u64,
    /// The whole message's size, as its header states it.
    whole_bytes: u64,
    /// The ledger's verdict, the joined message on the piece that completed it.
    verdict: crate::segment_chain::Verdict,
    /// Whether the message still misses its front on a list a ceiling took
    /// messages or payloads of before this walk read them.
    front_trimmed: bool,
}

/// The fold: the payload plane's walk ([`crate::payload::PayloadFold`]),
/// keeping the payloads its selector picks, and the joining state of the
/// pieces among them.
///
/// The joining state lives in the fold and not beside it: a fold that begins
/// again (another selector, a cursor below the last, a capture it cannot
/// continue in, other key ids or segment declarations) takes its payloads
/// again from the first message, and its pieces must be joined again from the
/// first piece. One value, so the two cannot begin at different places.
#[derive(Debug, Clone)]
pub(crate) struct ValuesFold {
    plane: crate::payload::PayloadFold,
    /// How many first bytes of a payload the call that feeds the fold keeps
    /// ([`Self::keep`]).
    kept: usize,
    held: Vec<Held>,
    segments: crate::segment_chain::SegmentLedger,
    /// The lists a ceiling took messages or payloads of before this walk read
    /// them: a message met first past its front may have begun in one of them.
    trimmed: BTreeSet<usize>,
}

impl ValuesFold {
    /// A fold that has taken nothing, of the payloads `filter` picks, reading
    /// references by `map` and by the ids `known` declares.
    fn begin(
        dissection: &crate::Dissection,
        filter: &crate::filter::Filter,
        grouping: &crate::node::SessionGrouping,
        map: &FormatMap<'_>,
        known: Option<crate::agg::KeyexprSpaces>,
    ) -> Self {
        let mut plane = crate::payload::PayloadFold::begin(dissection, filter, grouping);
        if let Some(known) = known {
            plane.know(known);
        }
        plane.fix_key_ids(map.key_bindings());
        let mut fold = Self {
            plane,
            kept: usize::MAX,
            held: Vec::new(),
            segments: crate::segment_chain::SegmentLedger::new(),
            trimmed: BTreeSet::new(),
        };
        fold.keep(map);
        fold
    }

    /// Keep, in the walk that feeds the fold next, as much of each payload as a
    /// reader of its values under `map`'s limit begins with; the rest is read
    /// when a record's value needs it. A payload that may be a piece is joined
    /// out of all of its bytes, and without a limit every value is written whole:
    /// then a payload is kept whole.
    fn keep(&mut self, map: &FormatMap<'_>) {
        self.kept = if map.has_segment_rules() {
            usize::MAX
        } else {
            map.value_limit().reads()
        };
    }

    /// Join, in the order they were taken, the payloads not yet joined: each
    /// one a segment rule's profile recognises is a piece, judged by the
    /// ledger, and every other payload is an ordinary message.
    ///
    /// The order taken is capture order, and the ledger keys a stream by its
    /// list and its carrier, so the pieces of one stream meet in the order the
    /// field document meets them and join to the same messages. A payload no
    /// piece may ride in (a request's put, an error's) is joined into nothing,
    /// as the field document joins nothing out of it.
    fn join(&mut self, map: &FormatMap<'_>) {
        let Self {
            held,
            segments,
            trimmed,
            ..
        } = self;
        for held in held.iter_mut().filter(|h| !h.fed) {
            held.fed = true;
            if held.slot == Slot::Retired {
                trimmed.insert(held.list);
            }
            // A final lets go of its query's reply streams. This document
            // writes no record for it, so a reply message it left unfinished is
            // told only by its pieces, none of which completed it.
            if let Some(request) = held.closes {
                let _ = segments.close(held.list, Some(held.from_low), request);
                continue;
            }
            if !held.slot.is_here() || !map.has_segment_rules() {
                continue;
            }
            let Some(carrier) = held.carrier else {
                continue;
            };
            let covering = match &held.keyexpr {
                Some(keyexpr) => crate::payload::formats::SegmentKey::Resolved(keyexpr),
                None => crate::payload::formats::SegmentKey::Unresolved,
            };
            let Some(matched) = map.segment_for(covering) else {
                continue;
            };
            let Some(piece) = crate::segment_profile::recognise(matched.profile, &held.bytes)
            else {
                continue;
            };
            let key = match (&held.keyexpr, &held.missed) {
                (Some(keyexpr), _) => crate::segment_chain::KeyRef::Resolved(keyexpr.clone()),
                (None, Some((id, suffix))) => crate::segment_chain::KeyRef::Unresolved {
                    id: *id,
                    suffix: suffix.as_deref().map(alloc::boxed::Box::from),
                },
                (None, None) => continue,
            };
            let verdict = segments.receive(
                matched.profile,
                &piece,
                held.list,
                Some(held.from_low),
                key,
                carrier,
            );
            held.piece = Some(HeldPiece {
                profile: String::from(matched.profile.name()),
                transfer: verdict.values[matched.profile.transfer()],
                whole_bytes: verdict.values[matched.profile.total()],
                front_trimmed: crate::segment_chain::front_is_missing(&verdict.missing)
                    && trimmed.contains(&held.list),
                verdict,
            });
            held.bytes = Vec::new();
        }
    }
}

impl crate::ordered_fold::OrderedFold for ValuesFold {
    fn relist(&mut self, moves: &crate::list_moves::ListMoves) {
        let Self {
            plane,
            kept: _,
            held,
            segments,
            trimmed,
        } = self;
        *trimmed = trimmed.iter().map(|list| moves.list(*list)).collect();
        plane.relist(moves);
        for held in held {
            held.list = moves.list(held.list);
        }
        segments.renumber_lists(|list| moves.list(list));
    }

    fn let_go(&mut self, list: usize) {
        self.trimmed.insert(list);
        self.plane.let_go(list);
    }

    fn settle(&mut self) {
        self.plane.settle();
        // The payloads the selector picked are what is read here. The verdict of
        // every row judged is not, and kept it would grow with the capture.
        self.plane.forget_rows(&|_| false);
    }

    fn moving_facts(&self) -> crate::filter::MovingFacts {
        self.plane.moving_facts()
    }

    /// The payloads held are records', and the pieces are joined by their list.
    fn regroups(&self) -> bool {
        self.plane.regroups()
    }

    fn reads_tree(&self) -> bool {
        self.plane.reads_tree()
    }

    fn payload_bytes_read(&self) -> usize {
        self.plane.judged_payload_bytes().max(self.kept)
    }

    fn feed(
        &mut self,
        flow: &crate::link::FlowKey,
        list: usize,
        packet: usize,
        frame: &crate::messages::Row<'_>,
        message: Option<&[u8]>,
        grouping: &crate::node::SessionGrouping,
    ) {
        let held = &mut self.held;
        let mut sink = |sighting: crate::payload::Sighting<'_>| match sighting {
            crate::payload::Sighting::Payload(payload) => {
                let (list, _, produced) = payload.row.parts();
                held.push(Held {
                    list,
                    produced: produced as u64,
                    record: payload.record,
                    observed_at_ns: payload.observed_at_ns,
                    keyexpr: payload.keyexpr.map(String::from),
                    fixed: payload.fixed,
                    missed: payload
                        .missed
                        .map(|(id, suffix)| (id, suffix.map(String::from))),
                    from_low: payload.from_low,
                    carrier: payload.carrier,
                    declared: HeldEncoding::of(payload.declared),
                    // A stand-in is no value to keep.
                    bytes: match payload.slot {
                        Slot::Retired => Vec::new(),
                        Slot::Here | Slot::Elsewhere => payload.bytes.to_vec(),
                    },
                    whole_bytes: payload.bytes.len() + payload.unread,
                    slot: payload.slot,
                    fed: false,
                    piece: None,
                    closes: None,
                });
            }
            crate::payload::Sighting::Final(seen) => {
                let (list, _, produced) = seen.row.parts();
                held.push(Held {
                    list,
                    produced: produced as u64,
                    record: seen.record,
                    observed_at_ns: None,
                    keyexpr: None,
                    fixed: false,
                    missed: None,
                    from_low: seen.from_low,
                    carrier: None,
                    declared: HeldEncoding::Absent,
                    bytes: Vec::new(),
                    whole_bytes: 0,
                    slot: Slot::Here,
                    fed: false,
                    piece: None,
                    closes: Some(seen.request),
                });
            }
        };
        self.plane.feed_selecting(
            flow,
            list,
            packet,
            frame,
            message,
            grouping,
            Some(&mut sink),
        );
    }
}

/// One kept value: a decoded field at one of the asked paths.
struct Picked {
    path: String,
    typed: Option<crate::payload::formats::TypedValue>,
    size: Option<crate::value_limit::ValueSize>,
}

/// What reading a record's payload came to, in the words of the field
/// document's `payload_decode.state`.
enum Outcome {
    Decoded {
        schema: Option<String>,
        /// The field document's `type_hash`: the body schema's type hash
        /// where the format computes one.
        type_hash: Option<String>,
        typed: bool,
        values: Vec<Picked>,
        /// How the format was chosen, and the declared encoding's schema
        /// suffix: the field document's `chosen_by` and `encoding_schema`.
        chosen_by: ChosenBy,
        encoding_schema: Option<String>,
    },
    Refused {
        why: String,
        /// As on [`Self::Decoded`].
        chosen_by: ChosenBy,
        encoding_schema: Option<String>,
    },
    EncodingMismatch {
        declared: String,
    },
    NotOnTheWire,
    /// The payload was let go of before the walk read it, to stay inside the
    /// capture's byte ceiling.
    Retired,
    KeyexprUnresolved,
    /// A piece of a split message that does not complete it: the message is
    /// not whole here, so it has no value yet, and the record's `segment` or
    /// `transfer_message` says why (still missing bytes, a piece that joins
    /// nothing, a copy after the message was whole).
    SegmentPiece,
}

/// Every word a record's `state` can say: the walk the document's value family
/// is held to, by the families gate.
#[cfg(test)]
pub(crate) fn state_names() -> Vec<&'static str> {
    [
        Outcome::Decoded {
            schema: None,
            type_hash: None,
            typed: false,
            values: Vec::new(),
            chosen_by: ChosenBy::Rule,
            encoding_schema: None,
        },
        Outcome::Refused {
            why: String::new(),
            chosen_by: ChosenBy::Rule,
            encoding_schema: None,
        },
        Outcome::EncodingMismatch {
            declared: String::new(),
        },
        Outcome::NotOnTheWire,
        Outcome::Retired,
        Outcome::KeyexprUnresolved,
        Outcome::SegmentPiece,
    ]
    .iter()
    .map(Outcome::word)
    .collect()
}

impl Outcome {
    const fn word(&self) -> &'static str {
        match self {
            Self::Decoded { .. } => "decoded",
            Self::Refused { .. } => "refused",
            Self::EncodingMismatch { .. } => "encoding_mismatch",
            Self::NotOnTheWire => "not_on_the_wire",
            Self::Retired => crate::RETIRED,
            Self::KeyexprUnresolved => "keyexpr_unresolved",
            Self::SegmentPiece => "segment_piece",
        }
    }
}

/// A record that is a piece of a transfer: the binding of the channel it came
/// on, and what the handle's judge made of it.
struct Moved<'a> {
    binding: &'a crate::payload::formats::TransferBinding,
    message: &'a crate::transfer_ledger::TransferMessage,
}

/// What the record `held` is of a transfer, when it is a piece of one. A
/// message of a transfer that is no piece is read as any other payload is.
fn moved<'a>(map: &'a FormatMap<'_>, judged: &'a E2eTable, held: &Held) -> Option<Moved<'a>> {
    if !map.has_transfer_rules() || held.piece.is_some() {
        return None;
    }
    let matched = map.transfer_for(held.keyexpr.as_deref()?)?;
    let record = u32::try_from(held.record).ok()?;
    let message = judged
        .get(held.list, held.produced, record)?
        .transfer
        .as_deref()?;
    message.is_piece().then_some(Moved {
        binding: matched.binding,
        message,
    })
}

/// The rest of a payload whose first bytes a fold took, as its row still has it:
/// the row may have been let go of since.
struct Rest<'a> {
    payload: Option<crate::messages::LastPayload<'a>>,
    /// A reader asked for bytes that are gone.
    asked_in_vain: Cell<bool>,
}

impl PayloadPieces for Rest<'_> {
    fn from(&self, at: usize) -> Option<Cow<'_, [u8]>> {
        let found = self.payload.as_ref().and_then(|payload| payload.from(at));
        if found.is_none() {
            self.asked_in_vain.set(true);
        }
        found
    }
}

/// What a call reads its records with.
struct Reading<'a> {
    map: &'a FormatMap<'a>,
    questions: &'a Questions<'a>,
    /// The lists of the capture, in the order the fold names them by.
    lists: &'a [crate::messages::Messages<'a>],
}

impl Reading<'_> {
    /// Read one piece of a transfer: the message it completed, under the key that
    /// message was announced by, and otherwise the piece itself, which has no
    /// value. Nothing on the wire declares an encoding for that message.
    fn read_moved(&self, moved: &Moved<'_>) -> Option<Outcome> {
        let Some(whole) = &moved.message.whole else {
            return Some(Outcome::SegmentPiece);
        };
        match &whole.key {
            Ok(key) => self.outcome_of(key, PayloadRun::together(&whole.bytes), Encoding::Absent),
            Err(_) => Some(Outcome::KeyexprUnresolved),
        }
    }

    /// Read one held payload, keeping the fields the questions ask for;
    /// `None` when no rule covers its key or no question is of it, which is a
    /// record nobody asked about.
    fn read(&self, held: &Held, moved: Option<&Moved<'_>>) -> Option<Outcome> {
        if let Some(moved) = moved {
            return self.read_moved(moved);
        }
        // A final is held for joining and is no record.
        if held.closes.is_some() {
            return None;
        }
        if let Some(piece) = &held.piece {
            return self.read_piece(held, piece);
        }
        let Some(keyexpr) = &held.keyexpr else {
            // An id no binding resolves cannot be matched against a rule, and a
            // plot asked about some key is told a record of an unknown one came.
            return Some(Outcome::KeyexprUnresolved);
        };
        if !self.questions.any(keyexpr) {
            return None;
        }
        match held.slot {
            Slot::Here => self.read_payload(held, keyexpr),
            // A payload that rides shared memory is a descriptor here, and no
            // rule's decoder reads it; the field document says the same.
            Slot::Elsewhere => self
                .map
                .matching_rule(keyexpr)
                .map(|_| Outcome::NotOnTheWire),
            Slot::Retired => self.retired(keyexpr),
        }
    }

    /// A payload under `keyexpr` the capture let go of.
    fn retired(&self, keyexpr: &str) -> Option<Outcome> {
        self.map.matching_rule(keyexpr).map(|_| Outcome::Retired)
    }

    /// Read a payload that stands in its slot: from the bytes held, and on from
    /// the row that carried it where they are its first ones.
    fn read_payload(&self, held: &Held, keyexpr: &str) -> Option<Outcome> {
        let (first, len) = (held.bytes.as_slice(), held.whole_bytes);
        let declared = held.declared.get();
        if first.len() == len {
            return self.outcome_of(keyexpr, PayloadRun::together(first), declared);
        }
        let rest = Rest {
            payload: self.row_end(held).and_then(|end| end.payload(len)),
            asked_in_vain: Cell::new(false),
        };
        let outcome = self.outcome_of(
            keyexpr,
            PayloadRun::in_pieces(first, len, Some(&rest)),
            declared,
        )?;
        // The first bytes may be all a value needs. Where they were not, what was
        // read is a payload cut short, which is no reading of the one sent.
        Some(if rest.asked_in_vain.get() {
            Outcome::Retired
        } else {
            outcome
        })
    }

    /// The end of the row that carried `held`, or `None` when its list holds it
    /// no more.
    fn row_end(&self, held: &Held) -> Option<RowEnd<'_>> {
        let list = *self.lists.get(held.list)?;
        let first = list.produced() - list.len() as u64;
        let index = usize::try_from(held.produced.checked_sub(first)?).ok()?;
        Some(RowEnd::of(list, index))
    }

    /// Read one PIECE: the message it completed, when it completed one, and
    /// otherwise the piece itself, which has no value.
    ///
    /// Asked about when a rule covers the message's key, the condition a whole
    /// message is asked about on, so a plot of a key sees every piece of each of
    /// its messages and the value on the one that completed it. A piece whose key
    /// is unknown is told as an unknown key is, and with its `segment`, so the
    /// reader learns that the message came in pieces and how far it got.
    fn read_piece(&self, held: &Held, piece: &HeldPiece) -> Option<Outcome> {
        let Some(keyexpr) = &held.keyexpr else {
            return Some(match piece.verdict.joined {
                Some(_) => Outcome::KeyexprUnresolved,
                None => Outcome::SegmentPiece,
            });
        };
        self.map.matching_rule(keyexpr)?;
        if !self.questions.any(keyexpr) {
            return None;
        }
        match &piece.verdict.joined {
            // The message is read as a whole message is, under the encoding the
            // completing piece's sample declared, as the field document's
            // `segment.joined` reads it.
            Some(joined) => {
                self.outcome_of(keyexpr, PayloadRun::together(joined), held.declared.get())
            }
            None => Some(Outcome::SegmentPiece),
        }
    }

    /// Read one message under `keyexpr`, keeping the fields the questions ask of
    /// that key; `None` when no rule covers the key or nothing is asked of it,
    /// and then the message is not read.
    fn outcome_of(
        &self,
        keyexpr: &str,
        payload: PayloadRun<'_>,
        declared: Encoding<'_>,
    ) -> Option<Outcome> {
        if !self.questions.any(keyexpr) {
            return None;
        }
        // A run of the declarations for this one payload: what the field
        // document's ledger would record of it is that document's to report.
        let run = Declarations::new(self.map);
        let decoding = decode_payload_parts(
            PayloadParts {
                keyexpr: String::from(keyexpr),
                payload,
                declared,
                base: 0,
                publisher: None,
            },
            &run,
        );
        Some(match decoding {
            PayloadDecoding::Decoded {
                fields,
                typed,
                schema,
                type_hash,
                chosen_by,
                encoding_schema,
                ..
            } => Outcome::Decoded {
                schema,
                type_hash,
                typed,
                chosen_by,
                encoding_schema,
                values: fields
                    .into_iter()
                    .filter(|f| self.questions.ask(keyexpr, &f.path))
                    .map(|f| Picked {
                        path: f.path,
                        typed: f.typed,
                        size: f.size,
                    })
                    .collect(),
            },
            PayloadDecoding::Refused {
                why,
                chosen_by,
                encoding_schema,
                ..
            } => Outcome::Refused {
                why,
                chosen_by,
                encoding_schema,
            },
            PayloadDecoding::EncodingMismatch { declared, .. } => {
                Outcome::EncodingMismatch { declared }
            }
            PayloadDecoding::NotOnTheWire { .. } => Outcome::NotOnTheWire,
            PayloadDecoding::KeyexprUnresolved => Outcome::KeyexprUnresolved,
            // Not covered by any rule, or no payload to read: not asked about. A
            // piece is found by joining before this is asked (`read_piece`), so a
            // payload read here as a piece is one joining did not take, a joined
            // message whose own bytes open with a piece's header among them; it
            // has no value to give here.
            PayloadDecoding::NoRule(_)
            | PayloadDecoding::NoRules
            | PayloadDecoding::NoPayload
            | PayloadDecoding::SegmentPiece { .. } => return None,
        })
    }
}

/// What a caller asks of the values door between one cursor and the next: what
/// tells its calls from another's of the same handle.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Asker {
    declarations: String,
    selector: String,
    paths: Vec<String>,
    asked: Vec<(usize, Option<String>)>,
}

/// The walk one asker's calls go on with.
#[derive(Debug, Clone)]
struct Walk {
    fold: crate::ordered_fold::Resumable<ValuesFold>,
    /// The selector as the fold judges records by it: its `flow` terms read
    /// against the handle's list ids and its `row` terms against the places
    /// the rows had at the last call. Another reading is another walk.
    read: crate::filter::Filter,
    /// The declarations the fold keys and joins by
    /// ([`FormatMap::keying_text`]): the key ids it reads references under and
    /// the segment rules it joins pieces by. Other text there is another fold.
    keying: String,
    /// The cursor it was last asked at: the payloads held are the ones after it,
    /// so a lower cursor cannot be answered from them.
    asked_from: u64,
}

/// What a live handle keeps between calls of the values door: the walk of each
/// asker (its declarations, its selector and its paths, as given), up to a count,
/// the one asked longest ago given up when another needs the place.
///
/// Two askers of one handle each keep a cursor, and a walk holds the payloads past
/// ONE: with a walk between them, the one behind the other finds its payloads
/// given up and every call of it reads the whole holding again. An asker that is
/// new takes a copy of a walk that can answer it (the same selector and keying, a
/// cursor not past its own), so another path list costs no walk.
#[derive(Debug, Default)]
pub struct ValuesMemory {
    walks: crate::bounded_slots::BoundedSlots<Asker, Walk>,
    stats: crate::FoldStats,
    /// The node census the session grouping is read off, kept so that a call
    /// folds the messages that arrived into it and not every message again. One
    /// for every walk: no selector narrows it.
    nodes: crate::node::NodeMemory,
    /// Where a payload that has to be read whole and came in pieces is put
    /// together, between calls.
    buffer: Vec<u8>,
}

impl ValuesMemory {
    /// A memory that has folded nothing, and keeps one walk.
    pub fn new() -> Self {
        Self::default()
    }

    /// Keep the walks of up to `n` askers, `n` held to
    /// `1..=`[`crate::MAX_SELECTOR_MEMORIES`], and return the number in effect.
    /// Lowering it gives up the least recently used first.
    pub fn set_capacity(&mut self, n: usize) -> usize {
        self.walks.set_capacity(n)
    }

    /// Read the next call's payloads through `buffer`
    /// ([`FormatMap::lend_buffer`]), for a caller that keeps one for more than
    /// this door.
    pub fn lend_buffer(&mut self, buffer: Vec<u8>) {
        self.buffer = buffer;
    }

    /// The buffer back.
    pub fn take_buffer(&mut self) -> Vec<u8> {
        core::mem::take(&mut self.buffer)
    }

    /// The messages folded and the times the walk began again.
    pub fn stats(&self) -> crate::FoldStats {
        self.stats
    }

    /// What the node census inside this memory has done, for a test.
    #[cfg(test)]
    pub(crate) fn node_stats(&self) -> crate::node::NodeStats {
        self.nodes.stats()
    }

    /// The payloads held, waiting to be written or passed by a cursor, of every
    /// walk.
    pub fn held(&self) -> usize {
        self.walks
            .values()
            .filter_map(|walk| walk.fold.fold())
            .map(|fold| fold.held.iter().filter(|h| h.closes.is_none()).count())
            .sum()
    }

    /// Bytes the memory holds that follow the row count, allocated, over every
    /// walk: the payloads the selector picked past the cursor (each one's bytes,
    /// key and declared schema, and for a piece the verdict and the message it
    /// completed).
    ///
    /// The segment ledger is not counted. Its open transfers are bounded by its
    /// held-bytes bound; its verdict per judged piece is a B-tree, which a report
    /// does not model (`wz_session_core::heap_account` says why), so the figure
    /// is a lower bound wherever pieces were joined, as every report is.
    pub fn memory(&self) -> usize {
        self.walks.values().map(Walk::memory).sum()
    }
}

impl Walk {
    fn memory(&self) -> usize {
        let held = |fold: &ValuesFold| {
            wz_session_core::heap_account::vec_bytes(&fold.held)
                + fold.held.iter().map(Held::heap_bytes).sum::<usize>()
        };
        self.fold.fold().map_or(0, |fold| fold.plane.memory())
            + self.fold.copies().map(held).sum::<usize>()
    }
}

impl Held {
    /// Bytes this payload owns on the heap, allocated. A completed message is
    /// shared with the joining state and counted here once, by its length, which
    /// leaves out the shared allocation's own counts and so stays a lower bound.
    fn heap_bytes(&self) -> usize {
        use wz_session_core::heap_account::vec_bytes;
        let schema = match &self.declared {
            HeldEncoding::Known {
                schema: Some(schema),
                ..
            } => vec_bytes(schema),
            _ => 0,
        };
        let suffix = self
            .missed
            .as_ref()
            .and_then(|(_, suffix)| suffix.as_ref())
            .map_or(0, String::capacity);
        let piece = self.piece.as_ref().map_or(0, |piece| {
            piece.profile.capacity()
                + vec_bytes(&piece.verdict.values)
                + vec_bytes(&piece.verdict.missing)
                + vec_bytes(&piece.verdict.ended)
                + piece
                    .verdict
                    .joined
                    .as_ref()
                    .map_or(0, |joined| joined.len())
        });
        vec_bytes(&self.bytes)
            + self.keyexpr.as_ref().map_or(0, String::capacity)
            + suffix
            + schema
            + piece
    }
}

/// The inputs of one call.
pub struct ValuesAsk<'a> {
    /// The declaration text, as every door that reads payloads takes it.
    pub declarations: &'a str,
    /// The selector's text, which the memory is kept for.
    pub selector: &'a str,
    /// The selector, parsed.
    pub filter: &'a crate::filter::Filter,
    /// What is asked for: a path list, or questions that name their keys.
    pub asked: Asked<'a>,
    /// How much of one string or byte string is written, each value then with
    /// its size ([`crate::value_limit`]).
    pub limit: crate::value_limit::ValueLimit,
    /// The cursor: the records of rows numbered above it are written.
    pub after_seq: u64,
    /// The highest number the handle has issued, the cursor to give next.
    pub through_seq: u64,
}

/// Why a call wrote no document.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ValuesError {
    /// The declaration text was refused: its line and error.
    Declarations(crate::payload::formats::DeclarationError),
    /// The path list was refused.
    Paths(ValuesRefusal),
    /// The progress hook stopped the walk.
    Cancelled,
}

/// The values document over `dissection` for one call: the records after the
/// cursor, each row numbered by `ids`. `judge` is the handle's judge of what a
/// record is of a transfer; it is advanced when the declarations describe one.
///
/// # Errors
///
/// The declarations or the path list refused, both before any walk, or the
/// walk stopped by `progress`.
pub fn field_values_since(
    dissection: &crate::Dissection,
    ids: &dyn RowCoordinates,
    ask: ValuesAsk<'_>,
    memory: &mut ValuesMemory,
    judge: &mut crate::E2eMemory,
    progress: Option<&crate::Progress<'_>>,
) -> Result<String, ValuesError> {
    let questions = Questions::read(ask.asked).map_err(ValuesError::Paths)?;
    let mut map = FormatMap::new();
    map.declare_all(ask.declarations)
        .map_err(ValuesError::Declarations)?;
    map.limit_values(ask.limit);
    // The key ids and segment declarations are read by the WALK (a key decides
    // what a selector picks and which stream a piece joins), so another text of
    // them is another walk; every other declaration is read when a record is
    // written, and another text of those reads the same kept payloads.
    let keying = map.keying_text();
    // A `flow` term compares the handle's list ids and a `row` term the places
    // the documents give the rows, so the selector is read against both before
    // the walk, as the selection doors read it. Places that moved since the
    // last call judge the payloads already walked differently: another walk.
    let read = crate::fields_json::read_against_the_documents(dissection, ask.filter, Some(ids));
    let ValuesMemory {
        walks,
        stats,
        nodes,
        buffer,
    } = memory;
    let grouping = crate::node::SessionGrouping::of(&nodes.nodes(dissection));
    let asker = Asker {
        declarations: String::from(ask.declarations),
        selector: String::from(ask.selector),
        paths: questions.paths.clone(),
        asked: questions
            .asked
            .iter()
            .map(|(path, key)| (*path, key.map(String::from)))
            .collect(),
    };
    let mut known = None;
    let (walk, found) = walks.touch_from(
        &asker,
        |walk| {
            walk.fold.fold().is_some()
                && walk.read == read
                && walk.keying == keying
                && walk.asked_from <= ask.after_seq
        },
        Walk::clone,
        |held| {
            // What a walk before knew of the key ids is a fact about the capture
            // and not about its selector: the row that declared one may be gone by
            // now. The newest walk has read the furthest.
            known = held.iter().rev().find_map(|(_, walk)| {
                let (fold, moves) = walk.fold.fold_and_moves_since(dissection, &grouping)?;
                Some(fold.plane.known(&moves))
            });
            Walk {
                fold: crate::ordered_fold::Resumable::default(),
                read: read.clone(),
                keying: keying.clone(),
                asked_from: ask.after_seq,
            }
        },
    );
    for copy in walk.fold.copies_mut() {
        copy.keep(&map);
    }
    let begun = stats.restarts;
    walk.fold
        .advance(dissection, &grouping, stats, progress, || {
            ValuesFold::begin(dissection, &read, &grouping, &map, known)
        })
        .ok_or(ValuesError::Cancelled)?;
    let continued = found && stats.restarts == begun;
    walk.asked_from = ask.after_seq;
    // Joined BEFORE the cursor gives payloads up: a piece at or below the
    // cursor still belongs to a message that may complete after it.
    for copy in walk.fold.copies_mut() {
        copy.join(&map);
    }
    // Asked only for declarations that describe a transfer: the judgement of a
    // frame is no part of this document.
    let judged = if map.has_transfer_rules() {
        judge
            .advance(dissection, &map, ask.declarations, ids, progress)
            .ok_or(ValuesError::Cancelled)?
    } else {
        E2eTable::default()
    };
    // The payloads the cursor has passed are the caller's now. One whose row the
    // caller holds no more has no number to be written under or passed by: the
    // window counts it, and it goes, or a list a ceiling keeps full would leave
    // every payload it let go of here.
    let after = ask.after_seq;
    for copy in walk.fold.copies_mut() {
        copy.held.retain(|h| {
            ids.row_seq(h.list, h.produced)
                .is_some_and(|seq| seq > after)
        });
    }
    let Some(fold) = walk.fold.fold() else {
        return Err(ValuesError::Cancelled);
    };
    let lists: Vec<_> = dissection.message_lists().map(|(_, list)| list).collect();
    let reading = Reading {
        map: &map,
        questions: &questions,
        lists: &lists,
    };
    map.lend_buffer(core::mem::take(buffer));
    let document = render(&reading, ids, &ask, fold, continued, &judged);
    *buffer = map.take_buffer();
    Ok(document)
}

/// The document: the held payloads in the window, read by `map`, in row order
/// and in batch order within a row.
fn render(
    reading: &Reading<'_>,
    ids: &dyn RowCoordinates,
    ask: &ValuesAsk<'_>,
    fold: &ValuesFold,
    continued: bool,
    judged: &E2eTable,
) -> String {
    let mut out = String::from("{");
    crate::doc_revision::envelope_into(crate::doc_revision::FIELD_VALUES, &mut out);
    let _ = write!(
        out,
        ",\"window\":{{\"after_seq\":{},\"through_seq\":{},\"rows_trimmed\":",
        ask.after_seq, ask.through_seq
    );
    match rows_trimmed(ids, ask) {
        Some(rows) => {
            let _ = write!(out, "{rows}");
        }
        None => out.push_str("null"),
    }
    let _ = write!(out, ",\"continued\":{continued}}},\"paths\":[");
    for (i, path) in reading.questions.paths.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        escape_into(path, &mut out);
    }
    out.push_str("],\"records\":[");
    let mut rows: Vec<(u64, &Held)> = fold
        .held
        .iter()
        .filter_map(|h| {
            let seq = ids.row_seq(h.list, h.produced)?;
            (seq > ask.after_seq && seq <= ask.through_seq).then_some((seq, h))
        })
        .collect();
    rows.sort_by_key(|(seq, h)| (*seq, h.record));
    let mut written = 0usize;
    for (seq, held) in rows {
        let moved = moved(reading.map, judged, held);
        let Some(outcome) = reading.read(held, moved.as_ref()) else {
            continue;
        };
        if written > 0 {
            out.push(',');
        }
        written += 1;
        let sized = ask.limit.is_set();
        push_record(seq, held, moved.as_ref(), &outcome, sized, &mut out);
    }
    out.push_str("]}");
    out
}

/// How many rows numbered in the window the caller holds no more, or `None` where
/// it cannot say what it holds. A record of one is not in the document, whether or
/// not a walk read it before it went.
fn rows_trimmed(ids: &dyn RowCoordinates, ask: &ValuesAsk<'_>) -> Option<u64> {
    let held = ids.held_rows_between(ask.after_seq, ask.through_seq)?;
    let numbered = ask.through_seq.saturating_sub(ask.after_seq);
    Some(numbered.saturating_sub(held))
}

fn push_record(
    seq: u64,
    held: &Held,
    moved: Option<&Moved<'_>>,
    outcome: &Outcome,
    sized: bool,
    out: &mut String,
) {
    let _ = write!(
        out,
        "{{\"seq\":{seq},\"record\":{},\"time_ns\":",
        held.record
    );
    match held.observed_at_ns {
        Some(ns) => crate::proto_decode_json::push_integer(i128::from(ns), out),
        None => out.push_str("null"),
    }
    out.push_str(",\"keyexpr\":");
    match &held.keyexpr {
        Some(k) => escape_into(k, out),
        None => out.push_str("null"),
    }
    // Revision 2: where `keyexpr` came from, in the field document's words.
    out.push_str(",\"keyexpr_source\":");
    let source = match (&held.keyexpr, held.fixed) {
        (None, _) => None,
        (Some(_), false) => Some(crate::payload_decode::KeySource::Wire),
        (Some(_), true) => Some(crate::payload_decode::KeySource::FixedId),
    };
    match source {
        Some(source) => escape_into(source.word(), out),
        None => out.push_str("null"),
    }
    // Revision 2: the piece's verdict, on every record, `null` on one that is
    // not a piece of a split message.
    out.push_str(",\"segment\":");
    match &held.piece {
        Some(piece) => push_piece(piece, out),
        None => out.push_str("null"),
    }
    // Revision 6: the same of a piece of a transfer.
    out.push_str(",\"transfer_message\":");
    match moved {
        Some(moved) => push_moved(moved, out),
        None => out.push_str("null"),
    }
    out.push_str(",\"state\":\"");
    out.push_str(outcome.word());
    out.push('"');
    match outcome {
        Outcome::Decoded {
            schema,
            type_hash,
            typed,
            values,
            chosen_by,
            encoding_schema,
        } => {
            out.push_str(",\"typed\":");
            out.push_str(if *typed { "true" } else { "false" });
            out.push_str(",\"schema\":");
            push_opt_text(schema.as_deref(), out);
            // Revision 4: the schema's type hash beside it, as the field
            // document writes it.
            out.push_str(",\"type_hash\":");
            push_opt_text(type_hash.as_deref(), out);
            out.push_str(",\"values\":[");
            for (i, v) in values.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                push_value(v, sized, out);
            }
            out.push(']');
            push_choice(*chosen_by, encoding_schema.as_deref(), out);
        }
        Outcome::Refused {
            why,
            chosen_by,
            encoding_schema,
        } => {
            out.push_str(",\"why\":");
            escape_into(why, out);
            push_choice(*chosen_by, encoding_schema.as_deref(), out);
        }
        Outcome::EncodingMismatch { declared } => {
            out.push_str(",\"declared\":");
            escape_into(declared, out);
        }
        Outcome::NotOnTheWire
        | Outcome::Retired
        | Outcome::KeyexprUnresolved
        | Outcome::SegmentPiece => {}
    }
    out.push('}');
}

/// A text, or `null`.
fn push_opt_text(text: Option<&str>, out: &mut String) {
    match text {
        Some(text) => escape_into(text, out),
        None => out.push_str("null"),
    }
}

/// Revision 4: the two keys that close a record whose payload a format was
/// applied to (`decoded`, `refused`), after its other keys, as they close the
/// field document's decoding: `chosen_by`, whether a rule covering the key or
/// the sample's declared encoding under an encoding rule chose the format, and
/// `encoding_schema`, the declared encoding's schema suffix or `null`.
fn push_choice(chosen_by: ChosenBy, encoding_schema: Option<&str>, out: &mut String) {
    out.push_str(",\"chosen_by\":");
    escape_into(chosen_by.word(), out);
    out.push_str(",\"encoding_schema\":");
    push_opt_text(encoding_schema, out);
}

/// A piece's `segment`: which message of its stream it belongs to, how big that
/// message is, where the piece sits in it or why it joins nothing, what of the
/// message is still missing, and the messages of its stream it ended before
/// they were whole. The words and the integers are the field document's
/// `segment` block's, a subset of it: what a reader of values needs to say why a
/// message has no value yet.
fn push_piece(piece: &HeldPiece, out: &mut String) {
    let integer = push_piece_integer;
    let verdict = &piece.verdict;
    out.push_str("{\"profile\":");
    escape_into(&piece.profile, out);
    out.push_str(",\"transfer\":");
    integer(piece.transfer, out);
    out.push_str(",\"whole_bytes\":");
    integer(piece.whole_bytes, out);
    out.push_str(",\"place\":");
    match verdict.place {
        Some(place) => escape_into(place.word(), out),
        None => out.push_str("null"),
    }
    out.push_str(",\"unjoined\":");
    match verdict.unjoined {
        Some(why) => escape_into(why.word(), out),
        None => out.push_str("null"),
    }
    push_joining(&verdict.missing, piece.front_trimmed, &verdict.ended, out);
    out.push('}');
}

/// What a piece of a transfer is: the transfer, by its protocol and id, what is
/// wrong with the piece or where it sits, and the message it completed with
/// the key that is read under. The words are the field document's
/// `transfer_message` block's, a subset of it.
fn push_moved(moved: &Moved<'_>, out: &mut String) {
    let integer = push_piece_integer;
    let message = moved.message;
    out.push_str("{\"protocol\":");
    escape_into(moved.binding.protocol.name(), out);
    out.push_str(",\"id\":");
    match message.role(crate::transfer_protocol::Role::Id) {
        Some(id) => integer(id, out),
        None => out.push_str("null"),
    }
    out.push_str(",\"fault\":");
    push_opt_text(message.fault.map(|fault| fault.word()), out);
    out.push_str(",\"place\":");
    push_opt_text(message.taken.place.map(|place| place.word()), out);
    let taken = &message.taken;
    push_joining(&taken.missing, message.front_trimmed, &taken.ended, out);
    out.push_str(",\"joined\":");
    match &message.whole {
        Some(whole) => {
            out.push_str("{\"target\":");
            match whole.target {
                Some(target) => integer(target, out),
                None => out.push_str("null"),
            }
            out.push_str(",\"target_keyexpr\":");
            push_opt_text(whole.key.as_deref().ok(), out);
            out.push_str(",\"target_cause\":");
            push_opt_text(whole.key.as_ref().err().map(|why| why.word()), out);
            out.push_str(",\"whole_bytes\":");
            integer(whole.bytes.len() as u64, out);
            out.push('}');
        }
        None => out.push_str("null"),
    }
    out.push('}');
}

/// What joining has of a message and what it gave up: the ranges still missing,
/// whether its front may have gone with rows or payloads a ceiling took before
/// they were read, and the transfers ended before they were whole.
fn push_joining(
    missing: &[(u64, u64)],
    front_trimmed: bool,
    ended: &[crate::segment_chain::Ended],
    out: &mut String,
) {
    let integer = push_piece_integer;
    out.push_str(",\"missing_ranges\":[");
    for (i, (from, to)) in missing.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        out.push('[');
        integer(*from, out);
        out.push(',');
        integer(*to, out);
        out.push(']');
    }
    let _ = write!(
        out,
        "],\"front_trimmed\":{front_trimmed},\"ended_transfers\":["
    );
    for (i, ended) in ended.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        out.push_str("{\"transfer\":");
        integer(ended.transfer, out);
        out.push_str(",\"whole_bytes\":");
        match ended.total {
            Some(total) => integer(total, out),
            None => out.push_str("null"),
        }
        out.push_str(",\"received_bytes\":");
        integer(ended.received, out);
        let _ = write!(out, ",\"evicted\":{}}}", ended.evicted());
    }
    out.push(']');
}

/// Every integer of a record's `segment` and `transfer_message`, through the
/// shared integer door: `id`, `target`, `transfer`, `whole_bytes`, the bounds of each `missing_ranges` pair and the
/// `transfer`, `whole_bytes` and `received_bytes` of each `ended_transfers`
/// entry. One writer, so they are one cell of the integer rule.
fn push_piece_integer(value: u64, out: &mut String) {
    wz_session_core::json::u64_into(value, out);
}

/// One value. `sized` writes its size beside it, which a document asked for
/// under a limit does of every value and no other document does.
fn push_value(v: &Picked, sized: bool, out: &mut String) {
    out.push_str("{\"path\":");
    escape_into(&v.path, out);
    let typed = v.typed.as_ref();
    out.push_str(",\"type\":");
    match typed.and_then(|t| t.ty.as_deref()) {
        Some(ty) => escape_into(ty, out),
        None => out.push_str("null"),
    }
    out.push_str(",\"typed_value\":");
    out.push_str(typed.and_then(|t| t.json.as_deref()).unwrap_or("null"));
    out.push_str(",\"enum_number\":");
    match typed.and_then(|t| t.enum_number) {
        Some(n) => {
            let _ = write!(out, "{n}");
        }
        None => out.push_str("null"),
    }
    if sized {
        out.push_str(",\"whole_bytes\":");
        match v.size {
            // The size of a value that is held: a bare number, as every such count is.
            Some(size) => {
                let _ = write!(out, "{}", size.whole_bytes);
            }
            None => out.push_str("null"),
        }
        let cut = v.size.is_some_and(|size| size.cut);
        let _ = write!(out, ",\"cut\":{cut}");
    }
    out.push('}');
}
