// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! R311y616 (§1.1f) — the FILTER LANGUAGE: the selector a reader types, turned
//! into a predicate over the records the aggregation planes fold.
//!
//! Every plane before this one answers "what is in this capture". The question
//! a reader actually arrives with is narrower — *what is in this capture ABOUT
//! `demo/**`*, *which queries took longer than a second*, *what is B sending
//! that A is not* — and until now the only way to ask it was to write the fold
//! by hand, which is the same reason [`crate::agg`] exists one layer down.
//!
//! ## The rule this module exists to enforce
//!
//! **A filter that cannot decide says so. It never answers `false`.**
//!
//! A capture is a partial observation by construction: a keyexpr may reference
//! an id whose declaration went past before the tap started, and a capture
//! format may carry no clock at all. A predicate over such a record has three
//! answers, not two, and collapsing the third into "no match" is the exact
//! fabrication this crate refuses everywhere else — the reader would see a
//! filtered total that is quietly short and indistinguishable from one that is
//! whole.
//!
//! So evaluation is Kleene's strong three-valued logic ([`crate::filter::Truth`]), and the
//! undecidable records are COUNTED ([`crate::filter::Selection::undecided`]) rather than
//! silently dropped. Three-valued and not merely "propagate unknown": `unknown
//! AND no` is `no`, because a record that fails the decidable half of a
//! conjunction is out whatever the missing field held. Only where the missing
//! field could still change the answer does the record become undecidable.
//!
//! ## The language
//!
//! ```text
//! filter := or
//! or     := and (("or" | "||") and)*
//! and    := unary (("and" | "&&") unary)*
//! unary  := ("not" | "!") unary | atom
//! atom   := "(" filter ")" | term
//! term   := field op value
//! ```
//!
//! | field | values | operators | undecidable when |
//! |---|---|---|---|
//! | `key` | a keyexpr pattern (`demo/**`) | `==` `!=` | the reference did not resolve |
//! | `dir` | `a` / `b`, either case | `==` `!=` | never |
//! | `kind` | `put` `del` `query` `reply` `err` | `==` `!=` | never |
//! | `bytes` | an integer | `==` `!=` `<` `<=` `>` `>=` | the record carries a payload this build cannot size |
//! | `time` | an integer, ms since the Unix epoch; an ISO 8601 date, with a clock time (its seconds to nine places) and an offset or without; a clock time alone, on the capture's day; a date or a clock time with a POSIX TZ rule in brackets | `==` `!=` `<` `<=` `>` `>=` | the capture carried no clock; the packet's clock is coarser than the value and its tick straddles a bound the term compares with (see below); for a clock time alone, also the plane was not told the origin, or its rule skips or repeats it on the capture's day |
//! | `elapsed` | an interval since the capture began: an integer of ms, or a number and a unit (`250ms`, `1.5s`) | `==` `!=` `<` `<=` `>` `>=` | no clock, or the plane was not told the origin |
//! | `offset` | an integer, bytes into the framing unit | `==` `!=` `<` `<=` `>` `>=` | never — every record was walked out of a unit |
//! | `delay` | an interval, as `elapsed` writes one, from the source's stamp to arrival | `==` `!=` `<` `<=` `>` `>=` | no source clock, no arrival clock, or the source's clock is ahead |
//! | `zid` | the zid the record's sender announced, in zenoh's spelling, either case: all of it, or a prefix of eight or more digits | `==` `!=` | this capture never saw the sender name itself, or the value is a prefix that begins more than one zid of the capture |
//! | `replies` | an integer | `==` `!=` `<` `<=` `>` `>=` | the plane does not correlate exchanges |
//! | `errs` | an integer | `==` `!=` `<` `<=` `>` `>=` | as above |
//! | `first_reply` | an interval, as `elapsed` writes one | `==` `!=` `<` `<=` `>` `>=` | as above, or nothing answered, or no clock |
//! | `completion` | an interval, as `elapsed` writes one | `==` `!=` `<` `<=` `>` `>=` | as above, or it never closed |
//! | `closed` | `yes` / `no`, or `y` / `n` | `==` `!=` | the plane does not correlate exchanges |
//! | `value` | the payload bytes: a quoted text, or `0x` and whole bytes in hex | `contains` `==` `!=` | the record's payload cannot be separated from its message, or is not carried in it |
//! | `node` | the name of the node that sent the record | `==` `!=` | never judged: the name is bound to a `zid` term before any record is asked (see below) |
//! | `msg` | a message name (`Push`, `Declare`, `Frame`, ...): `yes` when any message the row rode in has it | `==` `!=` | the plane was not given the row's facts |
//! | `src` | the sending end's address: IPv4 or IPv6 with an optional `/prefix`, a MAC, a vsock context id | `==` `!=` | as above |
//! | `dst` | the receiving end's address, as `src` | `==` `!=` | as above |
//! | `addr` | either end's address, as `src` | `==` `!=` | as above |
//! | `sport` | an integer, the sending end's port | `==` `!=` `<` `<=` `>` `>=` | as above |
//! | `dport` | an integer, the receiving end's port | `==` `!=` `<` `<=` `>` `>=` | as above |
//! | `port` | an integer, either end's port | `==` `!=` `<` `<=` `>` `>=` | as above |
//! | `link` | `tcp` `udp` `raweth` `serial` `vsock` | `==` `!=` | as above |
//! | `flow` | an integer, the number the document gives the row's flow (`list_id`) | `==` `!=` `<` `<=` `>` `>=` | as above |
//! | `packet` | an integer, the packet the document numbers the row by | `==` `!=` `<` `<=` `>` `>=` | as above, or the reader cannot place the message |
//! | `zenoh` | the flow's word for whether its bytes are zenoh: `yes` `no` `undecided` | `==` `!=` | as above, or the plane holds no evidence of the row's flow (a tap handed no node census) |
//! | `e2e` | the end-to-end judge's verdict on the record's frame: `ok` `error` `unjudged` `none` | `==` `!=` | the record is a published sample and the plane was handed no declarations, or its key did not resolve |
//! | `e2e.crc` | `ok` `error`; absent where the record carries no frame | `==` `!=` | as `e2e` |
//! | `e2e.counter` | `none` `repeat` `out_of_range` `unjudged`; absent as `e2e.crc` | `==` `!=` | as `e2e` |
//! | `e2e.timeout` | `ok` `error` `unjudged`; absent as `e2e.crc` | `==` `!=` | as `e2e` |
//! | `row` | an integer, the row's place in the documents' row order, from 0 | `==` `!=` `<` `<=` `>` `>=` | the plane was not given the row's facts, or was not told where the documents place it (a build without `dissect`, which has no document to place a row) |
//! | `zids` | either end's zid, the sender's or the receiver's, as `zid` takes it | `==` `!=` | an end that is not the node is one this capture never saw name itself, or the value is an ambiguous prefix |
//! | `session` | the two zids of a session, either order, `a/b`, each as `zid` takes it | `==` `!=` | an end that is one of the two is matched with one this capture never saw name itself, or a value is an ambiguous prefix |
//! | `iface` | the name a capture interface's description gives it (`eth0`), a word or a quoted text: `yes` when the packet that carried the row's first byte was read off an interface of that name | `==` `!=` | the capture cannot name that packet's interface (see below), or the plane was not given the row's interface |
//! | `iface.all` | the same name, read the same way: a row's first byte came in one packet, so any and every interface agree | `==` `!=` | as `iface` |
//!
//! The table is the language's field list as it is WRITTEN. The list the
//! parser reads and the one the field list document prints are one
//! declaration (`selector_fields!`), and a test holds this table to it by
//! offering the parser every name here.
//!
//! ## `row` is the place the documents give the row
//!
//! `packet` names the capture packet that carried the row's first byte, and a
//! packet that carries several messages gives them all one number. `row` is
//! the row's own: its place in the order the selection document writes its
//! rows (the field document's rows, flow after flow), counted from 0. Every
//! row a list ever produced holds its place, so a ceiling that takes the front
//! of a list moves no number, and a document's `max_messages_shown_per_flow`
//! moves none either. What does move a number is a flow written before the row
//! gaining a row, which is why a door reads every `row` term against the
//! dissection it renders ([`crate::filter::Filter::rows_numbered_by`]), once,
//! before any row is judged.
//!
//! ## `time` takes a date or a clock time, and the intervals a unit
//!
//! `time` compares instants since the Unix epoch, and takes them written as
//! a person reads them as well: an ISO 8601 date with a clock time and an
//! offset (`2026-11-23T12:04:00+09:00`), a date alone (its midnight), or a
//! clock time alone (`12:04`, `12:04:00.250`), which names that time on the
//! day the capture began, so `time > 12:04` means what it looks like in a
//! capture of an afternoon. A literal with no offset is read in UTC; a consumer
//! that shows times in another zone hands its offset to the binder
//! ([`crate::filter::bind_json_in_zone`]), which writes it onto every such
//! literal, so no door is told a zone. A zone that changes its clock is a POSIX
//! TZ rule written in brackets after the time, inside quotes
//! (`"12:04[CET-1CEST,M3.5.0,M10.5.0/3]"`): a date is read at the offset the
//! rule puts in force then, and refused where the clock skips it or shows it
//! twice; a clock time is read on the capture's day at the offset in force
//! there, and is undecided on a day that skips or repeats it. The binder that
//! takes such a rule ([`crate::filter::bind_json_in_tz`]) writes the offset
//! onto a date and the rule onto a clock time. `elapsed`, `delay`,
//! `first_reply` and `completion` take a number and a unit (`250ms`, `1.5s`,
//! `2min`) that comes to a whole number of milliseconds. `filter::clock` and
//! `filter::tz` have the rules.
//!
//! ## `time` compares at the capture's own resolution
//!
//! A packet's stamp is a tick of the clock that stamped it: the interface's
//! `if_tsresol` in a pcapng, the microsecond or the nanosecond a classic pcap's
//! magic names. A tick names a stretch of time and not a point
//! ([`crate::capture_time`]), and so does a written value: the unit of its last
//! digit, which is a millisecond for an integer and for a time written to the
//! millisecond or coarser, and a microsecond or a nanosecond for one written to
//! six or nine places of a second (`12:04:00.000250`,
//! `2026-11-23T12:04:00.000000250Z`). Up to nine places are read; a tenth names
//! an instant finer than the nanosecond the dissection keeps, and is refused
//! rather than rounded.
//!
//! `time == v` is `yes` when the packet's tick lies inside `v`'s unit, `<`
//! when it ends by the unit's start, `<=` when it ends by the unit's end, and
//! `>` and `>=` the mirror of the two; `!=` is the negation of `==`. Both
//! sides are integers over a common unit, so the comparison loses nothing, and
//! two packets of one millisecond on a microsecond or a nanosecond clock are
//! told apart by a value written to their digits. A clock COARSER than the
//! value leaves undecided only the packets whose tick straddles a bound the
//! term compares with: on a one-second clock `time < 12:04:00.250` is
//! undecided for the packets stamped 12:04:00 and decided for every other, and
//! on a clock of a millisecond or finer a value written to the millisecond is
//! decided for every packet, as it always was. A packet whose clock is not
//! known (a row the plane was not given the facts of, the serial line, a source
//! that states none) is compared at the nanosecond the dissection keeps.
//!
//! ## `zids` and `session` name the nodes at BOTH ends
//!
//! `zid` is the sender's. `zids` is either end's, so `zids == a1b2c3d4` is
//! every message that node sent or was sent, and `session == a1b2c3d4/b2b2b2b2`
//! every message between the two, either way and on every link of theirs. The
//! receiver's zid comes from the node plane the sender's does
//! ([`crate::filter::RecordView::receiver_zid`]), so an end this capture never
//! saw name itself leaves undecided what it could have decided, as `zid` does.
//! Both read a value as `zid` reads one, a prefix included.
//!
//! ## `iface` reads the interface a row's packet was captured on
//!
//! A pcapng capture numbers its interfaces in each section's Interface
//! Description Blocks, and each packet names the one it was read off. The
//! dissection keeps, for each direction of a flow, the interface each packet
//! was read off ([`crate::ip_facts::InterfaceRuns`]). A row's interface is the
//! one the packet that carried its first byte was read off (the documents'
//! `first_byte`, whose `section` and `interface_id` name it), and an `iface`
//! term compares the NAME that section's description of it gives (`if_name`)
//! with the value, byte for byte. A flow read off two interfaces (two taps, a
//! bond, a capture of every interface) has rows of each, and each row answers
//! for its own packet:
//!
//! * `iface == eth0` is `yes` on the rows whose packet came off `eth0` and
//!   `no` on the rows whose packet came off an interface of another name.
//!   `!=` is its negation, and `in {eth0, eth1}` is `== eth0 or == eth1`.
//! * `iface.all` reads the same interface: a row's first byte came in one
//!   packet, so any interface the row was read off and every one are that one.
//!   `in` stays refused on it.
//!
//! An interface the capture cannot name is UNDECIDED, never another name: its
//! description states no name, or no description numbers it (a classic pcap
//! names no interface at all). A row whose packet's interface is not kept is
//! undecided too: a row of the serial line, whose interfaces no flow keeps, a
//! row a plane judges with no census of its lists, a row the reader cannot
//! place at a packet, and one whose packet a release of the flow's packets let
//! go of. The names are read against the capture once, before any row is
//! judged ([`crate::filter::Filter::interfaces_named_by`]), by the
//! whole-capture entry points. A packet's interface is fixed when the packet is
//! read, and the description that names it comes before it, so the answer about
//! a row already judged never moves.
//!
//! ## Any other word is a PATH into the record's dissection
//!
//! A word that is not one of the fields above names a field of the record's
//! dissection tree by its dotted path: `qos.priority == Data`,
//! `put.encoding.id == 5`, `source_info.zid == a1b2c3d4…`,
//! `Push.put.payload contains "x"`. The names are the walker's own, the path
//! may be written from the message or as any tail of it, and it is resolved
//! when the selector is parsed, so a typo is refused at its first byte with
//! the names nearest it. [`crate::field_path`] has the rules: what a path
//! names, why a tail that ends fields of two kinds is refused, and why a field
//! a walked message does not carry is a decided `no` (`!=` is `yes`) while a
//! record whose message this plane did not walk is undecided.
//!
//! A path's KIND decides what it admits: integers (`uint`, `bits`) take the
//! six comparisons; a `flag` takes `yes` / `no`; a `label` takes one of its
//! closed words and refuses any other; a `text` and a `label` take a word or a
//! quoted text, and `bytes` the `value` field's literals; a `zid` takes a zid
//! as `zid` does; a group (`nested`) and an `opaque` field take only the
//! presence test and `len()`.
//!
//! The operators the paths brought are open to the fixed fields as well:
//!
//! ```text
//! term := field op value
//!       | field ("in" | "not" "in") "{" value ("," value)* "}"
//!       | field ("contains" | "matches") value
//!       | path                                  -- presence
//!       | "len" "(" path ")" op integer
//! ```
//!
//! * `in {a, b}` is `== a or == b`, term by term, and `not in` its negation.
//!   Values are separated by commas, spaces or both; a value that holds a
//!   comma is quoted. `node` refuses it: the binder replaces a `node` term
//!   whole, one name per term.
//! * `contains` is a byte substring test, now of `key` (its resolved text) too.
//! * `matches` searches a regular expression in a `key`, a `value`, or a
//!   text, label or byte path (`crate::pattern`); a build without
//!   `filter-regex` refuses it at the operator.
//! * `len(p)` is the field's width on the wire in bytes, a text's UTF-8 bytes
//!   and not its characters.
//!
//! ## `value` is the payload AS THE PUBLISHER PUT IT
//!
//! The bytes compared are the application payload of a `Put`, a `Reply` or an
//! `Err`, after the transport has decompressed and reassembled the message
//! and before any encoding is applied to them: `value == "42"` is the two
//! bytes `0x34 0x32`, whatever the record's encoding calls them. `contains`
//! is a byte substring test, `==` and `!=` compare the whole payload.
//!
//! A text literal is quoted. Inside the quotes `\"`, `\'` and `\\` stand for
//! the character, and `\xNN` (two hex digits) for one byte, so a payload that
//! is not text is still expressible; any other backslash is refused at its own
//! byte. Bytes are written `0x` and an even number of hex digits.
//!
//! It is undecidable, never false, where the capture cannot say what the
//! payload was: a `Del` has none, a `Query`'s value that this reader cannot
//! open, and a payload that rides shared memory instead of the wire. A
//! record whose message was cut before its payload ended is not a record the
//! plane produced at all, so a payload this term sees is always a whole one.
//!
//! ## The `e2e` fields read the end-to-end judge's verdict
//!
//! A `Push` or a `Reply` carrying a `put` under a key a profile rule covers is
//! a FRAME, and the judge that writes the field document's `e2e` block says
//! what became of it. The four fields read that verdict in closed words, made
//! in one place ([`crate::e2e_words`], which has the table of what each word
//! restates): `e2e.crc == error` selects the frames whose CRC did not match,
//! and `e2e == error` every frame anything was wrong with. `unjudged` is not a
//! failure: the first frame of a slot, a frame from a sender the capture never
//! named, a frame whose packet carried no time and a frame that came in a
//! reply to a query (whose counter and timeout are never judged) are judged as
//! far as they can be, and say which part was not.
//!
//! A record that carries no frame (no profile rule covers its key, or it is a
//! `del`, a query, a request's put, an error) reads `e2e == none`, decided,
//! with no parts. A
//! frame's verdict depends on the frames of its slot before it, so only the
//! payload plane judges one, as it walks the capture, and only when the door
//! was handed the declarations that name the profiles
//! (`crate::e2e_plane`); over a door handed none, every `e2e` term over a
//! sample is undecided.
//!
//! ## R311y636 (§1.1v) — the last five are about the OUTCOME, not the request
//!
//! Everything above the rule was a property of one record AS IT WENT PAST, so a
//! predicate could be answered the instant the record was decoded. The questions
//! a reader actually arrives with are not all of that shape: *which queries went
//! unanswered*, *which took longer than 100ms* are properties of how the
//! exchange TURNED OUT, and no amount of looking at the `Request` decides them.
//!
//! They are not a second language. They are the same one, and what moved is
//! WHEN the single verdict is taken: a plane that correlates exchanges now asks
//! the filter once per exchange **at its close** (or at the end of the flow, for
//! one that never closed), where the request's own fields are all still known
//! and the outcome's are known too. A selector built only from the first five
//! fields therefore gets exactly the verdict it always got — the answer cannot
//! depend on when a question about the request alone is asked.
//!
//! ## And on a plane that does not correlate exchanges, they are UNKNOWN
//!
//! [`crate::agg`] folds records, not exchanges; it has no `replies` to count for
//! the record in its hand. So [`crate::filter::RecordView::outcome`] is `None` there and every
//! outcome term is [`crate::filter::Truth::Unknown`] — the same answer, for the same reason, as
//! a `time` term over a capture with no clock. A reader who points `replies == 0`
//! at the throughput plane sees `undecided == seen` and has been told precisely
//! what happened: the question was well-formed and that plane cannot answer it.
//! Answering `no` would have produced an empty table indistinguishable from a
//! capture with no unanswered queries in it.
//!
//! ## The row documents ask two planes, and say which one answered
//!
//! The selection and field documents write the selector's word on each message
//! row, and a row's records are judged by the plane whose unit they are. A
//! `Request` and the `ResponseFinal` that closes it are an exchange, judged by
//! the exchange plane, so the outcome terms decide on those two rows and a
//! `ResponseFinal` answers every field as the request it closes does. A `Push`
//! and a `Response` are records, judged by the payload plane, where the outcome
//! terms are `undecided` as above. `kind` is the record's own on every row:
//! `kind == reply` picks a `Response` carrying a `Reply` whatever the reply
//! carries.
//!
//! ## R311y638 (§1.1r) — `elapsed` is the one a person can actually type
//!
//! `time` is the capture clock in absolute milliseconds, which is the right
//! thing to compare two captures on and the wrong thing to write by hand: a
//! reader wanting the first five seconds of a file has to look up its epoch
//! first. `elapsed` counts from
//! [`Dissection::capture_origin_ms`](crate::Dissection::capture_origin_ms), so
//! `elapsed < 5000` means what it looks like.
//!
//! It is a SECOND FIELD and not a second syntax on `time`, because the two
//! answer different questions and a reader must be able to see which one a
//! selector asked. The origin is the capture's earliest instant over every
//! PACKET, so a file that opens with traffic this reader cannot decode still
//! starts when the capture tool started.
//!
//! The origin reaches a plane only through the whole-capture entry points
//! ([`aggregate_where`](crate::agg::aggregate_where) and its siblings). A
//! caller folding flows by hand has not said where the capture began, so
//! `elapsed` is [`crate::filter::Truth::Unknown`] there — the same shape as a `time` term
//! over a capture with no clock, and for the same reason.
//!
//! `dir` is `a` / `b` and not `a2b` / `b2a` because
//! [`Direction`] is what the rest of the
//! crate says and a second vocabulary for one axis is a second thing to get
//! wrong.
//!
//! What the two words name is an ordering of endpoints and not a role: `a` is
//! the half that travels from a flow's lesser `(address, port)` endpoint
//! (`FlowKey::low`) to its greater, `b` the other. `dir == a` therefore picks
//! the ACCEPTOR's records whenever the acceptor sorts lower, which is the usual
//! shape of a router on a small port and a client on an ephemeral one, and the
//! initiator's when it does not. The language has no term for a role; a reader
//! that needs one reads it off the handshake, where the Init whose `a` flag is
//! clear is the initiator's.
//!
//! `key` matching is zenoh's own — `keyexpr_matches`, the matcher the
//! subscriber and queryable registries use — rather than a glob written here.
//! A filter language for zenoh traffic that did not speak zenoh's keyexpr
//! dialect would be a second dialect a reader has to learn, and it would
//! disagree with the router about `**` at exactly the interesting cases.
//!
//! ## A zid may be written as a PREFIX, and the CAPTURE decides what it names
//!
//! A reader takes a zid from a list that prints its first eight digits, so
//! `zid == cbf383be` has to mean something. The value is compared with the
//! zids the capture NAMES (the nodes of [`crate::node::NodeCensus`]), through
//! [`crate::filter::Filter::resolved_against`], by four rules.
//!
//! * A value of [`crate::filter::ZID_PREFIX_MIN_DIGITS`] (eight) or more digits that is
//!   a prefix of EXACTLY ONE of the capture's zids names that zid, and the
//!   selector then judges as if the whole zid had been written. A value of
//!   fewer digits is a whole value and is judged as the language always
//!   judged it: it names the zid it spells in full, or none.
//! * The prefix is compared with the zid's WRITTEN SPELLING, the one every
//!   document prints. Zenoh drops one leading zero nibble when it prints a
//!   zid, so a node whose top byte is below `0x10` is shown without it and the
//!   digits a reader copies are the first digits of THAT text, not of the
//!   zero-padded 32-digit form. Either case is read.
//! * A value that spells one of the capture's zids IN FULL names it, whatever
//!   else it is a prefix of. `a1a1a1a1` is the whole id of a node of four
//!   bytes and the first eight digits of another's, and the reader who typed
//!   all of a node's id has named that node: the comparison with a whole value
//!   keeps the behaviour it had.
//! * A prefix that begins TWO OR MORE of the capture's zids is AMBIGUOUS, and
//!   an ambiguous selector JUDGES NOTHING in that capture. `no` would be false
//!   (the reader may have meant either node, and each has records), so every
//!   record is [`crate::filter::Truth::Unknown`] and the selector as a whole is unjudged, not
//!   only the term: the terms around it do not rescue it. The refusal, with
//!   the candidates, is reported beside the verdict
//!   ([`crate::filter::ResolvedFilter::ambiguities`]).
//!
//! The judgement is per CAPTURE: the same text can be ambiguous in one capture
//! and unique in another, because the zids it is compared with are the ones
//! that capture names. A prefix that begins no zid names nothing, and is judged
//! as a whole value that no node announced.
//!
//! It is applied by the whole-capture entry points (they hold the node census),
//! the same shape as the capture origin `elapsed` needs. A caller folding
//! frames by hand has not said which zids the capture names, so for it a value
//! is only ever a whole value.
//!
//! ## Wildcards are a feature, and their absence is a REFUSAL
//!
//! `keyexpr_matches`' wildcard arms are per-capability features of
//! `wz-session-core`, and with them off a `**` token DEGRADES TO A LITERAL
//! CHUNK — `demo/**` quietly stops matching `demo/a` and matches the literal
//! chunk `**` instead. That degradation is right for an MCU client composing
//! its own matcher and catastrophic for a filter language, where it turns a
//! reader's selector into a silently empty answer.
//!
//! So this module refuses instead: with `filter-wildcards` off, a pattern
//! carrying `*` is a PARSE ERROR ([`crate::filter::FilterErrorKind::WildcardUnsupported`]).
//! The reader is told the build cannot answer their question, which is the one
//! outcome that is never a wrong answer.

use alloc::string::{String, ToString};
use alloc::vec::Vec;
use core::fmt;

use wz_session_core::keyexpr_match::keyexpr_matches;
use wz_session_core::passive::Direction;

#[cfg(feature = "dissect")]
use crate::field_path::PathKind;
use crate::field_path::{FieldPath, PathRefusal, PathTest};
use crate::pattern::{Pattern, PatternRefusal};

mod clock;
mod tz;

/// Which counter a record moves — the record's kind as a filter can ask about
/// it.
///
/// Deliberately the NETWORK-level kinds and not the wire message names: a
/// reader asks for "the puts", and whether a put arrived inside a `Push` or
/// inside a `Request` is a routing detail of the sender's, not a property of
/// the traffic.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RecordKind {
    /// A `MsgPut`, in a `Push` or a `Request`.
    Put,
    /// A `MsgDel`.
    Del,
    /// A `Query`.
    Query,
    /// A `Reply`, whatever it carries — including one carrying a `MsgPut`.
    ///
    /// The kinds partition records exactly as
    /// [`KeyexprCounts`](crate::agg::KeyexprCounts) does, so `kind == reply`
    /// and the `replies` counter can never disagree about the same record. A
    /// reader after reply payloads asks `kind == reply and bytes > 0`.
    Reply,
    /// An `Err`.
    Err,
}

impl RecordKind {
    fn parse(word: &str) -> Option<Self> {
        Some(match word {
            "put" => Self::Put,
            "del" => Self::Del,
            "query" => Self::Query,
            "reply" => Self::Reply,
            "err" => Self::Err,
            _ => return None,
        })
    }

    /// The word a selector writes for this kind, and the one a document writes
    /// when it names the kind of a record.
    pub const fn word(self) -> &'static str {
        match self {
            Self::Put => "put",
            Self::Del => "del",
            Self::Query => "query",
            Self::Reply => "reply",
            Self::Err => "err",
        }
    }

    /// Every word [`Self::word`] can return, by walking the variants: what a
    /// declared value family is held to. Exhaustive on purpose, so a kind added
    /// later fails to compile here rather than missing from the declaration.
    pub fn names() -> Vec<&'static str> {
        [Self::Put, Self::Del, Self::Query, Self::Reply, Self::Err]
            .into_iter()
            .map(|k| match k {
                Self::Put | Self::Del | Self::Query | Self::Reply | Self::Err => k.word(),
            })
            .collect()
    }
}

/// R311y636 (§1.1v) — how an exchange TURNED OUT, for the terms no `Request`
/// can answer.
///
#[cfg_attr(
    feature = "network-codecs",
    doc = "Built by the plane that correlates exchanges ([`crate::exchange`]) at the"
)]
#[cfg_attr(
    not(feature = "network-codecs"),
    doc = "Built by the plane that correlates exchanges (`exchange`, with \
           `network-codecs`) at the"
)]
/// point the exchange is complete, which is the only point every field below is
/// a fact rather than a guess. Every interval is an `Option` for the reason the
/// rest of this crate keeps them so: an exchange nothing answered has no
/// first-reply interval AT ALL, and reporting `0` for it would put the fastest
/// possible number on the one exchange that never came back.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct OutcomeView {
    /// `Response` records carrying a `Reply`.
    pub replies: u64,
    /// `Response` records carrying an `Err`.
    pub errs: u64,
    /// Request to first answer, in ms — `None` when nothing answered, when the
    /// capture carried no clock, or when the clock ran backwards across the
    /// pair.
    pub first_reply_ms: Option<u64>,
    /// Request to close, in ms — `None` for the same three reasons, plus the
    /// fourth: the exchange never closed.
    pub completion_ms: Option<u64>,
    /// Whether a `ResponseFinal` closed it. `false` covers both "the capture
    /// ended first" and "the rid was reused", which is what
    #[cfg_attr(
        feature = "network-codecs",
        doc = "[`ExchangeTable::unclosed`](crate::exchange::ExchangeTable::unclosed)"
    )]
    #[cfg_attr(not(feature = "network-codecs"), doc = "`ExchangeTable::unclosed`")]
    /// already counts as one thing.
    pub closed: bool,
}

/// One record, as a filter sees it.
///
/// Every optional field is optional for a REASON rather than for convenience,
/// and the reason is the same in each: the observation may not carry the fact. A
/// `None` here is what makes a term over that field undecidable instead of
/// false.
#[derive(Debug, Clone, Copy)]
pub struct RecordView<'a> {
    /// The direction the record travelled.
    pub direction: Direction,
    /// The resolved keyexpr, or `None` when the reference named an id no space
    /// had bound (see [`crate::agg::UnresolvedAlias`]).
    pub keyexpr: Option<&'a str>,
    /// What the record is: see [`Record`].
    pub kind: Record,
    /// Application payload bytes present in it, or `None` when the record
    /// carries a payload this build cannot SIZE.
    ///
    /// R311y637 (§1.1w) — `None` is not "no payload". A `Query`'s value rides
    /// an ext whose body is `encoding` then `payload`, and this decoder models
    /// that ext as one opaque ZBUF, so the application half cannot be
    /// separated out. `Some(0)` and `None` are different facts: the first is a
    /// record with nothing in it, the second is a record whose contents are
    /// real and unmeasured. Reporting the second as `0` made `bytes > 0`
    /// answer `no` about traffic that was there.
    pub payload_bytes: Option<u64>,
    /// The payload's BYTES, where [`Self::payload_bytes`] is only their count.
    /// Asked by the `value` term; see [`Content`] for what each answer means.
    pub value: Content<'a>,
    /// The capture clock as of the frame that carried it, in nanoseconds since
    /// the Unix epoch, or `None` when the capture format carried no timestamp
    /// ([`PassiveFrame::observed_at_ns`](wz_session_core::passive::PassiveFrame::observed_at_ns)).
    /// A `time` term reads it as a tick of the clock of the row's interface
    /// ([`RowFacts::interface`]), and at the nanosecond where none is known.
    pub observed_at_ns: Option<u64>,
    /// R311y638 (§1.1r) — milliseconds from the capture's first instant to
    /// this record's, or `None` when either end is unknown.
    ///
    /// `None` covers two different absences that a filter answers identically:
    /// this record had no clock, or the plane was never told where the capture
    /// began. Both mean the question cannot be decided HERE, which is the only
    /// thing a predicate needs to know.
    pub elapsed_ms: Option<u64>,
    /// R311y641 (§1.1n) — byte offset of this record's message within the
    /// framing unit that carried it, composed from
    /// [`PassiveFrame::unit_offset`](wz_session_core::passive::PassiveFrame::unit_offset),
    /// [`PassiveFrame::batch_offset`](wz_session_core::passive::PassiveFrame::batch_offset)
    /// and the record's own span within the batch.
    ///
    /// `0` is the front of a unit. Anything above it is a record a reader that
    /// treated a framing unit as ONE message would never have seen at all —
    /// which is what R311y631 measured and, until R311y641, could only report
    /// as an ordinal.
    ///
    /// R311y645 (§4.37 / §4.38) — an `Option`, and it was NOT one until this
    /// round, which is the whole of the defect. The number was the record's
    /// offset within its `Frame`'s PAYLOAD while the name said framing unit, so
    /// `offset == 0` selected every record that merely came first inside its own
    /// frame — however deep into the unit that frame began. `None` now covers
    /// the two cases where no wire coordinate exists at all: a batch
    /// decompressed out of an lz4 body and a batch reassembled from several
    /// fragments both index a buffer this reader built, and the old field
    /// reported those buffer offsets as capture ones.
    pub unit_offset: Option<u64>,
    /// R311y644 (§1.1p) — milliseconds from the SOURCE stamping this record to
    /// this observer seeing it, or `None` when the question cannot be answered
    /// here.
    ///
    /// `None` covers three absences a predicate answers identically: the record
    /// carries no source clock (a `Query`, an `Err`, a `Put` with its `T` flag
    /// clear), the capture carried no arrival clock, or the source's stamp is
    /// LATER than the arrival -- which is not a negative delay but proof the two
    /// machines' clocks are offset.
    pub source_delay_ms: Option<u64>,
    /// R311y636 (§1.1v) — the outcome of the exchange this record opened, or
    /// `None` on a plane that does not correlate exchanges.
    ///
    /// `None` is a statement about the PLANE and not about the traffic, which
    /// is why it makes the outcome terms undecidable rather than false: the
    /// throughput plane has not decided that this record's exchange had no
    /// replies, it has decided nothing at all about exchanges.
    pub outcome: Option<OutcomeView>,
    /// R2757 (open debt 790) — the ZID the node that SENT this record
    /// announced, or `None` where this capture never learned one.
    ///
    /// The answer comes from the node plane
    /// ([`crate::node::SessionGrouping`]), carried to the walk as a
    /// [`crate::node::ListContext`]. It is NOT re-derived here, and that is
    /// the same rule `crate::payload` states for `kind`: a second reading is a
    /// second spelling, and two spellings of one record's identity is how the
    /// planes come to disagree about who sent it.
    ///
    /// # What `None` means, and the one thing it does NOT mean
    ///
    /// A [`crate::node::ObservedLink`] exists only where BOTH ends named
    /// themselves with an INIT on one flow, so a capture that began
    /// mid-session has no link for its lists and every record on them answers
    /// `None` here. That is an honest absence — nobody announced an identity
    /// this capture could read — and it is the absence [`Self::keyexpr`]
    /// already spells.
    ///
    /// It does NOT mean "this record had no sender". Reporting a stand-in for
    /// one would put an identity on the wire that nobody sent, which is the
    /// line the consumer's own half-row rule draws from the other side.
    pub zid: Option<&'a [u8]>,
    /// The ZID the node this record was SENT TO announced, or `None` where
    /// this capture never learned one: the other end of [`Self::zid`], from
    /// the same node plane and with the same meaning of `None`. What the
    /// `zids` and `session` terms read beside the sender's.
    pub receiver_zid: Option<&'a [u8]>,
    /// The record's message as the dissection walked it, inside the transport
    /// message that carried it, for the terms that name a field by its path
    /// ([`crate::field_path`]); `None` where this plane did not walk it.
    ///
    /// `None` is the plane's to answer for and never a statement about the
    /// message: the bytes were not kept whole (a batch this reader could not
    /// open), the message did not walk, or the selector holds no path term and
    /// the walk was not worth making ([`Filter::reads_tree`]). A path term over
    /// it is undecidable, which is the rule every other optional field here
    /// keeps; a tree that was walked and lacks the field is the decided `no`,
    /// except for a field of a `Frame` the tree did not read
    /// ([`crate::field_path::Envelope::Unread`]), which is undecidable too.
    pub tree: Option<&'a crate::field_path::RecordTree>,
    /// Where the record was carried: the messages around it, the packet, the
    /// flow and its endpoints. `None` where the plane was not given them, and
    /// then every term over them is undecidable.
    pub row: Option<RowFacts<'a>>,
    /// What the end-to-end judge made of the record, in the words the `e2e`
    /// terms read ([`crate::e2e_words`]), or `None` where whether it is a frame
    /// cannot be decided here.
    ///
    /// A record that is not a `Push` carrying a `put` carries no frame, and
    /// that needs no declarations to say: [`E2eWords::NONE`](crate::e2e_words::E2eWords::NONE)
    /// on every plane. A sample is judged only by the payload plane, and only
    /// when it was handed declarations (`crate::e2e_plane`); `None` there is
    /// a plane handed none, or a sample whose key did not resolve, so no rule
    /// can be matched against it.
    pub e2e: Option<crate::e2e_words::E2eWords>,
}

/// Whether a judged message is a record, and of what kind: the three states a
/// row can be in, kept apart because two of them would otherwise be one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Record {
    /// A record of this kind.
    Is(RecordKind),
    /// A ROW THAT CARRIES NO RECORD: a `Declare`, an `Interest`, an `Oam`, a
    /// transport message. The row was read and holds none, so every term about
    /// a record (`key`, `kind`, `bytes`, `value`, `delay`, the outcome terms)
    /// is about a field the row does not carry, and is DECIDED as a path the
    /// walked tree lacks is: `==` and the orderings say `no`, `!=` says `yes`.
    None,
    /// A record this capture cannot read: a `ResponseFinal` whose request the
    /// capture does not hold answers every record term as that request would,
    /// and the request is not there. Every term about a record is UNDECIDED,
    /// never `no`.
    Unread,
}

