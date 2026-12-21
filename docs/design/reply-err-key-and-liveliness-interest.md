# The key of an Err reply and the keys of a liveliness interest

Status: reference, 2026-12-09.

Two wire choices where the presets differ and a receiver needs less than is sent. Each is a policy
of the session (`deploy/wz-config.toml`), its preset values the originals' own.

## 1. What upstream does

- **The key of an Err reply.** zenoh's queryable writes the query's key into the `Response` that
  carries an Err (`zenoh/src/api/builders/reply.rs` @
  `suffix: std::borrow::Cow::Owned(self.query.key_expr().as_str().to_owned()),`). zenoh-pico
  writes the empty key (`vendor/zenoh-pico/src/protocol/definitions/network.c` @
  `dst->_body._response._key = _z_wireexpr_null();`, sent by `_z_send_reply_err`,
  `vendor/zenoh-pico/src/net/primitives.c` @
  `_z_n_msg_make_reply_err(&msg, &zn->_local_zid, query->_request_id,`). Neither reads the key
  of an Err it receives: zenoh hands the Err to the query's callback by its request id
  (`zenoh/src/api/session.rs` @ `ResponseBody::Err(e) => {`), and zenoh-pico passes the body
  alone (`vendor/zenoh-pico/src/session/rx.c` @
  `return _z_trigger_reply_err(zn, resp->_request_id, &resp->_body._err, &replier_id);`).
- **The keys a liveliness interest asks for.** Both originals ask for key expressions and tokens
  when a liveliness subscriber or get is declared (`zenoh/src/api/session.rs` @
  `options: InterestOptions::KEYEXPRS + InterestOptions::TOKENS,`, in the subscriber's interest
  and the get's; `vendor/zenoh-pico/src/net/liveliness.c` @
  `_Z_INTEREST_FLAG_KEYEXPRS | _Z_INTEREST_FLAG_TOKENS`, in the same two). With `KEYEXPRS` asked, the
  peer may name each token it answers by an id it declares first.

## 2. The features

| | Meaning | wz mechanism | Package part | How a gain is measured |
|---|---|---|---|---|
| Err reply key | An Err tells the querier why its query failed; the querier finds it by its request id, so the key it carries is read by no one. | Policy `reply-err-key` = `query-key` (zenoh, zenoh-c) or `empty` (zenoh-pico): the writer of a reply names no key for an Err under `empty`, id 0 and no suffix, as zenoh-pico's empty key; every path that writes a `Response` (the lent writer, the owned one, a group's) reads the one value. | It names the preset its peers expect. | Bytes of one Err under each value, on the same query: `empty` saves the key's length and its text. Counted in the test that reads both. |
| Liveliness interest keys | A liveliness subscriber or get asks its peers for the tokens on a key; asking for key declarations too lets a peer shorten the keys of its answer, which a node that resolves keys from a dictionary shared by every node does not need. | Policy `liveliness-interest-keyexprs` = `ask` (both originals) or `omit`; `omit` is admitted only where the session names keys by the shared dictionary (`key-wire-form = shared`), and the open refuses it anywhere else, since there a peer's answer without its declarations carries whole keys. | It states `omit` for a deployment that holds the dictionary. | Bytes a peer answers a liveliness get with, under each value, in a deployment of the shared dictionary. |

No gain is claimed until it is counted.

## 3. Alternatives not taken

- An Err with the key of its query under a flag of the reply's own: the choice is the deployment's
  (what its peers expect), not a reply's, so it is a policy of the session.
- `omit` where the key set is closed (`key-set = closed`): that set filters what a node takes; it
  does not tell a peer how to name what it sends, so it is no ground to stop asking for the
  declarations.

## 4. Tests

- Each value of `reply-err-key` read on the wire: the Err's key, and the bytes saved.
- Each value of `liveliness-interest-keyexprs` read in the interest a get and a subscriber send,
  and the open's refusal of `omit` without the shared form.
- The preset of each original holds its own value (`SessionPolicy::of_original`).
