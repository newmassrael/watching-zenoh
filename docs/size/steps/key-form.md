# A key's form is judged once, where the key is made

Status: structural replacement KF, three steps (register rows KF-1 to KF-3). Owner rulings of
2026-12-19 and 2026-12-20.

## 1. The cell

A caller's key text was judged twice: where a key is made of it, and again at every door that
declares, asks or sends it, which rewrote a text not in canon form into a room of its own. Upstream
zenoh judges it once, where the key is made (`commons/zenoh-keyexpr/src/key_expr/borrowed.rs` @
`fn try_from(value: &'a str) -> Result<Self, Self::Error> {`), and its unchecked constructor leaves
the form to the caller. zenoh-pico's doors judge and rewrite nothing: they send the text the key
holds, so the pico body of everything section 3 deletes is 0 bytes.

## 2. What stays

`judge_canon` in `crates/wz-capi-pico/src/keyexpr.rs` for a view, and the canonizer's walk under
`PartsForm::AsGiven` for an owned key, which answers the same question while it writes the key.
Every door that makes a key refuses a text not in canon form with `Z_EINVAL`. The check is the
form alone: a key in canon form that zenoh-pico's canonizer aborts on (`**/c/*`) is a valid key of
zenoh and is made and sent.

An unchecked view is sent as it is given. Its bytes are checked to be UTF-8 at each door that reads
them (`keyexpr_str`), so a text not in canon form breaks no memory safety: the matchers walk any
text, and the tables keep it as they keep any other.

## 3. The steps and what each deletes

| step | deletes |
|---|---|
| KF-1 | the doors' rewriting: `declared_form`, `form_within_bound`, `with_sent_key`, `canonized_then`, `SENDS_CANON_FORM`; the kept text of `keyexpr-canonical-only` off: `PartsForm::Verbatim`, `verbatim_parts` |
| KF-2 | what carried the form to the engine: `carried_form`, `in_canon_form`, the order's and the request's `canon`, `publish_in_form`, `KeySpace::canon_key`, `BudgetKeys::canon_key`, `canon_len`, `is_form_of`, `CanonUnkept`, `DeclareOrder::keyed` |
| KF-3 | the outbound key gate: the capability and the session policy `outbound-key-canon`, `OutboundKeyGate`, `outbound_key`, `written_key`, `pico_safe_key`, the marks of slot 2, the pico-abort filter |

The policy `keyexpr-canonical-only` keeps its row, since the preset configurations and the built
library state it, at `on`. A build that states it `off` is refused when it is compiled, by name:
no body is left that would keep such a text.