/// THE ROW'S FACTS, as the `msg`, `src`, `dst`, `addr`, `sport`, `dport`,
/// `port`, `link`, `flow`, `packet`, `row`, `iface` and `iface.all` terms
/// read them.
///
/// One value per message row, built by [`RowFacts::of`] for every reader of a
/// row, so a census plane judging a record and the field document judging the
/// row it sits in read the same packet number and the same endpoints.
#[derive(Debug, Clone, Copy)]
pub struct RowFacts<'a> {
    /// The names of the messages the record rode in, outermost first: the
    /// transport message, and for a record of a batch the network message as
    /// well (`["Frame", "Push"]`). A `msg` term is `yes` when ANY of them is
    /// the name asked, as a display filter reads a packet's layers.
    pub messages: &'a [&'a str],
    /// Whether the row may carry a message `messages` does not name: the part
    /// of a batch past where its walk stopped, which may hold a record no
    /// reader named. A `msg` term naming none of `messages` is then undecided
    /// rather than `no` ([`Self::with_an_unread_remainder`]).
    pub unread_remainder: bool,
    /// The packet carrying the message's first byte, as the documents number
    /// it (a datagram row's `packet`, a stream row's `first_byte.packet`), or
    /// `None` where the reader cannot place it.
    pub packet: Option<u64>,
    /// The row's produced-index in its list: how many messages the list had
    /// produced before it, which no front trim moves. What a `row` term looks
    /// the row up by ([`RowOrdinals`]); `None` where the walk did not say.
    pub produced: Option<u64>,
    /// The number of the message list the row belongs to (a live handle's
    /// `list_id`).
    pub flow: u64,
    /// The link the flow was read off.
    pub link: crate::link::LinkKind,
    /// The end that sent the message.
    pub src: crate::link::Endpoint,
    /// The end it was sent to.
    pub dst: crate::link::Endpoint,
    /// The flow's word for whether its bytes are zenoh, from the evidence the
    /// flow holds when the row is judged, or `None` where the plane was handed
    /// none (a list no census named). A flow's word moves as its Inits arrive,
    /// so a row's answer to a `zenoh` term is as true as the capture it was
    /// judged over, and the since door reports the rows it moved as revised.
    pub zenoh: Option<crate::session_table::ZenohVerdict>,
    /// The capture interface the packet that carried the row's first byte was
    /// read off ([`Self::packet`]), or `None` where the plane was handed none
    /// (a list no census named, the serial line, a row placed at no packet):
    /// what an `iface` term reads, and the clock a `time` term compares at
    /// ([`Self::with_interface`]).
    pub interface: Option<crate::ip_facts::PacketInterface>,
}

/// The names of the messages one record or row rode in, outermost first, held
/// for a [`RowFacts`] to borrow: the transport message the frame is (none for a
/// lowlatency unit, which IS its network message, nor for a frame that did not
/// decode) and the network message, when there is one.
#[derive(Debug, Clone, Copy)]
pub struct MessageNames {
    names: [&'static str; 2],
    len: usize,
}

impl MessageNames {
    /// The names around `record` (a network message's name) inside `frame`.
    pub fn of(
        frame: &wz_session_core::passive::PassiveFrame,
        record: Option<&'static str>,
    ) -> Self {
        let mut out = Self {
            names: ["", ""],
            len: 0,
        };
        let transport = frame
            .frame
            .as_ref()
            .ok()
            .map(|f| f.kind_name())
            .filter(|name| *name != "Network");
        for name in [transport, record].into_iter().flatten() {
            out.names[out.len] = name;
            out.len += 1;
        }
        out
    }

    /// The names a single message carries: a scouting datagram's.
    pub fn one(name: &'static str) -> Self {
        Self {
            names: [name, ""],
            len: 1,
        }
    }

    /// The names, outermost first.
    pub fn as_slice(&self) -> &[&'static str] {
        &self.names[..self.len]
    }
}

impl<'a> RowFacts<'a> {
    /// The facts of a row of `flow` that travelled in `direction`: `a` is from
    /// the flow's lesser endpoint to its greater.
    pub fn of(
        messages: &'a [&'a str],
        packet: Option<usize>,
        produced: Option<u64>,
        list: usize,
        flow: &crate::link::FlowKey,
        direction: Direction,
        zenoh: Option<crate::session_table::ZenohVerdict>,
    ) -> Self {
        let (src, dst) = match direction {
            Direction::A => (flow.low, flow.high),
            Direction::B => (flow.high, flow.low),
        };
        Self {
            messages,
            unread_remainder: false,
            packet: packet.map(|p| p as u64),
            produced,
            flow: list as u64,
            link: flow.link(),
            src,
            dst,
            zenoh,
            interface: None,
        }
    }

    /// These facts, with the capture interface the row's packet was read off:
    /// what a plane that holds a census of the lists hands an `iface` term.
    pub fn with_interface(self, interface: Option<crate::ip_facts::PacketInterface>) -> Self {
        Self { interface, ..self }
    }

    /// These facts for the unread remainder of the row's batch: a record that
    /// may stand there has no name any reader gave it.
    pub fn with_an_unread_remainder(self) -> Self {
        Self {
            unread_remainder: true,
            ..self
        }
    }
}

/// An interface as a packet names it: its pcapng section and its id within
/// that section.
type InterfaceAt = (u32, u32);

/// THE NAMES ONE CAPTURE GIVES ITS INTERFACES, as an `iface` term is read
/// against them ([`Filter::interfaces_named_by`]).
///
/// An interface is named by its section and its id within it, as a packet
/// names the one it was read off; ids restart in each pcapng section, so the
/// same id in two sections is two interfaces. One no description numbers,
/// one a description numbers with no name, and one described twice with two
/// names are interfaces this capture cannot name.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct InterfaceNames {
    /// `((section, id), name)` for each interface the capture names, sorted.
    named: Vec<(InterfaceAt, String)>,
}

impl InterfaceNames {
    /// The names `described` give, in the walk's order
    /// ([`crate::Dissection::described_interfaces`]).
    pub fn of(described: &[crate::pcapng::InterfaceDescription]) -> Self {
        let key = |i: &crate::pcapng::InterfaceDescription| {
            (u32::try_from(i.section).unwrap_or(u32::MAX), i.id)
        };
        let mut keys: Vec<InterfaceAt> = described.iter().map(key).collect();
        keys.sort_unstable();
        keys.dedup();
        let named = keys
            .into_iter()
            .filter_map(|at| {
                let mut names = described
                    .iter()
                    .filter(|i| key(i) == at)
                    .map(|i| i.name.as_deref());
                let first = names.next()??;
                names
                    .all(|name| name == Some(first))
                    .then(|| (at, String::from(first)))
            })
            .collect();
        Self { named }
    }

    /// The name the capture gives interface `id` of section `section`, or
    /// `None` where it cannot name it.
    pub fn name_of(&self, section: u32, id: u32) -> Option<&str> {
        self.named
            .binary_search_by_key(&(section, id), |(at, _)| *at)
            .ok()
            .map(|at| self.named[at].1.as_str())
    }

    /// The interfaces named `name`, and the interfaces named anything else,
    /// each sorted.
    fn split(&self, name: &str) -> (Vec<InterfaceAt>, Vec<InterfaceAt>) {
        let mut matching = Vec::new();
        let mut other = Vec::new();
        for (at, named) in &self.named {
            if named == name {
                matching.push(*at);
            } else {
                other.push(*at);
            }
        }
        (matching, other)
    }
}

/// Which of the row facts that MOVE after a row was judged a selector reads:
/// the flow's word for whether its bytes are zenoh, which moves when the flow's
/// first Init arrives, and the place of its list, which moves when a flow
/// appears in front of it. A fold kept between calls begins again when a fact
/// it reads moved (`crate::node::SessionGrouping`'s `continues_as`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct MovingFacts {
    /// A `zenoh` term.
    pub(crate) word: bool,
    /// A `flow` term no document's numbers were read for.
    pub(crate) place: bool,
}

/// What a record's payload is, as the `value` term reads it.
///
/// A sibling of [`RecordView::payload_bytes`] and answering the same
/// question one step further: not how many bytes the payload has but which.
/// It borrows from the decoded message, so a plane that folds records pays
/// nothing for it unless a selector asks.
///
/// There is deliberately no "a prefix of the payload" state. Every plane here
/// walks a message that decoded whole, and a payload whose length the wire
/// does not back is [`Self::Unavailable`] already (the same line
/// `payload_bytes` draws with `None`), so a `contains` answer is never
/// "no" about bytes that were cut off.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Content<'a> {
    /// The payload cannot be told from this record: a `Del` carries none, a
    /// `Query`'s value that this build cannot open is one opaque ext, and a
    /// payload that rides shared memory is a descriptor on this wire, not the
    /// data. A `value` term over it is undecidable and never false.
    Unavailable,
    /// The payload was here and the capture has let go of it to stay inside its
    /// byte ceiling ([`crate::DissectionLimits::stream_bytes_total`]). A
    /// `value` term over it is undecidable, as over [`Self::Unavailable`]; the
    /// two are apart because this one could be told when the message arrived.
    Retired,
    /// The payload, every byte of it. An empty slice is a real empty payload.
    Whole(&'a [u8]),
}

/// A three-valued answer.
///
/// [`Self::Unknown`] is not "probably not". It is "this capture does not carry
/// the fact this predicate needs", and it is a distinct outcome all the way out
/// to [`crate::filter::Selection::undecided`] so a reader can see how much of the capture the
/// filter could not speak about.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Truth {
    /// The record matches.
    Yes,
    /// The record does not match.
    No,
    /// The capture does not carry what deciding would need.
    Unknown,
}

impl Truth {
    fn of(b: bool) -> Self {
        if b {
            Self::Yes
        } else {
            Self::No
        }
    }

    /// Kleene negation: the unknown stays unknown.
    fn not(self) -> Self {
        match self {
            Self::Yes => Self::No,
            Self::No => Self::Yes,
            Self::Unknown => Self::Unknown,
        }
    }
}

/// How the six comparisons are spelled, once.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Op {
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
}

impl Op {
    pub(crate) fn apply(self, lhs: u64, rhs: u64) -> bool {
        match self {
            Self::Eq => lhs == rhs,
            Self::Ne => lhs != rhs,
            Self::Lt => lhs < rhs,
            Self::Le => lhs <= rhs,
            Self::Gt => lhs > rhs,
            Self::Ge => lhs >= rhs,
        }
    }

    const fn as_str(self) -> &'static str {
        match self {
            Self::Eq => "==",
            Self::Ne => "!=",
            Self::Lt => "<",
            Self::Le => "<=",
            Self::Gt => ">",
            Self::Ge => ">=",
        }
    }
}

/// THE SELECTOR'S FIELDS, declared once.
///
/// The parser reads a field's name through [`Field::from_name`] and the
/// unknown-field refusal prints [`Field::ALL`], both out of this one list, so a
/// field cannot be accepted and go unnamed, or be named and refused. They were
/// three hand-written lists (the parser's `match`, the name table a value error
/// reads, and the refusal's sentence) and `zid` was in the first two and not the
/// third, which is the disagreement this replaces.
///
/// A macro rather than a table beside an enum, because the two halves have to
/// be written together: an enum variant with no row would be a field no text can
/// name, and a row with no variant a name the parser cannot act on.
macro_rules! selector_fields {
    ($($variant:ident => $name:literal,)+) => {
        /// A field of the selector language, as the parser reads it.
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        enum Field {
            $($variant,)+
        }

        impl Field {
            /// Every field, in the order the refusal lists them.
            const ALL: &'static [Field] = &[$(Field::$variant,)+];

            /// The word a selector writes for this field.
            const fn name(self) -> &'static str {
                match self {
                    $(Field::$variant => $name,)+
                }
            }
        }
    };
}

selector_fields! {
    Key => "key",
    Dir => "dir",
    Kind => "kind",
    Bytes => "bytes",
    Time => "time",
    Elapsed => "elapsed",
    Offset => "offset",
    Delay => "delay",
    Zid => "zid",
    Replies => "replies",
    Errs => "errs",
    FirstReply => "first_reply",
    Completion => "completion",
    Closed => "closed",
    Value => "value",
    Node => "node",
    Msg => "msg",
    Src => "src",
    Dst => "dst",
    Addr => "addr",
    Sport => "sport",
    Dport => "dport",
    Port => "port",
    Link => "link",
    Flow => "flow",
    Packet => "packet",
    Zenoh => "zenoh",
    E2e => "e2e",
    E2eCrc => "e2e.crc",
    E2eCounter => "e2e.counter",
    E2eTimeout => "e2e.timeout",
    Row => "row",
    Zids => "zids",
    Session => "session",
    Iface => "iface",
    IfaceAll => "iface.all",
}

/// The words a `msg` term takes: every message name a row or a record can
/// carry, transport, network and scouting. Held to the dissection's own
/// `MessageName` words (and the walker's `Unknown`) by a test, so a message the
/// walker learns cannot be one a selector refuses.
pub const MESSAGE_WORDS: &[&str] = &[
    "Init",
    "Open",
    "Close",
    "KeepAlive",
    "Frame",
    "Fragment",
    "Join",
    "Oam",
    "Push",
    "Request",
    "Response",
    "ResponseFinal",
    "Interest",
    "Declare",
    "Scout",
    "Hello",
    "Unknown",
];

impl Field {
    /// The field a selector's word names, or `None` for a word the language
    /// does not have. The ONLY way text becomes a field.
    fn from_name(word: &str) -> Option<Self> {
        Self::ALL.iter().copied().find(|f| f.name() == word)
    }
}

/// The names of every field of the selector language, in the order the
/// unknown-field refusal prints them.
///
/// For a consumer that holds its own copy of the vocabulary (a header comment,
/// a completion list) to be held to the language by a test, and the walk the
/// refusal's sentence is built from, so the two cannot differ.
pub fn field_names() -> Vec<&'static str> {
    Field::ALL.iter().map(|f| f.name()).collect()
}

impl Field {
    /// The operators a term over this field admits, as the field list prints
    /// them. `not in` is `in`'s negation and is not listed apart.
    ///
    /// A table beside the parser, and held to it by
    /// `the_field_list_names_the_operators_the_parser_admits`, which offers
    /// every operator to every field and compares what is refused.
    const fn operators(self) -> &'static [&'static str] {
        const ORDERED: &[&str] = &["==", "!=", "<", "<=", ">", ">=", "in"];
        const EQUALITY: &[&str] = &["==", "!=", "in"];
        const TEXT: &[&str] = &["==", "!=", "in", "contains", "matches"];
        match self {
            Self::Key | Self::Value => TEXT,
            Self::Dir
            | Self::Kind
            | Self::Zid
            | Self::Closed
            | Self::Msg
            | Self::Src
            | Self::Dst
            | Self::Addr
            | Self::Link
            | Self::Zenoh
            | Self::E2e
            | Self::E2eCrc
            | Self::E2eCounter
            | Self::E2eTimeout
            | Self::Zids
            | Self::Session
            | Self::Iface => EQUALITY,
            // The binder replaces a `node` term whole, one name per term, and
            // `iface.all in {a, b}` read term by term would not be "every
            // interface is one of these".
            Self::Node | Self::IfaceAll => &["==", "!="],
            Self::Bytes
            | Self::Time
            | Self::Elapsed
            | Self::Offset
            | Self::Delay
            | Self::Replies
            | Self::Errs
            | Self::FirstReply
            | Self::Completion
            | Self::Sport
            | Self::Dport
            | Self::Port
            | Self::Flow
            | Self::Packet
            | Self::Row => ORDERED,
        }
    }

    /// The closed set of words this field's value is one of, where it has one.
    fn words(self) -> Option<Vec<&'static str>> {
        match self {
            Self::Dir => Some(alloc::vec!["a", "b"]),
            Self::Kind => Some(RecordKind::names()),
            Self::Closed => Some(alloc::vec!["yes", "no"]),
            Self::Msg => Some(MESSAGE_WORDS.to_vec()),
            Self::Link => Some(crate::link::LinkKind::names()),
            Self::Zenoh => Some(crate::session_table::ZenohVerdict::names()),
            _ => self.e2e_part().map(|part| part.words().to_vec()),
        }
    }

    /// The part of the end-to-end verdict this field reads, for the four that
    /// read one ([`crate::e2e_words`]).
    const fn e2e_part(self) -> Option<crate::e2e_words::E2ePart> {
        use crate::e2e_words::E2ePart;
        match self {
            Self::E2e => Some(E2ePart::Verdict),
            Self::E2eCrc => Some(E2ePart::Crc),
            Self::E2eCounter => Some(E2ePart::Counter),
            Self::E2eTimeout => Some(E2ePart::Timeout),
            _ => None,
        }
    }
}

/// THE FIELD LIST, `wz_dissect_selector_fields`'s document: every field a
/// selector can name, the operators each admits and, where its values are a
/// closed set, the words, rendered HERE for the reason [`diagnose_json`] is.
///
/// `{envelope,"matches":B,"fields":[…],"paths":[…]}`:
///
/// * `matches` -- whether this build compiles `matches` patterns (feature
///   `filter-regex`). Where it does not, no `operators` list carries
///   `matches`, so a consumer that offers what the lists offer offers nothing
///   the parser refuses.
/// * `fields` -- the fixed fields, `{"name","operators"}` and `words` for the
///   three whose values are a closed set (`dir`, `kind`, `closed`).
/// * `paths` -- every declared path into a record's dissection, from its
///   message root (`Push.qos.priority`), `{"path","kind","operators","len"}`
///   and `words` for a `label`. A selector may write any TAIL of a path; see
///   [`crate::field_path`]. `len` says whether `len()` reads the field, which
///   is its WIRE width in bytes (a text's UTF-8 bytes, not its characters).
///
/// The list is what a consumer completes against and checks a selector
/// against before it is sent, and the unknown-field refusal names only the few
/// names nearest the one typed: this is where the whole list is.
pub fn selector_fields_json() -> String {
    let patterns = crate::field_path::patterns_supported();
    let operators = |out: &mut String, ops: &[&str]| {
        out.push_str(",\"operators\":[");
        let mut first = true;
        for op in ops.iter().filter(|op| patterns || **op != "matches") {
            if !first {
                out.push(',');
            }
            first = false;
            wz_session_core::json::escape_into(op, out);
        }
        out.push(']');
    };
    let words = |out: &mut String, words: &[&str]| {
        out.push_str(",\"words\":[");
        for (i, w) in words.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            wz_session_core::json::escape_into(w, out);
        }
        out.push(']');
    };
    let mut out = String::from("{");
    crate::doc_revision::envelope_into(crate::doc_revision::SELECTOR_FIELDS, &mut out);
    let _ = fmt::Write::write_fmt(&mut out, format_args!(",\"matches\":{patterns}"));
    out.push_str(",\"fields\":[");
    for (i, field) in Field::ALL.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        out.push_str("{\"name\":");
        wz_session_core::json::escape_into(field.name(), &mut out);
        operators(&mut out, field.operators());
        if let Some(w) = field.words() {
            words(&mut out, &w);
        }
        out.push('}');
    }
    out.push_str("],\"paths\":[");
    for (i, path) in crate::field_path::catalog().iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        out.push_str("{\"path\":");
        wz_session_core::json::escape_into(&path.path, &mut out);
        let _ = fmt::Write::write_fmt(
            &mut out,
            format_args!(",\"kind\":\"{}\",\"len\":{}", path.kind, path.has_width),
        );
        operators(&mut out, path.operators);
        if let Some(w) = &path.words {
            words(&mut out, w);
        }
        out.push('}');
    }
    // Every rename since paths were first published: a former name a saved
    // selector holds still reads as the field it named, and this is what a
    // consumer rewrites its stored text by.
    out.push_str("],\"renamed\":[");
    for (i, r) in crate::field_path::renamed().iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        out.push_str("{\"from\":");
        wz_session_core::json::escape_into(r.from, &mut out);
        out.push_str(",\"to\":");
        wz_session_core::json::escape_into(r.to, &mut out);
        let _ = fmt::Write::write_fmt(&mut out, format_args!(",\"since\":{}}}", r.since));
    }
    out.push_str("]}");
    out
}

/// The clock a clock-time term is read on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ClockZone {
    /// A clock this many milliseconds ahead of UTC all year.
    Fixed(i64),
    /// A clock that goes forward and back as a POSIX TZ rule says (`tz`).
    Rule(tz::ZoneRule),
}

impl ClockZone {
    /// The clock `rule` keeps: one offset where it never changes.
    fn of(rule: tz::ZoneRule) -> Self {
        match rule.fixed_east_ms() {
            Some(east_ms) => Self::Fixed(east_ms),
            None => Self::Rule(rule),
        }
    }
}

/// Where a `time` value written with no offset sits in the selector's text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Unzoned {
    /// The value's first byte, its opening quote for a quoted one.
    start: usize,
    /// One past the value's last byte, its closing quote included.
    end: usize,
    /// Where an offset is written: after the value's last character, inside
    /// its quotes for a quoted one.
    insert_at: usize,
}

/// One comparison, already validated against its field's admissible operators.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Term {
    /// A keyexpr pattern, matched against the record's key.
    Key {
        pattern: String,
        negated: bool,
    },
    /// R2757 (open debt 790) — the ZID a record's sender announced.
    ///
    /// The wanted value is held as BYTES rather than as the hex the selector
    /// was written in, so evaluation does no parsing and — more to the point —
    /// so `a1a1a1a1` and `A1A1A1A1` are one term rather than two that never
    /// match each other. The record side is bytes already; making the written
    /// side bytes too is what puts the two on one axis.
    ///
    /// The text is kept as well, because what a value NAMES depends on the
    /// capture it is judged in: [`Filter::resolved_against`] reads it as a
    /// prefix of the capture's zids and replaces `want` by the zid it names.
    /// `written` is lower case, the case [`zid_to_zenoh_hex`] prints, and
    /// `span` is the byte range of the value token in the selector, which is
    /// where an ambiguity points.
    ///
    /// [`zid_to_zenoh_hex`]: wz_session_core::zid_hex::zid_to_zenoh_hex
    Zid {
        want: Vec<u8>,
        written: String,
        span: (usize, usize),
        negated: bool,
    },
    Dir {
        want: Direction,
        negated: bool,
    },
    Kind {
        want: RecordKind,
        negated: bool,
    },
    Bytes {
        op: Op,
        value: u64,
    },
    /// An instant and the unit its last digit names: an integer of
    /// milliseconds, or a date read at its offset or its zone rule (`clock`,
    /// `tz`). `unzoned` is where a date written with neither sits, for a
    /// binder that zones it.
    Time {
        op: Op,
        value: clock::WrittenInstant,
        unzoned: Option<Unzoned>,
    },
    /// A clock time with no date, nanoseconds after the midnight of the clock
    /// `zone` keeps, and the unit of its last digit: the instant is that time
    /// on the day the clock reads the capture's first instant in
    /// (`clock::anchor`, `tz::anchor_in`). `unzoned` as for `Term::Time`.
    Clock {
        op: Op,
        of_day_ns: u64,
        unit_ns: u64,
        zone: ClockZone,
        unzoned: Option<Unzoned>,
    },
    /// Either end of the record is this node: the sender (`zid`) or the
    /// receiver. `!=` is built as the negation.
    Zids {
        want: ZidValue,
    },
    /// The record went between these two nodes, either way. `!=` is built as
    /// the negation.
    Session {
        pair: [ZidValue; 2],
    },
    /// R311y638 (§1.1r) — the same comparison against the capture-relative
    /// clock.
    Elapsed {
        op: Op,
        value: u64,
    },
    /// R311y641 (§1.1n) — the byte-offset axis: where in its framing unit the
    /// record's message began.
    Offset {
        op: Op,
        value: u64,
    },
    /// R311y644 (§1.1p) -- the one-way axis: source stamp to observer arrival.
    Delay {
        op: Op,
        value: u64,
    },
    /// R311y636 (§1.1v) — the outcome axis. One variant per field rather than a
    /// `field: OutcomeField` discriminant carried alongside, so a new outcome
    /// field cannot be added without the match below failing to compile.
    Replies {
        op: Op,
        value: u64,
    },
    Errs {
        op: Op,
        value: u64,
    },
    FirstReply {
        op: Op,
        value: u64,
    },
    Completion {
        op: Op,
        value: u64,
    },
    Closed {
        want: bool,
        negated: bool,
    },
    /// The content axis: the payload's bytes against `needle`.
    ///
    /// The needle is bytes and not text because a payload is bytes: the
    /// literal the reader typed (`"abc"`, `0x00ff`) is decoded once, at parse,
    /// so the per-record path is a slice comparison.
    Value {
        op: ValueOp,
        needle: Vec<u8>,
    },
    /// A node NAME. It never reaches a record: [`Filter::parse`] refuses a
    /// selector that holds one, and [`bind_nodes`] is what turns it into the
    /// `zid` term the name stands for. The variant exists so the binder can
    /// read the terms it must replace out of the one tree the parser builds,
    /// instead of keeping a second reader of the grammar that would disagree
    /// about where a term begins.
    Node {
        name: String,
        /// The byte range of the WHOLE term, field to value, which is what the
        /// binder replaces and what a refusal points at.
        span: (usize, usize),
        negated: bool,
    },
    /// The resolved keyexpr holding a run of text.
    KeyContains(String),
    /// The resolved keyexpr the pattern is found in.
    KeyMatches(Pattern),
    /// The payload's bytes the pattern is found in.
    ValueMatches(Pattern),
    /// A field of the record's dissection, named by its path.
    Path {
        path: FieldPath,
        test: PathTest,
    },
    /// One of the messages the row rode in has this name. `!=` is built as
    /// the negation.
    Msg(&'static str),
    /// An end's address is the one written. `!=` is built as the negation.
    Address {
        end: End,
        want: Address,
    },
    /// An end's port compares with the integer. `!=` is built as the negation.
    Ports {
        end: End,
        op: Op,
        value: u64,
    },
    /// The flow was read off this link.
    Link {
        want: crate::link::LinkKind,
        negated: bool,
    },
    /// The row's flow has this word for whether its bytes are zenoh
    /// ([`crate::session_table::ZenohVerdict`]), as the flow's evidence stands
    /// when the selector is judged.
    Zenoh {
        want: crate::session_table::ZenohVerdict,
        negated: bool,
    },
    /// The end-to-end judge's word for one part of the record's frame is this
    /// one ([`crate::e2e_words`]).
    E2e {
        part: crate::e2e_words::E2ePart,
        want: &'static str,
        negated: bool,
    },
    /// The row's list number compares with the integer.
    Flow {
        op: Op,
        value: u64,
    },
    /// The row's list is one of these LIST INDICES: a `flow` term after the
    /// numbers a document prints were read against its lists
    /// ([`Filter::numbered_by`]).
    FlowIn(Vec<u64>),
    /// The row's packet compares with the integer.
    Packet {
        op: Op,
        value: u64,
    },
    /// The row's place in the documents' row order compares with the integer,
    /// before the term was read against a dissection: no plane can place a row
    /// by it, so it is undecided ([`Filter::rows_numbered_by`]).
    Row {
        op: Op,
        value: u64,
    },
    /// A `row` term read against a dissection: the rows whose place satisfied
    /// it, as `(list, produced-index)` sorted ascending, and the lists the
    /// documents write, sorted. A row of any other list has no place.
    RowIn {
        rows: Vec<(u64, u64)>,
        lists: Vec<u64>,
    },
    /// The interface the row's packet was read off has this name (`iface`,
    /// `iface.all`), before the name was read against a capture: no plane can
    /// name an interface by it, so it is undecided
    /// ([`Filter::interfaces_named_by`]). `!=` is built as the negation.
    Iface {
        name: String,
    },
    /// An `iface` term read against a capture's interface names: `matching`
    /// the `(section, id)` of the interfaces it names `name`, `other` of
    /// those it names otherwise, each sorted. An interface in neither is one
    /// the capture cannot name.
    IfaceIn {
        name: String,
        matching: Vec<InterfaceAt>,
        other: Vec<InterfaceAt>,
    },
}

/// Which end of a row an address or port term asks about.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum End {
    /// The end that sent it (`src`, `sport`).
    Src,
    /// The end it went to (`dst`, `dport`).
    Dst,
    /// Either (`addr`, `port`): `yes` when one of them is.
    Either,
}

/// An address as a selector writes it, read once at parse into what the
/// endpoints hold. Which family it is decides which links it can name: an IP
/// address (with a prefix length, `10.0.0.0/8`) only the IP links, a MAC only
/// raweth, a decimal context id only vsock. A serial line has no address, and
/// no address term is `yes` on it.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Address {
    Ip { bytes: Vec<u8>, prefix: u8 },
    Mac([u8; 6]),
    Cid(u64),
}

impl Address {
    /// Read `text`: an IPv4 or IPv6 address with an optional `/prefix`, a MAC
    /// as six hex pairs joined by `:` or `-`, or a vsock context id in decimal.
    fn parse(text: &str) -> Option<Self> {
        use core::str::FromStr;
        let (address, prefix) = match text.split_once('/') {
            Some((a, p)) => (a, Some(p.parse::<u8>().ok()?)),
            None => (text, None),
        };
        if let Ok(v4) = core::net::Ipv4Addr::from_str(address) {
            let prefix = prefix.unwrap_or(32);
            return (prefix <= 32).then(|| Self::Ip {
                bytes: v4.octets().to_vec(),
                prefix,
            });
        }
        if let Ok(v6) = core::net::Ipv6Addr::from_str(address) {
            let prefix = prefix.unwrap_or(128);
            return (prefix <= 128).then(|| Self::Ip {
                bytes: v6.octets().to_vec(),
                prefix,
            });
        }
        if prefix.is_some() {
            return None;
        }
        let pairs: Vec<&str> = address.split([':', '-']).collect();
        if pairs.len() == 6 && pairs.iter().all(|p| p.len() == 2) {
            let mut mac = [0u8; 6];
            for (slot, pair) in mac.iter_mut().zip(&pairs) {
                *slot = u8::from_str_radix(pair, 16).ok()?;
            }
            return Some(Self::Mac(mac));
        }
        address.parse::<u64>().ok().map(Self::Cid)
    }

    /// Whether `end`, read off `link`, is this address.
    fn names(&self, end: &crate::link::Endpoint, link: crate::link::LinkKind) -> bool {
        use crate::link::LinkKind as L;
        match (link, self) {
            (L::Tcp | L::Udp, Self::Ip { bytes, prefix }) => {
                let have = end.addr();
                have.len() == bytes.len() && prefix_equal(have, bytes, usize::from(*prefix))
            }
            (L::RawEth, Self::Mac(mac)) => end.addr() == mac.as_slice(),
            (L::Vsock, Self::Cid(cid)) => end.vsock_cid() == Some(*cid),
            _ => false,
        }
    }
}

/// Whether the first `bits` bits of `a` and `b` agree.
fn prefix_equal(a: &[u8], b: &[u8], bits: usize) -> bool {
    let whole = bits / 8;
    if a[..whole] != b[..whole] {
        return false;
    }
    let rest = bits % 8;
    rest == 0 || {
        let mask = 0xFFu8 << (8 - rest);
        (a[whole] & mask) == (b[whole] & mask)
    }
}

/// An end's port, where the link has ports: TCP, UDP and vsock. A raweth
/// frame and a serial line carry none.
fn port_of(end: &crate::link::Endpoint, link: crate::link::LinkKind) -> Option<u64> {
    use crate::link::LinkKind as L;
    matches!(link, L::Tcp | L::Udp | L::Vsock).then_some(u64::from(end.port))
}

/// How a `value` term compares: the three the language admits.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ValueOp {
    Contains,
    Eq,
    Ne,
}

/// What a term reads of the node census a row is judged under
/// ([`crate::node::SessionGrouping`]) that a LATER packet can change for a row
/// already judged.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CensusFact {
    /// Nothing: the term's answer about a row stands as the capture grows.
    Settled,
    /// The zids: the ones the capture names, which a prefix is read against, and
    /// the two a list's handshake gives its rows. A list's first INIT is judged
    /// before the second has named the other end, so even a list that carries
    /// handshake messages alone holds rows this answer moves for.
    Zids,
    /// The flow's word for whether its bytes are zenoh.
    Word,
    /// The place of a row's list among the lists, which is what a `flow` term
    /// compares where no document's numbers were read for it.
    Place,
}

impl Term {
    /// Which fact of the census this term reads that can move after a row was
    /// judged by it. The ONE place a fold kept between calls learns when it
    /// must begin again ([`Filter::reads_zid`], [`Filter::reads_flow_word`]).
    ///
    /// Every term is written out, with no arm for the rest: a term the language
    /// gains is a compile error here until someone says which it reads, where a
    /// catch-all would let a fold go on over rows whose answer moved.
    fn reads_of_the_census(&self) -> CensusFact {
        match self {
            Self::Zid { .. } | Self::Zids { .. } | Self::Session { .. } => CensusFact::Zids,
            Self::Zenoh { .. } => CensusFact::Word,
            Self::Flow { .. } => CensusFact::Place,
            // The record's own bytes, its key through its session's
            // declarations, and its exchange: read off network messages, and a
            // list that carried one is never given a session without the fold
            // beginning again (`SessionGrouping::regroups_as`).
            Self::Key { .. }
            | Self::KeyContains(_)
            | Self::KeyMatches(_)
            | Self::Kind { .. }
            | Self::Bytes { .. }
            | Self::Delay { .. }
            | Self::Replies { .. }
            | Self::Errs { .. }
            | Self::FirstReply { .. }
            | Self::Completion { .. }
            | Self::Closed { .. }
            | Self::Value { .. }
            | Self::ValueMatches(_)
            | Self::E2e { .. }
            // The message, its packet and its flow's endpoints.
            | Self::Dir { .. }
            | Self::Path { .. }
            | Self::Msg(_)
            | Self::Address { .. }
            | Self::Ports { .. }
            | Self::Link { .. }
            | Self::Packet { .. }
            | Self::Offset { .. }
            // The packet's clock and the capture's origin, which a fold
            // compares for itself.
            | Self::Time { .. }
            | Self::Clock { .. }
            | Self::Elapsed { .. }
            // The interface a packet was read off, named before the packet.
            | Self::Iface { .. }
            | Self::IfaceIn { .. }
            // Read against the documents' numbering, which makes another selector
            // of it when what it picks moved. A reading that is the same picks
            // the same lists though others moved: the lists it named keep their
            // order and are among the ones it names now, so as many of them at
            // the same places are the same ones, each where it stood.
            | Self::FlowIn(_)
            | Self::RowIn { .. }
            // Undecided of every row until it is read.
            | Self::Row { .. }
            // Bound to a `zid` term before a selector judges anything.
            | Self::Node { .. } => CensusFact::Settled,
        }
    }

    /// The answer of a term about a RECORD over a row that carries none, or
    /// `None` for a term that is not about a record.
    ///
    /// The field is absent from what was read, and that is decided, on the
    /// rule a path the walked tree lacks follows: an equality or an ordering
    /// is `no`, an inequality `yes`, a substring or a pattern `no`.
    fn absent_from_a_row(&self) -> Option<Truth> {
        Some(match self {
            Self::Key { negated, .. }
            | Self::Kind { negated, .. }
            | Self::Closed { negated, .. }
            | Self::E2e { negated, .. } => Truth::of(*negated),
            Self::Bytes { op, .. }
            | Self::Delay { op, .. }
            | Self::Replies { op, .. }
            | Self::Errs { op, .. }
            | Self::FirstReply { op, .. }
            | Self::Completion { op, .. } => Truth::of(*op == Op::Ne),
            Self::Value { op, .. } => Truth::of(*op == ValueOp::Ne),
            Self::KeyContains(_) | Self::KeyMatches(_) | Self::ValueMatches(_) => Truth::No,
            _ => return None,
        })
    }

