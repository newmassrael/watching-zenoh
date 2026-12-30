# The contract of zenoh-pico: get

What a program is promised when it asks for data, on a session or through a querier it declared. The
form of this document is `README.md`'s; the class of a clause is the verdicts of its cells and is
printed by the gate, never written here.

Subjects: `z_get`, `z_get_with_parameters_substr`, `z_querier_get`,
  `z_querier_get_with_parameters_substr`, `z_get_options_default`, `z_querier_get_options_default`,
  `z_query_target_default`, `z_query_consolidation_default`, `z_query_consolidation_auto`,
  `z_query_consolidation_none`, `z_query_consolidation_monotonic`, `z_query_consolidation_latest`,
  `z_reply_keyexpr_default`, `Z_QUERY_TARGET_BEST_MATCHING`, `Z_QUERY_TARGET_ALL`,
  `Z_QUERY_TARGET_ALL_COMPLETE`, `Z_CONSOLIDATION_MODE_AUTO`, `Z_CONSOLIDATION_MODE_NONE`,
  `Z_CONSOLIDATION_MODE_MONOTONIC`, `Z_CONSOLIDATION_MODE_LATEST`, `Z_REPLY_KEYEXPR_ANY`,
  `Z_REPLY_KEYEXPR_MATCHING_QUERY`

## get.asks-the-queryables-of-its-key

A get sends one Request under the key expression it names on every link its locality allows, and
answers 0 where it was sent.

- protocol: `commons/zenoh-protocol/src/network/request.rs` @
  `/// - N: Named          if N==1 then the key expr has name/suffix`
- documents: `vendor/zenoh-pico/include/zenoh-pico/api/primitives.h` @
  `* Sends a distributed query for a given keyexpr.`,
  `vendor/zenoh-pico/tests/z_multi_queryable_test.c` @
  `ASSERT_OK(z_get(z_loan(s_cli), z_loan(qke), "", z_closure_reply_move(&rcb), &gopts));`
- source: `vendor/zenoh-pico/src/api/api.c` @
  `ret = _z_query(zs, _z_optional_id_make_none(), keyexpr, parameters, parameters_len, opt.target,`
- cells: `z_get 1 typical`, `z_get 1 boundary`, `z_get 2 typical`, `z_get 2 boundary`,
  `z_get_with_parameters_substr 1 typical`, `z_get_with_parameters_substr 1 boundary`,
  `z_get_with_parameters_substr 2 typical`, `z_get_with_parameters_substr 2 boundary`

## get.needs-no-word-of-a-queryable

A get through a querier is sent though its peer has declared no queryable yet: until the peer has told
all it holds, a queryable of its may be on its way. Once it has told all and none matches, the get is
sent nowhere and answers 0, and a subscriber the peer declared is no queryable. The cells of a querier's
get run in a session whose peer has not told, so each valid input is a case of this clause.

- protocol: `commons/zenoh-protocol/src/network/interest.rs` @ `///     |     DECL FINAL    |`
- documents: `vendor/zenoh-pico/include/zenoh-pico/api/primitives.h` @
  `* Query data from the matching queryables in the system.`
- source: `vendor/zenoh-pico/src/net/filtering.c` @ `ctx->state = WRITE_FILTER_ACTIVE;`,
  `vendor/zenoh-pico/src/api/api.c` @
  `bool should_proceed = ret == _Z_RES_OK && !_z_write_filter_active(&querier->_filter);`
- cells: `z_querier_get 0 scene-untold-peer`, `z_querier_get 0 scene-subscriber-alone`,
  `z_querier_get 1 typical`, `z_querier_get 1 boundary`, `z_querier_get 2 *`,
  `z_querier_get 3 live`, `z_querier_get 4 [!m]*`, `z_querier_get_with_parameters_substr 1 typical`,
  `z_querier_get_with_parameters_substr 1 boundary`, `z_querier_get_with_parameters_substr 2 *`,
  `z_querier_get_with_parameters_substr 3 [!m]*`, `z_querier_get_with_parameters_substr 4 live`,
  `z_querier_get_with_parameters_substr 5 [!m]*`

## get.takes-its-closure-and-drops-it-once

The closure is the library's from the call on, whatever the call answers: it is dropped once, after
its last reply.

