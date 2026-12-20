# A key's form is judged once, where the key is made

Status: structural replacement KF, six steps (register rows KF-1 to KF-6). Owner rulings of
2026-12-19 and 2026-12-20.

## 1. The cell

A caller's key text was judged twice: where a key is made of it, and again at every door that
declares, asks or sends it, which rewrote a text not in canon form into a room of its own. Upstream
zenoh judges it once, where the key is made (`commons/zenoh-keyexpr/src/key_expr/borrowed.rs` @
`fn try_from(value: &'a str) -> Result<Self, Self::Error> {`), and its unchecked constructor leaves
the form to the caller. zenoh-pico's doors judge and rewrite nothing: they send the text the key
holds, so the pico body of everything section 3 deletes is 0 bytes.

## 2. What stays

`is_canon`, called by `key_from` (`crates/wz-capi-pico/src/keyexpr.rs`) for a view, which asks
zenoh-pico's own walk (`canon_status`) and nothing else, and the canonizer's pass under
`PartsForm::AsGiven` for an owned key, which answers the same question while it writes the key. A
text canonized where it lies is in canon form when the pass ends, so it is not read again.
Every door that makes a key refuses a text not in canon form with `Z_EINVAL`. The check is the
form alone: a key in canon form that zenoh-pico's canonizer aborts on (`**/c/*`) is a valid key of
zenoh and is made and sent.

A view has no length of its own, as zenoh-pico's has none: a key past `MAX_KEYEXPR_BYTES` is refused
where a row would store it (a declaration, a get), and a put sends it whole. A build whose matcher
bounds the chunks of a key (`REFUSES_DEEP_KEYS`) refuses a deeper one where the key is made, since
its declaration and its put would answer success and reach nobody; the released builds bound none
and hold no such check.

An unchecked view is sent as it is given. Every constructor, an unchecked one too, reads the bytes
as UTF-8 where it makes the view and makes an empty one of bytes that are not, so a door reads the
text as it lies (`keyexpr_str`) and a text not in canon form breaks no memory safety: the matchers
walk any text, and the tables keep it as they keep any other. The program keeps the bytes of a view
unchanged while the view stands, which is zenoh-pico's contract of one.

A reply names its key as it is held too: whether the query covers it is judged
(`ReplyError::KeyExprNotMatch`), its form is not, as zenoh-pico's reply judges the intersection
alone.

## 3. The steps and what each deletes

| step | deletes |
|---|---|
| KF-1 | the doors' rewriting: `declared_form`, `form_within_bound`, `with_sent_key`, `canonized_then`, `SENDS_CANON_FORM`; the kept text of `keyexpr-canonical-only` off: `PartsForm::Verbatim`, `verbatim_parts` |
| KF-2 | what carried the form to the engine: `carried_form`, `in_canon_form`, the order's and the request's `canon`, `publish_in_form`, `KeySpace::canon_key`, `BudgetKeys::canon_key`, `canon_len`, `is_form_of`, `CanonUnkept`, `DeclareOrder::keyed` |
| KF-3 | the doors' gate: the capability and the session policy `outbound-key-canon`, `outbound_keyexpr`, `outbound_key`, `written_key`, `pico_safe_key`, `canon_key`, `judge_canon`, the marks of slot 2 (`proof_of_canon`, `proof_of`), the reply's `KeyVerdict`, `own_key` and `reply_key`, `CanonKey`, `canon_reply_intersects`, the tables' judgement (`DeclareRules::outbound`, `Unnamed::Outbound`) |
| KF-4 | what judged a key for the other engines: `OutboundKeyGate` and the session's `key_gate`, `NamedKey::check_outbound`, the row's `proven`, the pico-abort filter and `adv_ke_is_outbound_safe`, the zenoh-c doors' second judgement, the advanced subscriber's heartbeat left out |
| KF-5 | the second walk that judged a form: `is_canon_walked`, `verdict_walk`, `is_plain_canon`, `canon_verdict`, the writer `OfText`; the second reading of a text canonized where it lies |
| KF-6 | the second writer of a form into bytes: `OverText`, `canonize_parts_uninit`, `write_bytes` and every `unsafe` block of the canonizer |

The policy `keyexpr-canonical-only` keeps its row, since the preset configurations and the built
library state it, at `on`. A build that states it `off` is refused when it is compiled, by name:
no body is left that would keep such a text.

## 4. Tried and not kept

`z_keyexpr_from_str` and `z_keyexpr_from_substr` asking `is_canon` and storing the caller's text as it
lies, with no room, no write of the form and no comparison of it with the text. It grows
`pico-api-coop-nostd` by 80 bytes of flash, the RAM +0: `key_from` gains 72 (464 to 536), and
`key_make` loses nothing, since a concatenation, a join and the canonizing constructors still write
into its room, and a text past `MAX_KEYEXPR_BYTES` still goes to it to be refused for what its form
is. What it saves is instructions at these two doors, which were not counted: no operation of the
probe (`scripts/host-bench/op_probe.c`) makes a key. The other images were not measured.