    fn eval(&self, record: &RecordView<'_>) -> Truth {
        match record.kind {
            Record::Is(_) => {}
            Record::None => {
                if let Some(answer) = self.absent_from_a_row() {
                    return answer;
                }
            }
            // The record is there and cannot be read: every term about it is
            // undecided, exactly where `absent_from_a_row` would have decided.
            Record::Unread => {
                if self.absent_from_a_row().is_some() {
                    return Truth::Unknown;
                }
            }
        }
        match self {
            // The row's own facts: undecidable where the plane was not given
            // them, decided everywhere else.
            Self::Msg(want) => match record.row {
                None => Truth::Unknown,
                Some(row) if row.messages.contains(want) => Truth::Yes,
                // A message past the stop may be the one asked for.
                Some(row) if row.unread_remainder => Truth::Unknown,
                Some(_) => Truth::No,
            },
            Self::Address { end, want } => match record.row {
                None => Truth::Unknown,
                Some(row) => Truth::of(match end {
                    End::Src => want.names(&row.src, row.link),
                    End::Dst => want.names(&row.dst, row.link),
                    End::Either => want.names(&row.src, row.link) || want.names(&row.dst, row.link),
                }),
            },
            Self::Ports { end, op, value } => match record.row {
                None => Truth::Unknown,
                Some(row) => {
                    let ends: &[&crate::link::Endpoint] = match end {
                        End::Src => &[&row.src],
                        End::Dst => &[&row.dst],
                        End::Either => &[&row.src, &row.dst],
                    };
                    Truth::of(
                        ends.iter()
                            .filter_map(|e| port_of(e, row.link))
                            .any(|p| op.apply(p, *value)),
                    )
                }
            },
            Self::Link { want, negated } => match record.row {
                None => Truth::Unknown,
                Some(row) => Truth::of((row.link == *want) != *negated),
            },
            // The flow's word is a fact about the FLOW, and a plane that was
            // handed no census of it (a live tap with no grouping) has none to
            // give: undecided, and never `no`, for the reason the `zid` arm
            // below states. `not zenoh == x` is undecided with it.
            Self::Zenoh { want, negated } => match record.row.map(|row| row.zenoh) {
                None | Some(None) => Truth::Unknown,
                Some(Some(word)) => Truth::of((word == *want) != *negated),
            },
            // A name no capture was asked about names no interface yet: a
            // plane that holds no census of the capture's interfaces cannot
            // say, and `no` would drop the row as one read off another.
            Self::Iface { .. } => Truth::Unknown,
            Self::IfaceIn {
                matching, other, ..
            } => match record.row.and_then(|row| row.interface) {
                None => Truth::Unknown,
                Some(read_off) => {
                    let at = (read_off.section, read_off.id);
                    if matching.binary_search(&at).is_ok() {
                        Truth::Yes
                    } else if other.binary_search(&at).is_ok() {
                        Truth::No
                    } else {
                        Truth::Unknown
                    }
                }
            },
            // Undecided where the judge could not be asked; a part the record
            // does not carry (every part of a record that is not a frame) is
            // decided, as a path the walked tree lacks is.
            Self::E2e {
                part,
                want,
                negated,
            } => match record.e2e {
                None => Truth::Unknown,
                Some(words) => Truth::of((words.word(*part) == Some(*want)) != *negated),
            },
            Self::Flow { op, value } => match record.row {
                None => Truth::Unknown,
                Some(row) => Truth::of(op.apply(row.flow, *value)),
            },
            Self::FlowIn(lists) => match record.row {
                None => Truth::Unknown,
                Some(row) => Truth::of(lists.contains(&row.flow)),
            },
            Self::Packet { op, value } => match record.row.map(|r| r.packet) {
                None | Some(None) => Truth::Unknown,
                Some(Some(packet)) => Truth::of(op.apply(packet, *value)),
            },
            // A row's place is the documents' to give, and a plane that was
            // not handed it cannot rank a row: undecided, never `no`.
            Self::Row { .. } => Truth::Unknown,
            Self::RowIn { rows, lists } => match record.row {
                Some(row) if lists.binary_search(&row.flow).is_ok() => match row.produced {
                    Some(at) => Truth::of(rows.binary_search(&(row.flow, at)).is_ok()),
                    None => Truth::Unknown,
                },
                _ => Truth::Unknown,
            },
            Self::Key { pattern, negated } => match record.keyexpr {
                // The undecidable case, and the one this module exists for: the
                // record HAS a keyexpr, the capture just never carried the
                // declaration that names it. Answering `no` would drop it from
                // the reader's total silently.
                None => Truth::Unknown,
                Some(target) => Truth::of(keyexpr_matches(pattern, target) != *negated),
            },
            // R2757 (open debt 790) — `None` is UNDECIDABLE and not `no`, for
            // the reason the `Key` arm above gives and one more that is this
            // axis's own.
            //
            // A record whose list carried no handshake HAS a sender; this
            // capture just never saw it name itself. Answering `no` would put
            // "we could not tell" and "it was somebody else" in one bucket,
            // and a reader asking `zid == x` would read a silent drop as a
            // measured exclusion. The consumer draws the same line from its
            // side: a half-row is a row whose value was not observed, not a
            // row whose value is absent.
            //
            // ⚠ AND `not zid == x` IS UNDECIDABLE TOO, which is why the
            // negation rides inside rather than wrapping the answer. Negating
            // an unknown gives an unknown: a record whose sender we cannot name
            // cannot be shown to be someone else either.
            // Compared in CANONICAL form. `want` came out of
            // `zenoh_hex_to_zid` and is length-trimmed; a wire zid from a peer
            // that padded it with trailing zero bytes prints as the same text
            // (`zid_to_zenoh_hex` zero-pads to 16), so it must select the same
            // node rather than a second one that reads alike.
            Self::Zid { want, negated, .. } => match record.zid {
                None => Truth::Unknown,
                Some(seen) => Truth::of(
                    (wz_session_core::zid_hex::canonical_zid(seen) == want.as_slice()) != *negated,
                ),
            },
            // Either end. One end that is the node is `yes` whatever the other
            // is; with neither, an end this capture never heard name itself
            // leaves the answer undecidable, for the reason the `Zid` arm gives.
            Self::Zids { want } => {
                let is_it = |seen: Option<&[u8]>| seen.is_some_and(|z| names_zid(z, &want.want));
                if is_it(record.zid) || is_it(record.receiver_zid) {
                    Truth::Yes
                } else if record.zid.is_some() && record.receiver_zid.is_some() {
                    Truth::No
                } else {
                    Truth::Unknown
                }
            }
            // An end that is neither node of the pair is another session,
            // whatever the other end is. Both ends named and each one of the
            // pair is the session when they are two nodes.
            Self::Session { pair } => {
                let of_the_pair = |seen: &[u8]| pair.iter().any(|end| names_zid(seen, &end.want));
                match [record.zid, record.receiver_zid] {
                    ends if ends.into_iter().flatten().any(|seen| !of_the_pair(seen)) => Truth::No,
                    [Some(from), Some(to)] => Truth::of(!same_node(from, to)),
                    _ => Truth::Unknown,
                }
            }
            Self::Dir { want, negated } => {
                Truth::of((dir_index(record.direction) == dir_index(*want)) != *negated)
            }
            Self::Kind { want, negated } => {
                Truth::of((record.kind == Record::Is(*want)) != *negated)
            }
            Self::Bytes { op, value } => match record.payload_bytes {
                // R311y637 (§1.1w) — the fifth undecidable case, and the one
                // that had been answering `no` instead: a payload this build
                // cannot size is not a payload of zero bytes.
                None => Truth::Unknown,
                Some(bytes) => Truth::of(op.apply(bytes, *value)),
            },
            Self::Time { op, value, .. } => match record.observed_at_ns {
                // The second undecidable case: pcap carries a timestamp per
                // packet and a raw byte-stream fixture carries none, so a
                // `time` term over a clockless capture is a question this
                // observation cannot answer. R311y615 made this representable
                // by keeping the clock an `Option` all the way up.
                None => Truth::Unknown,
                Some(ns) => instant_truth(*op, stamp_of(record, ns), *value),
            },
            // A clock time is a day's time until the capture says which day,
            // and the capture's first instant is the record's less its elapsed
            // time: undecidable exactly where `time` or `elapsed` is.
            // A clock time in a zone that changes its clock is undecided on a
            // day that skips or repeats it, as on a capture with no clock.
            Self::Clock {
                op,
                of_day_ns,
                unit_ns,
                zone,
                ..
            } => match (
                record.observed_at_ns,
                clock_instant(record, *of_day_ns, zone),
            ) {
                (Some(ns), Some(instant)) => instant_truth(
                    *op,
                    stamp_of(record, ns),
                    clock::WrittenInstant {
                        ns: instant,
                        unit_ns: *unit_ns,
                    },
                ),
                _ => Truth::Unknown,
            },
            // R311y638 (§1.1r) — undecidable for either of two reasons, and
            // deliberately not told apart: a record with no clock and a plane
            // with no origin both leave this question unanswerable here.
            Self::Elapsed { op, value } => match record.elapsed_ms {
                None => Truth::Unknown,
                Some(ms) => Truth::of(op.apply(ms, *value)),
            },
            // R311y645 (§4.37) — the fifth undecidable case, and it was decided
            // wrongly rather than left open until this round: a record walked
            // out of a decompressed or reassembled buffer has an offset into
            // that buffer and none into the capture, so the term declines
            // instead of reporting where the reader's own scratch space put it.
            Self::Offset { op, value } => match record.unit_offset {
                None => Truth::Unknown,
                Some(at) => Truth::of(op.apply(at, *value)),
            },
            // Undecidable for three different reasons the field's doc names,
            // and deliberately not told apart here: each means the question
            // cannot be answered about THIS record.
            Self::Delay { op, value } => match record.source_delay_ms {
                None => Truth::Unknown,
                Some(ms) => Truth::of(op.apply(ms, *value)),
            },
            // R311y636 (§1.1v). The third undecidable case, and the widest: a
            // plane with no exchange correlation carries no outcome at all, so
            // all five say so rather than guessing at a count of zero.
            Self::Replies { op, value } => match record.outcome {
                None => Truth::Unknown,
                Some(o) => Truth::of(op.apply(o.replies, *value)),
            },
            Self::Errs { op, value } => match record.outcome {
                None => Truth::Unknown,
                Some(o) => Truth::of(op.apply(o.errs, *value)),
            },
            // The fourth: an exchange nothing answered has no first-reply
            // interval, so `first_reply > 100` over it is not `no`. Saying `no`
            // would rank the query that never came back among the fast ones.
            // The question a reader means by that is `replies == 0`, and it is
            // decidable.
            Self::FirstReply { op, value } => match record.outcome.and_then(|o| o.first_reply_ms) {
                None => Truth::Unknown,
                Some(ms) => Truth::of(op.apply(ms, *value)),
            },
            Self::Completion { op, value } => match record.outcome.and_then(|o| o.completion_ms) {
                None => Truth::Unknown,
                Some(ms) => Truth::of(op.apply(ms, *value)),
            },
            Self::Closed { want, negated } => match record.outcome {
                None => Truth::Unknown,
                Some(o) => Truth::of((o.closed == *want) != *negated),
            },
            // The content axis. `Unavailable` is the sixth undecidable case: a
            // record whose payload this capture cannot tell is not a record
            // whose payload is different, so `value != "x"` over it is
            // undecidable too, for the reason the `Zid` arm gives.
            Self::Value { op, needle } => match record.value {
                Content::Unavailable | Content::Retired => Truth::Unknown,
                Content::Whole(bytes) => Truth::of(match op {
                    ValueOp::Contains => contains_bytes(bytes, needle),
                    ValueOp::Eq => bytes == needle.as_slice(),
                    ValueOp::Ne => bytes != needle.as_slice(),
                }),
            },
            // Unreachable through a `Filter` a caller holds, which refuses a
            // node name at parse. If a future path builds one anyway, the
            // honest answer is that it was not judged, and never a miss.
            Self::Node { .. } => Truth::Unknown,
            // The keyexpr as TEXT, for the reader who does not know the
            // pattern: undecidable where the reference did not resolve, as
            // `key ==` is.
            Self::KeyContains(needle) => match record.keyexpr {
                None => Truth::Unknown,
                Some(target) => Truth::of(target.contains(needle.as_str())),
            },
            Self::KeyMatches(pattern) => match record.keyexpr {
                None => Truth::Unknown,
                Some(target) => Truth::of(pattern.is_match(target.as_bytes())),
            },
            Self::ValueMatches(pattern) => match record.value {
                Content::Unavailable | Content::Retired => Truth::Unknown,
                Content::Whole(bytes) => Truth::of(pattern.is_match(bytes)),
            },
            // The seventh undecidable case: a plane that did not walk the
            // record's message cannot say what is in it. A tree that WAS
            // walked answers for every path, the absent ones included.
            Self::Path { path, test } => match record
                .tree
                .and_then(|tree| crate::field_path::judge(tree, path, test))
            {
                None => Truth::Unknown,
                Some(answer) => Truth::of(answer),
            },
        }
    }
}

/// Whether `haystack` holds `needle` as a run of bytes. The empty needle is in
/// every payload, the empty one included, as it is for a string.
pub(crate) fn contains_bytes(haystack: &[u8], needle: &[u8]) -> bool {
    needle.is_empty() || haystack.windows(needle.len()).any(|w| w == needle)
}

// R2757 (open debt 790) — `dir_index` used to be spelled here TOO, identically.
// It now lives once, in `crate::agg`, which is where the per-direction pairs it
// indexes are defined; see that function's doc for why a duplicate of a rule
// with this consequence is worth removing rather than keeping in sync.
use crate::agg::dir_index;

/// R2757 (open debt 790) — a ZID as written in a selector, as the bytes a
/// record carries.
///
/// Bare hex in ZENOH'S spelling, no prefix and no separators, either case.
///
/// THE NOTATION IS THE ONE EVERY OTHER SURFACE PRINTS. It used to be
/// the wire order, byte by byte: `0a0b0c0d` meant the bytes `0a 0b 0c 0d`, an
/// even number of digits was required, and it matched what the field document
/// then printed, so a reader could lift a zid off a row into a selector. That
/// spelling is not the one zenohd logs or the one a config file's `id` takes:
/// zenoh prints the little-endian id read as a `u128`, so the same node was
/// `af0b5b89…` in the log and `584f1edb…` in the census. Both documents and this
/// notation now go through [`zid_to_zenoh_hex`] and its inverse, so what a
/// reader copies from a row, a report, a log line or a config is what a selector
/// takes.
///
/// What that changes for a selector typed against the old notation: a leading
/// `0` is refused, exactly as zenohd refuses it in an `id`, and an ODD number of
/// digits is now the ordinary case (`4030201` is a zid; zenoh strips the leading
/// zero nibble when it prints one). A stored `zid == 0a0b0c0d` therefore fails
/// LOUDLY instead of quietly selecting some other node.
///
/// Two departures from [`zenoh_hex_to_zid`], both deliberate because a selector
/// is typed by a reader and not loaded from a config: UPPERCASE is accepted (the
/// selector took either case before, and `A1A1A1A1` and `a1a1a1a1` are one
/// zid), and a leading `+` is not (upstream's config loader takes it as a quirk
/// of `from_str_radix`; nothing here should).
///
/// ⚠ THE EMPTY GUARD IS UNREACHABLE FROM THE PARSER, and it is kept anyway —
/// with the reason stated rather than left to look like a live arm. `zid ==`
/// with nothing after it is refused one level up, by the tokenizer, as
/// `UnexpectedEnd`; measured, not assumed. What the guard buys is that this
/// function is correct on its OWN terms for a second caller that does not come
/// through the grammar.
///
/// [`zid_to_zenoh_hex`]: wz_session_core::zid_hex::zid_to_zenoh_hex
/// [`zenoh_hex_to_zid`]: wz_session_core::zid_hex::zenoh_hex_to_zid
fn parse_zid(value: &str, at: usize) -> Result<Vec<u8>, FilterError> {
    let refuse = || FilterError {
        at,
        kind: FilterErrorKind::UnknownValue {
            field: "zid",
            value: value.to_string(),
        },
    };
    if value.is_empty() || !value.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(refuse());
    }
    wz_session_core::zid_hex::zenoh_hex_to_zid(&value.to_ascii_lowercase()).ok_or_else(refuse)
}

/// A zid literal compared with a zid FIELD of a message's tree: [`parse_zid`],
/// and the zero id, spelled `0`.
///
/// The `zid` term names a node, and no node has the zero id, which is why
/// [`parse_zid`] refuses it as zenoh does. A path names a field, and a field
/// holds what the wire held: the zero id is a value a field can show, and is
/// shown as `0` ([`wz_session_core::zid_hex::zid_to_zenoh_hex`]), so a
/// selector must be able to write it back.
#[cfg(feature = "dissect")]
fn parse_zid_field(value: &str, at: usize) -> Result<Vec<u8>, FilterError> {
    if value == "0" {
        return Ok(wz_session_core::zid_hex::canonical_zid(&[0u8; 16]).to_vec());
    }
    parse_zid(value, at)
}

/// A zid a `zids` or `session` term names: the bytes, the digits as written
/// (lower case) and the byte span of the digits in the selector, kept for the
/// reason `Term::Zid` keeps them: a value of eight digits or more may be a
/// prefix, and which zid it names is the capture's to say.
#[derive(Debug, Clone, PartialEq, Eq)]
struct ZidValue {
    want: Vec<u8>,
    written: String,
    span: (usize, usize),
}

impl ZidValue {
    /// `text`, at `span` in the selector, as a zid a term of `field` names.
    fn parse(field: &'static str, text: &str, span: (usize, usize)) -> Result<Self, FilterError> {
        let want = parse_zid(text, span.0).map_err(|_| FilterError {
            at: span.0,
            kind: FilterErrorKind::UnknownValue {
                field,
                value: text.to_string(),
            },
        })?;
        Ok(Self {
            want,
            written: text.to_ascii_lowercase(),
            span,
        })
    }

    /// This value read against the zids a capture names, as a `zid` term's is
    /// ([`Filter::resolved_against`]), with an ambiguity recorded in `found`.
    fn resolved(&self, named: &NamedZids, found: &mut Vec<ZidAmbiguity>) -> Self {
        match named.resolve(&self.want, &self.written) {
            ZidResolution::AsWritten => self.clone(),
            ZidResolution::Names(want) => Self {
                want,
                ..self.clone()
            },
            ZidResolution::Ambiguous(candidates) => {
                found.push(ZidAmbiguity {
                    start: self.span.0,
                    end: self.span.1,
                    prefix: self.written.clone(),
                    candidates,
                });
                self.clone()
            }
        }
    }
}

/// Whether the zid a record carries is the one a term wants, compared in the
/// canonical form the `zid` term compares in.
fn names_zid(seen: &[u8], want: &[u8]) -> bool {
    wz_session_core::zid_hex::canonical_zid(seen) == want
}

/// Whether two zids a record carries are one node's.
fn same_node(a: &[u8], b: &[u8]) -> bool {
    wz_session_core::zid_hex::canonical_zid(a) == wz_session_core::zid_hex::canonical_zid(b)
}

/// The instant, in nanoseconds since the Unix epoch, a clock-time term
/// compares the record's own with: the clock time on the day the capture
/// began, whose first instant is the record's instant less its elapsed time.
///
/// The day and the zone are read in milliseconds: a day and an offset are
/// whole seconds, so the part of a millisecond the clock time carries is
/// added after them unchanged.
fn clock_instant(record: &RecordView<'_>, of_day_ns: u64, zone: &ClockZone) -> Option<u128> {
    let observed_ms = record.observed_at_ns? / clock::NANOS_PER_MILLI;
    let origin = observed_ms.checked_sub(record.elapsed_ms?)?;
    let of_day_ms = of_day_ns / clock::NANOS_PER_MILLI;
    let anchored_ms = match zone {
        ClockZone::Fixed(offset_ms) => clock::anchor(origin, of_day_ms, *offset_ms),
        ClockZone::Rule(rule) => tz::anchor_in(origin, of_day_ms, rule),
    }?;
    Some(
        u128::from(anchored_ms) * u128::from(clock::NANOS_PER_MILLI)
            + u128::from(of_day_ns % clock::NANOS_PER_MILLI),
    )
}

/// The stamp of a record observed at `ns`: a tick of the clock of the
/// interface its row's packet was read off, or the nanosecond the dissection
/// keeps where the plane holds no interface for it.
fn stamp_of(record: &RecordView<'_>, ns: u64) -> crate::capture_time::Stamp {
    let resolution = record
        .row
        .and_then(|row| row.interface)
        .map(|interface| interface.resolution);
    crate::capture_time::Stamp::of(ns, resolution)
}

/// A `time` term's answer about a packet stamped `at` against the written
/// `value`, the stretch `[value.ns, value.ns + value.unit_ns)`: `yes` when
/// every moment of the stamp satisfies the comparison, `no` when none does,
/// undecided when the stamp straddles a bound the comparison reads.
fn instant_truth(op: Op, at: crate::capture_time::Stamp, value: clock::WrittenInstant) -> Truth {
    let from = value.ns;
    let to = value.ns.saturating_add(u128::from(value.unit_ns));
    let (yes, no) = match op {
        Op::Lt => (at.ends_at_or_before(from), at.starts_at_or_after(from)),
        Op::Le => (at.ends_at_or_before(to), at.starts_at_or_after(to)),
        Op::Gt => (at.starts_at_or_after(to), at.ends_at_or_before(to)),
        Op::Ge => (at.starts_at_or_after(from), at.ends_at_or_before(from)),
        Op::Eq => (
            at.starts_at_or_after(from) && at.ends_at_or_before(to),
            at.ends_at_or_before(from) || at.starts_at_or_after(to),
        ),
        Op::Ne => return instant_truth(Op::Eq, at, value).not(),
    };
    if yes {
        Truth::Yes
    } else if no {
        Truth::No
    } else {
        Truth::Unknown
    }
}

/// A `time` term: milliseconds since the Unix epoch, a date with or without a
/// clock time, or a clock time alone, each with an offset, a zone rule in
/// brackets, or neither. `place` is where the value sits in the text.
fn time_term(op: Op, value: &str, at: usize, place: Unzoned) -> Result<Term, FilterError> {
    if reads_as_integer(value) {
        return Ok(Term::Time {
            op,
            value: clock::WrittenInstant::of_millis(integer(value, at)?),
            unzoned: None,
        });
    }
    if let Some((time, rule)) = tz::bracketed(value) {
        return time_in_rule(op, time, rule, value, at);
    }
    let refused = || FilterError {
        at,
        kind: FilterErrorKind::UnknownValue {
            field: "time",
            value: value.to_string(),
        },
    };
    let unzoned = |zoned: bool| (!zoned).then_some(place);
    Ok(match clock::time_literal(value).ok_or_else(refused)? {
        clock::TimeLiteral::Instant { at: instant, zoned } => Term::Time {
            op,
            value: instant,
            unzoned: unzoned(zoned),
        },
        clock::TimeLiteral::Clock {
            of_day_ns,
            unit_ns,
            offset_ms,
            zoned,
        } => Term::Clock {
            op,
            of_day_ns,
            unit_ns,
            zone: ClockZone::Fixed(offset_ms),
            unzoned: unzoned(zoned),
        },
    })
}

/// A `time` value `value`, written as the time `time` and the zone rule
/// `rule` in brackets after it. A date is read at the offset the rule puts in
/// force at that local time, and refused where the rule's clock skips it or
/// shows it twice; a clock time keeps the rule, for the day a capture gives it.
/// A time that also carries an offset names two zones and is refused.
fn time_in_rule(
    op: Op,
    time: &str,
    rule: &str,
    value: &str,
    at: usize,
) -> Result<Term, FilterError> {
    let refusal = |kind| FilterError { at, kind };
    let rule = tz::ZoneRule::parse(rule).map_err(|e| {
        refusal(FilterErrorKind::BadZone {
            value: value.to_string(),
            why: e.to_string(),
        })
    })?;
    let not_a_time = || {
        refusal(FilterErrorKind::UnknownValue {
            field: "time",
            value: value.to_string(),
        })
    };
    match clock::time_literal(time).ok_or_else(not_a_time)? {
        clock::TimeLiteral::Instant { zoned: true, .. }
        | clock::TimeLiteral::Clock { zoned: true, .. } => Err(not_a_time()),
        clock::TimeLiteral::Instant { at: local, .. } => {
            // The rule's transitions fall on whole seconds, so the millisecond
            // the local time falls in is in force where the time is.
            let local_ms = local
                .millis()
                .and_then(|ms| i64::try_from(ms).ok())
                .ok_or_else(not_a_time)?;
            match rule.resolve(local_ms) {
                tz::Local::One(east_ms) => Ok(Term::Time {
                    op,
                    value: clock::WrittenInstant {
                        ns: u128::try_from(
                            i128::try_from(local.ns).map_err(|_| not_a_time())?
                                - i128::from(east_ms) * i128::from(clock::NANOS_PER_MILLI),
                        )
                        .map_err(|_| not_a_time())?,
                        unit_ns: local.unit_ns,
                    },
                    unzoned: None,
                }),
                tz::Local::Skipped => Err(refusal(FilterErrorKind::SkippedLocalTime {
                    value: value.to_string(),
                })),
                tz::Local::Repeated => Err(refusal(FilterErrorKind::RepeatedLocalTime {
                    value: value.to_string(),
                })),
            }
        }
        clock::TimeLiteral::Clock {
            of_day_ns, unit_ns, ..
        } => Ok(Term::Clock {
            op,
            of_day_ns,
            unit_ns,
            zone: ClockZone::of(rule),
            unzoned: None,
        }),
    }
}

/// An interval of `field`: an integer of milliseconds, or a number and a unit
/// that comes to a whole number of them (`clock`).
fn duration(field: &'static str, value: &str, at: usize) -> Result<u64, FilterError> {
    if reads_as_integer(value) {
        return integer(value, at);
    }
    clock::duration_ms(value).ok_or_else(|| FilterError {
        at,
        kind: FilterErrorKind::UnknownValue {
            field,
            value: value.to_string(),
        },
    })
}

/// Whether a `time` or interval value is read as a bare integer: all digits,
/// or a word that does not open with one, which is refused as a number as it
/// was before dates and units were read.
fn reads_as_integer(value: &str) -> bool {
    let digit = |c: char| c.is_ascii_digit();
    value.chars().all(digit) || !value.starts_with(digit)
}

/// The parsed expression tree.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Node {
    /// The empty filter — every record matches, nothing is undecidable.
    Any,
    /// A selector with a zid prefix that begins more than one zid of the
    /// capture it was resolved against: it judges NOTHING there. Built only by
    /// [`Filter::resolved_against`], never by the parser, so a selector as typed
    /// is never this.
    Ambiguous,
    Or(Vec<Node>),
    And(Vec<Node>),
    Not(alloc::boxed::Box<Node>),
    Term(Term),
}

impl Node {
    fn eval(&self, record: &RecordView<'_>) -> Truth {
        match self {
            Self::Any => Truth::Yes,
            // `no` from a selector whose meaning is not settled would be a
            // measurement of nothing, so the answer is the one that says the
            // record was not judged.
            Self::Ambiguous => Truth::Unknown,
            Self::Term(t) => t.eval(record),
            Self::Not(inner) => inner.eval(record).not(),
            // Kleene conjunction: one decided `No` settles it whatever the rest
            // could not decide. Short-circuiting on `No` is not an optimisation
            // here, it is the semantics — `unknown AND no` must be `no`.
            Self::And(nodes) => {
                let mut unknown = false;
                for n in nodes {
                    match n.eval(record) {
                        Truth::No => return Truth::No,
                        Truth::Unknown => unknown = true,
                        Truth::Yes => {}
                    }
                }
                if unknown {
                    Truth::Unknown
                } else {
                    Truth::Yes
                }
            }
            // The dual: one decided `Yes` settles a disjunction.
            Self::Or(nodes) => {
                let mut unknown = false;
                for n in nodes {
                    match n.eval(record) {
                        Truth::Yes => return Truth::Yes,
                        Truth::Unknown => unknown = true,
                        Truth::No => {}
                    }
                }
                if unknown {
                    Truth::Unknown
                } else {
                    Truth::No
                }
            }
        }
    }
}

/// A compiled selector.
///
/// Parsed once and evaluated per record — the pattern chunk split, the operator
/// dispatch and every value conversion happen at [`Filter::parse`], so the
/// per-record path is a tree walk with no text handling in it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Filter {
    root: Node,
}

impl Default for Filter {
    fn default() -> Self {
        Self::any()
    }
}

impl Filter {
    /// The filter that selects everything.
    ///
    /// The identity the unfiltered entry points pass, so there is ONE fold in
    /// the aggregation planes rather than a filtered one and an unfiltered copy
    /// that drift.
    pub fn any() -> Self {
        Self { root: Node::Any }
    }

    /// `true` when this filter selects everything — an empty selector, or the
    /// literal [`Filter::any`].
    pub fn is_any(&self) -> bool {
        self.root == Node::Any
    }

    /// The filter that answers `not` this one: `yes` where this is `no`, `no`
    /// where it is `yes`, and undecided where it is.
    pub fn negated(&self) -> Self {
        Self {
            root: Node::Not(alloc::boxed::Box::new(self.root.clone())),
        }
    }

    /// Compile a selector.
    ///
    /// An empty (or all-whitespace) selector is [`Filter::any`]: the natural
    /// reading of "no filter given", and it keeps a caller wiring a command-line
    /// flag from having to special-case the empty string into a different code
    /// path.
    ///
    /// A selector that holds a `node` term is refused ([`FilterErrorKind::UnboundNode`])
    /// at the term: a node NAME is not something a record carries, so no
    /// record could be judged by it, and answering `no` (or `unknown`) for
    /// every record would be a silent empty table. [`bind_nodes`] is what
    /// resolves the name, and the text it returns parses.
    pub fn parse(source: &str) -> Result<Self, FilterError> {
        let filter = Self::parse_tree(source)?;
        let mut nodes = Vec::new();
        filter.root.node_terms(&mut nodes);
        match nodes.into_iter().next() {
            None => Ok(filter),
            Some(node) => Err(FilterError {
                at: node.span.0,
                kind: FilterErrorKind::UnboundNode { name: node.name },
            }),
        }
    }

    /// The parse itself, `node` terms included. [`Self::parse`] is this plus
    /// the refusal; the binder reads the terms it must replace out of it.
    fn parse_tree(source: &str) -> Result<Self, FilterError> {
        Self::parse_read(source).0
    }

    /// The parse, and what it read each lexed token as: one entry per token,
    /// `None` where the parse did not reach it. A selector the lexer refuses is
    /// never parsed, so it has no roles at all.
    fn parse_read(source: &str) -> (Result<Self, FilterError>, Vec<Option<TokenRole>>) {
        let tokens = match lex(source) {
            Ok(tokens) => tokens,
            Err(e) => return (Err(e), Vec::new()),
        };
        if tokens.is_empty() {
            return (Ok(Self::any()), Vec::new());
        }
        let mut parser = Parser {
            tokens: &tokens,
            at: 0,
            end: source.len(),
            roles: alloc::vec![None; tokens.len()],
        };
        let parsed = parser.expression().and_then(|root| match parser.peek() {
            Some(tok) => Err(FilterError {
                at: tok.at,
                kind: FilterErrorKind::TrailingInput,
            }),
            None => Ok(Self { root }),
        });
        (parsed, parser.roles)
    }

    /// Decide one record.
    pub fn matches(&self, record: &RecordView<'_>) -> Truth {
        self.root.eval(record)
    }

    /// `true` when some term of this selector compares the payload's bytes.
    ///
    /// For a plane that must KEEP a record's payload until it can be judged
    /// (the exchange plane judges at the close) to copy it only when a
    /// selector will read it, instead of holding every open query's bytes for
    /// the sake of a term nobody wrote.
    pub fn reads_value(&self) -> bool {
        self.root.reads_value()
    }

    /// `true` when some term names a field of the record's dissection by its
    /// path.
    ///
    /// For a plane to walk a record's message into a tree only when a
    /// selector will read it: the walk is the dearest thing a plane can do per
    /// record, and a selector of the fixed fields alone needs none of it.
    pub fn reads_tree(&self) -> bool {
        self.root.reads_tree()
    }

    /// `true` when some term reads the flow's word for whether its bytes are
    /// zenoh (`zenoh`): the one row fact that is the flow's EVIDENCE and so can
    /// move after a row was judged, when the flow's first Init arrives. For a
    /// fold that is kept between calls to begin again when such a word moves,
    /// and only then.
    pub fn reads_flow_word(&self) -> bool {
        self.root
            .any_term(&|term| term.reads_of_the_census() == CensusFact::Word)
    }

    /// `true` when some term reads the capture interface a row's packet was
    /// read off (`iface`, `iface.all`).
    pub fn reads_interfaces(&self) -> bool {
        self.root
            .any_term(&|term| matches!(term, Term::Iface { .. } | Term::IfaceIn { .. }))
    }

    /// The row facts that move after a row was judged which this selector
    /// reads, for a fold kept between calls.
    pub(crate) fn moving_facts(&self) -> MovingFacts {
        MovingFacts {
            word: self.reads_flow_word(),
            place: self
                .root
                .any_term(&|term| term.reads_of_the_census() == CensusFact::Place),
        }
    }

    /// `true` when some term reads the zids the capture names (`zid`, `zids`,
    /// `session`): a fold kept between calls must then begin again when the
    /// nodes the capture names move, since a prefix is read against them
    /// ([`Self::resolved_against`]) and a row, a transport message included, is
    /// judged by the zids its list's handshake gave it.
    ///
    /// The answer is the same of a selector and of what it was resolved to: one
    /// that was AMBIGUOUS in a capture has no term left and still reads the
    /// zids, since another node named can change what it is ambiguous between.
    pub fn reads_zid(&self) -> bool {
        self.root.holds_an_ambiguity()
            || self
                .root
                .any_term(&|term| term.reads_of_the_census() == CensusFact::Zids)
    }

    /// `true` when some term reads the end-to-end judge's verdict (`e2e`,
    /// `e2e.crc`, `e2e.counter`, `e2e.timeout`): for a plane handed
    /// declarations to judge the samples it walks only when a selector asks.
    pub fn reads_e2e(&self) -> bool {
        self.root.any_term(&|term| matches!(term, Term::E2e { .. }))
    }

    /// `true` when some term reads what a row carried: its payload's bytes, a
    /// field of its dissection or its frame's judgement. What such a term asks
    /// cannot be decided once the row's body was let go.
    pub fn reads_content(&self) -> bool {
        self.reads_value() || self.reads_tree() || self.reads_e2e()
    }

    /// The most bytes this selector reads of a payload, for a walk that reads a
    /// row no further than its readers do
    /// (`crate::ordered_fold::OrderedFold::payload_bytes_read`): all of them
    /// where a term reads content, and none otherwise.
    pub(crate) fn payload_bytes_read(&self) -> usize {
        if self.reads_content() {
            usize::MAX
        } else {
            0
        }
    }

    /// `true` when some term reads the row's facts ([`RowFacts`]): for a
    /// plane that judges two rows by one record (an exchange's request and its
    /// close) to judge the second apart only when the answer can differ.
    pub fn reads_row(&self) -> bool {
        self.root.any_term(&|term| {
            matches!(
                term,
                Term::Msg(_)
                    | Term::Address { .. }
                    | Term::Ports { .. }
                    | Term::Link { .. }
                    | Term::Zenoh { .. }
                    | Term::Flow { .. }
                    | Term::FlowIn(_)
                    | Term::Packet { .. }
                    | Term::Row { .. }
                    | Term::RowIn { .. }
                    | Term::Iface { .. }
                    | Term::IfaceIn { .. }
            )
        })
    }

    /// `true` when some term compares the row's place in the documents' row
    /// order (`row`), which a door must read against the dissection it renders
    /// first ([`Self::rows_numbered_by`]).
    pub fn reads_row_ordinal(&self) -> bool {
        self.root.any_term(&|term| matches!(term, Term::Row { .. }))
    }

    /// Read this selector's `row` terms against the places `ordinals` gives
    /// the rows of one dissection, and return the filter that judges by them.
    ///
    /// The place of a row moves when a flow written before it gains a row, so
    /// a term is read into the set of rows whose place satisfies it NOW, once
    /// per document and before any row is judged: the verdict a row is given
    /// then cannot depend on when in the walk it was reached. A filter kept
    /// between calls that compares this result with the last one begins again
    /// when the places moved, which is the case that needs it.
    pub fn rows_numbered_by(&self, ordinals: &RowOrdinals) -> Filter {
        Filter {
            root: self.root.rows_numbered(ordinals),
        }
    }

    /// Read this selector against the zids ONE capture names, and say what its
    /// `zid` terms mean there.
    ///
    /// `zids` are the capture's nodes, in the order the capture first named
    /// them (a duplicate, or a spelling of one zid with trailing zero bytes, is
    /// one zid). The rules are the module's, under "A zid may be written as a
    /// PREFIX": a value of [`ZID_PREFIX_MIN_DIGITS`] or more digits that begins
    /// exactly one of them names it, one that spells one in full names that one,
    /// and one that begins two or more is ambiguous.
    ///
    /// The result is a NEW filter and `self` is untouched: a selector is text a
    /// reader typed and compiled once, and it may be judged against more than
    /// one capture, with a different answer in each.
    pub fn resolved_against<Z: AsRef<[u8]>>(&self, zids: &[Z]) -> ResolvedFilter {
        let named = NamedZids::of(zids);
        let mut ambiguities = Vec::new();
        let root = self.root.resolved(&named, &mut ambiguities);
        // An ambiguous term does not leave the REST of the selector standing:
        // `no` from the other terms would be a verdict on a question that was
        // not settled, so the whole filter judges nothing.
        let root = if ambiguities.is_empty() {
            root
        } else {
            Node::Ambiguous
        };
        ResolvedFilter {
            filter: Filter { root },
            ambiguities,
        }
    }

    /// Read this selector's `flow` terms against the numbers a DOCUMENT gives
    /// its lists, and return the filter that judges by them.
    ///
    /// A `flow` term compares the number a reader sees on a flow, which is the
    /// document's `list_id`. A file document numbers its lists by their
    /// position, which is the number a plane hands a row, so it needs no
    /// reading. A live handle numbers them itself, and keeps a list's number
    /// across trims; so its documents read each `flow` term into the set of list
    /// positions whose number satisfies it, once per document, before any row
    /// is judged. A list `id_of` gives no number cannot satisfy any `flow` term.
    pub fn numbered_by(&self, lists: usize, id_of: &dyn Fn(usize) -> Option<u64>) -> Filter {
        Filter {
            root: self.root.numbered(lists, id_of),
        }
    }

    /// Read this selector's `iface` terms against the names ONE capture gives
    /// its interfaces, and return the filter that judges by them.
    ///
    /// Each term's name is read into the interfaces the capture names by it
    /// and the ones it names otherwise, once, before any row is judged; an
    /// interface in neither is one the capture cannot name, and leaves a row
    /// read off it undecided. A term already read is read again, so the filter
    /// a capture that grew is judged by names what the capture names now.
    pub fn interfaces_named_by(&self, names: &InterfaceNames) -> Filter {
        Filter {
            root: self.root.interfaces_named(names),
        }
    }
}