- protocol: silent
- documents: `vendor/zenoh-pico/include/zenoh-pico/api/primitives.h` @
  `automatically dropped once all replies are processed.`, `vendor/zenoh-pico/docs/concepts.rst` @
  `it takes ownership of the passed object.`
- source: `vendor/zenoh-pico/src/api/api.c` @ `z_internal_closure_reply_null(&callback->_this);`
- cells: `z_get 4 [!n]*`, `z_get_with_parameters_substr 5 [!n]*`, `z_querier_get 3 [gm]*`,
  `z_querier_get_with_parameters_substr 4 [gm]*`, `z_querier_get 0 scene-null-encoding`

## get.ends-once-every-peer-has-ended

A get ends when each peer it was sent to has sent its ResponseFinal, or at its time limit, and tells
its closure of a limit that cut it short. Until then it holds the replies its consolidation holds
back, and hands them on as it ends, whichever way it ends.

- protocol: `commons/zenoh-protocol/src/network/response.rs` @ `/// # ResponseFinal message`
- documents: `vendor/zenoh-pico/docs/config.rst` @
  `Default value for a request timeout, in milliseconds.`,
  `vendor/zenoh-pico/include/zenoh-pico/api/types.h` @ `0 means default timeout.`
- source: `vendor/zenoh-pico/src/session/query.c` @ `if (pen_qry->_remaining_finals > 0) {`,
  `vendor/zenoh-pico/src/session/query.c` @ `_Z_INFO("Dropping query because of timeout");`
- cells: `z_get 0 scene-deadline-holding-a-reply`, `z_get 0 scene-ended-before-every-final`

## get.consolidates-as-asked

Replies of one key are handed on all (NONE), each newer than the last (MONOTONIC) or the newest
alone (LATEST), as the get asks, and AUTO is LATEST but for a selector that names a time. The Query
states the mode by the protocol's number.

- protocol: `commons/zenoh-protocol/src/zenoh/query.rs` @
  `/// No consolidation applied: multiple samples may be received for the same key-timestamp.`,
  `commons/zenoh-protocol/src/zenoh/query.rs` @
  `/// Holds back samples to only send the set of samples that had the highest timestamp for their key.`
- documents: `vendor/zenoh-pico/include/zenoh-pico/api/constants.h` @
  `ts2 > ts1. It optimizes latency.`, `vendor/zenoh-pico/include/zenoh-pico/api/constants.h` @
  `Z_CONSOLIDATION_MODE_LATEST: It guarantees unicity of replies for the same key expression.`
- source: `vendor/zenoh-pico/src/net/primitives.c` @ `consolidation = Z_CONSOLIDATION_MODE_LATEST;`
- cells: `Z_CONSOLIDATION_MODE_* 0 scene`, `z_query_consolidation_* 0 call`,
  `z_get 0 scene-consolidation-byte`

## get.names-its-target

A get is asked of the best matching queryable, of all that match or of all complete ones, as its
target says, the best matching where it says nothing.

- protocol: `commons/zenoh-protocol/src/network/request.rs` @
  `/// Deliver the query to all queryables matching the query's key expression.`,
  `commons/zenoh-protocol/src/network/request.rs` @
  `/// Let Zenoh find the BestMatching queryable capabale of serving the query.`
- documents: `vendor/zenoh-pico/include/zenoh-pico/api/constants.h` @
  `Z_QUERY_TARGET_ALL: All matching queryables.`,
  `vendor/zenoh-pico/include/zenoh-pico/api/constants.h` @
  `Z_QUERY_TARGET_ALL_COMPLETE: A set of complete queryables.`
- source: `vendor/zenoh-pico/src/api/api.c` @ `options->target = z_query_target_default();`
- cells: `Z_QUERY_TARGET_* 0 scene`, `z_query_target_default 0 call`

## get.hears-replies-of-its-key

A reply under a key expression the get's own does not meet is handed on only where the get accepts
any.

- protocol: `zenoh/src/api/query.rs` @
  `/// Accept replies whose key expressions match the query key expression.`
- documents: `vendor/zenoh-pico/include/zenoh-pico/api/constants.h` @
  `Z_REPLY_KEYEXPR_ANY: Accept replies on any key expression.`,
  `vendor/zenoh-pico/tests/z_api_queryable_test.c` @
  `assert(z_query_accepts_replies(z_loan(query)) == Z_REPLY_KEYEXPR_ANY);`