impl Node {
    fn numbered(&self, lists: usize, id_of: &dyn Fn(usize) -> Option<u64>) -> Node {
        match self {
            Self::Any => Self::Any,
            Self::Ambiguous => Self::Ambiguous,
            Self::Or(nodes) => Self::Or(nodes.iter().map(|n| n.numbered(lists, id_of)).collect()),
            Self::And(nodes) => Self::And(nodes.iter().map(|n| n.numbered(lists, id_of)).collect()),
            Self::Not(inner) => Self::Not(alloc::boxed::Box::new(inner.numbered(lists, id_of))),
            Self::Term(Term::Flow { op, value }) => Self::Term(Term::FlowIn(
                (0..lists)
                    .filter(|&list| id_of(list).is_some_and(|id| op.apply(id, *value)))
                    .map(|list| list as u64)
                    .collect(),
            )),
            Self::Term(_) => self.clone(),
        }
    }

    fn interfaces_named(&self, names: &InterfaceNames) -> Node {
        match self {
            Self::Any => Self::Any,
            Self::Ambiguous => Self::Ambiguous,
            Self::Or(nodes) => Self::Or(nodes.iter().map(|n| n.interfaces_named(names)).collect()),
            Self::And(nodes) => {
                Self::And(nodes.iter().map(|n| n.interfaces_named(names)).collect())
            }
            Self::Not(inner) => Self::Not(alloc::boxed::Box::new(inner.interfaces_named(names))),
            Self::Term(Term::Iface { name } | Term::IfaceIn { name, .. }) => {
                let (matching, other) = names.split(name);
                Self::Term(Term::IfaceIn {
                    name: name.clone(),
                    matching,
                    other,
                })
            }
            Self::Term(_) => self.clone(),
        }
    }

    fn rows_numbered(&self, places: &RowOrdinals) -> Node {
        match self {
            Self::Any => Self::Any,
            Self::Ambiguous => Self::Ambiguous,
            Self::Or(nodes) => Self::Or(nodes.iter().map(|n| n.rows_numbered(places)).collect()),
            Self::And(nodes) => Self::And(nodes.iter().map(|n| n.rows_numbered(places)).collect()),
            Self::Not(inner) => Self::Not(alloc::boxed::Box::new(inner.rows_numbered(places))),
            Self::Term(Term::Row { op, value }) => Self::Term(Term::RowIn {
                rows: places.satisfying(*op, *value),
                lists: places.lists.clone(),
            }),
            Self::Term(_) => self.clone(),
        }
    }
}

/// THE PLACE EACH ROW HAS IN THE DOCUMENTS' ROW ORDER, for one dissection: what
/// a `row` term compares.
///
/// Built by the documents' own enumeration (`crate::fields_json`), so the
/// number a term reads is the place the selection document writes the row at.
/// Kept by `(list, produced-index)`, the coordinates a plane hands a row
/// ([`RowFacts::flow`] and [`RowFacts::produced`]), which no front trim moves.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RowOrdinals {
    /// `(list, produced-index, place)`, sorted by the first two.
    rows: Vec<(u64, u64, u64)>,
    /// The lists the documents write, sorted.
    lists: Vec<u64>,
}

impl RowOrdinals {
    /// Name `list` as one the documents write: a row of it with no place is a
    /// row the walk did not reach, not one of a list no document writes.
    #[cfg(feature = "dissect")]
    pub(crate) fn write_list(&mut self, list: usize) {
        self.lists.push(list as u64);
    }

    /// Give the row at produced-index `produced` of `list` the place `place`.
    #[cfg(feature = "dissect")]
    pub(crate) fn place(&mut self, list: usize, produced: u64, place: u64) {
        self.rows.push((list as u64, produced, place));
    }

    /// The places, put in the order a term is looked up by. A row is placed
    /// once, so no two entries share a list and a produced-index.
    #[cfg(feature = "dissect")]
    pub(crate) fn sorted(mut self) -> Self {
        self.rows.sort_unstable();
        self.lists.sort_unstable();
        self.lists.dedup();
        self
    }

    /// The place of the row at produced-index `produced` of `list`, or `None`
    /// for a row the documents do not write.
    pub fn place_of(&self, list: usize, produced: u64) -> Option<u64> {
        let key = (list as u64, produced);
        let at = self.rows.binary_search_by_key(&key, |&(l, p, _)| (l, p));
        at.ok().map(|at| self.rows[at].2)
    }

    /// The rows whose place satisfies `op value`, as `(list, produced-index)`
    /// in the order they are kept.
    fn satisfying(&self, op: Op, value: u64) -> Vec<(u64, u64)> {
        let mut out = Vec::new();
        for &(list, produced, place) in &self.rows {
            if op.apply(place, value) {
                out.push((list, produced));
            }
        }
        out
    }
}

/// Fewest digits of a zid a selector's value may have to be read as a PREFIX.
///
/// Eight is what the capture's flow list prints of a zid, which is where the
/// digits come from. Below it a value is a whole zid and nothing else: seven
/// digits are a prefix of too many ids to be a name, and a short value that
/// happened to begin one node would change meaning when a second node joined
/// the capture.
pub const ZID_PREFIX_MIN_DIGITS: usize = 8;

/// A selector read against the zids of one capture: the filter to judge with,
/// and the terms that could not be read.
///
/// See [`Filter::resolved_against`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedFilter {
    filter: Filter,
    ambiguities: Vec<ZidAmbiguity>,
}

impl ResolvedFilter {
    /// The filter to judge this capture's records with.
    ///
    /// Every `zid` term names the zid it was resolved to. When
    /// [`Self::is_ambiguous`] it is a filter that judges NOTHING: every record
    /// is [`Truth::Unknown`].
    pub fn filter(&self) -> &Filter {
        &self.filter
    }

    /// `true` when a `zid` term began more than one of the capture's zids.
    pub fn is_ambiguous(&self) -> bool {
        !self.ambiguities.is_empty()
    }

    /// The terms that began more than one zid, in the order the selector writes
    /// them. Empty for a selector that is not ambiguous in this capture.
    pub fn ambiguities(&self) -> &[ZidAmbiguity] {
        &self.ambiguities
    }

    /// [`Self::ambiguities`], owned.
    pub fn into_ambiguities(self) -> Vec<ZidAmbiguity> {
        self.ambiguities
    }
}

/// One `zid` term whose value begins more than one zid of the capture.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ZidAmbiguity {
    /// Byte offset of the value's first byte in the selector, the unit
    /// [`FilterError::at`] and [`LexedToken::start`] use.
    pub start: usize,
    /// Byte offset one past the value's last byte, as [`LexedToken::end`]. A
    /// quoted value's span includes both quotes, as its token's does.
    pub end: usize,
    /// The digits typed, lower case, which is how the documents print a zid.
    pub prefix: String,
    /// The zids of the capture the prefix begins, in the spelling the
    /// documents print and the order the capture first named them. Two or more.
    pub candidates: Vec<String>,
}

/// The `ambiguous_zid_prefixes` key a document that judged a selector writes
/// when it was ambiguous in the capture, with its leading comma, and NOTHING
/// when it was not: an absent key is how a document says there is no such
/// thing to report, and an empty array would say it looked and found none.
///
/// ONE writer for every document that carries the report, so the census and the
/// selection document cannot differ in the shape of what they say.
pub fn push_ambiguous_zid_prefixes(ambiguities: &[ZidAmbiguity], out: &mut String) {
    if ambiguities.is_empty() {
        return;
    }
    out.push_str(",\"ambiguous_zid_prefixes\":[");
    for (i, a) in ambiguities.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        let _ = fmt::Write::write_fmt(
            out,
            format_args!("{{\"start\":{},\"end\":{},\"prefix\":", a.start, a.end),
        );
        wz_session_core::json::escape_into(&a.prefix, out);
        out.push_str(",\"candidates\":[");
        for (j, candidate) in a.candidates.iter().enumerate() {
            if j > 0 {
                out.push(',');
            }
            wz_session_core::json::escape_into(candidate, out);
        }
        out.push_str("]}");
    }
    out.push(']');
}

/// The zids ONE capture names, each beside the spelling the documents print.
struct NamedZids {
    /// `(canonical wire bytes, written spelling)`, one per distinct spelling, in
    /// the order the capture named them.
    entries: Vec<(Vec<u8>, String)>,
}

/// What a `zid` term's value names in one capture.
enum ZidResolution {
    /// The value is judged as written: it spells a zid in full, or it is too
    /// short to be a prefix, or it begins none.
    AsWritten,
    /// The value is a prefix that begins exactly one zid.
    Names(Vec<u8>),
    /// The value is a prefix that begins several: their spellings.
    Ambiguous(Vec<String>),
}

impl NamedZids {
    fn of<Z: AsRef<[u8]>>(zids: &[Z]) -> Self {
        let mut entries: Vec<(Vec<u8>, String)> = Vec::new();
        for zid in zids {
            let canonical = wz_session_core::zid_hex::canonical_zid(zid.as_ref());
            // Two byte strings that print alike are ONE zid to zenoh (the
            // printed form zero-pads to 16 bytes), so they are one here.
            let spelling = wz_session_core::zid_hex::zid_to_zenoh_hex(canonical);
            if !entries.iter().any(|(_, seen)| *seen == spelling) {
                entries.push((canonical.to_vec(), spelling));
            }
        }
        Self { entries }
    }

    /// `want` is the value parsed as a whole zid and `written` the digits it
    /// was typed with, lower case.
    fn resolve(&self, want: &[u8], written: &str) -> ZidResolution {
        // A whole value is checked FIRST, and it wins over any prefix reading:
        // the reader who typed every digit of a zid named it, and a selector
        // that did so before prefixes existed must keep its meaning.
        if self.entries.iter().any(|(zid, _)| zid == want) || written.len() < ZID_PREFIX_MIN_DIGITS
        {
            return ZidResolution::AsWritten;
        }
        // Against the SPELLING, which has dropped its leading zero nibble, and
        // not against the zero-padded 32-digit form the same id has.
        let begins: Vec<&(Vec<u8>, String)> = self
            .entries
            .iter()
            .filter(|(_, spelling)| spelling.starts_with(written))
            .collect();
        match begins.as_slice() {
            [] => ZidResolution::AsWritten,
            [(zid, _)] => ZidResolution::Names(zid.clone()),
            several => ZidResolution::Ambiguous(
                several
                    .iter()
                    .map(|(_, spelling)| spelling.clone())
                    .collect(),
            ),
        }
    }
}

impl Node {
    /// This tree with every `zid` term read against `named`, and the ones that
    /// could not be read recorded in `found`, left to right as the selector
    /// writes them.
    fn resolved(&self, named: &NamedZids, found: &mut Vec<ZidAmbiguity>) -> Node {
        match self {
            Self::Any => Self::Any,
            Self::Ambiguous => Self::Ambiguous,
            Self::Or(nodes) => Self::Or(nodes.iter().map(|n| n.resolved(named, found)).collect()),
            Self::And(nodes) => Self::And(nodes.iter().map(|n| n.resolved(named, found)).collect()),
            Self::Not(inner) => Self::Not(alloc::boxed::Box::new(inner.resolved(named, found))),
            Self::Term(Term::Zid {
                want,
                written,
                span,
                negated,
            }) => match named.resolve(want, written) {
                ZidResolution::AsWritten => self.clone(),
                ZidResolution::Names(zid) => Self::Term(Term::Zid {
                    want: zid,
                    written: written.clone(),
                    span: *span,
                    negated: *negated,
                }),
                ZidResolution::Ambiguous(candidates) => {
                    found.push(ZidAmbiguity {
                        start: span.0,
                        end: span.1,
                        prefix: written.clone(),
                        candidates,
                    });
                    self.clone()
                }
            },
            Self::Term(Term::Zids { want }) => Self::Term(Term::Zids {
                want: want.resolved(named, found),
            }),
            Self::Term(Term::Session { pair: [a, b] }) => Self::Term(Term::Session {
                pair: [a.resolved(named, found), b.resolved(named, found)],
            }),
            Self::Term(_) => self.clone(),
        }
    }

    /// Every `time` value written with no offset and no zone rule: what a
    /// binder writes a zone onto.
    fn unzoned_times(&self, out: &mut Vec<UnzonedTime>) {
        match self {
            Self::Any | Self::Ambiguous => {}
            Self::Or(nodes) | Self::And(nodes) => nodes.iter().for_each(|n| n.unzoned_times(out)),
            Self::Not(inner) => inner.unzoned_times(out),
            Self::Term(Term::Time {
                value,
                unzoned: Some(place),
                ..
            }) => out.push(UnzonedTime::Date {
                local_ms: value.millis(),
                place: *place,
            }),
            Self::Term(Term::Clock {
                unzoned: Some(place),
                ..
            }) => out.push(UnzonedTime::Clock { place: *place }),
            Self::Term(_) => {}
        }
    }

    /// Whether any term asks for the payload's bytes.
    fn reads_value(&self) -> bool {
        self.any_term(&|term| matches!(term, Term::Value { .. } | Term::ValueMatches(_)))
    }

    /// Whether any term names a field of the record's dissection.
    fn reads_tree(&self) -> bool {
        self.any_term(&|term| matches!(term, Term::Path { .. }))
    }

    /// Whether this tree, or a part of it, stands for a selector whose zid
    /// prefix began more than one zid of the capture it was resolved against.
    fn holds_an_ambiguity(&self) -> bool {
        match self {
            Self::Ambiguous => true,
            Self::Any | Self::Term(_) => false,
            Self::Or(nodes) | Self::And(nodes) => nodes.iter().any(Self::holds_an_ambiguity),
            Self::Not(inner) => inner.holds_an_ambiguity(),
        }
    }

    fn any_term(&self, which: &dyn Fn(&Term) -> bool) -> bool {
        match self {
            Self::Any | Self::Ambiguous => false,
            Self::Or(nodes) | Self::And(nodes) => nodes.iter().any(|n| n.any_term(which)),
            Self::Not(inner) => inner.any_term(which),
            Self::Term(term) => which(term),
        }
    }

    /// Every `node` term, left to right as the selector writes them.
    fn node_terms(&self, out: &mut Vec<NodeTerm>) {
        match self {
            Self::Any | Self::Ambiguous => {}
            Self::Or(nodes) | Self::And(nodes) => nodes.iter().for_each(|n| n.node_terms(out)),
            Self::Not(inner) => inner.node_terms(out),
            Self::Term(Term::Node {
                name,
                span,
                negated,
            }) => out.push(NodeTerm {
                name: name.clone(),
                span: *span,
                negated: *negated,
            }),
            Self::Term(_) => {}
        }
    }
}

/// A `node` term as the binder reads it out of a parsed selector.
struct NodeTerm {
    name: String,
    /// The whole term, field to value.
    span: (usize, usize),
    negated: bool,
}

/// THE NAMES OF THE NODES, handed in by the application.
///
/// A `node` term names a node the way the application's own list does
/// (`node == "front camera"`), and a capture knows nodes only by the zid each
/// announced. The table is what connects them, and it is the application's
/// because only the application knows what it calls a node: this crate has no
/// name to offer and does not invent one.
///
/// A table keeps EVERY pair it is given. A name given two different zids is
/// not an error of the table but of the term that uses it: `node == "x"` over
/// a name that stands for two nodes would have to pick one, and picking is a
/// guess that silently drops the other node's traffic, so [`bind_nodes`]
/// refuses that term and leaves the table's other names usable.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NodeNames {
    /// `(name, zid)` in the order given; the zid is canonical (trailing zero
    /// bytes trimmed), so one zid is one entry however it was spelled.
    entries: Vec<(String, Vec<u8>)>,
}

/// Why a name table could not be built.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NodeNamesError {
    /// The document is not readable JSON; the offset is a byte of it.
    NotJson { offset: usize },
    /// The document is readable but is not an object of name to zid.
    NotAnObject,
    /// A name whose value is not a string.
    ZidNotText { name: String },
    /// A name whose zid is not a zid in zenoh's spelling: bare hex, either
    /// case, no leading zero, at most 32 digits.
    BadZid { name: String, zid: String },
}

impl fmt::Display for NodeNamesError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotJson { offset } => write!(f, "the name table is not JSON (byte {offset})"),
            Self::NotAnObject => write!(f, "the name table must be an object of name to zid"),
            Self::ZidNotText { name } => write!(f, "the zid of {name:?} must be a string"),
            Self::BadZid { name, zid } => {
                write!(
                    f,
                    "the zid {zid:?} of {name:?} is not a zid in zenoh's spelling"
                )
            }
        }
    }
}

impl NodeNames {
    /// An empty table: every `node` term is then an unknown name.
    pub fn new() -> Self {
        Self::default()
    }

    /// Add one name for the node with this zid (zenoh's spelling, either case).
    /// A name may be added again with another zid; see the type's note.
    pub fn add(&mut self, name: &str, zid: &str) -> Result<(), NodeNamesError> {
        let bad = || NodeNamesError::BadZid {
            name: name.to_string(),
            zid: zid.to_string(),
        };
        let parsed = parse_zid(zid, 0).map_err(|_| bad())?;
        let entry = (name.to_string(), parsed);
        if !self.entries.contains(&entry) {
            self.entries.push(entry);
        }
        Ok(())
    }

    /// A table from the application's JSON: one object, each key a node name
    /// and each value that node's zid as a string.
    ///
    /// `{"front camera":"a1b2c3d4e5f60718293a4b5c6d7e8f90"}`. A key written
    /// twice is the same name given twice, which is the name-with-two-zids case
    /// above and not a parse error; JSON5 comments and trailing commas are
    /// read, as they are everywhere this workspace reads JSON.
    pub fn from_json(text: &str) -> Result<Self, NodeNamesError> {
        let document = wz_session_core::json5::parse(text)
            .map_err(|e| NodeNamesError::NotJson { offset: e.offset })?;
        let wz_session_core::json5::Json5Value::Object(members) = document else {
            return Err(NodeNamesError::NotAnObject);
        };
        let mut table = Self::new();
        for (name, value) in members {
            let wz_session_core::json5::Json5Value::String(zid) = value else {
                return Err(NodeNamesError::ZidNotText { name });
            };
            table.add(&name, &zid)?;
        }
        Ok(table)
    }

    /// The distinct zids a name stands for, in the order they were given.
    fn zids_of(&self, name: &str) -> Vec<&[u8]> {
        let mut found: Vec<&[u8]> = Vec::new();
        for (n, zid) in &self.entries {
            if n == name && !found.contains(&zid.as_slice()) {
                found.push(zid);
            }
        }
        found
    }
}

/// Why [`bind_nodes`] did not produce a selector.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NodeBindError {
    /// The selector does not compile; its position is the verdict's.
    Selector(FilterError),
    /// A `node` term names something the table does not hold. The span is the
    /// whole term, so a caret lands on it.
    UnknownNode {
        name: String,
        start: usize,
        end: usize,
    },
    /// A `node` term names something the table gives two or more zids. They
    /// are listed in the order given, in zenoh's spelling.
    AmbiguousNode {
        name: String,
        zids: Vec<String>,
        start: usize,
        end: usize,
    },
}

impl fmt::Display for NodeBindError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Selector(e) => e.fmt(f),
            Self::UnknownNode { name, start, end } => {
                write!(f, "bytes {start}..{end}: no node is named {name:?}")
            }
            Self::AmbiguousNode {
                name,
                zids,
                start,
                end,
            } => write!(
                f,
                "bytes {start}..{end}: {name:?} names {} nodes ({})",
                zids.len(),
                zids.join(", ")
            ),
        }
    }
}

/// Replace every `node` term of a selector with the `zid` term its name stands
/// for, and return the selector text.
///
/// `node == "front camera"` becomes `zid == <the zid>`, `!=` stays `!=`, and
/// the rest of the text is untouched byte for byte, so every position a
/// diagnosis reports on the result is a position in a selector the reader
/// could have typed. The result is the language's own plain text: no door
/// needs to know a name table exists.
///
/// A name the table does not hold, or holds for two nodes, is REFUSED at its
/// term and never read as no match. The first such term in the selector is
/// the one reported.
///
/// ⚠ The bound term is an ordinary `zid` term, so a zid of eight or more
/// digits keeps the prefix reading `zid` has ("A zid may be written as a
/// PREFIX"): a node whose whole zid is that short, absent from the capture,
/// while another node's zid begins with the same digits, is read as that other
/// node. A zid generated by zenoh is 32 digits and cannot be one.
pub fn bind_nodes(source: &str, names: &NodeNames) -> Result<String, NodeBindError> {
    let filter = Filter::parse_tree(source).map_err(NodeBindError::Selector)?;
    let mut terms = Vec::new();
    filter.root.node_terms(&mut terms);
    let mut edits = Vec::with_capacity(terms.len());
    for term in terms {
        let (start, end) = term.span;
        let zids = names.zids_of(&term.name);
        let zid = match zids.as_slice() {
            [] => {
                return Err(NodeBindError::UnknownNode {
                    name: term.name,
                    start,
                    end,
                })
            }
            [one] => *one,
            many => {
                return Err(NodeBindError::AmbiguousNode {
                    name: term.name,
                    zids: many
                        .iter()
                        .map(|z| wz_session_core::zid_hex::zid_to_zenoh_hex(z))
                        .collect(),
                    start,
                    end,
                })
            }
        };
        let op = if term.negated { "!=" } else { "==" };
        let replacement = alloc::format!(
            "zid {op} {}",
            wz_session_core::zid_hex::zid_to_zenoh_hex(zid)
        );
        edits.push((start, end, replacement));
    }
    // Terms were collected left to right and do not overlap, so splicing from
    // the back keeps every earlier offset true.
    let mut bound = source.to_string();
    for (start, end, replacement) in edits.into_iter().rev() {
        bound.replace_range(start..end, &replacement);
    }
    Ok(bound)
}

/// What a filter did to the records it was shown.
///
/// The accounting is the point rather than a diagnostic: `matched` alone is a
/// number a reader would take for "the traffic about `demo/**`", and it is only
/// that if `undecided` is zero. Carried on the table so the export plane can
/// put it in the document beside the totals it qualifies.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Selection {
    /// Records the filter said yes to. These are the ones in the rows.
    pub matched: usize,
    /// Records the filter said no to.
    pub rejected: usize,
    /// Records the capture did not carry enough to decide.
    ///
    /// NOT in the rows, and not in `rejected` either: a reader asking "is this
    /// total the whole answer" has to be able to see the difference between a
    /// record that was excluded and a record that could not be judged.
    pub undecided: usize,
}

impl Selection {
    /// Every record the filter was shown.
    pub fn seen(&self) -> usize {
        self.matched + self.rejected + self.undecided
    }

    /// `true` when the filter decided every record it was shown.
    pub fn is_decisive(&self) -> bool {
        self.undecided == 0
    }

    /// Fold one verdict in.
    pub fn record(&mut self, truth: Truth) {
        match truth {
            Truth::Yes => self.matched += 1,
            Truth::No => self.rejected += 1,
            Truth::Unknown => self.undecided += 1,
        }
    }
}

/// Why a selector did not compile.
///
/// Carries the byte offset so a caller can point at the character rather than
/// reprinting the whole selector and leaving the reader to find it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FilterError {
    /// Byte offset into the source where the problem is, from `0` to the
    /// source's byte length inclusive.
    ///
    /// Every kind but one points AT the byte that is wrong. The exception is
    /// [`FilterErrorKind::UnexpectedEnd`]: the input ran out, so what is wrong
    /// is not a byte of it, and the position is the source's byte length, just
    /// past the last byte, where the next character belongs.
    pub at: usize,
    /// What went wrong.
    pub kind: FilterErrorKind,
}

/// The failure kinds, named rather than stringly-typed so a caller can branch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FilterErrorKind {
    /// A character that cannot begin any token.
    UnexpectedChar(char),
    /// A quoted value with no closing quote.
    UnterminatedQuote,
    /// A field name this language does not have.
    UnknownField(String),
    /// A value this field does not admit (`kind == frobnicate`).
    UnknownValue { field: &'static str, value: String },
    /// An operator this field does not admit (`key >= x`).
    OperatorNotAdmitted {
        field: &'static str,
        op: &'static str,
    },
    /// An integer that did not parse, or overflowed `u64`.
    NotAnInteger(String),
    /// The selector ended in the middle of something. Its position is the
    /// source's byte length: see [`FilterError::at`].
    UnexpectedEnd,
    /// An operator was expected and something else was found.
    ExpectedOperator,
    /// A `(` with no `)`.
    UnclosedGroup,
    /// Input after the expression ended.
    TrailingInput,
    /// A wildcard pattern in a build whose matcher does not wildcard.
    ///
    /// A refusal and NOT a degraded match, for the reason this module's header
    /// gives: the alternative is a selector that silently means something else.
    WildcardUnsupported,
    /// A backslash in a quoted value that is not followed by one of the
    /// escapes (`\"` `\'` `\\` `\xNN`). Its position is the backslash.
    BadEscape,
    /// A `node` term in a selector no name table was applied to. A node name
    /// is not a thing a record carries, so the term cannot be judged; the
    /// refusal is at the term, and [`bind_nodes`] is what resolves it.
    UnboundNode { name: String },
    /// A path that ends fields of more than one kind, so what it compares is
    /// not settled. `tails` are the longer paths that tell them apart, each
    /// with its kind word.
    AmbiguousPath {
        path: String,
        tails: Vec<(String, &'static str)>,
    },
    /// A path in a build that walks no dissection tree (feature `dissect`).
    PathsUnsupported,
    /// A value a path's kind does not admit (`qos.priority == Fast`).
    PathValue {
        path: String,
        kind: &'static str,
        value: String,
    },
    /// An operator a path's kind does not admit (`put.encoding == 3`, a group).
    PathOperator {
        path: String,
        kind: &'static str,
        op: &'static str,
    },
    /// `matches` in a build with no pattern engine (feature `filter-regex`).
    PatternUnsupported,
    /// A `matches` pattern the engine refused; its own words.
    BadPattern(String),
    /// `in` with something other than `{` after it.
    ExpectedList,
    /// A `{` with no `}`, or something inside it that is not a value.
    UnclosedList,
    /// `in {}`: a list with nothing to be in.
    EmptyList,
    /// A `time` value with a zone rule in brackets the rule grammar refuses:
    /// the value, and why.
    BadZone { value: String, why: String },
    /// A date with a zone rule that the rule's clock skips where it goes
    /// forward, so no instant shows it.
    SkippedLocalTime { value: String },
    /// A date with a zone rule that the rule's clock shows twice where it goes
    /// back, so it names two instants.
    RepeatedLocalTime { value: String },
}

impl fmt::Display for FilterError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "at byte {}: ", self.at)?;
        match &self.kind {
            FilterErrorKind::UnexpectedChar(c) => write!(f, "unexpected character {c:?}"),
            FilterErrorKind::UnterminatedQuote => write!(f, "unterminated quoted value"),
            // The candidates are the NEAREST names, out of the fixed table the
            // parser reads and the declared tree paths, and not every name:
            // with paths the language has hundreds, and a sentence that lists
            // them all is one nobody reads. The whole list is the field list
            // document's (`selector_fields_json`).
            FilterErrorKind::UnknownField(name) => {
                write!(f, "unknown field {name:?}")?;
                let near = crate::field_path::nearest(name, &field_names());
                if near.is_empty() {
                    return f.write_str("; no field is near it");
                }
                f.write_str(" (nearest: ")?;
                f.write_str(&near.join(", "))?;
                f.write_str(")")
            }
            FilterErrorKind::AmbiguousPath { path, tails } => {
                write!(f, "{path} ends fields of more than one kind (")?;
                for (i, (tail, kind)) in tails.iter().enumerate() {
                    if i > 0 {
                        f.write_str(", ")?;
                    }
                    write!(f, "{tail}: {kind}")?;
                }
                f.write_str("); write one of the longer paths")
            }
            FilterErrorKind::PathsUnsupported => write!(
                f,
                "this build walks no dissection tree, so a field path cannot be answered \
                 (feature `dissect`)"
            ),
            FilterErrorKind::PathValue { path, kind, value } => {
                write!(
                    f,
                    "{path} is a {kind} field and does not admit the value {value:?}"
                )
            }
            FilterErrorKind::PathOperator { path, kind, op } => {
                write!(f, "{path} is a {kind} field and does not admit {op}")
            }
            FilterErrorKind::PatternUnsupported => write!(
                f,
                "this build has no pattern engine, so `matches` cannot be answered \
                 (feature `filter-regex`)"
            ),
            FilterErrorKind::BadPattern(why) => write!(f, "the pattern does not compile: {why}"),
            FilterErrorKind::ExpectedList => write!(f, "`in` takes a list: {{a, b}}"),
            FilterErrorKind::UnclosedList => write!(f, "a list that is not closed by }}"),
            FilterErrorKind::EmptyList => write!(f, "`in` over an empty list"),
            FilterErrorKind::UnknownValue { field, value } => {
                write!(f, "{field} does not admit the value {value:?}")
            }
            FilterErrorKind::BadZone { value, why } => {
                write!(f, "time does not admit the value {value:?}: {why}")
            }
            FilterErrorKind::SkippedLocalTime { value } => write!(
                f,
                "{value:?} is a local time its zone skips where the clock goes forward, so no \
                 instant shows it"
            ),
            FilterErrorKind::RepeatedLocalTime { value } => write!(
                f,
                "{value:?} is a local time its zone shows twice where the clock goes back; \
                 write the offset of the one meant"
            ),
            FilterErrorKind::OperatorNotAdmitted { field, op } => {
                write!(f, "{field} does not admit the operator {op}")
            }
            FilterErrorKind::NotAnInteger(v) => write!(f, "{v:?} is not an unsigned integer"),
            FilterErrorKind::UnexpectedEnd => write!(f, "the selector ends here, unfinished"),
            FilterErrorKind::ExpectedOperator => write!(f, "expected a comparison operator"),
            FilterErrorKind::UnclosedGroup => write!(f, "unclosed ("),
            FilterErrorKind::TrailingInput => write!(f, "unexpected input after the expression"),
            FilterErrorKind::WildcardUnsupported => write!(
                f,
                "this build's keyexpr matcher has no wildcards, so a pattern \
                 containing '*' cannot be answered (feature `filter-wildcards`)"
            ),
            FilterErrorKind::BadEscape => write!(
                f,
                "a backslash in a quoted value must begin \\\" or \\' or \\\\ or \\xNN \
                 (two hex digits)"
            ),
            FilterErrorKind::UnboundNode { name } => write!(
                f,
                "the node name {name:?} is not bound to a zid; resolve node terms with a \
                 name table first"
            ),
        }
    }
}

/// One lexical token plus the byte span it covers.
///
/// `end` joined `at` so the span a token covers is the lexer's
/// answer rather than a consumer's re-derivation; see [`tokens`].
#[derive(Debug, Clone, PartialEq, Eq)]
struct Token {
    at: usize,
    end: usize,
    kind: TokenKind,
}

/// WHAT A LEXED TOKEN IS, as the closed set a consumer colours by.
///
/// The words are the lexer's own distinctions and no finer: `word` covers a
/// field name and an unquoted value alike, because telling those apart is the
/// parser's knowledge and the parser may never reach a token the lexer
/// produced (the verdict below carries tokens for a selector that failed).
/// `and` covers `and` and `&&`, `or` covers `or` and `||`, `not` covers `not`
/// and `!` — the span says which spelling was typed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TokenClass {
    /// An unquoted run of word characters that is not a keyword.
    Word,
    /// A quoted value, span including both quotes.
    Quoted,
    /// A comparison operator: `==` `!=` `<` `<=` `>` `>=`.
    Operator,
    /// `not` or `!`.
    Not,
    /// `and` or `&&`.
    And,
    /// `or` or `||`.
    Or,
    /// `(`.
    Open,
    /// `)`.
    Close,
    /// `{`, which opens the list of an `in`.
    OpenBrace,
    /// `}`.
    CloseBrace,
}

impl TokenClass {
    /// The word the selector verdict writes under a token's `kind`.
    pub const fn word(self) -> &'static str {
        match self {
            Self::Word => "word",
            Self::Quoted => "quoted",
            Self::Operator => "operator",
            Self::Not => "not",
            Self::And => "and",
            Self::Or => "or",
            Self::Open => "open",
            Self::Close => "close",
            Self::OpenBrace => "open_brace",
            Self::CloseBrace => "close_brace",
        }
    }

    /// Every word [`Self::word`] can return. The exhaustive match in
    /// `Self::of` is what breaks when the lexer gains a token kind, and this
    /// list is what the declared value family is held to.
    pub fn names() -> Vec<&'static str> {
        [
            Self::Word,
            Self::Quoted,
            Self::Operator,
            Self::Not,
            Self::And,
            Self::Or,
            Self::Open,
            Self::Close,
            Self::OpenBrace,
            Self::CloseBrace,
        ]
        .into_iter()
        .map(Self::word)
        .collect()
    }

    fn of(kind: &TokenKind) -> Self {
        match kind {
            TokenKind::Word(_) => Self::Word,
            TokenKind::Quoted(_) => Self::Quoted,
            TokenKind::Op(_) => Self::Operator,
            TokenKind::Not => Self::Not,
            TokenKind::And => Self::And,
            TokenKind::Or => Self::Or,
            TokenKind::Open => Self::Open,
            TokenKind::Close => Self::Close,
            TokenKind::OpenBrace => Self::OpenBrace,
            TokenKind::CloseBrace => Self::CloseBrace,
        }
    }
}

/// WHAT THE PARSER READ A TOKEN AS: the slot of the grammar it filled.
///
/// The class is the lexer's fact and this is the parser's, and they differ
/// exactly where a consumer colouring a selector needs them to: `in`,
/// `contains` and `matches` are `word`s that fill an operator's slot, the
/// values of a list are `word`s, `len` is a `word` that names a function, and
/// the `not` of `not in` is half an operator rather than a negation.
///
/// A role is written when the parser reads a token into its slot, so a token
/// the parser never reached has none: after the place a selector is refused,
/// and everywhere in a selector the lexer refused, since the parser never runs
/// over one. A word in a field's slot is the one token that can be reached and
/// still have none: whether it is a `field` or a `path` is decided by looking
/// it up, and a word the lookup refuses is neither.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TokenRole {
    /// A fixed field: `key`, `kind`, `zid`, `msg`, ….
    Field,
    /// A path into a record's dissection.
    Path,
    /// A comparison, `in`, `not in` (both of its tokens), `contains` or
    /// `matches`.
    Operator,
    /// A value compared against: after an operator, or inside a list.
    Value,
    /// `len`, the one function.
    Function,
    /// `and`, `or`, and a `not` that negates what follows it.
    Logic,
    /// A bracket: the `(` `)` of a group or of `len`, the `{` `}` of a list.
    Group,
}

impl TokenRole {
    /// The word the selector verdict writes under a token's `role`.
    pub const fn word(self) -> &'static str {
        match self {
            Self::Field => "field",
            Self::Path => "path",
            Self::Operator => "operator",
            Self::Value => "value",
            Self::Function => "function",
            Self::Logic => "logic",
            Self::Group => "group",
        }
    }

    /// Every word [`Self::word`] can return, by walking the variants: what the
    /// declared value family is held to.
    pub fn names() -> Vec<&'static str> {
        [
            Self::Field,
            Self::Path,
            Self::Operator,
            Self::Value,
            Self::Function,
            Self::Logic,
            Self::Group,
        ]
        .into_iter()
        .map(Self::word)
        .collect()
    }
}

/// One token as a consumer sees it: a BYTE span, a class and a role.
///
/// `start..end` are byte offsets into the selector, the same unit as
/// [`FilterError::at`], so a caret and a colour run are placed by one rule.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LexedToken {
    /// Byte offset of the token's first byte.
    pub start: usize,
    /// Byte offset one past the token's last byte.
    pub end: usize,
    /// What the lexer took it for.
    pub class: TokenClass,
    /// What the parser read it as; `None` where the parser did not reach it.
    pub role: Option<TokenRole>,
}

/// The selector verdict `wz_dissect_selector_diagnose` hands back, rendered
/// HERE rather than in the ABI crate.
///
/// Moved beside the revision that declares it. The document's
/// value family (`kind`) is declared in [`crate::doc_revision`], and the gate
/// that derives each family's carries verdict renders every document that
/// declares one. An emitter in another crate is one that gate cannot render,
/// so the verdict it checks would be a claim with no measurement behind it —
/// the shape `fields_json` and `census_json` already avoid by living here.
///
/// `{envelope,"ok":true,"tokens":[…]}`, or
/// `{envelope,"ok":false,"at":N,"message":"…","tokens":[…]}` with `at` a BYTE
/// offset: the byte that is wrong, or for a selector that ends unfinished its
/// byte length (see [`FilterError::at`]). The tokens close both branches, and
/// their spans do not depend on where the refusal is; see [`tokens`].
pub fn diagnose_json(expr: &str) -> String {
    let mut out = String::from("{");
    crate::doc_revision::envelope_into(crate::doc_revision::SELECTOR_DIAGNOSE, &mut out);
    match Filter::parse(expr) {
        Ok(_) => out.push_str(",\"ok\":true"),
        Err(e) => {
            let _ = fmt::Write::write_fmt(&mut out, format_args!(",\"ok\":false,\"at\":{}", e.at));
            out.push_str(",\"message\":");
            // The SAME escaper the census document uses: a message quotes the
            // operator's own text back (an unknown field name, a bad value), so
            // it carries whatever they typed.
            wz_session_core::json::escape_into(&e.to_string(), &mut out);
        }
    }
    out.push_str(",\"tokens\":[");
    for (i, t) in tokens(expr).into_iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        let _ = fmt::Write::write_fmt(
            &mut out,
            format_args!(
                "{{\"start\":{},\"end\":{},\"kind\":\"{}\"",
                t.start,
                t.end,
                t.class.word()
            ),
        );
        // ABSENT where the parser did not reach the token: not knowing is the
        // missing key, and no word stands for it.
        if let Some(role) = t.role {
            let _ = fmt::Write::write_fmt(&mut out, format_args!(",\"role\":\"{}\"", role.word()));
        }
        out.push('}');
    }
    out.push_str("]}");
    out
}

/// The binder's verdict, `wz_dissect_selector_bind`'s document, rendered HERE for
/// the reason [`diagnose_json`] is.
///
/// `{envelope,"ok":true,"selector":"…"}` carries the selector to hand the doors:
/// `selector` with every `node` term replaced by the `zid` term its name stands
/// for (see [`bind_nodes`]). Otherwise `{envelope,"ok":false,"refusal":"…",
/// "message":"…"}` and the keys the `refusal` word decides, none of them ever a
/// `null`:
///
/// * `table` -- `names_json` is not a table (see [`NodeNames::from_json`]); no
///   position, since the fault is not in the selector;
/// * `selector` -- the selector does not compile; `start` and `end` are the
///   caret `selector_diagnose` would give (`at`), a span of no width;
/// * `unknown_node` / `ambiguous_node` -- `name` and the BYTE span `start..end`
///   of the whole `node` term, and for the second `candidates`, the zids the
///   name stands for.
///
/// `names_json` of `None` is a table with no names, so a selector without a
/// `node` term binds to itself and one with a term is an unknown node.
pub fn bind_json(selector: &str, names_json: Option<&str>) -> String {
    bind_json_zoned(selector, names_json, None)
}

/// [`bind_json`], with every `time` value the selector writes with no offset
/// given the offset `offset_minutes` east of UTC (`540` writes `+09:00`,
/// `-330` writes `-05:30`, `0` writes `+00:00`): what
/// `wz_dissect_selector_bind_in_zone` writes.
///
/// A literal with no offset is read in UTC by every door, because which zone a
/// reader's clock shows is not a fact a capture carries. A consumer that shows
/// times in another zone hands its offset here, and the selector it gets back
/// carries the offset in its text, so no door needs to be told a zone and the
/// selector means the same instant wherever it is read again. The offset is
/// written right after the literal (inside its quotes for a quoted one), and
/// every other byte is as `bind_json` leaves it, so a refusal's position is a
/// position in the text typed.
///
/// `None` for an offset past 23:59 either way, which no zone has and ISO 8601
/// cannot spell.
pub fn bind_json_in_zone(
    selector: &str,
    names_json: Option<&str>,
    offset_minutes: i32,
) -> Option<String> {
    let offset = clock::offset_text(offset_minutes)?;
    Some(bind_json_zoned(
        selector,
        names_json,
        Some(Ok(Zone::Offset(&offset))),
    ))
}

/// [`bind_json`], with every `time` value the selector writes with no offset
/// zoned by the POSIX TZ rule `rule` (`CET-1CEST,M3.5.0,M10.5.0/3`): what
/// `wz_dissect_selector_bind_in_tz` writes.
///
/// A date gains the offset the rule puts in force at that local time, so a
/// date on either side of a change gets its own (`+01:00` in January,
/// `+02:00` in July). A clock time has no day until a capture gives it one,
/// so it gains the rule itself, in brackets, inside quotes
/// (`"12:04[CET-1CEST,M3.5.0,M10.5.0/3]"`), and each door reads it on the
/// capture's day at the offset in force there; a rule that never changes its
/// clock writes its one offset instead. Every other byte is as `bind_json`
/// leaves it.
///
/// A date the rule's clock skips where it goes forward, or shows twice where
/// it goes back, names no single instant and is refused, `skipped_time` or
/// `repeated_time` with the value's span in the text typed; a rule the
/// grammar refuses is `zone`, with no position, as a table that does not read
/// is `table`.
pub fn bind_json_in_tz(selector: &str, names_json: Option<&str>, rule: &str) -> String {
    let zone = tz::ZoneRule::parse(rule).map(|parsed| Zone::Rule {
        rule: parsed,
        text: rule,
    });
    bind_json_zoned(selector, names_json, Some(zone))
}

/// What a binder writes onto each `time` value that carries no offset.
enum Zone<'a> {
    /// One offset, as a literal spells it (`+09:00`).
    Offset(&'a str),
    /// A POSIX TZ rule, and the text it was read from.
    Rule { rule: tz::ZoneRule, text: &'a str },
}

/// A `time` value written with no offset, as a binder finds it.
#[derive(Clone, Copy)]
enum UnzonedTime {
    /// A date, read as UTC, so `local_ms` is the millisecond of the local
    /// time it writes (`None` past any a `u64` holds).
    Date {
        local_ms: Option<u64>,
        place: Unzoned,
    },
    /// A clock time.
    Clock { place: Unzoned },
}

impl UnzonedTime {
    fn place(self) -> Unzoned {
        match self {
            Self::Date { place, .. } | Self::Clock { place } => place,
        }
    }
}

/// Why a selector could not be zoned.
enum ZoneTimeError {
    /// The text does not compile.
    Selector(FilterError),
    /// A date the zone's clock skips (`repeated` false) or shows twice, at
    /// `place`.
    Local { repeated: bool, place: Unzoned },
}

impl Zone<'_> {
    /// The text `time` gains, as `(byte, text)` insertions into `out`.
    fn insertions(
        &self,
        time: UnzonedTime,
        out: &mut Vec<(usize, String)>,
    ) -> Result<(), ZoneTimeError> {
        let (rule, text) = match self {
            Self::Offset(offset) => {
                out.push((time.place().insert_at, String::from(*offset)));
                return Ok(());
            }
            Self::Rule { rule, text } => (rule, *text),
        };
        match time {
            UnzonedTime::Date { local_ms, place } => {
                let refused = |repeated| ZoneTimeError::Local { repeated, place };
                let local = local_ms
                    .and_then(|ms| i64::try_from(ms).ok())
                    .ok_or_else(|| refused(false))?;
                match rule.resolve(local) {
                    tz::Local::One(east_ms) => out.push((place.insert_at, offset_of(east_ms))),
                    tz::Local::Skipped => return Err(refused(false)),
                    tz::Local::Repeated => return Err(refused(true)),
                }
            }
            UnzonedTime::Clock { place } => match rule.fixed_east_ms() {
                Some(east_ms) => out.push((place.insert_at, offset_of(east_ms))),
                // A rule holds characters a bare word does not, so a word is
                // quoted to carry it.
                None if place.insert_at == place.end => {
                    out.push((place.start, String::from("\"")));
                    out.push((place.insert_at, alloc::format!("[{text}]\"")));
                }
                None => out.push((place.insert_at, alloc::format!("[{text}]"))),
            },
        }
        Ok(())
    }
}

/// `east_ms` ahead of UTC as a literal writes it. A rule's offsets are whole
/// minutes within 23:59, which `tz` holds them to.
fn offset_of(east_ms: i64) -> String {
    i32::try_from(east_ms / 60_000)
        .ok()
        .and_then(clock::offset_text)
        .unwrap_or_default()
}

/// `bound` with `zone` written onto its `time` values, once `typed`, the text it
/// was bound from, has been zoned without a refusal: a refusal's span is one in
/// the text typed.
fn zone_bound(typed: &str, bound: &str, zone: &Zone<'_>) -> Result<String, ZoneTimeError> {
    zone_times(typed, zone)?;
    zone_times(bound, zone)
}

/// `text` with `zone` written onto every `time` value that carries no offset.
///
/// `text` is a selector the binder has already read, so it parses; its terms
/// say where each value sits, so the grammar is read once, by the parser.
fn zone_times(text: &str, zone: &Zone<'_>) -> Result<String, ZoneTimeError> {
    let filter = Filter::parse_tree(text).map_err(ZoneTimeError::Selector)?;
    let mut times = Vec::new();
    filter.root.unzoned_times(&mut times);
    let mut insertions = Vec::with_capacity(times.len());
    for time in times {
        zone.insertions(time, &mut insertions)?;
    }
    // Stable, so a word's opening quote stays before what follows it.
    insertions.sort_by_key(|(at, _)| *at);
    let added: usize = insertions.iter().map(|(_, piece)| piece.len()).sum();
    let mut out = String::with_capacity(text.len() + added);
    let mut from = 0;
    for (position, piece) in insertions {
        out.push_str(&text[from..position]);
        out.push_str(&piece);
        from = position;
    }
    out.push_str(&text[from..]);
    Ok(out)
}

/// The binder's verdict, with `zone` written onto every `time` value the bound
/// selector writes with no offset, or with nothing written for `None`. A zone
/// that did not read is refused after the table and before the selector.
fn bind_json_zoned(
    selector: &str,
    names_json: Option<&str>,
    zone: Option<Result<Zone<'_>, tz::ZoneError>>,
) -> String {
    let mut out = String::from("{");
    crate::doc_revision::envelope_into(crate::doc_revision::SELECTOR_BIND, &mut out);
    let names = match names_json {
        None => Ok(NodeNames::new()),
        Some(text) => NodeNames::from_json(text),
    };
    let refusal = |out: &mut String,
                   which: BindRefusal,
                   message: &dyn fmt::Display,
                   name: Option<&str>,
                   span: Option<(usize, usize)>,
                   candidates: Option<&[String]>| {
        let word = which.word();
        let _ = fmt::Write::write_fmt(out, format_args!(",\"ok\":false,\"refusal\":\"{word}\""));
        out.push_str(",\"message\":");
        wz_session_core::json::escape_into(&message.to_string(), out);
        if let Some(name) = name {
            out.push_str(",\"name\":");
            wz_session_core::json::escape_into(name, out);
        }
        if let Some((start, end)) = span {
            let _ = fmt::Write::write_fmt(out, format_args!(",\"start\":{start},\"end\":{end}"));
        }
        if let Some(candidates) = candidates {
            out.push_str(",\"candidates\":");
            wz_session_core::json::push_str_array(candidates, out);
        }
    };
    let names = match names {
        Ok(names) => names,
        Err(e) => {
            refusal(&mut out, BindRefusal::Table, &e, None, None, None);
            out.push('}');
            return out;
        }
    };
    let zone = match zone {
        None => None,
        Some(Ok(zone)) => Some(zone),
        Some(Err(e)) => {
            refusal(&mut out, BindRefusal::Zone, &e, None, None, None);
            out.push('}');
            return out;
        }
    };
    match bind_nodes(selector, &names) {
        Ok(bound) => {
            // A date the zone cannot place is refused at its span in the text
            // typed, before any text is written; the text written is the
            // bound one, whose spans differ where a `node` term was replaced.
            let zoned = match &zone {
                None => Ok(bound),
                Some(zone) => zone_bound(selector, &bound, zone),
            };
            match zoned {
                Ok(text) => {
                    out.push_str(",\"ok\":true,\"selector\":");
                    wz_session_core::json::escape_into(&text, &mut out);
                }
                // Not reached: the text is one `bind_nodes` read, and the bound
                // text is its own. Were it refused, the refusal is the
                // selector's, at its byte.
                Err(ZoneTimeError::Selector(e)) => refusal(
                    &mut out,
                    BindRefusal::Selector,
                    &e,
                    None,
                    Some((e.at, e.at)),
                    None,
                ),
                Err(ZoneTimeError::Local { repeated, place }) => {
                    let value = &selector[place.start..place.end];
                    let (which, message) = if repeated {
                        (
                            BindRefusal::RepeatedTime,
                            alloc::format!(
                                "{value} is a local time the zone shows twice where its clock \
                                 goes back; write the offset of the one meant"
                            ),
                        )
                    } else {
                        (
                            BindRefusal::SkippedTime,
                            alloc::format!(
                                "{value} is a local time the zone skips where its clock goes \
                                 forward, so no instant shows it"
                            ),
                        )
                    };
                    refusal(
                        &mut out,
                        which,
                        &message,
                        None,
                        Some((place.start, place.end)),
                        None,
                    );
                }
            }
        }
        Err(e) => match &e {
            NodeBindError::Selector(f) => refusal(
                &mut out,
                BindRefusal::Selector,
                &e,
                None,
                Some((f.at, f.at)),
                None,
            ),
            NodeBindError::UnknownNode { name, start, end } => refusal(
                &mut out,
                BindRefusal::UnknownNode,
                &e,
                Some(name),
                Some((*start, *end)),
                None,
            ),
            NodeBindError::AmbiguousNode {
                name,
                zids,
                start,
                end,
            } => refusal(
                &mut out,
                BindRefusal::AmbiguousNode,
                &e,
                Some(name),
                Some((*start, *end)),
                Some(zids),
            ),
        },
    }
    out.push('}');
    out
}

/// The `refusal` words of the binder's verdict. A closed set, written once: the
/// document's declared family is held to [`bind_refusal_words`], which walks
/// this, so a refusal cannot be added here and go undeclared.
#[derive(Clone, Copy)]
enum BindRefusal {
    AmbiguousNode,
    RepeatedTime,
    Selector,
    SkippedTime,
    Table,
    UnknownNode,
    Zone,
}

impl BindRefusal {
    const ALL: [Self; 7] = [
        Self::AmbiguousNode,
        Self::RepeatedTime,
        Self::Selector,
        Self::SkippedTime,
        Self::Table,
        Self::UnknownNode,
        Self::Zone,
    ];

    const fn word(self) -> &'static str {
        match self {
            Self::AmbiguousNode => "ambiguous_node",
            Self::RepeatedTime => "repeated_time",
            Self::Selector => "selector",
            Self::SkippedTime => "skipped_time",
            Self::Table => "table",
            Self::UnknownNode => "unknown_node",
            Self::Zone => "zone",
        }
    }
}

/// Every word [`bind_json`] can write as `refusal`, for the declared family to
/// be held to.
pub fn bind_refusal_words() -> Vec<&'static str> {
    BindRefusal::ALL.iter().map(|r| r.word()).collect()
}

/// THE LEXER'S TOKENS, for a consumer that colours a selector.
///
/// The same walk [`Filter::parse`] runs, so a colouring and a verdict cannot
/// disagree about where a token begins. On a LEXICAL failure it returns every
/// token lexed before the failure and stops there: a selector being typed is
/// mostly well-formed, and colouring nothing because its last character is an
/// unclosed quote would make the colouring useless at exactly the moment it is
/// read. Where it stopped is [`Filter::parse`]'s `at`, not this function's to
/// repeat.
///
/// Each token carries the role the SAME parse read it as ([`TokenRole`]), and
/// none where that parse did not reach it.
pub fn tokens(source: &str) -> Vec<LexedToken> {
    let mut out = Vec::new();
    // The error is deliberately dropped: it is the verdict's to report.
    let _ = lex_into(source, &mut out);
    let (_, roles) = Filter::parse_read(source);
    out.into_iter()
        .enumerate()
        .map(|(i, t)| LexedToken {
            start: t.at,
            end: t.end,
            class: TokenClass::of(&t.kind),
            role: roles.get(i).copied().flatten(),
        })
        .collect()
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum TokenKind {
    Word(String),
    /// A quoted value — never re-read as a keyword, so `key == "or"` works.
    /// Its escapes are decoded, so these are the bytes the reader meant, which
    /// are not always UTF-8 (`"\xff"`); a field that wants text asks
    /// [`Literal::text`].
    Quoted(Vec<u8>),
    Op(Op),
    Not,
    And,
    Or,
    Open,
    Close,
    OpenBrace,
    CloseBrace,
}

/// Characters that may appear unquoted in a word.
///
/// A superset of what a keyexpr chunk admits (`$*` for the substring DSL, `@`
/// for the admin prefix, `#`/`?` because a selector value is not always a
/// keyexpr) minus everything the grammar itself uses. Anything outside it is
/// still expressible — in quotes.
pub(crate) fn is_word_char(c: char) -> bool {
    c.is_alphanumeric()
        || matches!(
            c,
            '/' | '*' | '$' | '-' | '_' | '.' | '@' | '#' | '?' | '%' | '+' | ':' | ','
        )
}

/// Whether the lexer reads `word` as a logic keyword and not as a word: an
/// unquoted run spelling one of these is never a field or a value.
pub(crate) fn is_keyword(word: &str) -> bool {
    matches!(word, "and" | "or" | "not")
}

/// Whether `word` is a field of the fixed table, which a term reads before any
/// path of the same spelling.
pub(crate) fn names_a_fixed_field(word: &str) -> bool {
    Field::from_name(word).is_some()
}

/// `source` as the left side of an `and` a sentence is joined to it by: `None`
/// for the empty selector, which an `and` would only restate, and otherwise
/// the text, put in brackets when its top level is an `or` (which binds looser
/// than `and`, so `a or b and c` would read as `a or (b and c)`).
///
/// A `node` term is accepted: the binder resolves names in the text a consumer
/// keeps, and a sentence added to that text is bound with it.
pub(crate) fn conjunct(source: &str) -> Result<Option<String>, FilterError> {
    let filter = Filter::parse_tree(source)?;
    let text = source.trim();
    Ok(match filter.root {
        Node::Any => None,
        Node::Or(_) => Some(alloc::format!("({text})")),
        _ => Some(String::from(text)),
    })
}

/// R2174 (open-debt item 551) — THE WALK IS OVER CHARACTERS, AND `at` STAYS A
/// BYTE OFFSET.
///
/// # What this replaced, and why it could not be patched in place
///
/// This function used to walk `source.as_bytes()` and turn each byte into a
/// `char` with `as`. That is not a UTF-8 decode, it is a LATIN-1
/// REINTERPRETATION: a UTF-8 lead byte `0xC2..=0xF4` becomes `'Â'..'ô'`, most
/// of which `char::is_alphanumeric` accepts, so the word scan stepped INTO a
/// multi-byte character; the continuation bytes `0x80..=0xBF` mostly are not,
/// so it stopped one byte in; and `&source[i..j]` then sliced off a char
/// boundary and PANICKED. Across `extern "C"` that panic could not even unwind
/// -- a consumer measured `abort`, exit 134, from
/// `wz_dissect_selector_diagnose`, the one door this header documents as the
/// one to call WHILE AN OPERATOR IS TYPING.
///
/// No local guard fixes that class. Rejecting high bytes in `is_word_char`
/// would have passed the reported Korean selectors and still mis-lexed `€`,
/// whose lead byte is alphanumeric while the character is not. The cast itself
/// is the defect, so the walk yields `char`s.
///
/// # `at` is unchanged, and that is a published contract
///
/// `wz_dissect.h` publishes `at` as a BYTE offset and a consumer places a caret
/// from it. So `i` remains a byte index into `source` -- it is advanced by
/// `len_utf8()` rather than by one -- and every `at` this emits still counts
/// bytes. Switching to character counts would have made slicing safe and moved
/// every caret in every selector containing a multi-byte character.
///
/// `i` is a char boundary at every iteration by construction: each arm below
/// advances by whole characters.
fn lex(source: &str) -> Result<Vec<Token>, FilterError> {
    let mut tokens = Vec::new();
    lex_into(source, &mut tokens)?;
    Ok(tokens)
}

/// The walk behind [`lex`], writing into `tokens` as it goes so that a caller
/// who wants what was lexed BEFORE a failure — [`tokens`], colouring a
/// half-typed selector — reads it from the same walk rather than a second one.
fn lex_into(source: &str, tokens: &mut Vec<Token>) -> Result<(), FilterError> {
    let mut i = 0usize;
    while i < source.len() {
        let c = source[i..]
            .chars()
            .next()
            .expect("i is below len and on a char boundary");
        let clen = c.len_utf8();
        if c.is_ascii_whitespace() {
            i += clen;
            continue;
        }
        let at = i;
        match c {
            '(' => {
                tokens.push(Token {
                    at,
                    end: at + clen,
                    kind: TokenKind::Open,
                });
                i += clen;
            }
            ')' => {
                tokens.push(Token {
                    at,
                    end: at + clen,
                    kind: TokenKind::Close,
                });
                i += clen;
            }
            '{' | '}' => {
                tokens.push(Token {
                    at,
                    end: at + clen,
                    kind: if c == '{' {
                        TokenKind::OpenBrace
                    } else {
                        TokenKind::CloseBrace
                    },
                });
                i += clen;
            }
            '"' | '\'' => {
                let quote = c;
                let start = i + clen;
                // The quoted arm SURVIVED the old walk by accident -- no UTF-8
                // byte equals 0x22 or 0x27, so the byte scan happened to stop
                // exactly on the closing quote. It is walked by characters here
                // anyway: an accident that holds is still an accident, and the
                // next person to touch this loop should not have to rediscover
                // why the one above it was fatal and this one was not.
                let mut j = start;
                let mut closed = false;
                // The decoded bytes, because `\xNN` can spell a byte that is
                // not UTF-8 and a `value` term compares bytes. `j` stays the
                // SOURCE offset of the next character to read, so the token's
                // span and every `at` after it keep counting source bytes.
                let mut bytes: Vec<u8> = Vec::new();
                let mut chars = source[start..].chars();
                while let Some(ch) = chars.next() {
                    if ch == quote {
                        closed = true;
                        break;
                    }
                    if ch != '\\' {
                        bytes.extend_from_slice(ch.encode_utf8(&mut [0u8; 4]).as_bytes());
                        j += ch.len_utf8();
                        continue;
                    }
                    let bad_escape = FilterError {
                        at: j,
                        kind: FilterErrorKind::BadEscape,
                    };
                    // A backslash with nothing after it is an unfinished
                    // quote, which the end of the loop reports.
                    let Some(escaped) = chars.next() else { break };
                    match escaped {
                        '"' | '\'' | '\\' => {
                            bytes.push(escaped as u8);
                            j += 2;
                        }
                        'x' => {
                            let high = chars.next();
                            let Some(high) = high else { break };
                            let low = chars.next();
                            let Some(low) = low else { break };
                            match (high.to_digit(16), low.to_digit(16)) {
                                (Some(h), Some(l)) => bytes.push((h * 16 + l) as u8),
                                _ => return Err(bad_escape),
                            }
                            j += 4;
                        }
                        _ => return Err(bad_escape),
                    }
                }
                if !closed {
                    return Err(FilterError {
                        at,
                        kind: FilterErrorKind::UnterminatedQuote,
                    });
                }
                tokens.push(Token {
                    at,
                    end: j + quote.len_utf8(),
                    kind: TokenKind::Quoted(bytes),
                });
                i = j + quote.len_utf8();
            }
            '=' | '!' | '<' | '>' | '&' | '|' => {
                let two = source.get(i..i + 2).unwrap_or("");
                let (kind, width) = match (c, two) {
                    (_, "==") => (TokenKind::Op(Op::Eq), 2),
                    (_, "!=") => (TokenKind::Op(Op::Ne), 2),
                    (_, "<=") => (TokenKind::Op(Op::Le), 2),
                    (_, ">=") => (TokenKind::Op(Op::Ge), 2),
                    (_, "&&") => (TokenKind::And, 2),
                    (_, "||") => (TokenKind::Or, 2),
                    ('<', _) => (TokenKind::Op(Op::Lt), 1),
                    ('>', _) => (TokenKind::Op(Op::Gt), 1),
                    ('!', _) => (TokenKind::Not, 1),
                    // A lone `=`, `&` or `|`: named as the character it is
                    // rather than silently taken for the two-character form,
                    // which would make `a = b` mean something the reader did
                    // not write.
                    _ => {
                        return Err(FilterError {
                            at,
                            kind: FilterErrorKind::UnexpectedChar(c),
                        })
                    }
                };
                tokens.push(Token {
                    at,
                    end: at + width,
                    kind,
                });
                i += width;
            }
            c if is_word_char(c) => {
                let mut j = i;
                for ch in source[i..].chars() {
                    if !is_word_char(ch) {
                        break;
                    }
                    j += ch.len_utf8();
                }
                let word = &source[i..j];
                let kind = match word {
                    "and" => TokenKind::And,
                    "or" => TokenKind::Or,
                    "not" => TokenKind::Not,
                    _ => TokenKind::Word(word.to_string()),
                };
                tokens.push(Token { at, end: j, kind });
                i = j;
            }
            _ => {
                return Err(FilterError {
                    at,
                    kind: FilterErrorKind::UnexpectedChar(c),
                })
            }
        }
    }
    Ok(())
}

struct Parser<'a> {
    tokens: &'a [Token],
    at: usize,
    /// The byte length of the source: where an input that ran out is refused.
    end: usize,
    /// What each token was read as, by index; see [`TokenRole`].
    roles: Vec<Option<TokenRole>>,
}

impl<'a> Parser<'a> {
    fn peek(&self) -> Option<&'a Token> {
        self.tokens.get(self.at)
    }

    /// Record that the token at `index` was read as `role`.
    fn mark(&mut self, index: usize, role: TokenRole) {
        if let Some(slot) = self.roles.get_mut(index) {
            *slot = Some(role);
        }
    }

    /// Record that the token just consumed was read as `role`.
    fn read_as(&mut self, role: TokenRole) {
        if let Some(index) = self.at.checked_sub(1) {
            self.mark(index, role);
        }
    }

    fn next(&mut self) -> Option<&'a Token> {
        let t = self.tokens.get(self.at);
        if t.is_some() {
            self.at += 1;
        }
        t
    }

    /// Where an input that RAN OUT is refused: just past its last byte.
    ///
    /// The start of the last token is where the thing the reader was typing
    /// began, and `UnexpectedEnd` is not about that thing. It says the selector
    /// stopped before it was finished, so the place that is wrong is the place
    /// the next character belongs. That is the byte length of the whole input,
    /// trailing whitespace included: the reader typed it, and the next
    /// character goes after it.
    fn end_offset(&self) -> usize {
        self.end
    }

    fn expression(&mut self) -> Result<Node, FilterError> {
        let mut nodes = alloc::vec![self.conjunction()?];
        while matches!(self.peek().map(|t| &t.kind), Some(TokenKind::Or)) {
            self.at += 1;
            self.read_as(TokenRole::Logic);
            nodes.push(self.conjunction()?);
        }
        Ok(if nodes.len() == 1 {
            nodes.pop().expect("just checked length")
        } else {
            Node::Or(nodes)
        })
    }

    fn conjunction(&mut self) -> Result<Node, FilterError> {
        let mut nodes = alloc::vec![self.unary()?];
        while matches!(self.peek().map(|t| &t.kind), Some(TokenKind::And)) {
            self.at += 1;
            self.read_as(TokenRole::Logic);
            nodes.push(self.unary()?);
        }
        Ok(if nodes.len() == 1 {
            nodes.pop().expect("just checked length")
        } else {
            Node::And(nodes)
        })
    }

    fn unary(&mut self) -> Result<Node, FilterError> {
        if matches!(self.peek().map(|t| &t.kind), Some(TokenKind::Not)) {
            self.at += 1;
            self.read_as(TokenRole::Logic);
            return Ok(Node::Not(alloc::boxed::Box::new(self.unary()?)));
        }
        self.atom()
    }

    fn atom(&mut self) -> Result<Node, FilterError> {
        let open_at = match self.peek() {
            None => {
                return Err(FilterError {
                    at: self.end_offset(),
                    kind: FilterErrorKind::UnexpectedEnd,
                })
            }
            Some(t) => t.at,
        };
        if matches!(self.peek().map(|t| &t.kind), Some(TokenKind::Open)) {
            self.at += 1;
            self.read_as(TokenRole::Group);
            let inner = self.expression()?;
            match self.next() {
                Some(Token {
                    kind: TokenKind::Close,
                    ..
                }) => {
                    self.read_as(TokenRole::Group);
                    Ok(inner)
                }
                _ => Err(FilterError {
                    at: open_at,
                    kind: FilterErrorKind::UnclosedGroup,
                }),
            }
        } else {
            self.term()
        }
    }

    fn term(&mut self) -> Result<Node, FilterError> {
        // `len(path)`: the one form a term opens with something other than a
        // field. A field named `len` (a slice's) is still `len == 3`, because
        // the call is told apart by the `(` after the word.
        if let (
            Some(Token {
                at,
                kind: TokenKind::Word(w),
                ..
            }),
            Some(Token {
                kind: TokenKind::Open,
                ..
            }),
        ) = (self.tokens.get(self.at), self.tokens.get(self.at + 1))
        {
            if w == "len" {
                let at = *at;
                self.mark(self.at, TokenRole::Function);
                self.mark(self.at + 1, TokenRole::Group);
                self.at += 2;
                return self.len_term(at);
            }
        }

        let (field_at, field) = match self.next() {
            Some(Token {
                at,
                kind: TokenKind::Word(w),
                ..
            }) => (*at, w.clone()),
            Some(t) => {
                return Err(FilterError {
                    at: t.at,
                    kind: FilterErrorKind::UnknownField(describe_token(&t.kind)),
                })
            }
            None => {
                return Err(FilterError {
                    at: self.end_offset(),
                    kind: FilterErrorKind::UnexpectedEnd,
                })
            }
        };

        // The ONE place text becomes a field. A word the fixed table holds is
        // that field; any other word is a path into the record's tree,
        // resolved against the declared shape HERE, so a word that names
        // neither is refused at its own byte with the names nearest it.
        let subject = match Field::from_name(&field) {
            Some(known) => Subject::Fixed(known),
            None => Subject::Path(resolve_path(&field, field_at)?),
        };
        self.read_as(match subject {
            Subject::Fixed(_) => TokenRole::Field,
            Subject::Path(_) => TokenRole::Path,
        });

        let (op_at, cmp) = match self.peek() {
            Some(Token {
                at,
                kind: TokenKind::Op(op),
                ..
            }) => (*at, Cmp::Plain(*op)),
            // `contains`, `matches` and `in` are WORDS, not lexical operators:
            // each is an operator only in the place one stands, so `key ==
            // contains` still names the chunk. The lexer's token classes (and
            // the diagnosis that publishes them) are unchanged by them.
            Some(Token {
                at,
                kind: TokenKind::Word(w),
                ..
            }) if w == "contains" => (*at, Cmp::Contains),
            Some(Token {
                at,
                kind: TokenKind::Word(w),
                ..
            }) if w == "matches" => (*at, Cmp::Matches),
            Some(Token {
                at,
                kind: TokenKind::Word(w),
                ..
            }) if w == "in" => (*at, Cmp::In),
            Some(Token {
                at,
                kind: TokenKind::Not,
                ..
            }) if matches!(
                self.tokens.get(self.at + 1).map(|t| &t.kind),
                Some(TokenKind::Word(w)) if w == "in"
            ) =>
            {
                // Half of the operator, not a negation of what follows.
                self.mark(self.at, TokenRole::Operator);
                self.at += 1;
                (*at, Cmp::NotIn)
            }
            // A path with nothing after it that could be an operator is a
            // PRESENCE test: the selector asks whether the record carries the
            // field at all. Only where a term may end: before `and`, `or`, `)`
            // or the end of the selector.
            None
            | Some(Token {
                kind: TokenKind::And | TokenKind::Or | TokenKind::Close,
                ..
            }) if matches!(subject, Subject::Path(_)) => {
                let Subject::Path(path) = subject else {
                    return Err(FilterError {
                        at: field_at,
                        kind: FilterErrorKind::ExpectedOperator,
                    });
                };
                return Ok(Node::Term(Term::Path {
                    path,
                    test: PathTest::Present,
                }));
            }
            Some(t) => {
                return Err(FilterError {
                    at: t.at,
                    kind: FilterErrorKind::ExpectedOperator,
                })
            }
            None => {
                return Err(FilterError {
                    at: self.end_offset(),
                    kind: FilterErrorKind::UnexpectedEnd,
                })
            }
        };
        self.at += 1;
        self.read_as(TokenRole::Operator);

        match cmp {
            // `f in {a, b}` IS `f == a or f == b`, built term by term so every
            // value is read and refused exactly as `==` reads it, and the
            // three-valued disjunction is the one `or` already is. `not in` is
            // its negation.
            Cmp::In | Cmp::NotIn => {
                let items = self.literal_list(&subject, op_at)?;
                let mut alternatives = Vec::with_capacity(items.len());
                for item in items {
                    alternatives.push(build_term(
                        &subject,
                        field_at,
                        op_at,
                        Cmp::Plain(Op::Eq),
                        cmp.word(),
                        item,
                    )?);
                }
                // One value is that value's term; several are their `or`.
                let any = match <[Node; 1]>::try_from(alternatives) {
                    Ok([one]) => one,
                    Err(several) => Node::Or(several),
                };
                Ok(if cmp == Cmp::NotIn {
                    Node::Not(alloc::boxed::Box::new(any))
                } else {
                    any
                })
            }
            _ => {
                let value = self.literal(&subject)?;
                build_term(&subject, field_at, op_at, cmp, cmp.word(), value)
            }
        }
    }

    /// One value token: a word or a quoted run.
    ///
    /// The token is a `value` from here whatever the field then makes of it: a
    /// value the field refuses is still the token in the value's slot.
    fn literal(&mut self, subject: &Subject) -> Result<Value, FilterError> {
        match self.next() {
            Some(Token {
                at,
                end,
                kind: TokenKind::Word(w),
            }) => {
                self.read_as(TokenRole::Value);
                Ok(Value {
                    at: *at,
                    end: *end,
                    literal: Literal::Word(w.clone()),
                })
            }
            Some(Token {
                at,
                end,
                kind: TokenKind::Quoted(bytes),
            }) => {
                self.read_as(TokenRole::Value);
                Ok(Value {
                    at: *at,
                    end: *end,
                    literal: Literal::Quoted(bytes.clone()),
                })
            }
            Some(t) => Err(FilterError {
                at: t.at,
                kind: match subject {
                    Subject::Fixed(known) => FilterErrorKind::UnknownValue {
                        field: known.name(),
                        value: describe_token(&t.kind),
                    },
                    Subject::Path(path) => FilterErrorKind::PathValue {
                        path: path.written(),
                        kind: path.kind_word(),
                        value: describe_token(&t.kind),
                    },
                },
            }),
            None => Err(FilterError {
                at: self.end_offset(),
                kind: FilterErrorKind::UnexpectedEnd,
            }),
        }
    }

    /// The `{ … }` of an `in`: words and quoted runs, separated by commas,
    /// whitespace or both. A comma is a word character elsewhere (a keyexpr
    /// chunk may hold one), so an unquoted word is SPLIT at its commas here
    /// and a value that holds a comma is written quoted.
    fn literal_list(&mut self, subject: &Subject, op_at: usize) -> Result<Vec<Value>, FilterError> {
        let open_at = match self.next() {
            Some(Token {
                at,
                kind: TokenKind::OpenBrace,
                ..
            }) => {
                let at = *at;
                self.read_as(TokenRole::Group);
                at
            }
            Some(t) => {
                return Err(FilterError {
                    at: t.at,
                    kind: FilterErrorKind::ExpectedList,
                })
            }
            None => {
                return Err(FilterError {
                    at: self.end_offset(),
                    kind: FilterErrorKind::UnexpectedEnd,
                })
            }
        };
        let mut items = Vec::new();
        loop {
            match self.peek() {
                Some(Token {
                    kind: TokenKind::CloseBrace,
                    ..
                }) => {
                    self.at += 1;
                    self.read_as(TokenRole::Group);
                    break;
                }
                Some(Token {
                    at,
                    kind: TokenKind::Word(w),
                    ..
                }) => {
                    let mut offset = *at;
                    for piece in w.split(',') {
                        if !piece.is_empty() {
                            items.push(Value {
                                at: offset,
                                end: offset + piece.len(),
                                literal: Literal::Word(piece.to_string()),
                            });
                        }
                        offset += piece.len() + 1;
                    }
                    self.at += 1;
                    self.read_as(TokenRole::Value);
                }
                Some(Token {
                    kind: TokenKind::Quoted(_),
                    ..
                }) => items.push(self.literal(subject)?),
                Some(t) => {
                    return Err(FilterError {
                        at: t.at,
                        kind: FilterErrorKind::UnclosedList,
                    })
                }
                None => {
                    return Err(FilterError {
                        at: open_at,
                        kind: FilterErrorKind::UnclosedList,
                    })
                }
            }
        }
        if items.is_empty() {
            return Err(FilterError {
                at: op_at,
                kind: FilterErrorKind::EmptyList,
            });
        }
        Ok(items)
    }

    /// `len(path) op integer`, after `len (` has been read.
    fn len_term(&mut self, len_at: usize) -> Result<Node, FilterError> {
        let (path_at, written) = match self.next() {
            Some(Token {
                at,
                kind: TokenKind::Word(w),
                ..
            }) => (*at, w.clone()),
            Some(t) => {
                return Err(FilterError {
                    at: t.at,
                    kind: FilterErrorKind::UnknownField(describe_token(&t.kind)),
                })
            }
            None => {
                return Err(FilterError {
                    at: self.end_offset(),
                    kind: FilterErrorKind::UnexpectedEnd,
                })
            }
        };
        let path = resolve_path(&written, path_at)?;
        self.read_as(TokenRole::Path);
        if !matches!(
            self.next(),
            Some(Token {
                kind: TokenKind::Close,
                ..
            })
        ) {
            return Err(FilterError {
                at: len_at,
                kind: FilterErrorKind::UnclosedGroup,
            });
        }
        self.read_as(TokenRole::Group);
        if !path.has_width() {
            return Err(FilterError {
                at: len_at,
                kind: FilterErrorKind::PathOperator {
                    path: path.written(),
                    kind: path.kind_word(),
                    op: "len",
                },
            });
        }
        let op = match self.next() {
            Some(Token {
                kind: TokenKind::Op(op),
                ..
            }) => {
                let op = *op;
                self.read_as(TokenRole::Operator);
                op
            }
            Some(t) => {
                return Err(FilterError {
                    at: t.at,
                    kind: FilterErrorKind::ExpectedOperator,
                })
            }
            None => {
                return Err(FilterError {
                    at: self.end_offset(),
                    kind: FilterErrorKind::UnexpectedEnd,
                })
            }
        };
        let value = match self.next() {
            Some(Token {
                at,
                kind: TokenKind::Word(w),
                ..
            }) => {
                self.read_as(TokenRole::Value);
                path_integer(w, *at)?
            }
            Some(t) => {
                return Err(FilterError {
                    at: t.at,
                    kind: FilterErrorKind::NotAnInteger(describe_token(&t.kind)),
                })
            }
            None => {
                return Err(FilterError {
                    at: self.end_offset(),
                    kind: FilterErrorKind::UnexpectedEnd,
                })
            }
        };
        // `!=` is the negation of `==`, as on every path: a field absent from
        // the tree has no width, so it is not "of another width" either.
        Ok(match op {
            Op::Ne => Node::Not(alloc::boxed::Box::new(Node::Term(Term::Path {
                path,
                test: PathTest::Len { op: Op::Eq, value },
            }))),
            op => Node::Term(Term::Path {
                path,
                test: PathTest::Len { op, value },
            }),
        })
    }
}