- source: `vendor/zenoh-pico/src/session/query.c` @
  `!_z_keyexpr_intersects(&pen_qry->_key, keyexpr)`
- cells: `Z_REPLY_KEYEXPR_* 0 scene`, `z_reply_keyexpr_default 0 call`

## get.passes-over-what-it-may-not-know

A reply that carries an extension the reader does not know is handed on, unless the extension is
marked as one it must know.

- protocol: `commons/zenoh-codec/src/common/extension.rs` @ `if u.is_mandatory() {`
- documents: silent
- source: `vendor/zenoh-pico/src/protocol/codec/message.c` @
  `z_result_t _z_reply_decode_extension(_z_msg_ext_t *extension, void *ctx) {`
- cells: `z_get 0 scene-reply-with-an-extension`

## get.carries-its-parameters

The parameters reach the queryable as the bytes the program gave, no parameters where they are null
or empty.

- protocol: `commons/zenoh-protocol/src/zenoh/query.rs` @
  `/// - P: Parameters     If P==1 then the parameters are present`
- documents: `vendor/zenoh-pico/include/zenoh-pico/api/primitives.h` @
  `parameters: Pointer to the parameters as a null-terminated string.`
- source: `vendor/zenoh-pico/src/net/primitives.c` @
  `if (parameters == NULL && parameters_len > 0) {`
- cells: `z_get 3 *`, `z_get_with_parameters_substr 3 *`, `z_get_with_parameters_substr 4 *`,
  `z_querier_get_with_parameters_substr 3 m*`

## get.refuses-what-is-no-key

A key expression that holds nothing names no data, and a get of it is refused and sent nowhere.

- protocol: `commons/zenoh-keyexpr/src/key_expr/borrowed.rs` @
  `These chunks are not allowed to be empty.`
- documents: silent
- source: `vendor/zenoh-pico/src/api/api.c` @
  `return z_get_with_parameters_substr(zs, keyexpr, parameters,`
- cells: `z_get 2 live-empty`, `z_get 2 loan-of-gravestone`,
  `z_get_with_parameters_substr 2 live-empty`, `z_get_with_parameters_substr 2 loan-of-gravestone`

## get.is-refused-by-a-closed-session

A get on a session that is closed, or on a querier that holds none, is refused with a negative value
and its closure is dropped.

- protocol: `zenoh/src/api/session.rs` @ `zread!(self.0.state).primitives.is_none()`
- documents: `vendor/zenoh-pico/include/zenoh-pico/api/primitives.h` @
  `if put operation is successful, `
- source: `vendor/zenoh-pico/src/net/primitives.c` @
  `return _z_session_is_closed(zn) ? _Z_ERR_SESSION_CLOSED : _Z_RES_OK;`
- cells: `z_get 0 scene-closed-session`, `z_get* 1 live-empty`, `z_get* 1 loan-of-gravestone`,
  `z_querier_get* 1 live-empty`, `z_querier_get* 1 loan-of-gravestone`

## get.asks-for-no-options

No options are the default ones, those `z_get_options_default` and its like write. A member the call
cannot use is refused.

- protocol: silent
- documents: `vendor/zenoh-pico/include/zenoh-pico/api/primitives.h` @ `* Builds a :c:type:`
  z_get_options_t` with default values.`
- source: `vendor/zenoh-pico/src/api/api.c` @ `z_get_options_default(&opt);`
- cells: `z_get 5 *`, `z_get_with_parameters_substr 6 *`, `z_querier_get 4 m*`,
  `z_querier_get_with_parameters_substr 5 m*`, `z_*get_options_default 1 [dmz]*`

## get.refuses-a-null-it-needs

A null session, querier, key expression, closure or place for options is refused, and nothing is
sent or written.

- protocol: silent
- documents: silent
- source: `vendor/zenoh-pico/src/api/api.c` @ `_z_closure_reply_t closure = callback->_this._val;`
- cells: `z_get [124] null`, `z_get_with_parameters_substr [125] null`, `z_querier_get [13] null`,
  `z_querier_get_with_parameters_substr [14] null`, `z_*get_options_default 1 null`