/// What a term's field is: one of the fixed fields, or a path into the tree.
enum Subject {
    Fixed(Field),
    Path(FieldPath),
}

/// One value of a term as written, and where.
struct Value {
    at: usize,
    end: usize,
    literal: Literal,
}

/// A written path resolved against the declared shape, or the refusal at its
/// first byte.
fn resolve_path(written: &str, at: usize) -> Result<FieldPath, FilterError> {
    FieldPath::resolve(written).map_err(|why| FilterError {
        at,
        kind: match why {
            PathRefusal::Unsupported => FilterErrorKind::PathsUnsupported,
            PathRefusal::Unknown => FilterErrorKind::UnknownField(written.to_string()),
            PathRefusal::Ambiguous(tails) => FilterErrorKind::AmbiguousPath {
                path: written.to_string(),
                tails,
            },
        },
    })
}

/// A `matches` pattern compiled, or refused: at the operator when the build
/// has no engine, at the value when the engine refuses the text.
fn compile_matches(
    literal: &Literal,
    op_at: usize,
    value_at: usize,
) -> Result<Pattern, FilterError> {
    let source = literal.text("matches", value_at)?;
    // A build with the engine refuses at the value, one without it at the operator.
    #[cfg(feature = "filter-regex")]
    let _ = op_at;
    Pattern::compile(&source).map_err(|why| match why {
        #[cfg(not(feature = "filter-regex"))]
        PatternRefusal::Unsupported => FilterError {
            at: op_at,
            kind: FilterErrorKind::PatternUnsupported,
        },
        #[cfg(feature = "filter-regex")]
        PatternRefusal::Invalid(message) => FilterError {
            at: value_at,
            kind: FilterErrorKind::BadPattern(message),
        },
    })
}

/// One comparison, built from its field, operator and value.
fn build_term(
    subject: &Subject,
    field_at: usize,
    op_at: usize,
    cmp: Cmp,
    op_word: &'static str,
    value: Value,
) -> Result<Node, FilterError> {
    match subject {
        Subject::Fixed(known) => build_fixed(*known, field_at, op_at, cmp, op_word, value),
        #[cfg(feature = "dissect")]
        Subject::Path(path) => build_path(path, op_at, cmp, op_word, value),
        #[cfg(not(feature = "dissect"))]
        Subject::Path(path) => path.unresolved(),
    }
}

/// A comparison over a PATH, typed by the kind the declared shape gives it.
///
/// `!=` is built as the negation of `==` on every kind, so a field the record
/// does not carry is `yes` under `!=`: see [`crate::field_path`].
#[cfg(feature = "dissect")]
fn build_path(
    path: &FieldPath,
    op_at: usize,
    cmp: Cmp,
    op_word: &'static str,
    value: Value,
) -> Result<Node, FilterError> {
    let kind = path.kind();
    let refuse_op = |op: &'static str| FilterError {
        at: op_at,
        kind: FilterErrorKind::PathOperator {
            path: path.written(),
            kind: kind.word(),
            op,
        },
    };
    let refuse_value = |shown: String| FilterError {
        at: value.at,
        kind: FilterErrorKind::PathValue {
            path: path.written(),
            kind: kind.word(),
            value: shown,
        },
    };
    let text = |literal: &Literal| match literal {
        Literal::Word(w) => Ok(w.clone()),
        Literal::Quoted(bytes) => String::from_utf8(bytes.clone())
            .map_err(|_| refuse_value(String::from_utf8_lossy(bytes).into_owned())),
    };
    let raw = |literal: &Literal| match literal {
        Literal::Word(w) => w.as_bytes().to_vec(),
        Literal::Quoted(bytes) => bytes.clone(),
    };
    let readable = matches!(kind, PathKind::Label | PathKind::Text | PathKind::Bytes);
    let test = match cmp {
        Cmp::Matches if readable => {
            PathTest::Matches(compile_matches(&value.literal, op_at, value.at)?)
        }
        Cmp::Contains if readable => PathTest::Contains(match kind {
            PathKind::Bytes => value
                .literal
                .value_bytes(value.at)
                .map_err(|_| refuse_value(describe_literal(&value.literal)))?,
            _ => raw(&value.literal),
        }),
        Cmp::Plain(op) => match kind {
            PathKind::Bits | PathKind::Uint => {
                let Literal::Word(w) = &value.literal else {
                    return Err(refuse_value(describe_literal(&value.literal)));
                };
                let wanted = path_integer(w, value.at)?;
                if op == Op::Ne {
                    return Ok(negated(Term::Path {
                        path: path.clone(),
                        test: PathTest::Int {
                            op: Op::Eq,
                            value: wanted,
                        },
                    }));
                }
                PathTest::Int { op, value: wanted }
            }
            PathKind::Nested | PathKind::Opaque => return Err(refuse_op(op_word)),
            _ if !matches!(op, Op::Eq | Op::Ne) => return Err(refuse_op(op.as_str())),
            PathKind::Flag => match text(&value.literal)?.as_str() {
                "yes" | "y" => PathTest::Flag(true),
                "no" | "n" => PathTest::Flag(false),
                other => return Err(refuse_value(other.to_string())),
            },
            PathKind::Label => {
                let word = text(&value.literal)?;
                // A closed set refuses a word outside it, as `kind` refuses a
                // kind it does not have: `qos.priority == Fast` names no band,
                // and answering `no` for every record would be a silent empty
                // table.
                if path
                    .words()
                    .is_some_and(|words| !words.contains(&word.as_str()))
                {
                    return Err(refuse_value(word));
                }
                PathTest::Word(word)
            }
            PathKind::Text => PathTest::Word(text(&value.literal)?),
            PathKind::Bytes => PathTest::Bytes(
                value
                    .literal
                    .value_bytes(value.at)
                    .map_err(|_| refuse_value(describe_literal(&value.literal)))?,
            ),
            PathKind::Zid => {
                let written = text(&value.literal)?;
                PathTest::Zid(
                    parse_zid_field(&written, value.at).map_err(|_| refuse_value(written))?,
                )
            }
        },
        _ => return Err(refuse_op(op_word)),
    };
    let term = Term::Path {
        path: path.clone(),
        test,
    };
    Ok(match cmp {
        Cmp::Plain(Op::Ne) => negated(term),
        _ => Node::Term(term),
    })
}

fn negated(term: Term) -> Node {
    Node::Not(alloc::boxed::Box::new(Node::Term(term)))
}

/// A path's integer: decimal, or `0x` and hex, as a display filter takes it.
fn path_integer(word: &str, at: usize) -> Result<u64, FilterError> {
    let parsed = match word.strip_prefix("0x").or_else(|| word.strip_prefix("0X")) {
        Some(hex) => u64::from_str_radix(hex, 16).ok(),
        None => word.parse::<u64>().ok(),
    };
    parsed.ok_or_else(|| FilterError {
        at,
        kind: FilterErrorKind::NotAnInteger(word.to_string()),
    })
}

#[cfg(feature = "dissect")]
fn describe_literal(literal: &Literal) -> String {
    match literal {
        Literal::Word(w) => w.clone(),
        Literal::Quoted(bytes) => String::from_utf8_lossy(bytes).into_owned(),
    }
}

/// A comparison over one of the FIXED fields.
fn build_fixed(
    known: Field,
    field_at: usize,
    op_at: usize,
    cmp: Cmp,
    op_word: &'static str,
    value: Value,
) -> Result<Node, FilterError> {
    let Value {
        at: value_at,
        end: value_end,
        literal,
    } = value;
    let refuse_op = |op: &'static str| FilterError {
        at: op_at,
        kind: FilterErrorKind::OperatorNotAdmitted {
            field: known.name(),
            op,
        },
    };
    // A `node` term is replaced whole by the binder, span for span; a list of
    // names would need one span per name, and a node is named once. An
    // `iface.all` list read term by term would be "every interface is `a`, or
    // every one is `b`", which is not what the list says.
    if matches!(known, Field::Node | Field::IfaceAll) && matches!(op_word, "in" | "not in") {
        return Err(refuse_op(op_word));
    }
    match (cmp, known) {
        (Cmp::Matches, Field::Key) => {
            return Ok(Node::Term(Term::KeyMatches(compile_matches(
                &literal, op_at, value_at,
            )?)))
        }
        (Cmp::Matches, Field::Value) => {
            return Ok(Node::Term(Term::ValueMatches(compile_matches(
                &literal, op_at, value_at,
            )?)))
        }
        (Cmp::Contains, Field::Key) => {
            return Ok(Node::Term(Term::KeyContains(
                literal.text(known.name(), value_at)?,
            )))
        }
        _ => {}
    }
    let op = match cmp {
        Cmp::Plain(op) => op,
        // `contains` is the `value` field's own operator (and `key`'s, above).
        // Every other field is refused it here, so the `Op` the `Value` arm is
        // handed is never read: that arm reads `cmp`.
        Cmp::Contains if known == Field::Value => Op::Eq,
        other => return Err(refuse_op(other.word())),
    };
    // The `value` field is the one whose literal is BYTES, and reads it as
    // it was lexed. Every other field reads TEXT, and a quoted value that
    // is not UTF-8 is a value that field does not admit.
    let value = match known {
        Field::Value => String::new(),
        _ => literal.text(known.name(), value_at)?,
    };
    let term = match known {
        Field::Value => {
            let op = match cmp {
                Cmp::Contains => ValueOp::Contains,
                Cmp::Plain(Op::Eq) => ValueOp::Eq,
                Cmp::Plain(Op::Ne) => ValueOp::Ne,
                other => return Err(refuse_op(other.word())),
            };
            Term::Value {
                op,
                needle: literal.value_bytes(value_at)?,
            }
        }
        // The node axis: a NAME, bound to a zid before any record is asked.
        Field::Node => {
            let negated = equality_negation(op, known.name(), op_at)?;
            Term::Node {
                name: value,
                span: (field_at, value_end),
                negated,
            }
        }
        Field::Key => {
            let negated = equality_negation(op, known.name(), op_at)?;
            Term::Key {
                pattern: compile_pattern(value, value_at)?,
                negated,
            }
        }
        // R2757 (open debt 790) — the node axis the consumer asked for.
        //
        // The notation is BARE HEX with no prefix and no separators, and
        // that is a measurement rather than a preference: the consuming
        // viewer renders a zid as exactly these characters, so a reader can
        // lift one off a row and drop it into a selector without
        // re-typing it. A `0x` prefix or a colon-separated form would have
        // made the two surfaces disagree about one value.
        //
        // "these characters" is ZENOH'S spelling now, and was the
        // wire order until a consumer found the census and the zenohd log
        // naming one node two ways. See `parse_zid` for what changed.
        //
        // The value is kept as the digits typed (lower case) beside the
        // bytes it parses to, because a value of eight digits or more may
        // be a PREFIX, and which zid a prefix names is the capture's to
        // say: see `Filter::resolved_against`.
        Field::Zid => {
            let negated = equality_negation(op, known.name(), op_at)?;
            Term::Zid {
                want: parse_zid(&value, value_at)?,
                written: value.to_ascii_lowercase(),
                span: (value_at, value_end),
                negated,
            }
        }
        Field::Dir => {
            let negated = equality_negation(op, known.name(), op_at)?;
            let want = match value.as_str() {
                "a" | "A" => Direction::A,
                "b" | "B" => Direction::B,
                _ => {
                    return Err(FilterError {
                        at: value_at,
                        kind: FilterErrorKind::UnknownValue {
                            field: known.name(),
                            value,
                        },
                    })
                }
            };
            Term::Dir { want, negated }
        }
        Field::Kind => {
            let negated = equality_negation(op, known.name(), op_at)?;
            let want = RecordKind::parse(&value).ok_or(FilterError {
                at: value_at,
                kind: FilterErrorKind::UnknownValue {
                    field: known.name(),
                    value: value.clone(),
                },
            })?;
            Term::Kind { want, negated }
        }
        Field::Bytes => Term::Bytes {
            op,
            value: integer(&value, value_at)?,
        },
        // A clock time or a date written with no offset is read in UTC, and
        // the binder writes a consumer's zone where `unzoned` says.
        Field::Time => {
            let insert_at = match literal {
                Literal::Quoted(_) => value_end - 1,
                Literal::Word(_) => value_end,
            };
            let place = Unzoned {
                start: value_at,
                end: value_end,
                insert_at,
            };
            time_term(op, &value, value_at, place)?
        }
        Field::Elapsed => Term::Elapsed {
            op,
            value: duration(known.name(), &value, value_at)?,
        },
        Field::Offset => Term::Offset {
            op,
            value: integer(&value, value_at)?,
        },
        Field::Delay => Term::Delay {
            op,
            value: duration(known.name(), &value, value_at)?,
        },
        Field::Replies => Term::Replies {
            op,
            value: integer(&value, value_at)?,
        },
        Field::Errs => Term::Errs {
            op,
            value: integer(&value, value_at)?,
        },
        Field::FirstReply => Term::FirstReply {
            op,
            value: duration(known.name(), &value, value_at)?,
        },
        Field::Completion => Term::Completion {
            op,
            value: duration(known.name(), &value, value_at)?,
        },
        Field::Closed => {
            let negated = equality_negation(op, known.name(), op_at)?;
            // `yes` / `no` and not `true` / `false`: the reader is asking
            // about what the capture showed, and this crate's own vocabulary
            // for a three-valued answer already spends `true`. A bare
            // `closed` with no value would have been shorter and would have
            // made `closed` the one field with a second grammar.
            let want = match value.as_str() {
                "yes" | "y" => true,
                "no" | "n" => false,
                _ => {
                    return Err(FilterError {
                        at: value_at,
                        kind: FilterErrorKind::UnknownValue {
                            field: known.name(),
                            value,
                        },
                    })
                }
            };
            Term::Closed { want, negated }
        }
        // The row's facts. `msg`, an address and a port can name more than one
        // thing on one row (two messages, two ends), so `!=` is the negation of
        // `==` rather than "some one differs": `msg != Frame` is `no` on every
        // row a Frame carried.
        Field::Msg => {
            let negated = equality_negation(op, known.name(), op_at)?;
            let Some(word) = MESSAGE_WORDS.iter().copied().find(|w| *w == value) else {
                return Err(FilterError {
                    at: value_at,
                    kind: FilterErrorKind::UnknownValue {
                        field: known.name(),
                        value,
                    },
                });
            };
            return Ok(negate_if(negated, Term::Msg(word)));
        }
        Field::Src | Field::Dst | Field::Addr => {
            let negated = equality_negation(op, known.name(), op_at)?;
            let Some(want) = Address::parse(&value) else {
                return Err(FilterError {
                    at: value_at,
                    kind: FilterErrorKind::UnknownValue {
                        field: known.name(),
                        value,
                    },
                });
            };
            let end = match known {
                Field::Src => End::Src,
                Field::Dst => End::Dst,
                _ => End::Either,
            };
            return Ok(negate_if(negated, Term::Address { end, want }));
        }
        Field::Sport | Field::Dport | Field::Port => {
            let end = match known {
                Field::Sport => End::Src,
                Field::Dport => End::Dst,
                _ => End::Either,
            };
            let value = integer(&value, value_at)?;
            return Ok(match op {
                Op::Ne => negate_if(
                    true,
                    Term::Ports {
                        end,
                        op: Op::Eq,
                        value,
                    },
                ),
                op => Node::Term(Term::Ports { end, op, value }),
            });
        }
        Field::Link => {
            let negated = equality_negation(op, known.name(), op_at)?;
            let Some(want) = crate::link::LinkKind::all()
                .iter()
                .copied()
                .find(|l| l.name() == value)
            else {
                return Err(FilterError {
                    at: value_at,
                    kind: FilterErrorKind::UnknownValue {
                        field: known.name(),
                        value,
                    },
                });
            };
            Term::Link { want, negated }
        }
        Field::Zenoh => {
            let negated = equality_negation(op, known.name(), op_at)?;
            let Some(want) = crate::session_table::ZenohVerdict::all()
                .into_iter()
                .find(|word| word.name() == value)
            else {
                return Err(FilterError {
                    at: value_at,
                    kind: FilterErrorKind::UnknownValue {
                        field: known.name(),
                        value,
                    },
                });
            };
            Term::Zenoh { want, negated }
        }
        Field::E2e | Field::E2eCrc | Field::E2eCounter | Field::E2eTimeout => {
            let negated = equality_negation(op, known.name(), op_at)?;
            let part = known
                .e2e_part()
                .expect("each of the four end-to-end fields reads a part");
            let Some(want) = part.words().iter().copied().find(|word| *word == value) else {
                return Err(FilterError {
                    at: value_at,
                    kind: FilterErrorKind::UnknownValue {
                        field: known.name(),
                        value,
                    },
                });
            };
            Term::E2e {
                part,
                want,
                negated,
            }
        }
        // Either end's zid, and the pair of a session. Each reads a zid as the
        // `zid` term does, a prefix included, and `!=` is the negation of
        // `==`, as for an address: an end this capture never named is
        // undecided under both.
        Field::Zids => {
            let negated = equality_negation(op, known.name(), op_at)?;
            let want = ZidValue::parse(known.name(), &value, (value_at, value_end))?;
            return Ok(negate_if(negated, Term::Zids { want }));
        }
        Field::Session => {
            let negated = equality_negation(op, known.name(), op_at)?;
            let refused = || FilterError {
                at: value_at,
                kind: FilterErrorKind::UnknownValue {
                    field: known.name(),
                    value: value.clone(),
                },
            };
            let start = match literal {
                Literal::Quoted(_) => value_at + 1,
                Literal::Word(_) => value_at,
            };
            let (a, b) = value.split_once('/').ok_or_else(refused)?;
            let middle = start + a.len();
            let first = ZidValue::parse(known.name(), a, (start, middle))?;
            let second = ZidValue::parse(known.name(), b, (middle + 1, start + value.len()))?;
            // A node is not in a session with itself.
            if first.want == second.want {
                return Err(refused());
            }
            let term = Term::Session {
                pair: [first, second],
            };
            return Ok(negate_if(negated, term));
        }
        // A name compared byte for byte with the one an interface description
        // states, of the one interface the row's packet was read off, which
        // any and every interface of the row are. `!=` is the negation of
        // `==`, so an interface the capture cannot name stays undecided.
        Field::Iface | Field::IfaceAll => {
            let negated = equality_negation(op, known.name(), op_at)?;
            return Ok(negate_if(negated, Term::Iface { name: value }));
        }
        Field::Flow => Term::Flow {
            op,
            value: integer(&value, value_at)?,
        },
        Field::Packet => Term::Packet {
            op,
            value: integer(&value, value_at)?,
        },
        Field::Row => Term::Row {
            op,
            value: integer(&value, value_at)?,
        },
    };
    Ok(Node::Term(term))
}

/// `term`, or its negation.
fn negate_if(negated: bool, term: Term) -> Node {
    if negated {
        self::negated(term)
    } else {
        Node::Term(term)
    }
}

/// `==` / `!=` only, answering whether the term is negated.
fn equality_negation(op: Op, field: &'static str, at: usize) -> Result<bool, FilterError> {
    match op {
        Op::Eq => Ok(false),
        Op::Ne => Ok(true),
        other => Err(FilterError {
            at,
            kind: FilterErrorKind::OperatorNotAdmitted {
                field,
                op: other.as_str(),
            },
        }),
    }
}

/// The operator a term was written with: one of the six comparisons, or the
/// word `contains`, which only the `value` field admits.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Cmp {
    Plain(Op),
    Contains,
    /// A pattern searched for (`filter-regex`).
    Matches,
    /// One of a list: `f in {a, b}`.
    In,
    /// None of a list: `f not in {a, b}`.
    NotIn,
}

impl Cmp {
    /// The operator as written, for a refusal to name.
    const fn word(self) -> &'static str {
        match self {
            Self::Plain(op) => op.as_str(),
            Self::Contains => "contains",
            Self::Matches => "matches",
            Self::In => "in",
            Self::NotIn => "not in",
        }
    }
}

/// The value of a term as the lexer produced it, before a field decides how to
/// read it. An unquoted run is text; a quoted one is the bytes its escapes
/// decode to, which are not always text.
enum Literal {
    Word(String),
    Quoted(Vec<u8>),
}

impl Literal {
    /// The literal as TEXT, for every field but `value`. A quoted run that is
    /// not UTF-8 is a value `field` does not admit, refused at the value.
    fn text(&self, field: &'static str, at: usize) -> Result<String, FilterError> {
        match self {
            Self::Word(w) => Ok(w.clone()),
            Self::Quoted(bytes) => String::from_utf8(bytes.clone()).map_err(|_| FilterError {
                at,
                kind: FilterErrorKind::UnknownValue {
                    field,
                    value: String::from_utf8_lossy(bytes).into_owned(),
                },
            }),
        }
    }

    /// The literal as the BYTES a `value` term compares: a quoted run as it was
    /// decoded, or an unquoted `0x` followed by whole bytes of hex. Any other
    /// unquoted run is refused rather than read as text, because text is
    /// quoted and a payload term that guessed at `abc` would guess differently
    /// from the reader.
    fn value_bytes(&self, at: usize) -> Result<Vec<u8>, FilterError> {
        match self {
            Self::Quoted(bytes) => Ok(bytes.clone()),
            Self::Word(word) => hex_bytes(word).ok_or_else(|| FilterError {
                at,
                kind: FilterErrorKind::UnknownValue {
                    field: "value",
                    value: word.clone(),
                },
            }),
        }
    }
}

/// `0x` and an even, non-zero number of hex digits, as the bytes they spell.
fn hex_bytes(word: &str) -> Option<Vec<u8>> {
    let digits = word
        .strip_prefix("0x")
        .or_else(|| word.strip_prefix("0X"))?;
    if digits.is_empty() || digits.len() % 2 != 0 || !digits.bytes().all(|b| b.is_ascii_hexdigit())
    {
        return None;
    }
    digits
        .as_bytes()
        .chunks(2)
        .map(|pair| {
            let high = (pair[0] as char).to_digit(16)?;
            let low = (pair[1] as char).to_digit(16)?;
            Some((high * 16 + low) as u8)
        })
        .collect()
}

fn integer(value: &str, at: usize) -> Result<u64, FilterError> {
    value.parse::<u64>().map_err(|_| FilterError {
        at,
        kind: FilterErrorKind::NotAnInteger(value.to_string()),
    })
}

/// Accept a keyexpr pattern for `keyexpr_matches`, refusing what this build's
/// matcher cannot answer.
fn compile_pattern(pattern: String, at: usize) -> Result<String, FilterError> {
    // The refusal, and it is deliberately at PARSE time rather than at match
    // time: a reader who typed a wildcard learns immediately that this build
    // cannot answer, instead of reading an empty table and concluding the
    // traffic was not there.
    #[cfg(not(feature = "filter-wildcards"))]
    if pattern.contains('*') {
        return Err(FilterError {
            at,
            kind: FilterErrorKind::WildcardUnsupported,
        });
    }
    let _ = at;
    Ok(pattern)
}

fn describe_token(kind: &TokenKind) -> String {
    match kind {
        TokenKind::Word(w) => w.clone(),
        TokenKind::Quoted(bytes) => String::from_utf8_lossy(bytes).into_owned(),
        TokenKind::Op(op) => op.as_str().to_string(),
        TokenKind::Not => "not".to_string(),
        TokenKind::And => "and".to_string(),
        TokenKind::Or => "or".to_string(),
        TokenKind::Open => "(".to_string(),
        TokenKind::Close => ")".to_string(),
        TokenKind::OpenBrace => "{".to_string(),
        TokenKind::CloseBrace => "}".to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn view<'a>(
        direction: Direction,
        keyexpr: Option<&'a str>,
        kind: RecordKind,
        payload_bytes: u64,
        observed_at_ms: Option<u64>,
    ) -> RecordView<'a> {
        RecordView {
            direction,
            keyexpr,
            kind: Record::Is(kind),
            payload_bytes: Some(payload_bytes),
            // The default carries no readable payload, on the rule the `zid`
            // line below states: a test that means to drive the content axis
            // writes `RecordView { value: Content::Whole(..), ..put(..) }`.
            value: Content::Unavailable,
            observed_at_ns: observed_at_ms.map(|ms| ms * clock::NANOS_PER_MILLI),
            // R2757 (open debt 790) — `None`, on the same rule the line below
            // states for the capture origin: a helper's default should put a
            // new axis in its UNDECIDABLE state, so a pre-existing test that
            // says nothing about nodes keeps saying nothing. A test that means
            // to drive this axis writes `RecordView { zid: Some(..), ..view(..) }`
            // and is visibly the one that cares.
            zid: None,
            // The other end, on the same rule.
            receiver_zid: None,
            // The default is a plane that was never told the capture origin,
            // so every pre-existing test below drives the undecidable arm.
            elapsed_ms: None,
            unit_offset: Some(0),
            source_delay_ms: None,
            // The default is the NON-correlating plane, so every pre-existing
            // test below drives the view the throughput plane builds.
            outcome: None,
            // Undecided, on the `zid` line's rule: a test that drives the
            // end-to-end axis writes `RecordView { e2e: Some(..), ..view(..) }`.
            e2e: None,
            // No tree, on the `zid` line's rule: a path term over the default
            // view is undecidable, and a test that drives the tree axis says so.
            tree: None,
            // No row facts, on the same rule.
            row: None,
        }
    }

    fn put(keyexpr: Option<&str>) -> RecordView<'_> {
        view(Direction::A, keyexpr, RecordKind::Put, 10, Some(100))
    }

    /// The empty selector is the identity, and it decides everything —
    /// including the records every other filter would have to call
    /// undecidable.
    #[test]
    fn an_empty_selector_selects_everything_and_decides_it() {
        for source in ["", "   ", "\t\n"] {
            let f = Filter::parse(source).expect("empty parses");
            assert!(f.is_any(), "{source:?}");
            assert_eq!(f.matches(&put(Some("demo/a"))), Truth::Yes);
            // No keyexpr, no clock: still decided, because nothing is asked.
            assert_eq!(f.matches(&put(None)), Truth::Yes);
        }
        assert!(Filter::any().is_any());
    }

    /// THE RULE. A record whose keyexpr the capture never bound is UNKNOWN, not
    /// `No` — and the difference is visible in the accounting rather than only
    /// in the enum.
    #[test]
    fn a_record_whose_keyexpr_never_resolved_is_undecided_rather_than_rejected() {
        let f = Filter::parse("key == demo/a").expect("parses");
        assert_eq!(f.matches(&put(Some("demo/a"))), Truth::Yes);
        assert_eq!(f.matches(&put(Some("other/b"))), Truth::No);
        assert_eq!(f.matches(&put(None)), Truth::Unknown);

        let mut sel = Selection::default();
        sel.record(f.matches(&put(Some("demo/a"))));
        sel.record(f.matches(&put(Some("other/b"))));
        sel.record(f.matches(&put(None)));
        assert_eq!(sel.matched, 1);
        assert_eq!(sel.rejected, 1);
        assert_eq!(sel.undecided, 1);
        assert_eq!(sel.seen(), 3);
        assert!(!sel.is_decisive());
    }

    /// R2757 (open debt 790) — THE SAME RULE ON THE NODE AXIS, and it is the
    /// arm the integration witness in `crate::agg` cannot reach.
    ///
    /// That witness grades SELECTION over a real capture, so it sees the `Yes`
    /// and the absence of a match. It cannot tell `No` from `Unknown`, because
    /// both leave a record out of the count — which is exactly the confusion
    /// this arm exists to prevent, so it has to be graded here where the three
    /// answers are three values rather than one number.
    #[test]
    fn a_record_whose_node_never_named_itself_is_undecided_rather_than_rejected() {
        let f = Filter::parse("zid == a1a1a1a1").expect("parses");
        let with = |zid: Option<&'static [u8]>| RecordView {
            zid,
            ..put(Some("demo/a"))
        };

        assert_eq!(f.matches(&with(Some(&[0xA1; 4]))), Truth::Yes);
        assert_eq!(f.matches(&with(Some(&[0xB2; 4]))), Truth::No);
        // The record HAS a sender. This capture never saw it name itself.
        assert_eq!(f.matches(&with(None)), Truth::Unknown);

        let mut sel = Selection::default();
        sel.record(f.matches(&with(Some(&[0xA1; 4]))));
        sel.record(f.matches(&with(Some(&[0xB2; 4]))));
        sel.record(f.matches(&with(None)));
        assert_eq!(sel.matched, 1);
        assert_eq!(sel.rejected, 1);
        assert_eq!(sel.undecided, 1, "an unnamed node is not a rejected one");
        assert!(!sel.is_decisive());
    }

    /// R2757 — NEGATING AN UNKNOWN IS STILL UNKNOWN, which is the arm a
    /// negation applied OUTSIDE the term would get wrong.
    ///
    /// `not zid == x` asks "was this somebody else". A record whose sender this
    /// capture never saw cannot be shown to be somebody else any more than it
    /// can be shown to be `x`, so the honest answer is the same one. Had the
    /// negation wrapped the term's verdict instead of riding inside it, this
    /// record would have answered `Yes` — reporting every unidentified record
    /// as positively not the node asked about.
    #[test]
    fn negating_the_node_term_does_not_turn_an_unknown_into_an_answer() {
        let f = Filter::parse("not zid == a1a1a1a1").expect("parses");
        let with = |zid: Option<&'static [u8]>| RecordView {
            zid,
            ..put(Some("demo/a"))
        };

        assert_eq!(f.matches(&with(Some(&[0xB2; 4]))), Truth::Yes);
        assert_eq!(f.matches(&with(Some(&[0xA1; 4]))), Truth::No);
        assert_eq!(
            f.matches(&with(None)),
            Truth::Unknown,
            "an unnamed sender is not evidence of being a different sender"
        );
    }

    /// R2757 — THE WRITTEN FORM IS BYTES, so the two spellings of one zid are
    /// ONE term rather than two that never match each other.
    ///
    /// A selector holding the hex as a STRING would compare `a1a1a1a1` against
    /// a record's bytes by first rendering them, and every such rendering picks
    /// a case. Whichever it picked, the other spelling would silently select
    /// nothing — which reads as a measurement about the capture rather than
    /// about the notation.
    #[test]
    fn a_node_is_the_same_node_in_either_case_of_hex() {
        let lower = Filter::parse("zid == a1a1a1a1").expect("parses");
        let upper = Filter::parse("zid == A1A1A1A1").expect("parses");
        let record = RecordView {
            zid: Some(&[0xA1; 4]),
            ..put(Some("demo/a"))
        };
        assert_eq!(lower.matches(&record), Truth::Yes);
        assert_eq!(upper.matches(&record), Truth::Yes);
    }

    /// R2757 — WHAT THE NOTATION REFUSES, each for its own reason.
    ///
    /// Separate cases rather than one "malformed" assertion, because they are
    /// different mistakes: a `0x` or a colon form has brought a convention from
    /// another tool, a non-hex digit is a typo, and each refusal is BY NAME so
    /// the message says which term was wrong rather than only that something
    /// was.
    ///
    /// The list is zenoh's refusals now. An ODD digit count LEFT it
    /// (it is how zenoh prints a zid whose top nibble is zero, so `a1a1a1a` is a
    /// zid), and three spellings ARRIVED: a leading `0` (`01020304`, the old
    /// per-byte spelling of `1 2 3 4`, which zenohd refuses in an `id` and which
    /// would otherwise have quietly meant a DIFFERENT node), a leading `+` (an
    /// upstream quirk of the config loader that a selector should not take), and
    /// a value past 32 digits, which is more than the 16 bytes a zid can be.
    ///
    /// ⚠ EMPTY IS NOT IN THIS LIST, and finding out why corrected this term's
    /// own documentation. `zid ==` with nothing after it never reaches
    /// `parse_zid`: the TOKENIZER refuses it first, as `UnexpectedEnd`. That is
    /// a correct refusal from the right layer, so it is asserted below as the
    /// different thing it is rather than folded in here — and `parse_zid`'s
    /// empty guard is documented as unreachable-from-the-grammar instead of
    /// being presented as the arm that catches this.
    #[test]
    fn the_node_notation_refuses_what_it_cannot_read() {
        let too_long = alloc::format!("1{}", "0".repeat(32));
        for bad in [
            "0xa1a1a1a1",
            "a1a1a1ag",
            "a1:a1:a1:a1",
            "01020304",
            "0",
            "+1",
            too_long.as_str(),
        ] {
            let parsed = Filter::parse(&alloc::format!("zid == {bad}"));
            assert!(parsed.is_err(), "this notation must not parse: {bad:?}");
            let err = parsed.unwrap_err();
            assert!(
                matches!(err.kind, FilterErrorKind::UnknownValue { field: "zid", .. }),
                "and it must be refused BY NAME so a reader knows which term \
                 it was: {bad:?} gave {err:?}"
            );
        }
        // What LEFT the list: an odd digit count is an ordinary zid.
        assert!(
            Filter::parse("zid == a1a1a1a").is_ok(),
            "an odd number of digits is how zenoh prints a zid with a zero top nibble"
        );
    }

    /// THE SELECTOR TAKES THE SPELLING ZENOH PRINTS, not the wire
    /// order, judged on a zid that is NOT a palindrome.
    ///
    /// The record's zid is the wire bytes `01 02 03 04`. Zenoh prints that as
    /// `4030201` (the little-endian id read as a `u128`), and that is what the
    /// census, the field document and a zenohd log now all say, so it is what
    /// selects the node. The per-byte spelling `01020304` is REFUSED (leading
    /// zero), and its digits reversed byte by byte, `1020304`, is a well-formed
    /// zid that names a DIFFERENT node — which is the whole reason a spelling
    /// change is announced by revision rather than slipped in: the old text does
    /// not stop working, it starts meaning someone else.
    ///
    /// A palindromic fixture (`a1a1a1a1`, `0a0a0a0a`) reads the same both ways
    /// and cannot tell any of this apart; every other zid test in this file uses
    /// one, which is how the disagreement went unseen.
    #[test]
    fn the_selector_takes_zenohs_spelling_and_the_wire_order_names_another_node() {
        let record = RecordView {
            zid: Some(&[0x01, 0x02, 0x03, 0x04]),
            ..put(Some("demo/a"))
        };
        let zenoh = Filter::parse("zid == 4030201").expect("parses");
        assert_eq!(
            zenoh.matches(&record),
            Truth::Yes,
            "zenoh's spelling selects it"
        );

        let err =
            Filter::parse("zid == 01020304").expect_err("the per-byte spelling has a leading 0");
        assert!(
            matches!(err.kind, FilterErrorKind::UnknownValue { field: "zid", .. }),
            "{err:?}"
        );

        let other = Filter::parse("zid == 1020304").expect("a well-formed zid");
        assert_eq!(
            other.matches(&record),
            Truth::No,
            "the old text's digits, in zenoh's order, are a different node"
        );
    }

    /// A wire zid a peer PADDED with trailing zero bytes is the node
    /// its printed text names.
    ///
    /// `zid_to_zenoh_hex` zero-pads to 16 bytes, so `01 02 03 04` and
    /// `01 02 03 04 00 00` print as the same `4030201` and are one node to
    /// zenoh. The selector compares in canonical form so the record with the
    /// padding is selected by that text instead of by a second selector that
    /// reads alike. The unpadded record is judged in the same test, so a
    /// comparison that only ever trimmed the wrong side cannot pass.
    #[test]
    fn a_zid_padded_with_trailing_zero_bytes_is_the_node_its_text_names() {
        let f = Filter::parse("zid == 4030201").expect("parses");
        let padded = RecordView {
            zid: Some(&[0x01, 0x02, 0x03, 0x04, 0x00, 0x00]),
            ..put(Some("demo/a"))
        };
        let plain = RecordView {
            zid: Some(&[0x01, 0x02, 0x03, 0x04]),
            ..put(Some("demo/a"))
        };
        assert_eq!(f.matches(&padded), Truth::Yes);
        assert_eq!(f.matches(&plain), Truth::Yes);
    }

    /// R2757 — and the empty value is refused ONE LAYER UP, which is where it
    /// belongs: a term with no value at all is a grammar error, not a bad zid.
    #[test]
    fn a_node_term_with_no_value_is_a_grammar_error_and_not_a_bad_node() {
        let err = Filter::parse("zid ==").expect_err("an empty value must not parse");
        assert!(
            matches!(err.kind, FilterErrorKind::UnexpectedEnd),
            "the tokenizer refuses it before the zid notation is consulted: {err:?}"
        );
    }

    /// A capture with no clock cannot answer a `time` question, and says so.
    /// The consumer of R311y615's decision to keep the clock an `Option`.
    #[test]
    fn a_clockless_capture_cannot_decide_a_time_term() {
        let f = Filter::parse("time >= 500").expect("parses");
        assert_eq!(
            f.matches(&view(
                Direction::A,
                Some("k"),
                RecordKind::Put,
                0,
                Some(500)
            )),
            Truth::Yes
        );
        assert_eq!(
            f.matches(&view(
                Direction::A,
                Some("k"),
                RecordKind::Put,
                0,
                Some(499)
            )),
            Truth::No
        );
        assert_eq!(
            f.matches(&view(Direction::A, Some("k"), RecordKind::Put, 0, None)),
            Truth::Unknown
        );
    }

    /// Kleene, exhaustively, in the shape that makes it more than
    /// "unknown infects everything": a decided `No` beside an unknown is `No`,
    /// and a decided `Yes` beside an unknown in a disjunction is `Yes`.
    ///
    /// Written as a table over the THREE inputs each connective can see, so a
    /// future short-circuit that reorders the walk cannot change an answer
    /// without a red here.
    #[test]
    fn the_three_valued_connectives_follow_kleene_rather_than_infecting() {
        // `key == demo/a` is unknown on an unresolved record; `bytes` is always
        // decided. The pair gives every combination without a mock evaluator.
        let unresolved = put(None);
        let resolved_match = put(Some("demo/a"));

        // unknown AND no => No: the decided half settles it.
        let f = Filter::parse("key == demo/a and bytes > 1000").expect("parses");
        assert_eq!(f.matches(&unresolved), Truth::No);
        // unknown AND yes => Unknown: the missing half could still say no.
        let f = Filter::parse("key == demo/a and bytes > 1").expect("parses");
        assert_eq!(f.matches(&unresolved), Truth::Unknown);
        // unknown OR yes => Yes.
        let f = Filter::parse("key == demo/a or bytes > 1").expect("parses");
        assert_eq!(f.matches(&unresolved), Truth::Yes);
        // unknown OR no => Unknown.
        let f = Filter::parse("key == demo/a or bytes > 1000").expect("parses");
        assert_eq!(f.matches(&unresolved), Truth::Unknown);
        // NOT unknown => Unknown. A negation cannot manufacture a decision.
        let f = Filter::parse("not key == demo/a").expect("parses");
        assert_eq!(f.matches(&unresolved), Truth::Unknown);
        assert_eq!(f.matches(&resolved_match), Truth::No);
        // And the decided cases stay ordinary two-valued logic.
        let f = Filter::parse("bytes > 1 and bytes < 100").expect("parses");
        assert_eq!(f.matches(&resolved_match), Truth::Yes);
        let f = Filter::parse("bytes > 1 and bytes < 5").expect("parses");
        assert_eq!(f.matches(&resolved_match), Truth::No);
    }

    /// `and` binds tighter than `or`, and parentheses override it. Without this
    /// `a or b and c` is ambiguous and two readers get two different answers.
    #[test]
    fn conjunction_binds_tighter_than_disjunction_and_groups_override_it() {
        let a = view(Direction::A, Some("x"), RecordKind::Put, 5, Some(1));
        // `dir == b and bytes > 100` is false; the `or` arm decides.
        let f = Filter::parse("kind == put or dir == b and bytes > 100").expect("parses");
        assert_eq!(f.matches(&a), Truth::Yes);
        // Grouped the other way the whole thing is false.
        let f = Filter::parse("(kind == put or dir == b) and bytes > 100").expect("parses");
        assert_eq!(f.matches(&a), Truth::No);
        // `&&` / `||` / `!` are the same operators spelled differently.
        let f = Filter::parse("kind == put && !(dir == b)").expect("parses");
        assert_eq!(f.matches(&a), Truth::Yes);
    }

    /// Every field's vocabulary, driven rather than described.
    #[test]
    fn each_field_reads_the_axis_it_names() {
        let r = view(
            Direction::B,
            Some("demo/temp"),
            RecordKind::Query,
            42,
            Some(7),
        );
        for (source, expected) in [
            ("dir == b", Truth::Yes),
            ("dir == a", Truth::No),
            ("dir != a", Truth::Yes),
            ("kind == query", Truth::Yes),
            ("kind == put", Truth::No),
            ("kind != put", Truth::Yes),
            ("bytes == 42", Truth::Yes),
            ("bytes != 42", Truth::No),
            ("bytes <= 42", Truth::Yes),
            ("bytes < 42", Truth::No),
            ("bytes >= 42", Truth::Yes),
            ("bytes > 42", Truth::No),
            ("time == 7", Truth::Yes),
            ("key == demo/temp", Truth::Yes),
            ("key != demo/temp", Truth::No),
            ("key == demo/other", Truth::No),
        ] {
            assert_eq!(
                Filter::parse(source).expect(source).matches(&r),
                expected,
                "{source}"
            );
        }
    }

    /// R311y638 (§1.1r) — the capture-relative clock, and the point that it is
    /// a DIFFERENT question from `time` rather than a nicer spelling of it.
    #[test]
    fn the_elapsed_axis_reads_the_capture_relative_clock() {
        let mut r = view(
            Direction::A,
            Some("demo/a"),
            RecordKind::Put,
            10,
            Some(1_700_000_005_000),
        );
        r.elapsed_ms = Some(5_000);
        for (source, expected) in [
            ("elapsed == 5000", Truth::Yes),
            ("elapsed != 5000", Truth::No),
            ("elapsed < 5000", Truth::No),
            ("elapsed <= 5000", Truth::Yes),
            ("elapsed > 4999", Truth::Yes),
            ("elapsed >= 5001", Truth::No),
            // Both axes over one record, which is the whole reason there are
            // two: an absolute window AND an offset into the file.
            ("time > 1700000000000 and elapsed < 6000", Truth::Yes),
            ("time > 1700000000000 and elapsed < 4000", Truth::No),
        ] {
            assert_eq!(
                Filter::parse(source).expect(source).matches(&r),
                expected,
                "{source}"
            );
        }

        // A plane that was never told where the capture began cannot answer,
        // and says so. The CONTROL is that `time` over the same record still
        // decides — the unknown is scoped to the axis that needs the origin.
        let no_origin = view(
            Direction::A,
            Some("demo/a"),
            RecordKind::Put,
            10,
            Some(1_700_000_005_000),
        );
        assert_eq!(
            Filter::parse("elapsed < 5000")
                .expect("parses")
                .matches(&no_origin),
            Truth::Unknown
        );
        assert_eq!(
            Filter::parse("time > 1700000000000")
                .expect("parses")
                .matches(&no_origin),
            Truth::Yes
        );
    }

    /// `time` READS A DATE AND A CLOCK TIME AS A PERSON WRITES THEM, and a
    /// clock time alone on the day the capture began: here 2023-11-14, whose
    /// first instant is 22:13:20 UTC, the record's instant less its elapsed time.
    #[test]
    fn time_reads_a_date_and_a_clock_time_on_the_captures_day() {
        let mut r = view(
            Direction::A,
            Some("demo/a"),
            RecordKind::Put,
            10,
            Some(1_700_000_005_000),
        );
        r.elapsed_ms = Some(5_000);
        for (source, expected) in [
            ("time > 22:13", Truth::Yes),
            ("time > 22:13:25", Truth::No),
            ("time >= 22:13:25", Truth::Yes),
            ("time == 22:13:25", Truth::Yes),
            ("time == 22:13:25.001", Truth::No),
            ("time < 22:13:25.001", Truth::Yes),
            ("time < 22:14Z", Truth::Yes),
            // At +09:00 the capture began at 07:13:20 on the 15th.
            ("time > 07:13+09:00", Truth::Yes),
            ("time > 07:14+09:00", Truth::No),
            ("time > 2023-11-14T22:13:00Z", Truth::Yes),
            ("time > 2023-11-15T07:13:25+09:00", Truth::No),
            ("time >= 2023-11-15T07:13:25+09:00", Truth::Yes),
            ("time >= \"2023-11-14 22:13:25\"", Truth::Yes),
            ("time < 2023-11-15", Truth::Yes),
            ("time == 1700000005000", Truth::Yes),
            ("time in {22:13:25, 23:00}", Truth::Yes),
        ] {
            assert_eq!(
                Filter::parse(source).expect(source).matches(&r),
                expected,
                "{source}"
            );
        }

        // A clock time needs the day, and a plane never told where the capture
        // began has none: undecided, where a date over the same record decides.
        let no_origin = view(
            Direction::A,
            Some("demo/a"),
            RecordKind::Put,
            10,
            Some(1_700_000_005_000),
        );
        for source in ["time > 22:13", "time != 22:13:25", "not time > 22:13"] {
            assert_eq!(
                Filter::parse(source).expect(source).matches(&no_origin),
                Truth::Unknown,
                "{source}"
            );
        }
        assert_eq!(
            Filter::parse("time > 2023-11-14")
                .expect("parses")
                .matches(&no_origin),
            Truth::Yes
        );
    }

    /// A `time` value that opens with a digit and is no integer, no date and no
    /// clock time is refused at the value as one `time` does not admit; a word
    /// is refused as a number, as it always was.
    #[test]
    fn a_time_that_is_no_date_and_no_clock_time_is_refused() {
        for value in [
            "25:00",
            "12:04:00.0000000001",
            "2023-02-29",
            "1969-12-31",
            "12:04+24:00",
        ] {
            let source = alloc::format!("time > {value}");
            let err = Filter::parse(&source).expect_err(&source);
            assert_eq!(
                err.kind,
                FilterErrorKind::UnknownValue {
                    field: "time",
                    value: value.to_string()
                },
                "{source}"
            );
            assert_eq!(err.at, 7, "{source}: at the value");
        }
        let err = Filter::parse("time > noon").expect_err("a word");
        assert!(matches!(err.kind, FilterErrorKind::NotAnInteger(_)));
    }

    /// THE FOUR INTERVALS TAKE A NUMBER AND A UNIT, read exactly: the value
    /// must come to a whole number of milliseconds.
    #[test]
    fn an_interval_takes_a_unit_and_comes_to_whole_milliseconds() {
        let mut r = view(
            Direction::A,
            Some("demo/a"),
            RecordKind::Put,
            10,
            Some(1_700_000_005_000),
        );
        r.elapsed_ms = Some(5_000);
        for (source, expected) in [
            ("elapsed == 5s", Truth::Yes),
            ("elapsed == 5000000us", Truth::Yes),
            ("elapsed < 5.001s", Truth::Yes),
            ("elapsed > 4999ms", Truth::Yes),
            ("elapsed >= 1min", Truth::No),
            ("elapsed in {5s, 6s}", Truth::Yes),
        ] {
            assert_eq!(
                Filter::parse(source).expect(source).matches(&r),
                expected,
                "{source}"
            );
        }
        for source in ["delay > 250ms", "first_reply < 1.5s", "completion >= 1h"] {
            assert!(Filter::parse(source).is_ok(), "{source}");
        }
        for (source, field, value) in [
            ("elapsed > 1.0005s", "elapsed", "1.0005s"),
            ("delay > 0.5ms", "delay", "0.5ms"),
            ("first_reply > 5m", "first_reply", "5m"),
            ("completion > 2days", "completion", "2days"),
        ] {
            assert_eq!(
                Filter::parse(source).expect_err(source).kind,
                FilterErrorKind::UnknownValue {
                    field,
                    value: value.to_string()
                },
                "{source}"
            );
        }
        // `bytes` counts bytes and takes no unit.
        assert!(matches!(
            Filter::parse("bytes > 5s").expect_err("a count").kind,
            FilterErrorKind::NotAnInteger(_)
        ));
    }

    /// `zids` IS EITHER END, `session` THE PAIR EITHER WAY, and an end this
    /// capture never heard name itself leaves undecided what the other end does
    /// not settle, `!=` and `not` included, as for `zid`.
    #[test]
    fn zids_reads_either_end_and_session_the_pair() {
        const A: &[u8] = &[0xA1; 4];
        const B: &[u8] = &[0xB2; 4];
        let judge = |source: &str, zid: Option<&'static [u8]>, to: Option<&'static [u8]>| {
            let record = RecordView {
                zid,
                receiver_zid: to,
                ..put(Some("demo/a"))
            };
            Filter::parse(source).expect(source).matches(&record)
        };
        for (source, expected) in [
            ("zids == a1a1a1a1", Truth::Yes),
            ("zids == b2b2b2b2", Truth::Yes),
            ("zids == c3c3c3c3", Truth::No),
            ("zids != c3c3c3c3", Truth::Yes),
            ("zids in {c3c3c3c3, b2b2b2b2}", Truth::Yes),
            ("session == a1a1a1a1/b2b2b2b2", Truth::Yes),
            ("session == b2b2b2b2/a1a1a1a1", Truth::Yes),
            ("session == a1a1a1a1/c3c3c3c3", Truth::No),
            ("session != a1a1a1a1/c3c3c3c3", Truth::Yes),
        ] {
            assert_eq!(judge(source, Some(A), Some(B)), expected, "{source}");
        }
        // The receiver unknown: the sender settles what it can.
        for (source, expected) in [
            ("zids == a1a1a1a1", Truth::Yes),
            ("zids == b2b2b2b2", Truth::Unknown),
            ("zids != b2b2b2b2", Truth::Unknown),
            ("not zids == b2b2b2b2", Truth::Unknown),
            ("session == a1a1a1a1/b2b2b2b2", Truth::Unknown),
            ("session == b2b2b2b2/c3c3c3c3", Truth::No),
        ] {
            assert_eq!(judge(source, Some(A), None), expected, "{source}");
        }
        // Neither end known, and a node at both ends, which is no session.
        assert_eq!(judge("zids == a1a1a1a1", None, None), Truth::Unknown);
        assert_eq!(
            judge("session == a1a1a1a1/b2b2b2b2", None, None),
            Truth::Unknown
        );
        assert_eq!(
            judge("session == a1a1a1a1/b2b2b2b2", Some(A), Some(A)),
            Truth::No
        );
    }

    /// A `session` value is two zids of two nodes joined by a slash, each half
    /// refused at its own digits; both fields take equality alone.
    #[test]
    fn a_session_is_two_zids_of_two_nodes() {
        for (source, at) in [
            ("session == a1a1a1a1", 11),
            ("session == a1a1a1a1/a1a1a1a1", 11),
            ("session == a1a1a1a1/xyz", 20),
            ("session == 0a1b/a1a1a1a1", 11),
        ] {
            let err = Filter::parse(source).expect_err(source);
            assert!(
                matches!(
                    err.kind,
                    FilterErrorKind::UnknownValue {
                        field: "session",
                        ..
                    }
                ),
                "{source}: {err}"
            );
            assert_eq!(err.at, at, "{source}");
        }
        let err = Filter::parse("zids < a1a1a1a1").expect_err("ordered");
        assert_eq!(
            err.kind,
            FilterErrorKind::OperatorNotAdmitted {
                field: "zids",
                op: "<"
            }
        );
        let err = Filter::parse("session > a/b").expect_err("ordered");
        assert_eq!(
            err.kind,
            FilterErrorKind::OperatorNotAdmitted {
                field: "session",
                op: ">"
            }
        );
    }

    /// THE ZONE BINDER writes the caller's offset after each `time` literal
    /// that carries none, leaves every other byte, and refuses an offset no
    /// zone has.
    #[test]
    fn the_zone_binder_writes_an_offset_onto_each_unzoned_time() {
        let bound = |selector: &str, minutes: i32| {
            let doc = bind_json_in_zone(selector, None, minutes).expect("an offset a zone has");
            let start = doc.find("\"selector\":\"").expect("a bound selector") + 12;
            doc[start..doc.len() - 2].to_string()
        };
        assert_eq!(bound("time > 12:04", 540), "time > 12:04+09:00");
        assert_eq!(bound("time > 12:04Z", 540), "time > 12:04Z");
        assert_eq!(
            bound("time > 5 and elapsed < 1s", 540),
            "time > 5 and elapsed < 1s"
        );
        assert_eq!(
            bound("time >= 2026-11-23", -330),
            "time >= 2026-11-23-05:30"
        );
        assert_eq!(
            bound("not time in {12:00,13:00}", 0),
            "not time in {12:00+00:00,13:00+00:00}"
        );
        // What the binder writes is a selector, and reads the instant the
        // offset names.
        let zoned = Filter::parse(&bound("time > 12:04", 540)).expect("parses");
        let written = Filter::parse("time > 12:04+09:00").expect("parses");
        assert_eq!(zoned, written);
        assert_eq!(bind_json_in_zone("time > 12:04", None, 1440), None);
        assert_eq!(bind_json_in_zone("time > 12:04", None, -1440), None);
        // A literal that carries an offset is the text the binder always wrote.
        assert_eq!(
            Some(bind_json("time > 12:04Z", None)),
            bind_json_in_zone("time > 12:04Z", None, 540)
        );
    }

    /// Central European time: an hour ahead in winter, two in summer, forward at
    /// 01:00 UTC on the last Sunday of March and back on the last of October.
    const CET: &str = "CET-1CEST,M3.5.0,M10.5.0/3";

    /// The selector a rule binder's verdict carries, as the JSON writes it.
    fn bound_in_tz(selector: &str, rule: &str) -> String {
        let doc = bind_json_in_tz(selector, None, rule);
        let start = doc.find("\"selector\":\"").expect("a bound selector") + 12;
        doc[start..doc.len() - 2].to_string()
    }

    /// THE RULE BINDER writes onto a date the offset its rule puts in force at
    /// that local time, on either side of both changes, and onto a clock time
    /// the rule itself, quoted, since its day is the capture's; a rule that
    /// never changes its clock writes its one offset.
    #[test]
    fn the_rule_binder_writes_the_offset_in_force_onto_each_date() {
        for (date, offset) in [
            ("2026-01-15T12:00", "+01:00"),
            ("2026-07-15T12:00", "+02:00"),
            ("2026-03-29T01:59", "+01:00"),
            ("2026-03-29T03:00", "+02:00"),
            ("2026-10-25T01:59", "+02:00"),
            ("2026-10-25T03:00", "+01:00"),
        ] {
            let typed = alloc::format!("time > {date}");
            assert_eq!(
                bound_in_tz(&typed, CET),
                alloc::format!("time > {date}{offset}"),
                "{date}"
            );
        }
        assert_eq!(
            bound_in_tz("time > \"2026-07-15 12:00\"", CET),
            "time > \\\"2026-07-15 12:00+02:00\\\""
        );
        assert_eq!(
            bound_in_tz("time > 12:04", CET),
            "time > \\\"12:04[CET-1CEST,M3.5.0,M10.5.0/3]\\\""
        );
        assert_eq!(
            bound_in_tz("time > '12:04'", CET),
            "time > '12:04[CET-1CEST,M3.5.0,M10.5.0/3]'"
        );
        assert_eq!(
            bound_in_tz("time in {12:00, 2026-07-15}", CET),
            "time in {\\\"12:00[CET-1CEST,M3.5.0,M10.5.0/3]\\\", 2026-07-15+02:00}"
        );
        assert_eq!(
            bound_in_tz("time > 12:04Z or time > 5", CET),
            "time > 12:04Z or time > 5"
        );
        assert_eq!(bound_in_tz("time > 12:04", "JST-9"), "time > 12:04+09:00");
        // What it writes is a selector the doors take, and a date it zoned
        // reads the instant the written offset names.
        const DATE_WITH_RULE: &str = "time > \"2026-07-15T12:00[CET-1CEST,M3.5.0,M10.5.0/3]\"";
        const CLOCK_WITH_RULE: &str = "time > \"12:04[CET-1CEST,M3.5.0,M10.5.0/3]\"";
        let parsed = |text: &str| Filter::parse(text).expect(text);
        assert_eq!(
            parsed(DATE_WITH_RULE),
            parsed("time > 2026-07-15T12:00+02:00")
        );
        assert!(Filter::parse(CLOCK_WITH_RULE).is_ok());
    }

    /// A date the rule's clock skips or shows twice names no single instant,
    /// and the rule binder refuses it at its span in the text TYPED, after a
    /// `node` term too; a rule that does not read is refused before the
    /// selector, and after the table.
    #[test]
    fn the_rule_binder_refuses_a_date_the_clock_skips_or_repeats() {
        fn refused_as(doc: &str, word: &str) -> bool {
            doc.contains(&alloc::format!("\"refusal\":\"{word}\""))
        }
        let skipped = bind_json_in_tz("kind == put and time > 2026-03-29T02:30", None, CET);
        assert!(refused_as(&skipped, "skipped_time"), "{skipped}");
        assert!(skipped.contains("\"start\":23,\"end\":39"), "{skipped}");
        let repeated = bind_json_in_tz("time < 2026-10-25T02:30", None, CET);
        assert!(refused_as(&repeated, "repeated_time"), "{repeated}");
        assert!(repeated.contains("\"start\":7,\"end\":23"), "{repeated}");
        let table = r#"{"cam":"ff0eedd0c0b0a0908070605040302011"}"#;
        let typed = "node == cam and time > 2026-03-29T02:30";
        let named = bind_json_in_tz(typed, Some(table), CET);
        assert!(named.contains("\"start\":23,\"end\":39"), "{named}");

        let zone = bind_json_in_tz("time > 12:04", None, "CET-1CEST");
        assert!(refused_as(&zone, "zone"), "{zone}");
        assert!(!zone.contains("\"start\""), "{zone}");
        let both = bind_json_in_tz("time > 12:04", Some("[]"), "CET-1CEST");
        assert!(refused_as(&both, "table"), "{both}");
    }

    /// Written by hand, a date with a rule the clock skips or repeats is
    /// refused at the value; a rule that does not read, and a time with an
    /// offset AND a rule, are refused too.
    #[test]
    fn a_date_with_a_rule_the_clock_skips_or_repeats_does_not_parse() {
        let kind = |selector: &str| Filter::parse(selector).expect_err(selector).kind;
        assert!(matches!(
            kind("time > \"2026-03-29T02:30[CET-1CEST,M3.5.0,M10.5.0/3]\""),
            FilterErrorKind::SkippedLocalTime { .. }
        ));
        assert!(matches!(
            kind("time > \"2026-10-25T02:30[CET-1CEST,M3.5.0,M10.5.0/3]\""),
            FilterErrorKind::RepeatedLocalTime { .. }
        ));
        assert!(matches!(
            kind("time > \"12:04[CET-1CEST]\""),
            FilterErrorKind::BadZone { .. }
        ));
        assert!(matches!(
            kind("time > \"12:04+01:00[CET-1]\""),
            FilterErrorKind::UnknownValue { field: "time", .. }
        ));
        let at = Filter::parse("time > \"2026-03-29T02:30[CET-1CEST,M3.5.0,M10.5.0/3]\"")
            .expect_err("skipped")
            .at;
        assert_eq!(at, 7);
    }

    /// A clock time with a rule is read on the capture's day at the offset in
    /// force there: the same `12:00` is 11:00 UTC on a January capture and
    /// 10:00 UTC on a July one. On the day the clock skips or repeats it, it is
    /// undecided.
    #[test]
    fn a_clock_time_with_a_rule_takes_the_offset_of_the_captures_day() {
        let at = |observed_ms: u64| {
            let mut r = view(
                Direction::A,
                Some("demo/a"),
                RecordKind::Put,
                10,
                Some(observed_ms),
            );
            r.elapsed_ms = Some(5_000);
            r
        };
        let judged = |selector: &str, observed_ms: u64| {
            let typed = alloc::format!("time {selector}");
            let bound = bound_in_tz(&typed, CET).replace("\\\"", "\"");
            Filter::parse(&bound)
                .expect(&bound)
                .matches(&at(observed_ms))
        };
        // 2026-01-15T11:00:05Z, five seconds into a capture: 12:00:05 there.
        let january = 1_768_474_805_000;
        assert_eq!(judged("> 12:00", january), Truth::Yes);
        assert_eq!(judged("> 12:01", january), Truth::No);
        // 2026-07-15T10:00:05Z: 12:00:05 there as well.
        let july = 1_784_109_605_000;
        assert_eq!(judged("> 12:00", july), Truth::Yes);
        assert_eq!(judged("> 12:01", july), Truth::No);
        // 2026-03-29T00:30:05Z: the day 02:30 is skipped there.
        let spring = 1_774_744_205_000;
        assert_eq!(judged("> 02:30", spring), Truth::Unknown);
        assert_eq!(judged("> 04:00", spring), Truth::No);
        // 2026-10-25T00:30:05Z: the day 02:30 is shown twice there.
        let autumn = 1_792_888_205_000;
        assert_eq!(judged("> 02:30", autumn), Truth::Unknown);
        assert_eq!(judged("< 03:30", autumn), Truth::Yes);
    }

    /// R311y636 (§1.1v) — the outcome axis, driven the same way: every field,
    /// every operator, over an exchange whose outcome is fully known.
    ///
    /// The view is an exchange that got two replies and one error, first
    /// answered 30ms after the request and closed 50ms after it.
    #[test]
    fn each_outcome_field_reads_the_axis_it_names() {
        let mut r = view(
            Direction::A,
            Some("demo/temp"),
            RecordKind::Query,
            0,
            Some(1_000),
        );
        r.outcome = Some(OutcomeView {
            replies: 2,
            errs: 1,
            first_reply_ms: Some(30),
            completion_ms: Some(50),
            closed: true,
        });
        for (source, expected) in [
            ("replies == 2", Truth::Yes),
            ("replies != 2", Truth::No),
            ("replies > 0", Truth::Yes),
            ("replies < 2", Truth::No),
            ("replies >= 2", Truth::Yes),
            ("replies <= 1", Truth::No),
            ("errs == 1", Truth::Yes),
            ("errs == 0", Truth::No),
            ("first_reply == 30", Truth::Yes),
            ("first_reply > 100", Truth::No),
            ("first_reply < 100", Truth::Yes),
            ("completion == 50", Truth::Yes),
            ("completion >= 50", Truth::Yes),
            ("completion > 50", Truth::No),
            ("closed == yes", Truth::Yes),
            ("closed == no", Truth::No),
            ("closed != no", Truth::Yes),
            // The point of ONE language: a request-time term and an
            // outcome-time term compose in a single predicate.
            ("key == demo/temp and completion > 40", Truth::Yes),
            ("key == demo/temp and completion > 60", Truth::No),
        ] {
            assert_eq!(
                Filter::parse(source).expect(source).matches(&r),
                expected,
                "{source}"
            );
        }
    }

    /// THE §1.1v QUESTION, in the two shapes the debt named: *the exchange
    /// nobody answered* and *the exchange that took too long*.
    ///
    /// Both are decidable, and the control legs are what make that a claim: the
    /// answered exchange is rejected by the first selector and the fast one by
    /// the second, so neither is a predicate that admits everything.
    #[test]
    fn an_unanswered_exchange_and_a_slow_one_are_both_expressible() {
        let exchange = |replies: u64, first: Option<u64>, completion: Option<u64>| {
            let mut r = view(Direction::A, Some("demo/q"), RecordKind::Query, 0, Some(1));
            r.outcome = Some(OutcomeView {
                replies,
                errs: 0,
                first_reply_ms: first,
                completion_ms: completion,
                closed: completion.is_some(),
            });
            r
        };
        let silent = exchange(0, None, Some(2_000));
        let answered = exchange(3, Some(12), Some(20));
        let slow = exchange(1, Some(450), Some(460));

        let unanswered = Filter::parse("replies == 0").expect("parses");
        assert_eq!(unanswered.matches(&silent), Truth::Yes);
        assert_eq!(unanswered.matches(&answered), Truth::No);

        let sluggish = Filter::parse("first_reply > 100").expect("parses");
        assert_eq!(sluggish.matches(&slow), Truth::Yes);
        assert_eq!(sluggish.matches(&answered), Truth::No);
        // An exchange nothing answered has NO first-reply interval, so this
        // question is undecidable over it rather than false. Answering `no`
        // would have filed the query that never came back among the fast ones.
        assert_eq!(sluggish.matches(&silent), Truth::Unknown);
        // And that is why the two selectors are different questions: the
        // reader who wants both writes the disjunction, and gets it.
        let either = Filter::parse("first_reply > 100 or replies == 0").expect("parses");
        assert_eq!(either.matches(&silent), Truth::Yes);
        assert_eq!(either.matches(&slow), Truth::Yes);
        assert_eq!(either.matches(&answered), Truth::No);
    }

    /// The rule that keeps the outcome axis honest on the planes that do not
    /// have one: UNDECIDABLE, never false.
    ///
    /// `put(..)` is the view [`crate::agg`] builds — `outcome: None` — so this
    /// is the throughput plane's answer to an exchange question, and the
    /// conjunction leg is the one that matters: `kind == put` is decidably
    /// `Yes` there and the pair still comes out unknown, so a reader cannot be
    /// handed a short table that looks whole.
    #[test]
    fn a_plane_that_does_not_correlate_exchanges_cannot_decide_an_outcome_term() {
        let r = put(Some("demo/a"));
        for source in [
            "replies == 0",
            "replies > 3",
            "errs == 0",
            "first_reply < 5",
            "completion > 1",
            "closed == yes",
            "closed == no",
            "kind == put and replies == 0",
        ] {
            assert_eq!(
                Filter::parse(source).expect(source).matches(&r),
                Truth::Unknown,
                "{source}"
            );
        }
        // Kleene, not infection: a decidable `No` still settles the
        // conjunction even though the other half is unanswerable.
        assert_eq!(
            Filter::parse("kind == query and replies == 0")
                .expect("parses")
                .matches(&r),
            Truth::No
        );
        // And negation leaves it unknown rather than flipping it to yes.
        assert_eq!(
            Filter::parse("not replies == 0")
                .expect("parses")
                .matches(&r),
            Truth::Unknown
        );
    }

    /// The outcome fields are refused the same way every other field is when
    /// they are misused — by name, at the offending byte.
    #[test]
    fn the_outcome_fields_refuse_what_they_do_not_admit() {
        let err = Filter::parse("closed >= yes").expect_err("closed is not ordered");
        assert_eq!(
            err.kind,
            FilterErrorKind::OperatorNotAdmitted {
                field: "closed",
                op: ">="
            }
        );
        let err = Filter::parse("closed == maybe").expect_err("two-valued on the wire");
        assert_eq!(
            err.kind,
            FilterErrorKind::UnknownValue {
                field: "closed",
                value: "maybe".to_string()
            }
        );
        let err = Filter::parse("replies > two").expect_err("not an integer");
        assert!(matches!(err.kind, FilterErrorKind::NotAnInteger(_)));
        let err = Filter::parse("elapsed == maybe").expect_err("not an integer");
        assert!(matches!(err.kind, FilterErrorKind::NotAnInteger(_)));
        let err = Filter::parse("latency > 100").expect_err("no such field");
        assert_eq!(
            err.kind,
            FilterErrorKind::UnknownField("latency".to_string())
        );
        // The unknown-field message names the fields NEAREST the word typed,
        // so a reader one letter off an outcome field is told its name. The
        // whole vocabulary is the field list document's.
        for (typed, meant) in [
            ("elapsd", "elapsed"),
            ("replys", "replies"),
            ("first_repl", "first_reply"),
            ("completon", "completion"),
            ("closd", "closed"),
        ] {
            let rendered = Filter::parse(&alloc::format!("{typed} > 1"))
                .expect_err(typed)
                .to_string();
            assert!(
                rendered.contains(meant),
                "{meant} missing from {rendered:?}"
            );
        }
    }

    /// A quoted value is never re-read as a keyword, so a keyexpr chunk called
    /// `or` is expressible. The one thing a bare-word lexer gets wrong.
    #[test]
    fn a_quoted_value_is_not_reread_as_a_keyword() {
        let f = Filter::parse("key == \"and\"").expect("parses");
        assert_eq!(f.matches(&put(Some("and"))), Truth::Yes);
        assert_eq!(f.matches(&put(Some("or"))), Truth::No);
        // Single quotes too, for the shell case.
        let f = Filter::parse("key == 'not'").expect("parses");
        assert_eq!(f.matches(&put(Some("not"))), Truth::Yes);
    }

    /// Malformed selectors are REFUSED with a position and a named reason —
    /// never accepted with a guessed meaning. Each row is a different failure
    /// path through the lexer and the parser.
    #[test]
    fn a_malformed_selector_is_refused_by_name_rather_than_guessed() {
        for (source, expected) in [
            (
                "frob == 1",
                FilterErrorKind::UnknownField("frob".to_string()),
            ),
            (
                "kind == frobnicate",
                FilterErrorKind::UnknownValue {
                    field: "kind",
                    value: "frobnicate".to_string(),
                },
            ),
            (
                "dir == c",
                FilterErrorKind::UnknownValue {
                    field: "dir",
                    value: "c".to_string(),
                },
            ),
            (
                "key >= demo",
                FilterErrorKind::OperatorNotAdmitted {
                    field: "key",
                    op: ">=",
                },
            ),
            (
                "bytes > many",
                FilterErrorKind::NotAnInteger("many".to_string()),
            ),
            ("bytes >", FilterErrorKind::UnexpectedEnd),
            ("bytes", FilterErrorKind::UnexpectedEnd),
            ("(bytes > 1", FilterErrorKind::UnclosedGroup),
            ("bytes > 1)", FilterErrorKind::TrailingInput),
            ("key == \"open", FilterErrorKind::UnterminatedQuote),
            ("bytes = 1", FilterErrorKind::UnexpectedChar('=')),
            ("bytes ~ 1", FilterErrorKind::UnexpectedChar('~')),
            ("bytes 1", FilterErrorKind::ExpectedOperator),
        ] {
            let err = Filter::parse(source).expect_err(source);
            assert_eq!(err.kind, expected, "{source}");
            assert!(err.at <= source.len(), "{source}: position out of range");
            // The rendering names the position, so a caller need not.
            let shown = alloc::format!("{err}");
            assert!(shown.starts_with("at byte "), "{shown}");
        }
    }

    /// An integer beyond `u64` is refused rather than wrapped — a filter that
    /// silently compared against a wrapped bound would be a wrong answer with
    /// no error attached.
    #[test]
    fn an_out_of_range_bound_is_refused_rather_than_wrapped() {
        let err = Filter::parse("bytes > 18446744073709551616").expect_err("overflows u64");
        assert!(matches!(err.kind, FilterErrorKind::NotAnInteger(_)));
    }

    /// The wildcard arm, in the build that HAS wildcards: `demo/**` speaks
    /// zenoh's dialect, matching the matcher the routers use rather than a
    /// second glob written here.
    #[cfg(feature = "filter-wildcards")]
    #[test]
    fn a_wildcard_pattern_matches_the_way_zenohs_own_matcher_does() {
        let f = Filter::parse("key == demo/**").expect("parses");
        assert_eq!(f.matches(&put(Some("demo/a"))), Truth::Yes);
        assert_eq!(f.matches(&put(Some("demo/a/b/c"))), Truth::Yes);
        assert_eq!(f.matches(&put(Some("demo"))), Truth::Yes);
        assert_eq!(f.matches(&put(Some("other/a"))), Truth::No);

        let f = Filter::parse("key == sensors/*/temp").expect("parses");
        assert_eq!(f.matches(&put(Some("sensors/1/temp"))), Truth::Yes);
        // A single `*` is exactly one chunk, as zenoh defines it.
        assert_eq!(f.matches(&put(Some("sensors/1/2/temp"))), Truth::No);
        // Unresolved is STILL unknown under a wildcard: a pattern that would
        // match everything does not get to decide a keyexpr nobody knows.
        assert_eq!(f.matches(&put(None)), Truth::Unknown);
    }

    /// The negative arm, and it is the whole justification for the feature: in
    /// a build whose matcher degrades `**` to a literal chunk, a wildcard
    /// selector is REFUSED. Without this the same selector would parse and
    /// quietly answer about a keyexpr literally named `**`.
    #[cfg(not(feature = "filter-wildcards"))]
    #[test]
    fn a_wildcard_pattern_is_refused_where_the_matcher_cannot_honour_it() {
        let err = Filter::parse("key == demo/**").expect_err("must refuse");
        assert_eq!(err.kind, FilterErrorKind::WildcardUnsupported);
        // A literal pattern still works — the refusal is scoped to what the
        // build cannot answer, not to the field.
        let f = Filter::parse("key == demo/a").expect("literals still parse");
        assert_eq!(f.matches(&put(Some("demo/a"))), Truth::Yes);
    }

    /// R2174 (open-debt item 551) — PARSING ARBITRARY UTF-8 ANSWERS; IT DOES
    /// NOT DIE.
    ///
    /// # Why a derived corpus and not the reported strings
    ///
    /// A consumer reported seven selectors that killed the process and this
    /// crate could have pinned exactly those seven. That is a regression list,
    /// and the item's own filing says why it is the wrong instrument: what was
    /// broken is a PROPERTY -- `lex` walked `source.as_bytes()` and cast each
    /// byte with `as char`, which is a Latin-1 reinterpretation, so EVERY
    /// multi-byte character was mis-lexed and the ones that panicked were
    /// simply the ones whose lead byte `is_alphanumeric()` happened to accept.
    /// Seven strings cannot separate "fixed" from "fixed for these seven".
    ///
    /// So the population is DERIVED: characters spanning every UTF-8 length
    /// and both sides of `is_word_char`, crossed with every POSITION the lexer
    /// has a different code path for. A build that lost the fix fails here
    /// whichever character it lost it for.
    ///
    /// # The oracle is "no panic", deliberately, and not a verdict per string
    ///
    /// Whether `key == 로봇` is ACCEPTED or REFUSED is a language decision the
    /// tests below make separately. What this one asserts is the thing the ABI
    /// promises and the defect broke: `parse` RETURNS. `Ok` and `Err` are both
    /// answers; an unwind across `extern "C"` is not one, and the consumer that
    /// filed this measured it as `abort`, exit 134, with no error code to read.
    #[test]
    fn parsing_any_utf8_answers_rather_than_dying() {
        // One character per UTF-8 length, on both sides of `is_word_char`, so
        // a fix that only handled the alphanumeric ones is still caught.
        let chars = [
            'a',         // 1 byte, word
            '=',         // 1 byte, grammar
            '\u{00A9}',  // 2 bytes, NOT alphanumeric  (©)
            '\u{00E9}',  // 2 bytes, alphanumeric      (é)
            '\u{20AC}',  // 3 bytes, NOT alphanumeric  (€)
            '\u{AC1C}',  // 3 bytes, alphanumeric      (개)
            '\u{1F916}', // 4 bytes, NOT alphanumeric (🤖)
            '\u{20BB7}', // 4 bytes, alphanumeric     (a CJK ext-B ideograph)
        ];
        // Every shape the lexer takes a different path for. `{}` is where the
        // character goes.
        let shapes = [
            "{}",
            "{} == 1",
            "key == {}",
            "key == a{}b",
            "key == {}/x",
            "bytes > 1 and key == {}",
            "key == \"{}\"", // quoted: the path that survives today
            "key == '{}'",
            "({})",
            "key == {}",
            "{}{}",
            "key =={}",
        ];

        let mut cases = 0usize;
        for c in chars {
            for shape in shapes {
                let selector = shape.replace("{}", &c.to_string());
                // The ASSERTION is that this call returns at all. A panic here
                // fails the test, which is exactly the defect's Rust-side face.
                let _ = Filter::parse(&selector);
                cases += 1;
            }
        }
        assert!(
            cases >= chars.len() * shapes.len(),
            "the corpus is derived from two lists; a population of {cases} \
             means one of them was emptied and this test measured nothing"
        );
    }

    /// R2174 (open-debt item 551) — AN UNQUOTED WORD CHARACTER IS THE SAME
    /// WORD, QUOTED OR NOT.
    ///
    /// `is_word_char` calls `char::is_alphanumeric`, not its `is_ascii_`
    /// sibling, so admitting non-ASCII letters unquoted is what this lexer was
    /// WRITTEN to do. It never did: `bytes[i] as char` meant the branch was
    /// only ever handed bytes 0..255, so the Unicode arm was unreachable code
    /// that looked live. Fixing the walk is what makes the author's own
    /// predicate mean what it says, and this test is what pins that the two
    /// spellings now agree rather than one of them being a second grammar.
    #[test]
    fn a_non_ascii_word_parses_to_the_same_filter_quoted_or_not() {
        let bare = Filter::parse("key == 로봇").expect("an unquoted word parses");
        let quoted = Filter::parse("key == \"로봇\"").expect("the quoted form parses");
        let sample = put(Some("로봇"));
        assert_eq!(bare.matches(&sample), Truth::Yes);
        assert_eq!(
            bare.matches(&sample),
            quoted.matches(&sample),
            "quoting a word must not change what it matches"
        );
        // And the quotes are still the escape hatch for what is NOT a word
        // character -- the sentence `is_word_char`'s own doc makes.
        let punctuation = Filter::parse("key == \"a b\"").expect("quoted space parses");
        assert_eq!(punctuation.matches(&put(Some("a b"))), Truth::Yes);
    }

    /// R2174 (open-debt item 551) — A REFUSAL NAMES THE CHARACTER THE OPERATOR
    /// TYPED, AND POINTS AT ITS FIRST BYTE.
    ///
    /// Two contracts in one test because a fix can satisfy either alone:
    ///
    ///   * the character. `bytes[i] as char` named the Latin-1 mojibake of the
    ///     LEAD BYTE, so `key == €` would have been refused citing `'â'` -- a
    ///     character the operator never typed and cannot find in their box;
    ///   * the offset. `wz_dissect.h` publishes `at` as a BYTE offset and a
    ///     consumer places a caret from it, so a fix that switched the walk to
    ///     character COUNTS to make slicing safe would move every caret in
    ///     every selector containing a multi-byte character.
    #[test]
    fn a_refusal_names_the_typed_character_at_its_byte_offset() {
        let err = Filter::parse("key == €").expect_err("€ is not a word character");
        assert_eq!(
            err.kind,
            FilterErrorKind::UnexpectedChar('€'),
            "the refusal must name what was typed, not a byte reinterpreted"
        );
        assert_eq!(err.at, "key == ".len(), "`at` is a BYTE offset");

        // And after a multi-byte character, so a byte offset and a character
        // count are different numbers here -- which is the whole point.
        let err = Filter::parse("key == 로봇 €").expect_err("still refused");
        assert_eq!(err.kind, FilterErrorKind::UnexpectedChar('€'));
        assert_eq!(
            err.at,
            "key == 로봇 ".len(),
            "a byte offset, which is 13 here and 9 if someone counted characters"
        );
    }

    /// Every class, every spelling, and the span each covers,
    /// written as the TEXT the span slices out so a wrong offset reads as the
    /// wrong substring rather than as a number.
    #[test]
    fn tokens_carry_the_byte_span_and_class_the_lexer_saw() {
        let src =
            "(key == 'a b') && not size>=3 || !x != \"로봇\" and y < 1 or z > 2 or k in {p,q}";
        let got: Vec<(&str, &str)> = tokens(src)
            .into_iter()
            .map(|t| (&src[t.start..t.end], t.class.word()))
            .collect();
        assert_eq!(
            got,
            alloc::vec![
                ("(", "open"),
                ("key", "word"),
                ("==", "operator"),
                ("'a b'", "quoted"),
                (")", "close"),
                ("&&", "and"),
                ("not", "not"),
                ("size", "word"),
                (">=", "operator"),
                ("3", "word"),
                ("||", "or"),
                ("!", "not"),
                ("x", "word"),
                ("!=", "operator"),
                ("\"로봇\"", "quoted"),
                ("and", "and"),
                ("y", "word"),
                ("<", "operator"),
                ("1", "word"),
                ("or", "or"),
                ("z", "word"),
                (">", "operator"),
                ("2", "word"),
                ("or", "or"),
                ("k", "word"),
                // `in` is a word, as `contains` is: an operator only where
                // one stands.
                ("in", "word"),
                ("{", "open_brace"),
                // The comma is a word character; the list splits it.
                ("p,q", "word"),
                ("}", "close_brace"),
            ]
        );
        // Every class the family declares was reached, so the table above is
        // not silently narrower than the vocabulary it is evidence for.
        let mut reached: Vec<&str> = got.iter().map(|(_, c)| *c).collect();
        reached.sort_unstable();
        reached.dedup();
        let mut declared = TokenClass::names();
        declared.sort_unstable();
        assert_eq!(reached, declared);
    }

    /// A LEXICAL failure keeps what came before it. The verdict's
    /// `at` says where lexing stopped; the tokens are the part a colouring can
    /// still use, and they end before that offset.
    #[test]
    fn tokens_stop_at_a_lexical_failure_and_keep_what_came_before() {
        let src = "key == \"unterminated";
        let got = tokens(src);
        assert_eq!(
            got.iter().map(|t| &src[t.start..t.end]).collect::<Vec<_>>(),
            alloc::vec!["key", "=="]
        );
        let at = Filter::parse(src).expect_err("an open quote is refused").at;
        assert!(got.iter().all(|t| t.end <= at));

        // A PARSE failure is not a lexical one: every token is there.
        assert_eq!(tokens("key ==").len(), 2);
        assert!(tokens("").is_empty());
    }

    /// AN UNFINISHED SELECTOR IS REFUSED AT ITS END, not at the start of the
    /// last thing typed.
    ///
    /// `UnexpectedEnd` says the selector ended and needs more, so the place it
    /// points at is where the next character goes: the byte length of the
    /// input. It used to report where the LAST TOKEN began, so `demo` was
    /// refused at byte 0 and a caret drawn from `at` sat on a word that was
    /// complete. Whitespace after the last token counts, because the input
    /// ended after it and the next character goes after it too.
    ///
    /// The rows are one per place the parser can run out: a field with no
    /// operator, an operator with no value, a connective with nothing after
    /// it, a `not` with nothing to negate, and a group that is still open. The
    /// last row ends in text whose byte length differs from its character
    /// count, so a position counted in characters is a different number there.
    #[test]
    fn an_unfinished_selector_is_refused_at_the_end_of_its_input() {
        for (source, at) in [
            ("kind", 4),
            ("kind ==", 7),
            ("kind == ", 8),
            ("  kind ==  ", 11),
            ("bytes >", 7),
            ("key == a and", 12),
            ("key == a or ", 12),
            ("not", 3),
            ("not ", 4),
            ("(bytes > 1 and", 14),
            ("zid ==", 6),
            ("key == 로봇 and", "key == 로봇 and".len()),
        ] {
            // The table's own number is the byte length, so a row typed wrong
            // is a red here and not a position the test then agrees with.
            assert_eq!(at, source.len(), "{source:?}: the row's number");
            let err = Filter::parse(source).expect_err(source);
            assert_eq!(err.kind, FilterErrorKind::UnexpectedEnd, "{source:?}");
            assert_eq!(
                err.at, at,
                "{source:?}: the selector ended, so the position is the byte \
                 length of the input and not where its last token began"
            );
            assert!(
                alloc::format!("{err}").starts_with(&alloc::format!("at byte {at}: ")),
                "{source:?}: the rendering carries the same position"
            );
        }
        // A word that is no fixed field is no longer a field waiting for its
        // operator: alone it is a whole presence test of a path, so a word that
        // names no path is refused AT the word, as an unknown field.
        let err = Filter::parse("demo").expect_err("no field and no path is named demo");
        assert_eq!(err.kind, FilterErrorKind::UnknownField("demo".to_string()));
        assert_eq!(err.at, 0);
    }

    /// Every refusal that is NOT an end of input keeps the position it had.
    ///
    /// The position of `UnexpectedEnd` moved and nothing else did, and that is
    /// a claim only a table of EXACT positions can hold: the other test in this
    /// file asserts `at <= len`, which a position moved to the end would also
    /// satisfy. Each row names the byte a caret belongs on.
    #[test]
    fn a_refusal_that_is_not_an_end_of_input_keeps_its_position() {
        for (source, kind, at) in [
            (
                "frob == 1",
                FilterErrorKind::UnknownField("frob".to_string()),
                0,
            ),
            (
                "bytes > 1 and frob == 1",
                FilterErrorKind::UnknownField("frob".to_string()),
                14,
            ),
            (
                "kind == frobnicate",
                FilterErrorKind::UnknownValue {
                    field: "kind",
                    value: "frobnicate".to_string(),
                },
                8,
            ),
            (
                "key >= demo",
                FilterErrorKind::OperatorNotAdmitted {
                    field: "key",
                    op: ">=",
                },
                4,
            ),
            (
                "bytes > many",
                FilterErrorKind::NotAnInteger("many".to_string()),
                8,
            ),
            ("(bytes > 1", FilterErrorKind::UnclosedGroup, 0),
            (
                "bytes > 1 and (kind == put",
                FilterErrorKind::UnclosedGroup,
                14,
            ),
            ("bytes > 1)", FilterErrorKind::TrailingInput, 9),
            ("key == \"open", FilterErrorKind::UnterminatedQuote, 7),
            ("bytes = 1", FilterErrorKind::UnexpectedChar('='), 6),
            ("bytes 1", FilterErrorKind::ExpectedOperator, 6),
        ] {
            let err = Filter::parse(source).expect_err(source);
            assert_eq!(err.kind, kind, "{source:?}");
            assert_eq!(err.at, at, "{source:?}");
        }
    }

    /// The diagnosis document reports the end position and leaves the token
    /// spans alone.
    ///
    /// `at` is one number and the tokens are `{start, end}` pairs in the same
    /// unit, so a consumer reading both sees a refusal that points just past
    /// the last token, which is what "the selector needs more" looks like. The
    /// token list is the lexer's and the lexer did not change: `demo` is still
    /// one word spanning `0..4`.
    #[test]
    fn the_diagnosis_places_an_unfinished_selector_past_its_last_token() {
        let doc = diagnose_json("kind");
        assert!(doc.contains("\"ok\":false,\"at\":4,"), "{doc}");
        assert!(
            doc.ends_with(
                ",\"tokens\":[{\"start\":0,\"end\":4,\"kind\":\"word\",\"role\":\"field\"}]}"
            ),
            "the token span is the lexer's and did not move: {doc}"
        );
        let doc = diagnose_json("kind == ");
        assert!(doc.contains("\"at\":8,"), "{doc}");
        assert!(
            doc.ends_with(
                ",\"tokens\":[{\"start\":0,\"end\":4,\"kind\":\"word\",\"role\":\"field\"},\
                 {\"start\":5,\"end\":7,\"kind\":\"operator\",\"role\":\"operator\"}]}"
            ),
            "{doc}"
        );
    }

    /// Each token of `src` as the text it spans and the role the parser read
    /// it as, `None` where the parser did not reach it.
    fn roles(src: &str) -> Vec<(&str, Option<&'static str>)> {
        tokens(src)
            .into_iter()
            .map(|t| (&src[t.start..t.end], t.role.map(TokenRole::word)))
            .collect()
    }

    /// THE PARSER'S ROLES, where the lexer's class cannot tell a consumer what
    /// to colour: the words that are operators, the words that are values, the
    /// word that is a function, and the `not` that is half an operator.
    #[test]
    fn tokens_carry_the_role_the_parser_read_them_as() {
        let src = "(kind in {put, del} or kind not in {put}) && ! key contains \"a\"";
        assert_eq!(
            roles(src),
            alloc::vec![
                ("(", Some("group")),
                ("kind", Some("field")),
                ("in", Some("operator")),
                ("{", Some("group")),
                // One lexed word holding a comma; the list splits it, and the
                // token is a value either way.
                ("put,", Some("value")),
                ("del", Some("value")),
                ("}", Some("group")),
                ("or", Some("logic")),
                ("kind", Some("field")),
                // `not in` is ONE operator in two tokens.
                ("not", Some("operator")),
                ("in", Some("operator")),
                ("{", Some("group")),
                ("put", Some("value")),
                ("}", Some("group")),
                (")", Some("group")),
                ("&&", Some("logic")),
                // A `not` before a term negates it.
                ("!", Some("logic")),
                ("key", Some("field")),
                ("contains", Some("operator")),
                ("\"a\"", Some("value")),
            ]
        );
        Filter::parse(src).expect("the table above is a selector that parses");

        // A word that fills a value's slot is a value whatever it spells.
        assert_eq!(
            roles("key == in"),
            alloc::vec![
                ("key", Some("field")),
                ("==", Some("operator")),
                ("in", Some("value")),
            ]
        );
    }

    /// The roles of a path and of `len`, which need the declared shape a path
    /// resolves against; and with them every role the family declares.
    #[cfg(feature = "dissect")]
    #[test]
    fn a_path_and_len_carry_their_roles() {
        let src = "len(put.payload) > 3 or put.payload";
        assert_eq!(
            roles(src),
            alloc::vec![
                ("len", Some("function")),
                ("(", Some("group")),
                ("put.payload", Some("path")),
                (")", Some("group")),
                (">", Some("operator")),
                ("3", Some("value")),
                ("or", Some("logic")),
                // A path alone is a presence test: a path with no operator.
                ("put.payload", Some("path")),
            ]
        );
        Filter::parse(src).expect("the table above is a selector that parses");
        let other = "(kind in {put} or kind not in {put}) && ! key contains \"a\"";
        let mut reached: Vec<&str> = roles(src)
            .into_iter()
            .chain(roles(other))
            .filter_map(|(_, r)| r)
            .collect();
        reached.sort_unstable();
        reached.dedup();
        let mut declared = TokenRole::names();
        declared.sort_unstable();
        assert_eq!(
            reached, declared,
            "every role the family declares was reached"
        );
    }

    /// NO ROLE WHERE THE PARSER DID NOT REACH: past a refusal, over a selector
    /// the lexer refused, and on a word in a field's slot that names nothing,
    /// which is neither a field nor a path. A value the field refuses is still
    /// the token in the value's slot.
    #[test]
    fn a_token_the_parser_did_not_reach_has_no_role() {
        assert_eq!(
            roles("kind == put and frob == 1"),
            alloc::vec![
                ("kind", Some("field")),
                ("==", Some("operator")),
                ("put", Some("value")),
                ("and", Some("logic")),
                ("frob", None),
                ("==", None),
                ("1", None),
            ]
        );
        assert_eq!(
            roles("kind == frobnicate"),
            alloc::vec![
                ("kind", Some("field")),
                ("==", Some("operator")),
                ("frobnicate", Some("value")),
            ]
        );
        // The lexer refuses the open quote, so the parser never ran.
        assert_eq!(
            roles("kind == put and key == \"open"),
            alloc::vec![
                ("kind", None),
                ("==", None),
                ("put", None),
                ("and", None),
                ("key", None),
                ("==", None),
            ]
        );
        // Trailing input: everything before it was read, the stray `)` was not.
        assert_eq!(
            roles("kind == put)"),
            alloc::vec![
                ("kind", Some("field")),
                ("==", Some("operator")),
                ("put", Some("value")),
                (")", None),
            ]
        );
    }

    /// The fixed fields the field list names: [`field_names`], the walk the
    /// list document and the refusal's nearest names are built from. (The
    /// refusal used to print the whole list and was read back here; it now
    /// prints the few nearest names, and the list is the document's.)
    fn fields_the_refusal_names() -> Vec<String> {
        field_names().into_iter().map(str::to_string).collect()
    }

    /// The fields the module's own table documents, read out of this file's
    /// header: the first cell of each row of the first table.
    fn fields_the_module_documents() -> Vec<String> {
        const SOURCE: &str = include_str!("filter.rs");
        SOURCE
            .lines()
            .take_while(|line| !line.starts_with("use "))
            .filter(|line| line.starts_with("//! | `"))
            .filter_map(|line| line.strip_prefix("//! | `")?.split('`').next())
            .map(str::to_string)
            .collect()
    }

    /// THE REFUSAL NAMES THE FIELDS THE PARSER ACCEPTS, AND NOTHING ELSE.
    ///
    /// A reader who typed a field the language does not have is told what it
    /// does have, and that sentence was a hand-written list beside the parser's
    /// own match: `zid` was accepted by the parser and missing from the
    /// message, so the one place that answers "what can I write" disagreed with
    /// the grammar.
    ///
    /// The set the parser accepts is MEASURED, by offering it names and asking
    /// whether it refuses each as an unknown field, and not read off the table
    /// the message is built from: a message and a table that agree with each
    /// other say nothing about a parser that moved. The names offered are every
    /// name either hand-written list carries (this module's own documentation
    /// table and the refusal itself) plus decoys a reader would plausibly try,
    /// so a field added to the parser alone, or to the message alone, changes
    /// one side of the comparison and not the other.
    #[test]
    fn the_unknown_field_refusal_names_exactly_the_fields_the_parser_accepts() {
        let named = fields_the_refusal_names();
        let documented = fields_the_module_documents();
        assert!(
            documented.len() >= 13 && named.len() >= 13,
            "anti-vacuity: both lists were read: {documented:?} {named:?}"
        );

        let mut offered: Vec<String> = named.iter().chain(documented.iter()).cloned().collect();
        offered.extend(
            [
                // The fields a consumer lists from its own use of the language,
                // which is where the omission was first seen: neither of the
                // two lists above carried `zid`, so a corpus built from them
                // alone could not have offered it.
                "key",
                "kind",
                "zid",
                "bytes",
                "elapsed",
                "latency",
                "size",
                "topic",
                "node",
                "sender",
                "source",
                "dst",
                "rate",
                "count",
                "len",
                "length",
                "name",
                "id",
                "seq",
                "ts",
                "timestamp",
                "qos",
                "priority",
                "Key",
                "KEY",
                "zid2",
                "keyexpr",
                "payload",
                "reply",
                "err",
                "closed_at",
            ]
            .map(str::to_string),
        );
        offered.sort();
        offered.dedup();

        // A FIXED field is one the parser takes without reading it as a path:
        // a selector that compiled and reads no tree, or a refusal that is
        // about the field's value or operator rather than about the word or a
        // path. Since the paths arrived, `qos == 1` is no longer an unknown
        // field (it is a group and refuses `==`), and that is a path's
        // refusal, which this measurement must not count as a fixed field.
        let mut accepted: Vec<String> = offered
            .iter()
            .filter(|name| match Filter::parse(&alloc::format!("{name} == 1")) {
                Ok(filter) => !filter.reads_tree(),
                Err(FilterError { kind, .. }) => !matches!(
                    kind,
                    FilterErrorKind::UnknownField(_)
                        | FilterErrorKind::AmbiguousPath { .. }
                        | FilterErrorKind::PathValue { .. }
                        | FilterErrorKind::PathOperator { .. }
                        | FilterErrorKind::PathsUnsupported
                ),
            })
            .cloned()
            .collect();
        accepted.sort();
        let mut named_sorted = named.clone();
        named_sorted.sort();
        assert_eq!(
            accepted, named_sorted,
            "the parser accepts {accepted:?} and the refusal names {named_sorted:?}"
        );

        let mut documented_sorted = documented.clone();
        documented_sorted.sort();
        assert_eq!(
            accepted, documented_sorted,
            "the parser accepts {accepted:?} and this module's table documents \
             {documented_sorted:?}"
        );
    }

    fn with_value(bytes: &[u8]) -> RecordView<'_> {
        RecordView {
            value: Content::Whole(bytes),
            ..put(Some("demo/a"))
        }
    }

    fn judge(selector: &str, record: &RecordView<'_>) -> Truth {
        Filter::parse(selector)
            .unwrap_or_else(|e| panic!("{selector:?} should parse: {e}"))
            .matches(record)
    }

    /// The three comparisons read the payload's bytes: a substring, the whole,
    /// and the whole's negation. The needle is bytes, so text and hex are one
    /// term shape, and the empty needle is in every payload.
    #[test]
    fn the_value_term_compares_the_payload_bytes() {
        let record = with_value(b"temp=21.5C");
        assert_eq!(judge(r#"value contains "21.5""#, &record), Truth::Yes);
        assert_eq!(judge(r#"value contains "22""#, &record), Truth::No);
        assert_eq!(judge(r#"value == "temp=21.5C""#, &record), Truth::Yes);
        assert_eq!(judge(r#"value == "temp=21.5""#, &record), Truth::No);
        assert_eq!(judge(r#"value != "temp=21.5""#, &record), Truth::Yes);
        assert_eq!(judge(r#"value != "temp=21.5C""#, &record), Truth::No);
        // Hex is the same bytes: `=` is 0x3d.
        assert_eq!(judge("value contains 0x3d3231", &record), Truth::Yes);
        assert_eq!(judge("value contains 0X3D3232", &record), Truth::No);
        // A needle longer than the payload is not in it, and the empty needle
        // is in every payload, the empty payload included.
        assert_eq!(judge(r#"value contains "temp=21.5C!""#, &record), Truth::No);
        assert_eq!(judge(r#"value contains """#, &record), Truth::Yes);
        assert_eq!(judge(r#"value == """#, &with_value(b"")), Truth::Yes);
        assert_eq!(judge(r#"value contains "a""#, &with_value(b"")), Truth::No);
        // `not` is Kleene negation over the same answer.
        assert_eq!(judge(r#"not value contains "21.5""#, &record), Truth::No);
    }

    /// A payload this capture cannot tell is not a payload that differs. All
    /// three comparisons are undecidable, `!=` and `not` included, and the
    /// connectives keep the rule they keep for every other axis.
    #[test]
    fn a_payload_that_cannot_be_read_is_undecided_and_never_a_miss() {
        let record = put(Some("demo/a"));
        assert_eq!(record.value, Content::Unavailable);
        for selector in [
            r#"value contains "x""#,
            r#"value == "x""#,
            r#"value != "x""#,
            r#"not value == "x""#,
        ] {
            assert_eq!(judge(selector, &record), Truth::Unknown, "{selector}");
        }
        // `unknown AND no` is `no`; `unknown OR yes` is `yes`.
        assert_eq!(
            judge(r#"value contains "x" and key == other"#, &record),
            Truth::No
        );
        assert_eq!(
            judge(r#"value contains "x" or key == demo/a"#, &record),
            Truth::Yes
        );
        assert_eq!(
            judge(r#"value contains "x" and key == demo/a"#, &record),
            Truth::Unknown
        );
    }

    /// Escapes make a payload that is not text expressible, and a bad one is
    /// refused at its own backslash rather than read as a literal.
    #[test]
    fn a_quoted_value_decodes_its_escapes_and_refuses_the_rest() {
        let record = with_value(b"say \"hi\" \\ \x00\xff");
        assert_eq!(judge(r#"value contains "say \"hi\"""#, &record), Truth::Yes);
        assert_eq!(judge(r#"value contains 'say "hi"'"#, &record), Truth::Yes);
        assert_eq!(
            judge(r#"value contains 'it\'s'"#, &with_value(b"it's")),
            Truth::Yes
        );
        assert_eq!(
            judge(r#"value contains "\\ \x00\xff""#, &record),
            Truth::Yes
        );
        assert_eq!(judge(r#"value contains "\xFF""#, &record), Truth::Yes);

        let at = |selector: &str| {
            let e = Filter::parse(selector).expect_err(selector);
            assert_eq!(e.kind, FilterErrorKind::BadEscape, "{selector}");
            e.at
        };
        // The position is the backslash, counted in source bytes.
        assert_eq!(at(r#"value == "ab\q""#), 12);
        assert_eq!(at(r#"value == "\xZ1""#), 10);
        assert_eq!(at(r#"value == "a\x4g""#), 11);
        // A selector that ends inside an escape is an unfinished quote.
        for unfinished in [r#"value == "a\"#, r#"value == "a\x"#, r#"value == "a\x4"#] {
            assert_eq!(
                Filter::parse(unfinished).expect_err(unfinished).kind,
                FilterErrorKind::UnterminatedQuote,
                "{unfinished}"
            );
        }
        // Escapes are the lexer's, so any field reads them: a quoted keyexpr
        // that is not UTF-8 is a value `key` does not admit.
        let e = Filter::parse(r#"key == "a\xffb""#).expect_err("not text");
        assert!(matches!(
            e.kind,
            FilterErrorKind::UnknownValue { field: "key", .. }
        ));
        assert_eq!(e.at, 7);
        assert!(Filter::parse(r#"key == "demo\x2fa""#).is_ok());
    }

    /// Text is quoted and bytes are `0x` and whole bytes; an unquoted word that
    /// is neither is refused at the value, because reading `abc` as text would
    /// guess differently from the reader.
    #[test]
    fn a_value_literal_is_quoted_text_or_whole_hex_bytes() {
        for refused in ["abc", "0x", "0xabc", "0xzz", "0x1g", "ff"] {
            let selector = alloc::format!("value == {refused}");
            let e = Filter::parse(&selector).expect_err(&selector);
            assert!(
                matches!(&e.kind, FilterErrorKind::UnknownValue { field: "value", value } if value == refused),
                "{selector}: {e:?}"
            );
            assert_eq!(e.at, 9, "{selector}");
        }
        assert!(Filter::parse("value == 0x00ff").is_ok());
    }

    /// `contains` is an operator of the fields that hold text or bytes (`value`
    /// and, since the paths arrived, `key`) and of no other, and it is an
    /// operator only where one stands.
    #[test]
    fn contains_is_an_operator_only_of_the_value_field() {
        let e = Filter::parse("kind contains put").expect_err("kind has no contains");
        assert_eq!(
            e.kind,
            FilterErrorKind::OperatorNotAdmitted {
                field: "kind",
                op: "contains"
            }
        );
        assert_eq!(e.at, 5);
        let e = Filter::parse(r#"value < "a""#).expect_err("no ordering of payloads");
        assert_eq!(
            e.kind,
            FilterErrorKind::OperatorNotAdmitted {
                field: "value",
                op: "<"
            }
        );
        // A word `contains` in the value position, or as a keyexpr chunk, is
        // the word it always was.
        assert!(Filter::parse("key == contains").is_ok());
        assert!(Filter::parse("key == contains/x").is_ok());
        // An unknown field is refused as an unknown field, not as a missing
        // operator, now that the operator position can hold a word.
        let e = Filter::parse(r#"payloads contains "x""#).expect_err("no such field");
        assert!(matches!(e.kind, FilterErrorKind::UnknownField(_)));
        assert_eq!(e.at, 0);
        // (`payload` alone is a path where the dissection exists, and an
        // unsettled one: it ends a byte field under `put` and a group under
        // `Frame`, and is refused as such. Without it, it is an unknown field.)
        let e = Filter::parse(r#"payload contains "x""#).expect_err("refused either way");
        if cfg!(feature = "dissect") {
            assert!(matches!(e.kind, FilterErrorKind::AmbiguousPath { .. }));
        } else {
            assert!(matches!(e.kind, FilterErrorKind::UnknownField(_)));
        }
        // The diagnosis' token classes are unchanged by the new word.
        let classes: Vec<_> = tokens(r#"value contains "x""#)
            .into_iter()
            .map(|t| t.class)
            .collect();
        assert_eq!(
            classes,
            [TokenClass::Word, TokenClass::Word, TokenClass::Quoted]
        );
    }

    const CAMERA: [u8; 16] = [
        0x11, 0x22, 0x33, 0x44, 0x55, 0x66, 0x77, 0x88, 0x99, 0xaa, 0xbb, 0xcc, 0xdd, 0xee, 0xf0,
        0x0f,
    ];
    const LIDAR: [u8; 16] = [
        0xa1, 0xb2, 0xc3, 0xd4, 0xe5, 0xf6, 0x07, 0x18, 0x29, 0x3a, 0x4b, 0x5c, 0x6d, 0x7e, 0x8f,
        0x90,
    ];

    fn names() -> NodeNames {
        let mut names = NodeNames::new();
        names
            .add(
                "front camera",
                &wz_session_core::zid_hex::zid_to_zenoh_hex(&CAMERA),
            )
            .expect("a zid");
        names
            .add(
                "lidar",
                &wz_session_core::zid_hex::zid_to_zenoh_hex(&LIDAR).to_uppercase(),
            )
            .expect("a zid, in capitals");
        names
    }

    /// A `node` name is not a thing a record carries: a selector that holds one
    /// is refused at the term, and is never judged as a miss.
    #[test]
    fn an_unbound_node_term_is_refused_at_the_term() {
        let e = Filter::parse(r#"kind == put and node == "lidar""#).expect_err("unbound");
        assert_eq!(
            e.kind,
            FilterErrorKind::UnboundNode {
                name: "lidar".to_string()
            }
        );
        // The term starts at its field, past `kind == put and `.
        assert_eq!(e.at, 16);
        // Both operators, a bare word, and a negation all hold a node term.
        for selector in ["node != x", "not node == x", "(node == x)"] {
            assert!(
                matches!(
                    Filter::parse(selector).expect_err(selector).kind,
                    FilterErrorKind::UnboundNode { .. }
                ),
                "{selector}"
            );
        }
        assert!(Filter::parse("node < x").is_err());
        assert!(Filter::parse("node contains x").is_err());
    }

    /// Binding replaces each node term by the zid term its name stands for and
    /// leaves every other byte of the selector alone; the result is a selector
    /// that parses and that selects the named node's records.
    #[test]
    fn binding_turns_a_node_name_into_the_zid_it_stands_for() {
        let selector =
            r#"kind == put  and ( node == "front camera" or not node != lidar ) and bytes > 3"#;
        let bound = bind_nodes(selector, &names()).expect("both names are in the table");
        let camera = wz_session_core::zid_hex::zid_to_zenoh_hex(&CAMERA);
        let lidar = wz_session_core::zid_hex::zid_to_zenoh_hex(&LIDAR);
        assert_eq!(
            bound,
            alloc::format!(
                "kind == put  and ( zid == {camera} or not zid != {lidar} ) and bytes > 3"
            )
        );
        let filter = Filter::parse(&bound).expect("the bound selector is plain language");
        let from = |zid: &'static [u8]| RecordView {
            zid: Some(zid),
            ..put(Some("demo/a"))
        };
        assert_eq!(filter.matches(&from(&CAMERA)), Truth::Yes);
        assert_eq!(filter.matches(&from(&LIDAR)), Truth::Yes);
        assert_eq!(filter.matches(&from(&[0x42; 16])), Truth::No);
        // A sender nobody named is undecided, as it is for a `zid` term.
        assert_eq!(filter.matches(&put(Some("demo/a"))), Truth::Unknown);
        // A selector without a node term comes back as it went in.
        assert_eq!(
            bind_nodes("kind == put", &names()).as_deref(),
            Ok("kind == put")
        );
        assert_eq!(bind_nodes("", &NodeNames::new()).as_deref(), Ok(""));
    }

    /// A name the table does not hold, or holds for two nodes, is refused at its
    /// term: neither is a match that found nothing.
    #[test]
    fn binding_refuses_a_name_it_cannot_resolve_to_one_node() {
        let selector = r#"node == "lidar" or node == "radar""#;
        assert_eq!(
            bind_nodes(selector, &names()),
            Err(NodeBindError::UnknownNode {
                name: "radar".to_string(),
                start: 19,
                end: 34
            })
        );
        let mut twice = names();
        // The same name for the same node, in another case, is one node.
        twice
            .add("lidar", &wz_session_core::zid_hex::zid_to_zenoh_hex(&LIDAR))
            .expect("a zid");
        assert!(bind_nodes(r#"node == lidar"#, &twice).is_ok());
        twice
            .add(
                "lidar",
                &wz_session_core::zid_hex::zid_to_zenoh_hex(&CAMERA),
            )
            .expect("a zid");
        let refused = bind_nodes(r#"kind == put and node == lidar"#, &twice).expect_err("two");
        assert_eq!(
            refused,
            NodeBindError::AmbiguousNode {
                name: "lidar".to_string(),
                zids: alloc::vec![
                    wz_session_core::zid_hex::zid_to_zenoh_hex(&LIDAR),
                    wz_session_core::zid_hex::zid_to_zenoh_hex(&CAMERA),
                ],
                start: 16,
                end: 29
            }
        );
        // The ambiguity belongs to the name: another name still binds.
        assert!(bind_nodes(r#"node == "front camera""#, &twice).is_ok());
        // A selector that does not compile is the selector's refusal.
        assert!(matches!(
            bind_nodes("node ==", &names()),
            Err(NodeBindError::Selector(FilterError {
                kind: FilterErrorKind::UnexpectedEnd,
                ..
            }))
        ));
    }

    /// The application's table is one JSON object of name to zid. A zid that is
    /// not a zid, and a document that is not that shape, are refused by name.
    #[test]
    fn the_name_table_reads_one_object_of_name_to_zid() {
        let camera = wz_session_core::zid_hex::zid_to_zenoh_hex(&CAMERA);
        let table = NodeNames::from_json(&alloc::format!(
            r#"{{"front camera":"{camera}", "lidar":"{}"}}"#,
            wz_session_core::zid_hex::zid_to_zenoh_hex(&LIDAR)
        ))
        .expect("a table");
        // A table holds zids and not their spelling, so the capitals `names()`
        // wrote one of them in are the same table.
        assert_eq!(table, names());
        // The same key written twice is a name with two zids, kept so the term
        // that uses it can be refused.
        let doubled = NodeNames::from_json(&alloc::format!(
            r#"{{"x":"{camera}", "x":"{}"}}"#,
            wz_session_core::zid_hex::zid_to_zenoh_hex(&LIDAR)
        ))
        .expect("a table");
        assert!(matches!(
            bind_nodes("node == x", &doubled),
            Err(NodeBindError::AmbiguousNode { .. })
        ));
        assert_eq!(
            NodeNames::from_json(r#"{"a":"0a0b"}"#),
            Err(NodeNamesError::BadZid {
                name: "a".to_string(),
                zid: "0a0b".to_string()
            })
        );
        assert_eq!(
            NodeNames::from_json(r#"{"a":7}"#),
            Err(NodeNamesError::ZidNotText {
                name: "a".to_string()
            })
        );
        assert_eq!(
            NodeNames::from_json(r#"["a"]"#),
            Err(NodeNamesError::NotAnObject)
        );
        assert!(matches!(
            NodeNames::from_json("{"),
            Err(NodeNamesError::NotJson { .. })
        ));
        assert_eq!(NodeNames::from_json("{}"), Ok(NodeNames::new()));
    }

    /// A build without `dissect` resolves no path: every term over one is
    /// refused at the path, before a term over its kind could be built.
    #[cfg(not(feature = "dissect"))]
    #[test]
    fn a_build_without_the_walker_refuses_a_path_before_its_term() {
        let unsupported = |at| {
            Some(FilterError {
                at,
                kind: FilterErrorKind::PathsUnsupported,
            })
        };
        assert_eq!(Filter::parse("Frame.sn == 1").err(), unsupported(0));
        assert_eq!(Filter::parse("put.payload").err(), unsupported(0));
        assert_eq!(Filter::parse("len(put.payload) == 2").err(), unsupported(4));
    }
}
