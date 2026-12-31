/* SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
 * SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
 *
 * WZ'S OWN FUNCTIONS IN libwz_capi_c.
 *
 * WHAT IS AND IS NOT IN THIS FILE, because the library has two surfaces
 * and only one of them is here:
 *
 *   - libwz_capi_c is a DROP-IN for zenoh-c. Every z_* / zc_* / ze_*
 *     symbol it exports is upstream's, and upstream's own zenoh.h is
 *     what declares them. This file does NOT redeclare any of those; a
 *     second declaration of a drop-in symbol is a second place for the
 *     ABI to drift, which is the whole failure a drop-in exists to
 *     avoid. Include zenoh.h for those, and include it BEFORE this file
 *     -- the declarations below use its types.
 *
 *   - The functions below are wz's OWN. They have no upstream
 *     counterpart and no upstream header can declare them. Upstream
 *     zenoh-c, in the release this library is built against, has
 *     sixteen config functions and not one of them validates anything, which is why the four verdict
 *     functions carry the wz_capi_c_ prefix rather than a zc_ one: a
 *     zc_ spelling would promise a name a caller could port back to
 *     zenoh-c, and there is nothing there to port to.
 *
 * EVERY wz_capi_c_ SYMBOL THE LIBRARY EXPORTS IS DECLARED HERE, and
 * every declaration here names a function the library exports. A
 * partial header would leave "is this one declared?" as a question a
 * program's author could answer only by reading the library's sources.
 *
 * MEMORY RULE: every const char* returned below is 'static and owned by
 * this library. Do NOT free one. The z_owned_string_t out-parameters
 * are the ordinary zenoh-c ownership: you own them, release them with
 * z_string_drop, and they hold a gravestone on any error return.
 *
 * STORAGE OF THE PROGRAM'S. A time base and a transport of the program's
 * (wz_capi_c_time_base_new_in, wz_capi_c_transport_new_in) each lie in
 * storage the program gives, and the library takes no memory of its own
 * for one. The object's wz_capi_c_*_storage_size answers how many bytes:
 * one number for as long as the process runs, which another library may
 * answer otherwise, so ask it at run time. The storage may start at any
 * address and hold anything. Nothing it holds is read, so an object that
 * lies there still is written over and not refused: give storage again
 * only once it is free. The handle is the object's address, so moving the
 * handle moves nothing in the storage.
 *
 * The storage is free, to release or to give again, once the program's own
 * handle went with wz_capi_c_time_base_drop or wz_capi_c_transport_drop
 * and nothing else holds the object, whether its table has a drop or not.
 * Nothing of the library's reads the storage, calls the table's functions
 * or passes its context after that. What may hold an object, each until
 * the call named here has returned:
 *   a config given it, a clone of one too
 *                      z_config_drop, or the call that took the config: an
 *                      open leaves the hold to the session it opened, and
 *                      to nothing where it was refused
 *   a session on it    z_session_drop, called outside every callback of
 *                      the session's. z_close is not enough
 *   what else is named at the object, by the text of its WHO OWNS WHAT.
 * A session dropped inside a callback that a thread of the library's runs
 * holds the object until that thread has left the session. The table's
 * drop tells it, on that thread, and nothing does where the drop is NULL.
 *
 * The table's drop(context), a member of the table and not the handle's
 * wz_capi_c_*_drop, tells the same moment. Where it is not NULL it is
 * called once, by the thread whose call let go last and inside that call,
 * which may be any call named above or at the object. The storage and the
 * context are the program's from that call on, so it may release both
 * itself, or give the storage to another wz_capi_c_*_new_in. It calls no
 * other function of the library, and the program holds no lock it takes
 * around a call that may let go last. A wz_capi_c_*_new_in that was
 * refused does not call it.
 *
 * THREADS: every function here is safe to call from any thread. They
 * read immutable tables or borrow a config the caller is responsible
 * for not mutating concurrently. A thread that is inside a function of the
 * library must not be ended from outside (pthread_cancel,
 * TerminateThread): a session may then neither close nor be dropped.
 */

#ifndef WZ_CAPI_C_H
#define WZ_CAPI_C_H

#include <stddef.h>
#include <stdint.h>

/* For z_loaned_config_t, z_owned_string_t and z_result_t. This header
 * declares none of them: they are upstream's types and upstream's
 * header owns them. */
#include "zenoh.h"

#ifdef __cplusplus
extern "C" {
#endif

/* ------------------------------------------------------------------ *
 * THE REVISION OF THIS FUNCTION SET.
 *
 * WHAT THIS NUMBER IS ABOUT, which is narrower than the library: it
 * moves when the set of wz_capi_c_* symbols changes, or when the
 * memory rule stated above changes. It says NOTHING about the drop-in
 * z_* / zc_* / ze_* surface -- that is upstream zenoh-c's contract and
 * upstream's header declares it. A number minted here could only be a
 * second, disagreeing opinion about somebody else's ABI.
 *
 * HOW TO USE THE PAIR. The macro is what you COMPILED against; the
 * function is what you are RUNNING against. They differ only when a
 * build is linked to a library it was not compiled for, which is the
 * one failure a header cannot detect on its own:
 *
 *     if (wz_capi_c_abi_version() != WZ_CAPI_C_ABI_REVISION) { ... }
 *
 * Starts at 1: this function set had no revision before, so there is
 * no earlier number to be compatible with.
 *
 * WARNING: THIS PAIR IS NOT A FEATURE PROBE, and the check above is the wrong
 * shape for "does this library have function X".
 *
 * To test for ONE function, RESOLVE THE SYMBOL -- dlsym, or a weak
 * reference -- and branch on that. It observes the artifact; a number
 * only DECLARES something about it, and the two come apart:
 *
 *   - `== N` refuses a later library that still has the function,
 *     because the revision moves on any symbol-set change;
 *   - `>= N` is not a guarantee either, since a REMOVAL is an ABI event
 *     too and leaves the number above N;
 *   - neither actually asks the question.
 *
 * Use the revision to EXPLAIN an absence, not to predict a presence: on
 * a failed lookup, report the number so the message reads "library
 * reports revision R; that function arrives at R+1" instead of a bare
 * missing symbol. Resolve wz_capi_c_abi_version itself before calling
 * it on that path -- a library old enough to lack a function may
 * predate the version function as well, and a probe that crashes while
 * diagnosing is worse than the gap it was diagnosing.
 *
 * The two move together: no symbol is added to the library without
 * this number moving. A check of a built library is the worked example
 * of the paragraph above: read the symbol SET out of the BUILT library
 * and the number by CALLING it, and hold the two against each other
 * rather than infer one from the other.
 *
 * wz_capi_c_revision.h, which this header includes, defines the number;
 * a function added after the first revision says the revision that
 * brought it ("Since revision N").
 * ------------------------------------------------------------------ */

#include "wz_capi_c_revision.h"

/* The revision the LOADED library reports. See the block above for why
 * this exists beside the macro. */
int32_t wz_capi_c_abi_version(void);

/* ------------------------------------------------------------------ *
 * THE STRUCTS A PROGRAM SIZES. Each struct of this header whose first
 * member is struct_size is the program's: the program sets struct_size to
 * its sizeof of the struct before every call that takes one, for the
 * library to read or to write. A later revision adds a member at the end
 * of a struct and moves none, so a program built with an earlier header
 * is taken as it was built:
 *
 *   - a struct the library reads is read no further than its struct_size,
 *     and a member past it counts as not stated. One longer than this
 *     library's is taken where every byte past this library's struct is
 *     zero, and refused with WZ_CAPI_C_E_UNSUPPORTED where one is not,
 *     as is a reserved member that is not zero: zero a struct before you
 *     fill it, or let its _default function write it;
 *   - a struct the library writes is written no further than its
 *     struct_size, which the library then sets to the bytes it wrote;
 *   - a _default function writes no further than the struct_size it is
 *     handed, which it keeps;
 *   - a struct_size short of the base, the members the struct had when it
 *     took its size, is refused with Z_EINVAL and nothing is written; a
 *     _default function writes nothing then.
 *
 * Until revision @abi-revision(sized-structs-c) these had no struct_size,
 * and a program built with an earlier header must be built again:
 * wz_capi_c_segment_result_t, wz_capi_c_segment_put_options_t,
 * wz_capi_c_member_options_t, wz_capi_c_event_t,
 * wz_capi_c_lifecycle_words_t, wz_capi_c_lifecycle_read_t,
 * wz_capi_c_identity_t, wz_capi_c_entity_ext_t, wz_capi_c_publish_ext_t,
 * wz_capi_c_query_ext_t, wz_capi_c_offload_options_t,
 * wz_capi_c_offload_stats_t and wz_capi_c_time_base_t.
 * ------------------------------------------------------------------ */

/* ------------------------------------------------------------------ *
 * The layout report -- each type's footprint as this build lays it out.
 * ------------------------------------------------------------------ */

/* In builds with the `layout-doors` feature, which is OFF by default
 * (zenoh-c has no such functions; a program reads a type's size from its
 * header): a tool that compares this library's types with zenoh-c's
 * reads the report out of a build with it on.
 *
 * Write at most `cap` footprints through `out` (ignored when NULL) and
 * return how many this build has. A short buffer gets a truncated
 * prefix and a count saying so; it is never written past. */
size_t wz_capi_c_layout(size_t *out, size_t cap);

/* The name of layout entry `index`, or NULL past the end. */
const char *wz_capi_c_layout_name(size_t index);

/* ------------------------------------------------------------------ *
 * The honoured config keys -- which keys wz's JSON5 reader applies.
 *
 * TWO FUNCTIONS, AND THE FIRST IS NOT A COMPLETE ANSWER. The list below
 * is the exactly-named part of the surface, and a key absent from it has
 * more than one reason to be: `zext/limits/MAX_SUBSCRIPTIONS` is
 * honoured and unlisted,
 * `plugins/storage_manager/storages/<name>/key_expr` is read and not
 * acted on for every <name> an operator writes, and a misspelt key is
 * neither. Walking the list tells none of them apart.
 *
 * To classify a key -- which is what a tool reading somebody's config
 * document is doing -- ASK wz_capi_c_config_disposition. Use the list
 * when you want the set wz NAMES, for instance to diff two builds'
 * surfaces; use the predicate when you have a key and want the answer.
 *
 * In builds with the `config-surface` feature, which is OFF by default
 * (zenoh-c has no such functions; a program hands its document to
 * z_open): the tools that classify a document or compare two builds
 * read a build with it on.
 * ------------------------------------------------------------------ */

/* How many config keys THIS LIBRARY honours when reading a stock zenoh
 * config. A key whose reader is a capability the library was built
 * without is not counted: the traffic policy's keys in a build without
 * `interceptors`, transport/link/tls in one with no tls/ or quic/ link,
 * gateway/south in one without `router-node`. For such a key
 * wz_capi_c_config_disposition answers WZ_CAPI_C_CONFIG_NOT_IN_BUILD.
 * Nor is a key this library's sessions read and do not act on:
 * `plugins` in every build, routing/interests/timeout in one with
 * neither `liveliness-get` nor `router-node`, and
 * routing/router/linkstate/transport_weights in one without
 * `router-node`. For such a key wz_capi_c_config_disposition answers
 * WZ_CAPI_C_CONFIG_DECLARED_UNHONOURED. Since revision
 * @abi-revision(config-not-in-build). */
size_t wz_capi_c_config_honoured_count(void);

/* The name of honoured key `index`, or NULL past the end. Walk it until
 * NULL rather than trusting the count. */
const char *wz_capi_c_config_honoured(size_t index);

/* The four answers wz_capi_c_config_disposition writes. The numbers
 * are ABI; the fourth moved WZ_CAPI_C_ABI_REVISION to 15.
 *
 * HONOURED             writing this key changes what this build does.
 * DECLARED_UNHONOURED  this build reads a document carrying the key,
 *                      applies nothing from it, AND SAYS SO ON PURPOSE.
 * UNKNOWN              this build has NO STATEMENT about the key: a
 *                      misspelling, or surface upstream grew later.
 * NOT_IN_BUILD         wz honours the key in a library built with the
 *                      capability its reader belongs to, and this one
 *                      was built without it: a config stating an
 *                      instruction there does not open, one stating
 *                      upstream's default opens and applies nothing.
 *
 * DECLARED_UNHONOURED and UNKNOWN are the pair a boolean would merge,
 * and they are opposite advice to whoever wrote the key -- one is a
 * supported deployment, the other is a mistake in their file. */
typedef uint8_t wz_capi_c_config_disposition_t;
#define WZ_CAPI_C_CONFIG_HONOURED ((wz_capi_c_config_disposition_t)0)
#define WZ_CAPI_C_CONFIG_DECLARED_UNHONOURED ((wz_capi_c_config_disposition_t)1)
#define WZ_CAPI_C_CONFIG_UNKNOWN ((wz_capi_c_config_disposition_t)2)
#define WZ_CAPI_C_CONFIG_NOT_IN_BUILD ((wz_capi_c_config_disposition_t)3)

/* What this build says about the config key `path`, written through
 * `out` as one of the four above. `out` is a wz_capi_c_config_disposition_t,
 * one byte, since revision @abi-revision(config-disposition-one-byte-c):
 * declare the variable as one. An int32_t handed there draws a warning
 * alone, and three of its bytes keep what they held.
 *
 * `path` is NUL-terminated and uses `/` SEPARATORS --
 * "transport/unicast/max_sessions", not a dotted or JSON-pointer
 * spelling. Nothing is normalised on the way in: a separator this
 * function silently accepted would make a misspelling look like a key,
 * which is the one thing WZ_CAPI_C_CONFIG_UNKNOWN exists to keep
 * visible.
 *
 * Z_OK, or Z_ENULL for a null argument and Z_EPARSE for a path that is
 * not UTF-8. `*out` is set to WZ_CAPI_C_CONFIG_UNKNOWN before anything
 * else, so a caller that ignores the return reads "no statement" rather
 * than whatever was on its stack. */
z_result_t wz_capi_c_config_disposition(const char *path,
                                        wz_capi_c_config_disposition_t *out);

/* ------------------------------------------------------------------ *
 * Emitting and judging a config.
 *
 * All four read the z_owned_config_t you already built with
 * zc_config_from_file / zc_config_insert_json5 / z_config_default.
 * There is no second config type to keep in step.
 *
 * In builds with the `config-verdict` feature, which is off by default,
 * as zenoh-c has no such functions: these functions, the rows functions
 * and wz_capi_c_config_device_requires below. A build without it
 * exports none of them.
 * ------------------------------------------------------------------ */

/* Render the config a STOCK ZENOH NODE would have been started with,
 * as the JSON5 `zenohd -c` reads.
 *
 * NOT zc_config_to_string, which echoes back EXACTLY the keys YOU
 * stated and nothing else, less the key material (the *_base64 members)
 * and what else upstream writes in no document. This one RESOLVES them,
 * so the document it writes also carries every honoured key you never mentioned -- which
 * is what a real zenoh node would have run with. A caller writing a
 * file for zenohd wants this one; a caller echoing its own
 * configuration wants that one.
 *
 * (Both nest: upstream's zc_config_to_string emits a nested document
 * and refuses a flat one, so a flat emit would be a defect, not a
 * variant.)
 *
 * If you write the result to a file for `zenohd -c`, THE FILE MUST HAVE
 * A .json5, .json OR .yaml EXTENSION. zenoh dispatches its config
 * parser on the extension and panics on a file without one, before
 * reading a single byte -- so nothing about the text can hint at it.
 *
 * Z_OK, or Z_ENULL / Z_EPARSE. ON AN ERROR THE STRING CARRIES THE
 * REASON and names the key at fault, so the text is a config document
 * only when the return is Z_OK. Check it. */
z_result_t wz_capi_c_config_to_json5(const z_loaned_config_t *config,
                                     z_owned_string_t *out_config_string);

/* Every reason this config cannot work, ONE PER LINE, judged as a stock
 * zenohd would -- every link scheme zenoh carries is assumed available.
 *
 * A line is
 *
 *     <VariantName>: <a human-readable message>
 *
 * The NAME is the stable half: it moves only when the defect enum gains
 * or renames a variant, which is an ABI-visible event. The MESSAGE is
 * prose and may be reworded in any release. Branch on the name; show
 * the message.
 *
 * An empty string is a clean verdict ON A Z_OK RETURN, and only there:
 * a config that could not be READ returns Z_ENULL / Z_EPARSE and writes
 * the reason into the same string. An unchecked reader therefore sees a
 * defect it does not recognise rather than a clean bill, which is the
 * direction of that mistake worth having -- but check the return. */
z_result_t wz_capi_c_config_validate(const z_loaned_config_t *config,
                                     z_owned_string_t *out_defects);

/* wz_capi_c_config_validate, plus the one verdict that depends on who
 * is reading: an endpoint whose scheme THIS BUILD was not compiled with
 * collects ProtocolNotCompiledIn here and nothing there.
 *
 * A caller standing a wz node up from a config wants this; a caller
 * writing a config for a stock zenohd wants the other. The two are
 * separate functions rather than one function with a flag because the
 * question differs, not a parameter.
 *
 * Use wz_capi_c_config_link_scheme to find out what this build does
 * carry. */
z_result_t wz_capi_c_config_validate_for_build(const z_loaned_config_t *config,
                                               z_owned_string_t *out_defects);

/* What an open of this config would ask of the operating system
 * (revision @abi-revision(config-device-requires)), as ONE JSON object with
 * these keys:
 *
 *     {"requires": [...], "may_require": [...] or null, "unknown": [...]}
 *
 * requires is what every run of the config cannot go on without;
 * may_require is the rest a run may ask for, null when part of it has no
 * facility name, and unknown says why. The words are the manifest's
 * facility vocabulary. The config is read through the same plan z_open
 * runs, and is not consumed.
 *
 * Z_OK with the object, or the code z_open would refuse the config with,
 * the string then naming the refusal and its keys. */
z_result_t wz_capi_c_config_device_requires(const z_loaned_config_t *config,
                                            z_owned_string_t *out_requirement);

/* Every reason this SET of configs cannot work TOGETHER, one per line,
 * in the same <VariantName>: <message> form.
 *
 * The questions one config cannot answer: a node dialling an endpoint
 * nobody listens on, two nodes claiming one address, a set in which
 * nothing accepts. Each node would start cleanly and nothing would
 * attach.
 *
 * `configs` is an array of `count` loaned configs. A count of zero is a
 * valid question with an empty answer. A NULL `configs` with a non-zero
 * count is Z_ENULL. An element that is NULL or unreadable fails the
 * WHOLE call rather than being skipped -- a verdict over a subset is a
 * different verdict, and narrowing the set silently is how a green
 * answer stops meaning anything.
 *
 * This reads the set as CLOSED: "nobody listens on it" means nobody
 * HERE. For a set that attaches to a zenoh node you do not own, use the
 * function below -- a closed reading of a fragment reports every outward
 * dial as dangling. */
z_result_t wz_capi_c_config_validate_topology(const z_loaned_config_t *const *configs,
                                              size_t count,
                                              z_owned_string_t *out_defects);

/* The same question for a set that attaches to listeners YOU DO NOT
 * OWN -- a handful of nodes talking to a zenohd somebody else runs,
 * which is the most ordinary fragment there is.
 *
 * `external` is an array of `external_count` NUL-terminated endpoint
 * strings: the addresses of those outside nodes. Declaring them changes
 * three verdicts, and each is a real failure of a real deployment:
 *
 *   - a dial answered by a declared listener is no longer dangling;
 *   - a declaration ANSWERING NO DIAL is UnusedExternalListener: the
 *     deployment believes it attaches somewhere it does not;
 *   - a declaration the set ALREADY answers is ExternalShadowsListener,
 *     and one that does not parse is MalformedExternalListener.
 *
 * With `external_count` zero this is exactly the closed reading above.
 * A non-UTF-8 declaration is Z_EPARSE naming its index, rather than
 * being decoded lossily: an endpoint is matched by STRING, and a
 * replacement character would compare unequal to what you meant while
 * looking plausible in the report. */
z_result_t wz_capi_c_config_validate_topology_with_external(
    const z_loaned_config_t *const *configs,
    size_t count,
    const char *const *external,
    size_t external_count,
    z_owned_string_t *out_defects);

/* ------------------------------------------------------------------ *
 * The config verdict as ROWS. Revision @abi-revision(config-verdict-rows).
 *
 * The verdict functions above answer in lines,
 * `<VariantName>: <message>`, and a line is for a person. A caller that attaches each
 * reason to the config field it is about would have to parse the
 * message to find the key, and the message is prose that may be
 * reworded in any release. These functions answer in a TABLE instead,
 * read a column at a time from one owned handle.
 *
 * A verdict is a list of FINDINGS, one per defect (the count of lines
 * the string functions would have written), and a finding can point at
 * several places: Unreachable at the three keys that could have given a
 * node a peer, a listen collision at every node claiming the address.
 * So the table is FLAT: one ROW per (finding, place), the finding's own
 * columns repeated. Walk the rows for places; group them by
 * wz_capi_c_config_verdict_row_finding for defects.
 *
 * COLUMNS. variant and message are on every row. The other three are on
 * a row only when the finding has one, and their readers say so: they
 * return false, with an EMPTY view, when it has none.
 *
 *   variant   the stable name, the same one the string functions put
 *             before the colon. Branch on this.
 *   message   the prose. Show this.
 *   node      the node, under the name YOU gave it, else its `id`, else
 *             node[<index>]. Absent for a config judged on its own and
 *             for a declaration typed at argv.
 *   key       the config key path at fault, `/`-separated as zenoh
 *             spells it: transport/link/tx/batch_size. Absent when no
 *             key is at fault: the text was not JSON5, or the finding is
 *             about an endpoint declared at argv.
 *   endpoint  the endpoint the defect is about, as given.
 *
 * A REFUSAL IS A ROW. A config that cannot be READ returns the code its
 * string function returns (Z_EPARSE for a config the reader refuses,
 * Z_ENULL for none) AND the reason as rows, with the key at fault in
 * the key column when the refusal is about one. The set function
 * reports EVERY refusal in the call, not the first; the code is the
 * first's, and no verdict is produced while anything is refused. A
 * refusal is named as a defect is: OutOfRange, UnknownMode,
 * NestConflict and the rest of the reader's own for a config; NoConfig,
 * NoExternal, ExternalNotUtf8, NameNotUtf8 (Z_EPARSE) and NameEmpty
 * (Z_EINVAL) for an argument; NoRoom (WZ_CAPI_C_E_FULL) when the heap
 * had no room to read the config.
 *
 * MEMORY. The verdict is yours and is freed by
 * wz_capi_c_config_verdict_drop. It is written on EVERY path that can
 * write one, the refusing paths included, and holds a gravestone where
 * the function could not read its arguments at all (Z_ENULL for a NULL
 * array with a non-zero count). A NULL `out` is the one case with
 * nowhere to write. A z_view_string_t read from a verdict borrows from
 * it and is valid until it is dropped; nothing is copied to you.
 *
 * A heap with no room for the rows leaves a gravestone and never a part
 * of the table: WZ_CAPI_C_E_FULL for a verdict, and the refusal's own
 * code for a refusal. The string functions above do the same with their
 * string. WZ_CAPI_C_E_FULL and not Z_EINVAL since revision
 * @abi-revision(no-room-is-full-c).
 * ------------------------------------------------------------------ */

/* Owned / loaned / moved. One pointer each: wz's own types, with no
 * upstream footprint to match. */
typedef struct wz_capi_c_owned_config_verdict_t { void *_handle; } wz_capi_c_owned_config_verdict_t;
typedef struct wz_capi_c_loaned_config_verdict_t { void *_handle; } wz_capi_c_loaned_config_verdict_t;
typedef struct wz_capi_c_moved_config_verdict_t {
  wz_capi_c_owned_config_verdict_t _this;
} wz_capi_c_moved_config_verdict_t;

/* wz_capi_c_config_validate, in rows. A config that cannot be read
 * returns the code that function returns and ONE refusal row. */
z_result_t wz_capi_c_config_validate_rows(const z_loaned_config_t *config,
                                          wz_capi_c_owned_config_verdict_t *out);

/* wz_capi_c_config_validate_for_build, in rows: the same verdict plus
 * ProtocolNotCompiledIn for a scheme this build lacks. */
z_result_t wz_capi_c_config_validate_for_build_rows(
    const z_loaned_config_t *config,
    wz_capi_c_owned_config_verdict_t *out);

/* wz_capi_c_config_validate_topology_with_external, in rows and with
 * YOUR names for the nodes.
 *
 * `names` is NULL, or an array of `count` entries, each NULL or a
 * NUL-terminated, non-empty UTF-8 name. A NULL array or entry leaves that
 * node to its default name. A name is a label and not an identity: two
 * nodes given one name are still two nodes. `external` is NULL or an
 * array of `external_count` NUL-terminated UTF-8 endpoints, as for the
 * function above; zero of them is the closed reading. */
z_result_t wz_capi_c_config_validate_topology_rows(
    const z_loaned_config_t *const *configs,
    const char *const *names,
    size_t count,
    const char *const *external,
    size_t external_count,
    wz_capi_c_owned_config_verdict_t *out);

/* How many rows the verdict has; 0 for a NULL verdict. */
size_t wz_capi_c_config_verdict_len(const wz_capi_c_loaned_config_verdict_t *this_);
/* How many findings: the count of defects. 0 for a NULL verdict. */
size_t wz_capi_c_config_verdict_finding_count(
    const wz_capi_c_loaned_config_verdict_t *this_);
/* Which finding row `index` belongs to, counted from 0 in reporting
 * order. Rows of one finding are adjacent and share it. Z_ENULL for a
 * NULL verdict or `out`, Z_EINVAL for an index past the end. */
z_result_t wz_capi_c_config_verdict_row_finding(
    const wz_capi_c_loaned_config_verdict_t *this_, size_t index, size_t *out);

/* The variant name and the prose, on every row. Z_ENULL / Z_EINVAL as
 * above, with an empty view. */
z_result_t wz_capi_c_config_verdict_row_variant(
    const wz_capi_c_loaned_config_verdict_t *this_, size_t index,
    z_view_string_t *out);
z_result_t wz_capi_c_config_verdict_row_message(
    const wz_capi_c_loaned_config_verdict_t *this_, size_t index,
    z_view_string_t *out);

/* The columns a row may lack: false, with an empty view, when this row
 * has no value (or the verdict or index is not valid). */
bool wz_capi_c_config_verdict_row_node(
    const wz_capi_c_loaned_config_verdict_t *this_, size_t index,
    z_view_string_t *out);
bool wz_capi_c_config_verdict_row_key(
    const wz_capi_c_loaned_config_verdict_t *this_, size_t index,
    z_view_string_t *out);
bool wz_capi_c_config_verdict_row_endpoint(
    const wz_capi_c_loaned_config_verdict_t *this_, size_t index,
    z_view_string_t *out);

const wz_capi_c_loaned_config_verdict_t *wz_capi_c_config_verdict_loan(
    const wz_capi_c_owned_config_verdict_t *this_);
/* Release the verdict and every view read from it. A second drop is a
 * no-op. */
void wz_capi_c_config_verdict_drop(wz_capi_c_moved_config_verdict_t *this_);
void wz_capi_c_internal_config_verdict_null(wz_capi_c_owned_config_verdict_t *this_);
bool wz_capi_c_internal_config_verdict_check(
    const wz_capi_c_owned_config_verdict_t *this_);

/* ------------------------------------------------------------------ *
 * What a config's access control decides
 * (revision @abi-revision(config-acl-verdicts)).
 *
 * In builds with `config-verdict` and `interceptors`, both ON by
 * default. A build without either exports no such function.
 *
 * WHAT IT ANSWERS. For each message you describe, whether the
 * access_control of `config` lets it through, which rule decided, and
 * when the answer depends on something about the sender you did not
 * state, what that is. The verdict is the one a node opened from the same
 * config enforces: the config is read as wz_capi_c_config_validate_rows
 * reads it, access_control is compiled as the node's enforcer compiles it,
 * and every answer is that enforcer's own decision, not a second reading
 * of the rules.
 *
 * WHICH ZENOH. access_control is read in the layout of one zenoh release,
 * the one this library is built against, and the answers NAME it in
 * `zenoh_layout` (below): `rules`, `subjects` and `policies` joined by
 * id, with `enabled` and `default_permission`. That layout has no other
 * version here. A config that states a key or a member that release does not
 * have is refused, as that release's zenohd refuses it, so a config written
 * for another layout is refused rather than misjudged. Compare
 * `zenoh_layout` with the release your configs are written for rather than
 * reading a number from this comment: it is taken from the one constant the
 * library states that release by.
 *
 * THE QUESTIONS. `questions_json` is a NUL-terminated JSON5 (so also
 * JSON) list, one object per message:
 *
 *   flow              required. "ingress" (a message arriving at the
 *                     node) or "egress" (one the node sends).
 *   message           required. One of upstream's access control message
 *                     names: put, delete, declare_subscriber, query,
 *                     declare_queryable, reply, liveliness_token,
 *                     declare_liveliness_subscriber, liveliness_query.
 *   key_expr          required. The message's key expression.
 *
 * and, for the sender, only what you know. A member LEFT OUT is unknown;
 * a member stated as null is known to be absent:
 *
 *   zid               the peer's zid, lowercase hex as zenoh spells it.
 *                     null: a link the node could not attribute to any
 *                     peer, which only rules naming no zid govern.
 *   link_protocol     the protocol of the link, as access_control's
 *                     `link_protocols` spells it (tcp, udp, tls, quic, ...).
 *                     It cannot be null: every link has one.
 *   interfaces        a list of the interface names the link sits on.
 *                     []: a link on no interface (a unix socket, a pipe).
 *   username          the name the peer authenticated with. null: none.
 *   cert_common_name  the common name of the peer's certificate.
 *                     null: none.
 *
 * Any other member is refused.
 *
 * THE ANSWERS. On Z_OK `out_answers` holds one JSON document:
 *
 *   {"document":{"name":"acl_verdicts","revision":1},
 *    "zenoh_layout":"<major>.<minor>.<patch>",
 *    "enabled":true,"default_permission":"deny","answers":[
 *     {"permission":"allow",
 *      "decided_by":[{"kind":"rule","rule":"r1","subject":"s1",
 *                     "policy":"p1","policy_index":0}],
 *      "needs":[],"exhaustive":true}, ...]}
 *
 *   document      the document's name and revision, the envelope every
 *                 document of the dissect library opens with: a key renamed
 *                 or removed moves the revision, so read by name and check
 *                 it. "revision":1 is the shape described here.
 *   zenoh_layout  the zenoh release whose config layout the questions were
 *                 put to, as a version string.
 *
 * `answers` is in the order of the questions.
 *
 *   permission   "allow" or "deny". null when it depends on a member you
 *                left out (see needs).
 *   decided_by   what decided, one entry per distinct answer:
 *                  {"kind":"rule", ...}  a rule. `rule`, `subject` and
 *                      `policy` are the ids in access_control/rules,
 *                      /subjects and /policies; a policy has no id unless
 *                      the config gives it one, so `policy` may be null
 *                      and `policy_index` is its position in the list.
 *                  {"kind":"default"}  no rule decided, so
 *                      default_permission did. A rule that only repeats
 *                      the default (an allow under an allow default) is
 *                      not consulted, as the enforcer does not consult it.
 *                  {"kind":"disabled"}  access_control/enabled is false
 *                      (zenoh's default), so no enforcer is installed and
 *                      nothing is refused; "enabled" says so too.
 *                A deny rule is checked before anything else, and the
 *                first one that applies decides. Under a deny default the
 *                first allow rule that applies decides.
 *   needs        the members you left out whose value changes the answer
 *                (the permission, or the rule that decides it): "zid",
 *                "link_protocol", "interfaces", "username",
 *                "cert_common_name". Every value a rule could tell apart
 *                was tried, so [] means the answer is the same whatever
 *                they are; when the permission alone is settled,
 *                decided_by lists every rule that can decide it.
 *   exhaustive   false only when the values to try outnumber 65536
 *                combinations; then permission is null, decided_by is
 *                empty, and needs lists every member that had several
 *                values to try. State more of the sender to narrow it.
 *
 * REFUSALS ARE THE VERDICT'S ROWS. `out_refusals` is the owned verdict
 * of the rows functions above, read with the same accessors and freed
 * with wz_capi_c_config_verdict_drop. On Z_OK it holds no rows.
 * Otherwise the function returns the FIRST refusal's code, writes an
 * empty `out_answers`, and reports EVERY refusal in the call as a row:
 *
 *   - a config that cannot be read: the code and the row
 *     wz_capi_c_config_validate_rows gives for it;
 *   - an access_control that reads and cannot become a policy (a policy
 *     naming a rule or subject no entry defines, an id given twice, a blank
 *     username, ...): Z_EPARSE, the row named after the reason
 *     (UnknownRule, DuplicateId, ...), its key the list at fault;
 *   - questions that cannot be read: NoQuestions (Z_ENULL),
 *     QuestionsNotUtf8, QuestionsNotJson5, QuestionsNotAList, and per
 *     question QuestionNotAnObject, QuestionMemberMissing,
 *     QuestionMemberUnknown and QuestionMemberInvalid (Z_EPARSE), whose
 *     message starts "question <index>:" and which carry no key.
 *
 * MEMORY. Both outputs are yours and are written on every path that can
 * write them, a gravestone first. Z_ENULL when either is NULL, with the
 * other left as a gravestone. */
z_result_t wz_capi_c_config_acl_verdicts(const z_loaned_config_t *config,
                                         const char *questions_json,
                                         z_owned_string_t *out_answers,
                                         wz_capi_c_owned_config_verdict_t *out_refusals);

/* ------------------------------------------------------------------ *
 * Link schemes: what this build carries, and what stock zenoh does.
 *
 * Both lists are needed and neither implies the other. Their DIFFERENCE
 * is exactly the set of endpoints a stock zenohd would accept and this
 * build would refuse -- the population
 * wz_capi_c_config_validate_for_build discriminates on. A consumer
 * holding one list cannot compute it.
 * ------------------------------------------------------------------ */

/* How many link schemes THIS BUILD can bind and dial. */
size_t wz_capi_c_config_link_scheme_count(void);

/* The name of this build's link scheme `index`, or NULL past the end. */
const char *wz_capi_c_config_link_scheme(size_t index);

/* How many link schemes STOCK ZENOH carries. */
size_t wz_capi_c_config_zenoh_link_scheme_count(void);

/* The name of stock zenoh's link scheme `index`, or NULL past the
 * end. */
const char *wz_capi_c_config_zenoh_link_scheme(size_t index);

/* ------------------------------------------------------------------ *
 * The sending side of an end-to-end protected message
 * (revision @abi-revision(e2e-sender)).
 * Present in a build with the `e2e-sender` feature, which is off by
 * default: it is wz's own surface, with no upstream zenoh-c
 * counterpart to be a drop-in for.
 *
 * WHAT IT IS FOR. A process that stays up and repeats a message must
 * advance the message's counter on every send. wz_dissect_e2e_wrap (in
 * the dissect library) builds one frame from values you write, the
 * counter among them, and a caller that numbers its own frames keeps
 * using it. This sender keeps the counter instead, so the rule for when
 * it advances is in one place. The frame comes out of the same writer,
 * so the two libraries cannot disagree about a header.
 *
 * ONE SENDER PER MESSAGE. Two messages that share a profile keep two
 * senders and so two counters; a periodic message is one sender called
 * again and again. One handle may be used from several threads: the
 * counter and the frame are taken under one lock, so two calls get two
 * values.
 *
 * THE COUNTER.
 *  - wz_capi_c_e2e_sender_new takes the value the FIRST frame carries.
 *    A process restarted on reconnect passes it again.
 *  - A frame that is built carries the next value, and the next value
 *    moves by one. A frame that is refused builds nothing and consumes
 *    no value.
 *  - The counter does NOT wrap by default. The frame that carries the
 *    largest value the counter field holds is built, and the next call
 *    is refused, with a reason that names the field and the value.
 *    WZ_CAPI_C_E2E_ROLLOVER_WRAP counts on from zero instead, and is
 *    chosen by name.
 *  - A start value that does not fit the field is refused by the first
 *    frame, like any value that does not fit, and consumes nothing.
 *  - The values text must NOT state the counter field; a text that does
 *    is refused, because there is no rule for which would win.
 *
 * REFUSALS ARE DOCUMENTS. As for every document function in the dissect
 * library, a text this library was handed and refused is a successful
 * diagnosis: wz_capi_c_e2e_sender_wrap returns Z_OK and writes the
 * e2e_wrap document, with "ok":false, the reason and the place. The
 * return value says whether the call was well formed; the document says
 * whether a frame was built, and its "frame" is the frame as lowercase
 * hex. The constructor is the exception: a sender that does not exist
 * cannot be handed back, so a profile that is not one is Z_EPARSE with
 * the same kind of document in `refusal`.
 *
 * The profile and the values text are those of wz_dissect_e2e_wrap,
 * described in wz_dissect.h, with one difference: the sender writes the
 * counter field the profile names.
 * ------------------------------------------------------------------ */

/* What the counter does after the frame that carried its largest value. One
 * byte since revision @abi-revision(one-type-each-family-c). */
typedef uint8_t wz_capi_c_e2e_rollover_t;
#define WZ_CAPI_C_E2E_ROLLOVER_REFUSE ((wz_capi_c_e2e_rollover_t)0)
#define WZ_CAPI_C_E2E_ROLLOVER_WRAP ((wz_capi_c_e2e_rollover_t)1)

typedef struct wz_capi_c_owned_e2e_sender_t { void *_handle; } wz_capi_c_owned_e2e_sender_t;
typedef struct wz_capi_c_loaned_e2e_sender_t { void *_handle; } wz_capi_c_loaned_e2e_sender_t;
typedef struct wz_capi_c_moved_e2e_sender_t { wz_capi_c_owned_e2e_sender_t _this; } wz_capi_c_moved_e2e_sender_t;

/* A sender for the message `profile_json` describes, whose first frame
 * carries `first_counter`. `this_` holds a gravestone on every error.
 * `refusal` may be NULL; when it is not, it is empty on success and on
 * Z_EPARSE holds the document that says why the profile was refused.
 * Z_ENULL for a null `this_` or `profile_json`, Z_EINVAL for text that
 * is not UTF-8 or a `rollover` this library does not know, Z_EPARSE for
 * a profile that is not one. */
z_result_t wz_capi_c_e2e_sender_new(wz_capi_c_owned_e2e_sender_t *this_,
                                    const char *profile_json,
                                    uint64_t first_counter,
                                    wz_capi_c_e2e_rollover_t rollover,
                                    z_owned_string_t *refusal);

/* Build the next frame of the message. `values_json` holds every header
 * field the sender and the mechanism do not supply, and may carry the
 * body as an "@body" member; `payload` is the body already serialized
 * (NULL only when `payload_len` is 0), and giving a body both ways is a
 * refusal. Z_OK for any call that was well formed, whether or not a
 * frame was built: read "ok" in the document. A frame that is not built
 * consumes no counter value. `out` holds a gravestone on every error
 * return. Z_ENULL for a null argument, Z_EINVAL for text that is not
 * UTF-8, WZ_CAPI_C_E_FULL when the heap has no room for the document,
 * whose frame then used its counter value. */
z_result_t wz_capi_c_e2e_sender_wrap(
    const wz_capi_c_loaned_e2e_sender_t *this_, const char *values_json,
    const uint8_t *payload, size_t payload_len, z_owned_string_t *out);

/* The value the next frame carries. false, and nothing written, when
 * the largest value was sent and the sender does not wrap, or when an
 * argument is null. */
bool wz_capi_c_e2e_sender_next(const wz_capi_c_loaned_e2e_sender_t *this_,
                               uint64_t *out);

/* Make `value` the one the next frame carries. A value past the counter
 * field's width is accepted here and refused by the frame, as a start
 * value is. Z_ENULL for a null or empty handle. */
z_result_t wz_capi_c_e2e_sender_set(
    const wz_capi_c_loaned_e2e_sender_t *this_, uint64_t value);

const wz_capi_c_loaned_e2e_sender_t *wz_capi_c_e2e_sender_loan(
    const wz_capi_c_owned_e2e_sender_t *this_);
void wz_capi_c_e2e_sender_drop(wz_capi_c_moved_e2e_sender_t *this_);
void wz_capi_c_internal_e2e_sender_null(wz_capi_c_owned_e2e_sender_t *this_);
bool wz_capi_c_internal_e2e_sender_check(
    const wz_capi_c_owned_e2e_sender_t *this_);

/* ------------------------------------------------------------------ *
 * The sender of a declared segment profile
 * (revision @abi-revision(segment-sender)).
 *
 * In builds with the `segment-sender` feature, which is OFF by default
 * (zenoh-c has no such functions): a participant that sends to a
 * deployment which splits its large messages builds the library with it
 * on.
 *
 * WHAT IT IS FOR. Some deployments cut a message larger than they put in
 * one sample into pieces, each an ordinary sample on the message's own
 * key whose payload is a small header (where the chunk sits, how large
 * the whole is, which transfer it belongs to, a check value) and the
 * chunk. The dissect library joins such pieces by a segment profile the
 * caller declares (wz_dissect.h). This sender writes them, from the SAME
 * profile text, by the reader's own field layout and CRC rule, so the
 * two cannot disagree about a header.
 *
 * WHO WRITES WHICH FIELD. A field with "equals" holds that value; the
 * transfer field is the sender's number; the total and offset fields are
 * the message's length and where each chunk starts; the crc field is the
 * CRC the profile's "cover" list describes. Every other field (the
 * "stream" fields among them) is the caller's, stated once in
 * `values_json` as a JSON object keyed by field name, e.g.
 * {"session": 305419896} or {"session": "0x12345678"}. Leaving one out,
 * or stating one the profile or the mechanism writes, is refused. A
 * deployment that draws its stream value at random expects the caller to
 * draw it.
 *
 * THE TRANSFER NUMBER. The first message carries `first_transfer`, each
 * after it the next value. A message refused before any piece consumes no
 * number; a message whose first piece went out has used its number, even
 * if a later piece did not. The number does NOT wrap by default: after
 * the largest value the field holds, the next message is refused.
 * WZ_CAPI_C_SEGMENT_ROLLOVER_RESTART goes back to `first_transfer`
 * instead, which states "never 0, wrap to 1" (first value 1, restarting).
 *
 * ONE SENDER PER STREAM. A message's pieces are written and handed on
 * under one lock, so two messages on one sender never interleave. Two
 * senders that share the caller's stream values on one key do interleave,
 * and a reader drops a transfer whose pieces interleave with another's.
 * A split callback must not call its own sender.
 * ------------------------------------------------------------------ */

/* One byte since revision @abi-revision(one-type-each-family-c). */
typedef uint8_t wz_capi_c_segment_rollover_t;
#define WZ_CAPI_C_SEGMENT_ROLLOVER_REFUSE ((wz_capi_c_segment_rollover_t)0)
#define WZ_CAPI_C_SEGMENT_ROLLOVER_RESTART ((wz_capi_c_segment_rollover_t)1)

typedef struct wz_capi_c_owned_segment_sender_t { void *_handle; } wz_capi_c_owned_segment_sender_t;
typedef struct wz_capi_c_loaned_segment_sender_t { void *_handle; } wz_capi_c_loaned_segment_sender_t;
typedef struct wz_capi_c_moved_segment_sender_t { wz_capi_c_owned_segment_sender_t _this; } wz_capi_c_moved_segment_sender_t;

/* How far one put or split went: the transfer number the pieces carried
 * (0 when the message was refused), how many pieces the message was cut
 * into (0 when refused), and how many went out. 32 bytes on a 64-bit
 * target, 24 on a 32-bit one. */
typedef struct wz_capi_c_segment_result_t {
  size_t struct_size; /* sizeof this struct, set by the program */
#if SIZE_MAX == 0xFFFFFFFFu
  uint32_t reserved_size; /* zero; struct_size takes 8 bytes on every target */
#endif
  uint64_t transfer;
  size_t pieces;
  size_t sent;
} wz_capi_c_segment_result_t;

/* The timestamp every piece of a put carries, BORROWED for the call;
 * NULL for none. 16 bytes on a 64-bit target, 8 on a 32-bit one. */
typedef struct wz_capi_c_segment_put_options_t {
  size_t struct_size; /* sizeof this struct, set by the program */
  const z_timestamp_t *timestamp;
} wz_capi_c_segment_put_options_t;

/* What a split hands each piece to. Anything but Z_OK stops the split,
 * which returns it. `piece` is valid only during the call. The context is
 * last since revision @abi-revision(segment-piece-context-last-c). */
typedef z_result_t (*wz_capi_c_segment_piece_fn)(const uint8_t *piece,
                                                 size_t len, void *context);

/* A sender for the profile `profile_json` describes, with the caller's
 * fields in `values_json`, whose first message carries `first_transfer`.
 * `this_` holds a gravestone on every error. `refusal` may be NULL; when
 * it is not, it is empty on success and on Z_EPARSE says why, beginning
 * "profile" or "values" and naming the place. Z_ENULL for a null
 * argument, Z_EINVAL for text that is not UTF-8 or an unknown
 * `rollover`, Z_EPARSE for a profile or values text that is refused,
 * WZ_CAPI_C_E_FULL when the heap has no room for the sender. A reason
 * the heap has no room for is not told: `refusal` is then null, here
 * and from the two functions that send. */
z_result_t wz_capi_c_segment_sender_new(
    wz_capi_c_owned_segment_sender_t *this_, const char *profile_json,
    const char *values_json, uint64_t first_transfer,
    wz_capi_c_segment_rollover_t rollover, z_owned_string_t *refusal);

/* Write the default options, no timestamp, no further than struct_size. */
void wz_capi_c_segment_put_options_default(
    wz_capi_c_segment_put_options_t *this_);

/* Cut `message` into chunks of `chunk_bytes` and put each piece on
 * `publisher`, in order (`options` may be NULL). `result` and `refusal`
 * may be NULL. Z_OK when every piece was put; Z_EINVAL when the message
 * was refused before any piece (`refusal` says why, no number used), and
 * WZ_CAPI_C_E_FULL when it was the heap that had no room for its pieces;
 * the failing put's code, after `result->sent` pieces, when one failed
 * (the number is used); Z_ENULL for a null sender, publisher, or message with
 * a length. A piece one peer took and another missed does not stop the
 * message, which the peers that took it join from every piece: the code
 * of the first such piece is answered once every piece was put, with
 * `result->sent` equal to `result->pieces`. Options or a result whose
 * struct_size is short of the base are Z_EINVAL, and options with a member
 * set that this library does not have WZ_CAPI_C_E_UNSUPPORTED: nothing is
 * put then and no number used, and `refusal` is empty. */
z_result_t wz_capi_c_segment_sender_put(
    const wz_capi_c_loaned_segment_sender_t *this_,
    const z_loaned_publisher_t *publisher, const uint8_t *message,
    size_t len, size_t chunk_bytes,
    const wz_capi_c_segment_put_options_t *options,
    wz_capi_c_segment_result_t *result, z_owned_string_t *refusal);

/* As wz_capi_c_segment_sender_put, but each piece is handed to `emit`
 * with `context` instead of put: for a caller that sends the pieces some
 * other way, as the replies of a query for instance. Returns what `emit`
 * returned when it stopped the split; Z_ENULL for a null `emit`. */
z_result_t wz_capi_c_segment_sender_split(
    const wz_capi_c_loaned_segment_sender_t *this_, const uint8_t *message,
    size_t len, size_t chunk_bytes, wz_capi_c_segment_piece_fn emit,
    void *context, wz_capi_c_segment_result_t *result,
    z_owned_string_t *refusal);

/* The number the next message carries. false, and nothing written, when
 * the largest was sent and the sender does not restart, or when an
 * argument is null. */
bool wz_capi_c_segment_sender_next(
    const wz_capi_c_loaned_segment_sender_t *this_, uint64_t *out);

/* Make `value` the number the next message carries. A value past the
 * transfer field's width is refused by the next message, as a first
 * number is. Z_ENULL for a null or empty handle. */
z_result_t wz_capi_c_segment_sender_set(
    const wz_capi_c_loaned_segment_sender_t *this_, uint64_t value);

const wz_capi_c_loaned_segment_sender_t *wz_capi_c_segment_sender_loan(
    const wz_capi_c_owned_segment_sender_t *this_);
void wz_capi_c_segment_sender_drop(wz_capi_c_moved_segment_sender_t *this_);
void wz_capi_c_internal_segment_sender_null(
    wz_capi_c_owned_segment_sender_t *this_);
bool wz_capi_c_internal_segment_sender_check(
    const wz_capi_c_owned_segment_sender_t *this_);

/* ------------------------------------------------------------------ *
 * What one message may weigh (revision @abi-revision(message-size-limit)).
 *
 * A z_put, z_delete, z_publisher_put or z_publisher_delete whose message
 * is larger than this session sends is refused BEFORE anything leaves,
 * with WZ_CAPI_C_E_VALUE_TOO_LARGE rather than the Z_EINVAL it used to
 * share with every other refusal. A refused message uses no sequence
 * number: the next value goes out as if this one had not been asked, and
 * the session carries on. The same code answers a key the codec cannot
 * carry. The number is outside zenoh-c's Z_E* range, so no upstream code
 * can take it.
 * ------------------------------------------------------------------ */

#define WZ_CAPI_C_E_VALUE_TOO_LARGE (-100)

/* The most bytes of ONE encoded message this session sends, through
 * `out`. The count is the whole network message (header, key,
 * extensions, payload and their headers), so a value is a little smaller
 * than it, by the key and a few tens of bytes: use the number to say a
 * limit and to size values, and the code above to know a particular put
 * was over. SIZE_MAX says the session refuses no message for its size,
 * which is this build's answer (a peer still drops a message past its own
 * transport/link/rx/max_message_size). Z_ENULL for a null or closed
 * `session` or a null `out`. */
z_result_t wz_capi_c_session_max_message_bytes(const z_loaned_session_t *session,
                                               size_t *out);

/* ------------------------------------------------------------------ *
 * A timestamp stated by a publisher's write (revision
 * @abi-revision(timed-put-c)).
 *
 * On a session whose policy entity-timestamp-opt-in is on, a
 * z_publisher_put or z_publisher_delete whose options state a timestamp
 * is refused with Z_EUNAVAILABLE BEFORE anything leaves: the policy lets
 * a publisher write with a time only where it was declared to stamp, and
 * zenoh-c declares none that is. One that states no timestamp is sent,
 * and z_put and z_delete of the session are not asked. The policy is off
 * where nothing turns it on, and then the time stated is the one sent,
 * as zenoh-c sends it.
 * ------------------------------------------------------------------ */

/* ------------------------------------------------------------------ *
 * Group membership: zenoh-ext's Group / Member / GroupEvent. Revision
 * @abi-revision(group-membership). Present only where
 * Z_FEATURE_UNSTABLE_API is, as every ze_ function is: upstream marks zenoh-ext's group unstable; and only in a
 * build with the `group` feature, which is off by default, as zenoh-c
 * has no group surface.
 *
 * WHY wz_capi_c_ AND NOT ze_. Upstream zenoh-c has NO group surface
 * in the release this library is built against, so there is no ze_
 * name to be a drop-in for, and a ze_ name wz invented would be a
 * guess about a symbol upstream has not defined -- a wrong guess is a
 * drop-in symbol with the wrong meaning, which is worse than none.
 *
 * THE NAMING RULE. Each name here is what zenoh-c's own convention
 * for its zenoh-ext surface (the ze_advanced_* family) produces for
 * the zenoh API's item, with ze_ spelt wz_capi_c_ (and ZE_ as WZ_CAPI_C_):
 *
 *   type T         ze_{owned,loaned,moved}_<t>_t, ze_<t>_loan,
 *                  ze_<t>_drop, a clone as z_<t>_clone is named,
 *                  ze_internal_<t>_null / _check
 *   method m of T  ze_<t>_<m>(object, ...); a constructor takes its
 *                  out-parameter first: join of Group is
 *                  wz_capi_c_group_join
 *   builder        ze_<t>_options_t + ze_<t>_options_default
 *   stream result  a ze_closure_<item> callback, as zenoh-c does
 *   enum E         ze_<e>_t with ZE_<E>_<VARIANT>
 *
 * So when upstream ships the surface, a caller renames wz_capi_c_ to
 * ze_ and the rest should match. The least certain names are the
 * member field readers (info, lease_ms, liveliness, refresh_ratio)
 * and the group_event readers: upstream keeps those fields private or
 * unpacks events with `match`, so those names apply the rule to a
 * FIELD rather than to a method upstream has.
 *
 * ONE C SESSION, ONE GROUP. A wz session reaches its peers through one
 * link each; the group you join is joined over every one of them and
 * over the session itself, and what these functions report is the
 * union: a member reached through two links is ONE member, and JOIN /
 * LEAVE / LEASE_EXPIRED fire when it enters or leaves the union. A
 * member only a lost link could see is reported LEASE_EXPIRED when that
 * link goes, not one lease later as upstream would. Other groups joined
 * on the same session see each other.
 *
 * STRINGS. A z_view_string_t written here borrows from the object it
 * was read from and is valid while that object is.
 *
 * THREADS. The event closure runs on a library thread, never on the
 * thread that called a function, and never twice at once for one group.
 * From inside it you may read the view, the size, the leader and any
 * member; wz_capi_c_group_subscribe answers Z_EBUSY_MUTEX there, and
 * wz_capi_c_group_wait_for_view_size answers at once rather than
 * waiting on a delivery the callback itself is holding up.
 * ------------------------------------------------------------------ */

#if defined(Z_FEATURE_UNSTABLE_API)

/* zenoh-ext MemberLiveliness. */
typedef uint8_t wz_capi_c_member_liveliness_t;
#define WZ_CAPI_C_MEMBER_LIVELINESS_AUTO ((wz_capi_c_member_liveliness_t)0)
#define WZ_CAPI_C_MEMBER_LIVELINESS_MANUAL ((wz_capi_c_member_liveliness_t)1)

/* zenoh-ext GroupEvent's variants. NEW_LEADER is declared and never
 * sent, upstream and here alike. */
typedef uint8_t wz_capi_c_group_event_kind_t;
#define WZ_CAPI_C_GROUP_EVENT_KIND_JOIN ((wz_capi_c_group_event_kind_t)0)
#define WZ_CAPI_C_GROUP_EVENT_KIND_LEAVE ((wz_capi_c_group_event_kind_t)1)
#define WZ_CAPI_C_GROUP_EVENT_KIND_LEASE_EXPIRED ((wz_capi_c_group_event_kind_t)2)
#define WZ_CAPI_C_GROUP_EVENT_KIND_NEW_LEADER ((wz_capi_c_group_event_kind_t)3)

/* Owned / loaned / moved. One pointer each: wz's own types, with no
 * upstream footprint to match. */
typedef struct wz_capi_c_owned_member_t { void *_handle; } wz_capi_c_owned_member_t;
typedef struct wz_capi_c_loaned_member_t { void *_handle; } wz_capi_c_loaned_member_t;
typedef struct wz_capi_c_moved_member_t { wz_capi_c_owned_member_t _this; } wz_capi_c_moved_member_t;
typedef struct wz_capi_c_owned_group_t { void *_handle; } wz_capi_c_owned_group_t;
typedef struct wz_capi_c_loaned_group_t { void *_handle; } wz_capi_c_loaned_group_t;
typedef struct wz_capi_c_moved_group_t { wz_capi_c_owned_group_t _this; } wz_capi_c_moved_group_t;

/* An event, lent to the event closure for the length of one call. */
typedef struct wz_capi_c_loaned_group_event_t wz_capi_c_loaned_group_event_t;

typedef struct wz_capi_c_owned_closure_member_t {
  void *_context;
  void (*_call)(const wz_capi_c_loaned_member_t *member, void *context);
  void (*_drop)(void *context);
} wz_capi_c_owned_closure_member_t;
typedef wz_capi_c_owned_closure_member_t wz_capi_c_loaned_closure_member_t;
typedef struct wz_capi_c_moved_closure_member_t {
  wz_capi_c_owned_closure_member_t _this;
} wz_capi_c_moved_closure_member_t;

typedef struct wz_capi_c_owned_closure_group_event_t {
  void *_context;
  void (*_call)(const wz_capi_c_loaned_group_event_t *event, void *context);
  void (*_drop)(void *context);
} wz_capi_c_owned_closure_group_event_t;
typedef wz_capi_c_owned_closure_group_event_t wz_capi_c_loaned_closure_group_event_t;
typedef struct wz_capi_c_moved_closure_group_event_t {
  wz_capi_c_owned_closure_group_event_t _this;
} wz_capi_c_moved_closure_group_event_t;

/* zenoh-ext Member's builder. `info` is consumed by
 * wz_capi_c_member_new on every path but that of a struct_size short of
 * the base; NULL for none. 40 bytes on a 64-bit target, 32 on a 32-bit
 * one. liveliness is one byte, after priority, since revision
 * @abi-revision(member-liveliness-one-byte-c). */
typedef struct wz_capi_c_member_options_t {
  size_t struct_size; /* sizeof this struct, set by the program */
  z_moved_string_t *info;
  uint64_t lease_ms;
  float refresh_ratio;
  z_priority_t priority;
  wz_capi_c_member_liveliness_t liveliness;
  uint8_t reserved[7]; /* zero */
} wz_capi_c_member_options_t;

/* The defaults of upstream's Member: no info, an 18 s lease refreshed
 * at 0.75 of it, AUTO liveliness, Z_PRIORITY_DATA_HIGH; written no further
 * than struct_size. */
void wz_capi_c_member_options_default(wz_capi_c_member_options_t *this_);

/* Make a member of this id; NULL options are the defaults.
 * Z_EINVAL for an id with a wildcard (upstream refuses it too), an
 * info that is not UTF-8, an unknown liveliness, a priority outside 1 to
 * 7, or a struct_size short of the base; WZ_CAPI_C_E_FULL when the heap
 * has no room to copy the info; WZ_CAPI_C_E_UNSUPPORTED for a reserved
 * member that is not zero, or a member set that this library does not
 * have. */
z_result_t wz_capi_c_member_new(wz_capi_c_owned_member_t *this_,
                                const z_loaned_keyexpr_t *id,
                                wz_capi_c_member_options_t *options);

/* The member's id. */
z_result_t wz_capi_c_member_id(const wz_capi_c_loaned_member_t *this_,
                               z_view_string_t *out);
/* The member's info; false, with an empty view, when it has none. */
bool wz_capi_c_member_info(const wz_capi_c_loaned_member_t *this_,
                           z_view_string_t *out);
uint64_t wz_capi_c_member_lease_ms(const wz_capi_c_loaned_member_t *this_);
wz_capi_c_member_liveliness_t wz_capi_c_member_liveliness(
    const wz_capi_c_loaned_member_t *this_);
float wz_capi_c_member_refresh_ratio(const wz_capi_c_loaned_member_t *this_);

const wz_capi_c_loaned_member_t *wz_capi_c_member_loan(
    const wz_capi_c_owned_member_t *this_);
z_result_t wz_capi_c_member_clone(wz_capi_c_owned_member_t *dst,
                                  const wz_capi_c_loaned_member_t *this_);
void wz_capi_c_member_drop(wz_capi_c_moved_member_t *this_);
void wz_capi_c_internal_member_null(wz_capi_c_owned_member_t *this_);
bool wz_capi_c_internal_member_check(const wz_capi_c_owned_member_t *this_);

void wz_capi_c_closure_member(
    wz_capi_c_owned_closure_member_t *this_,
    void (*call)(const wz_capi_c_loaned_member_t *member, void *context),
    void (*drop)(void *context), void *context);
void wz_capi_c_internal_closure_member_null(wz_capi_c_owned_closure_member_t *this_);
bool wz_capi_c_internal_closure_member_check(
    const wz_capi_c_owned_closure_member_t *this_);
const wz_capi_c_loaned_closure_member_t *wz_capi_c_closure_member_loan(
    const wz_capi_c_owned_closure_member_t *this_);
void wz_capi_c_closure_member_call(const wz_capi_c_loaned_closure_member_t *closure,
                                   const wz_capi_c_loaned_member_t *member);
void wz_capi_c_closure_member_drop(wz_capi_c_moved_closure_member_t *this_);

void wz_capi_c_closure_group_event(
    wz_capi_c_owned_closure_group_event_t *this_,
    void (*call)(const wz_capi_c_loaned_group_event_t *event, void *context),
    void (*drop)(void *context), void *context);
void wz_capi_c_internal_closure_group_event_null(
    wz_capi_c_owned_closure_group_event_t *this_);
bool wz_capi_c_internal_closure_group_event_check(
    const wz_capi_c_owned_closure_group_event_t *this_);
const wz_capi_c_loaned_closure_group_event_t *wz_capi_c_closure_group_event_loan(
    const wz_capi_c_owned_closure_group_event_t *this_);
void wz_capi_c_closure_group_event_call(
    const wz_capi_c_loaned_closure_group_event_t *closure,
    const wz_capi_c_loaned_group_event_t *event);
void wz_capi_c_closure_group_event_drop(wz_capi_c_moved_closure_group_event_t *this_);

/* Which kind of event this is. */
wz_capi_c_group_event_kind_t wz_capi_c_group_event_kind(
    const wz_capi_c_loaned_group_event_t *this_);
/* The id of the member the event is about, for every kind. */
z_result_t wz_capi_c_group_event_member_id(const wz_capi_c_loaned_group_event_t *this_,
                                           z_view_string_t *out);
/* The joining member of a JOIN, valid for the callback; NULL for the
 * other kinds, for which upstream carries only an id. */
const wz_capi_c_loaned_member_t *wz_capi_c_group_event_member(
    const wz_capi_c_loaned_group_event_t *this_);

/* Join the group. `member` is consumed on every path; `this_` holds a
 * gravestone on failure. Z_EINVAL for a group or member id that is not
 * a canonical, wildcard-free key expression. */
z_result_t wz_capi_c_group_join(wz_capi_c_owned_group_t *this_,
                                const z_loaned_session_t *session,
                                const z_loaned_keyexpr_t *group,
                                wz_capi_c_moved_member_t *member);
/* The group's id, and the id of the member that joined it here. */
z_result_t wz_capi_c_group_group_id(const wz_capi_c_loaned_group_t *this_,
                                    z_view_string_t *out);
z_result_t wz_capi_c_group_local_member_id(const wz_capi_c_loaned_group_t *this_,
                                           z_view_string_t *out);
/* How many members the view holds, this one included. */
size_t wz_capi_c_group_size(const wz_capi_c_loaned_group_t *this_);
/* The view: `callback` once per member, ordered by id and this
 * member included, on the calling thread; then it is dropped. */
z_result_t wz_capi_c_group_view(const wz_capi_c_loaned_group_t *this_,
                                wz_capi_c_moved_closure_member_t *callback);
/* The leader: the member with the greatest id, as an owned copy. */
z_result_t wz_capi_c_group_leader(const wz_capi_c_loaned_group_t *this_,
                                  wz_capi_c_owned_member_t *out);
/* Subscribe to the group: later events go to `callback`. Last-wins, as
 * upstream's is; the replaced closure is dropped before this returns. */
z_result_t wz_capi_c_group_subscribe(const wz_capi_c_loaned_group_t *this_,
                                     wz_capi_c_moved_closure_group_event_t *callback);
/* Whether the view reached `size` within
 * `timeout_ms`. */
bool wz_capi_c_group_wait_for_view_size(const wz_capi_c_loaned_group_t *this_,
                                        size_t size, uint64_t timeout_ms);
const wz_capi_c_loaned_group_t *wz_capi_c_group_loan(const wz_capi_c_owned_group_t *this_);
/* Leave the group. The event closure's drop has run when this returns,
 * unless it is called from inside that closure. */
void wz_capi_c_group_drop(wz_capi_c_moved_group_t *this_);
void wz_capi_c_internal_group_null(wz_capi_c_owned_group_t *this_);
bool wz_capi_c_internal_group_check(const wz_capi_c_owned_group_t *this_);

#endif /* Z_FEATURE_UNSTABLE_API */

/* ------------------------------------------------------------------ *
 * The observation plane (revision @abi-revision(observation-plane)).
 *
 * Four instruments zenoh-c has not, each a feature of the library that
 * is OFF in a build made as the reference is: a library built without
 * one does not export its functions, and a program that calls one it
 * was not built with fails to link, which is the report it is owed.
 * They are the node's own (one clock registry, one event log, one
 * supervisor, one resource sampler for the process), and the zenoh-pico
 * ABI's zext_* functions drive the same four, so a program that moves
 * between the two ABIs finds the same behaviour under another prefix.
 *
 * The library holds no thread and no timer for any of them: the
 * program calls `check` and `poll` on its own cadence.
 *
 * Codes. Z_EINVAL for a value the function does not take, Z_ENULL for a
 * null pointer it needs, Z_EGENERIC for a refusal with no more to say
 * (a snapshot not yet taken, a checkpoint that cannot be stopped while
 * its hook runs), and WZ_CAPI_C_E_FULL for a bounded thing with no room
 * (every clock registered, a full log that drops its newest event, a
 * buffer smaller than the record). The last is wz's own and outside
 * zenoh-c's Z_E* range, as WZ_CAPI_C_E_VALUE_TOO_LARGE is.
 * ------------------------------------------------------------------ */

#define WZ_CAPI_C_E_FULL (-101)

/* ---- The clock a program registers (feature clock-source) ---------- *
 *
 * The node's clock reads the registered clock in place of the system
 * clock, and `z_timestamp_new` gives a program that clock's time, as
 * upstream's gives its node clock's (a session whose role does not
 * timestamp holds no node clock and is given the system time, as
 * upstream's is). The read callback returns Z_OK with `*secs` (since the
 * Unix epoch) and `*nanos` (within the second, below 10^9) written, or
 * any other code when the clock cannot say what time it is; it is
 * called from whichever thread stamps, possibly several at once and with no
 * lock of the library held. After
 * unregister returns no read of it begins; one already running on another
 * thread may not have returned.
 *
 * The library takes the read, `drop` and `context` as one closure,
 * whatever register answers. `drop`, which may be NULL, runs once with
 * `context`, after the last read has returned: the read is not called after
 * it, and `context` is the program's again. It runs when the clock is
 * unregistered, when the registry is let go of with the block it lies in,
 * and before register returns when it refuses the clock; where a read of the
 * clock is running then, it runs as the last of them returns, on that
 * thread. It runs with no lock of the library held. `context` must stay
 * valid until then, and with no `drop` until the program knows that no read
 * runs. A clock may unregister itself from inside its read. Since revision
 * @abi-revision(sources-are-closures-c).
 *
 * The library cannot tell whether the clock follows a reference. The
 * program can, and reports it; a build whose clock-quality-stamping
 * policy is trusted-only stamps no data until it has (a publication, a
 * reply, a put it forwards), and an advanced publisher, every sample of
 * which carries a time, refuses its put (Z_EGENERIC) and its delete
 * (Z_EINVAL) until then. `z_timestamp_new` is a program reading the
 * clock and is answered whatever the clock's standing: the policy is the
 * stamper's, and upstream's clock always gives a time. Since revision
 * @abi-revision(node-clock-timestamp); before it `z_timestamp_new` read the
 * system clock.
 *
 * The registry is the process's instruments', which the program's first
 * config opens, its places as many as the runtime limits stated before it
 * say (CLOCK_SOURCES, at most the build's). Each function below answers
 * WZ_CAPI_C_E_NOT_OPEN before it, and WZ_CAPI_C_E_RELEASED after the pico
 * ABI of the same process gave its block back (zext_object_pool_release),
 * the clocks registered gone with it, until a next config opens them again;
 * nothing is registered, removed or reported. With no clock registered the
 * node reads the system clock. Neither the release nor an unregistration
 * waits for a read that runs. */

typedef z_result_t (*wz_capi_c_clock_read_fn)(uint64_t *secs, uint32_t *nanos, void *context);

typedef uint8_t wz_capi_c_clock_event_t;
#define WZ_CAPI_C_CLOCK_SYNC_ACQUIRED ((wz_capi_c_clock_event_t)0)
#define WZ_CAPI_C_CLOCK_SYNC_LOST ((wz_capi_c_clock_event_t)1)
#define WZ_CAPI_C_CLOCK_HOLDOVER_EXPIRED ((wz_capi_c_clock_event_t)2)

/* Register `read` after the clocks already registered (the first that
 * can say what time it is answers); `out_handle`, when not NULL,
 * receives the handle unregister takes. Z_ENULL for a NULL `read`,
 * WZ_CAPI_C_E_FULL when every place of the registry is taken. */
z_result_t wz_capi_c_clock_source_register(uint32_t *out_handle, wz_capi_c_clock_read_fn read,
                                           void (*drop)(void *context), void *context);
/* Z_EINVAL for a handle that is not registered. */
z_result_t wz_capi_c_clock_source_unregister(uint32_t handle);
/* One of the three events above; Z_EINVAL for another value. Reporting
 * what is already so is not an error. */
z_result_t wz_capi_c_clock_report(wz_capi_c_clock_event_t event);

/* ---- The event log (feature event-ring) ---------------------------- *
 *
 * An event is a level, a source and up to the build's integers. It
 * carries no text: the format it is read with is a constant the reader
 * holds, keyed by the source. One ring for the process; what a full
 * one gives up is the build's event-ring-full policy.
 *
 * A reader keeps its own cursor (a sequence number, 0 at the start), so
 * any number of programs read one log and none takes an event from
 * another. A log that has wrapped tells the reader how many it missed
 * before it hands over the oldest left. Under drop-newest nothing is
 * freed by reading: the program says how far it is done with
 * (release), and that makes room. */

typedef uint8_t wz_capi_c_event_kind_t;
#define WZ_CAPI_C_EVENT_RECORD ((wz_capi_c_event_kind_t)0) /* an event */
#define WZ_CAPI_C_EVENT_EMPTY ((wz_capi_c_event_kind_t)1)  /* nothing newer than the cursor */
#define WZ_CAPI_C_EVENT_LOST ((wz_capi_c_event_kind_t)2)   /* events were overwritten; `sequence` says how many */

/* The level and the sources the library writes with; a program's own
 * levels and sources are below. */
typedef uint16_t wz_capi_c_event_source_t;
#define WZ_CAPI_C_EVENT_LEVEL_LIBRARY ((uint8_t)255)
#define WZ_CAPI_C_EVENT_SOURCE_LIBRARY ((wz_capi_c_event_source_t)0xFF00)
/* A supervised checkpoint missed its deadline; one integer, its number.
 * 0xFF01, which is the number of another event, until revision
 * @abi-revision(supervision-expired-source-c). */
#define WZ_CAPI_C_EVENT_SOURCE_SUPERVISION_EXPIRED ((wz_capi_c_event_source_t)0xFF00)

/* One event: 32 bytes on every target. */
typedef struct wz_capi_c_event_t {
    size_t struct_size; /* sizeof this struct, set by the program */
#if SIZE_MAX == 0xFFFFFFFFu
    uint32_t reserved_size; /* zero; struct_size takes 8 bytes on every target */
#endif
    wz_capi_c_event_kind_t kind;
    uint8_t level;
    uint8_t arg_count; /* integers the event carries (more than fit the buffer is allowed) */
    uint8_t reserved;
    wz_capi_c_event_source_t source;
    uint16_t reserved2;
    uint64_t sequence; /* the event's number; for LOST, how many are gone */
    uint64_t timestamp; /* NTP64, or 0 where the clock did not know the date */
} wz_capi_c_event_t;

/* The log is the process's instruments', as the clock registry is, which
 * the program's first config opens. A call before it answers
 * WZ_CAPI_C_E_NOT_OPEN; one after the pico ABI of the same process gave its
 * block back (zext_object_pool_release), until a next config opens them
 * again, WZ_CAPI_C_E_RELEASED. Nothing is written or read, and a cursor does
 * not move. Both are wz's own and
 * outside zenoh-c's Z_E* range, as WZ_CAPI_C_E_FULL is. */
#define WZ_CAPI_C_E_NOT_OPEN (-103)
#define WZ_CAPI_C_E_RELEASED (-104)

/* WZ_CAPI_C_E_FULL when a full log under drop-newest refused the event
 * (it was counted); Z_ENULL for a NULL `args` with a count. */
z_result_t wz_capi_c_event_emit(uint8_t level, wz_capi_c_event_source_t source,
                                const uint64_t *args, size_t arg_count);
/* Read the event at `*cursor` into `out`, its integers into `args` (up
 * to `args_capacity`; `args` may be NULL when that is 0): `out`'s arg_count is
 * how many the event has, so one past `args_capacity` says how many were left
 * out. `*cursor`
 * moves past the event read or past the events lost. Z_ENULL for a
 * NULL `cursor` or `out`, or a NULL `args` with a capacity; Z_EINVAL
 * for a struct_size short of the base, `*cursor` then where it was. Set
 * struct_size before every read: a read sets it to the bytes it wrote. */
z_result_t wz_capi_c_event_read(uint64_t *cursor, wz_capi_c_event_t *out, uint64_t *args,
                                size_t args_capacity);
/* Every event before sequence number `upto` has been read and may be
 * overwritten. Only forward. */
z_result_t wz_capi_c_event_release(uint64_t upto);
/* Events a full log refused under drop-newest; 0 under overwrite-oldest,
 * and 0 with no log open, which refused nothing. */
uint32_t wz_capi_c_event_dropped(void);

/* ---- The supervisor (feature supervision) -------------------------- *
 *
 * A program that must keep making progress starts a checkpoint with a
 * timeout and feeds it on every pass, and calls check on its own
 * cadence; check runs the callback once for each checkpoint whose
 * deadline has passed. The supervisor is healthy only while every supervised
 * checkpoint has been fed in time, so a node that feeds a hardware
 * watchdog feeds it from healthy and from nowhere else. Time is
 * milliseconds since the first call, in 32 bits that wrap, which the
 * comparison survives.
 *
 * The callback runs on the thread that called check, with no lock of
 * the library held, so it may call any of these functions; stop on the
 * checkpoint whose callback is running is refused until it returns.
 * The expiry is written to the event log first, in a build that has it.
 */

/* A checkpoint missed its deadline: its number. */
typedef void (*wz_capi_c_supervision_callback_fn)(uint8_t checkpoint, void *context);

typedef uint8_t wz_capi_c_supervision_state_t;
#define WZ_CAPI_C_SUPERVISION_DISARMED ((wz_capi_c_supervision_state_t)0)
#define WZ_CAPI_C_SUPERVISION_ARMED ((wz_capi_c_supervision_state_t)1)
#define WZ_CAPI_C_SUPERVISION_EXPIRING ((wz_capi_c_supervision_state_t)2)
#define WZ_CAPI_C_SUPERVISION_EXPIRED ((wz_capi_c_supervision_state_t)3)
#define WZ_CAPI_C_SUPERVISION_NO_SUCH_CHECKPOINT ((wz_capi_c_supervision_state_t)255)

/* Set the callback check calls, or clear it with a NULL `call`. With none set
 * an expired checkpoint is still marked expired and makes the supervisor
 * unhealthy. The library takes `call`, `drop` and `context` as one closure,
 * as clock_source_register does: `drop`, which may be NULL, runs once with
 * `context`, after the last call has returned, when another callback takes its
 * place or it is cleared, and before this returns for a NULL `call`. A
 * callback may set another, or clear itself, from inside its call. Since
 * revision @abi-revision(supervision-callback-closure-c). */
z_result_t wz_capi_c_supervision_set_callback(wz_capi_c_supervision_callback_fn call,
                                              void (*drop)(void *context), void *context);
/* A deadline `timeout_ms` after now and after each feed. Z_EINVAL for a
 * checkpoint the build does not have, or a timeout of 0 or past
 * 2147483647 ms. A checkpoint already supervised is left as it is. */
z_result_t wz_capi_c_supervision_start(uint8_t checkpoint, uint32_t timeout_ms);
/* Start the deadline again; a checkpoint that is not armed ignores it.
 * Z_EINVAL for a checkpoint the build does not have. */
z_result_t wz_capi_c_supervision_feed(uint8_t checkpoint);
/* Z_EGENERIC when its callback is running; Z_EINVAL for a checkpoint the
 * build does not have. */
z_result_t wz_capi_c_supervision_stop(uint8_t checkpoint);
z_result_t wz_capi_c_supervision_check(void);
/* Whether at least one checkpoint is supervised and every supervised one is
 * armed. */
bool wz_capi_c_supervision_healthy(void);
/* The state of the checkpoint, one of the five above. */
wz_capi_c_supervision_state_t wz_capi_c_supervision_state(uint8_t checkpoint);

/* ---- The resource snapshot (feature resource-snapshot) ------------- *
 *
 * A fixed-layout, versioned record (it starts with its own layout
 * version and size, little-endian, so a reader of an older build can
 * tell a newer one): the CPU use, the heap and the tasks the platform
 * reports, and how the messages the session received were spaced. The
 * platform is the program's: it sets a source that answers what it can,
 * and a part it cannot answer is marked unavailable in the record, not
 * read as zero. poll takes a snapshot when the build's period has
 * passed since the last; read copies the latest out.
 *
 * The source runs on the thread that called poll, with no lock of the
 * library held. Time is microseconds since the first call, in 32 bits
 * that wrap. A hosted node serves the same record as JSON at
 * zext/@/<zid>/snapshot on its own. */

/* Which of the readings a source answers, one bit each. */
typedef uint16_t wz_capi_c_snapshot_parts_t;
#define WZ_CAPI_C_SNAPSHOT_HAS_CPU ((wz_capi_c_snapshot_parts_t)1)
#define WZ_CAPI_C_SNAPSHOT_HAS_HEAP ((wz_capi_c_snapshot_parts_t)2)
#define WZ_CAPI_C_SNAPSHOT_HAS_TASKS ((wz_capi_c_snapshot_parts_t)4)

/* The library hands the source this struct with struct_size set to its
 * bytes, every field zeroed, and the source writes no byte past
 * struct_size: a field is only ever added at the end, so a source
 * compiled before it leaves it unanswered. A reserved byte the source
 * left other than zero, or a bit of `available` this library does not
 * know, makes the whole answer no answer: what it means, this library
 * cannot tell. 32 bytes on every target. Since revision
 * @abi-revision(sources-are-closures-c). */
typedef struct wz_capi_c_resource_reading_t {
    size_t struct_size;
#if SIZE_MAX == 0xFFFFFFFFu
    uint32_t reserved_size; /* zero; struct_size takes 8 bytes on every target */
#endif
    uint64_t heap_in_use;
    uint64_t heap_high_water;
    wz_capi_c_snapshot_parts_t available; /* the WZ_CAPI_C_SNAPSHOT_HAS_* bits */
    uint16_t cpu_permille; /* busy share of the CPU since the last reading, in thousandths */
    uint16_t tasks;
    uint16_t reserved; /* zero */
} wz_capi_c_resource_reading_t;

/* Fill `out` and return Z_OK, or return any other code when the source
 * cannot answer at all, which takes the snapshot with no part available. */
typedef z_result_t (*wz_capi_c_snapshot_source_fn)(wz_capi_c_resource_reading_t *out,
                                                   void *context);

/* Set the source poll asks, or clear it with a NULL `read`. With none set a
 * snapshot is still taken, with the message counts and no part of the
 * platform's. The library takes `read`, `drop` and `context` as one closure,
 * as clock_source_register does: `drop`, which may be NULL, runs once with
 * `context`, after the last read has returned, when another source takes its
 * place or it is cleared, and before this returns for a NULL `read`. A source
 * may set another, or clear itself, from inside its read. Since revision
 * @abi-revision(sources-are-closures-c). */
z_result_t wz_capi_c_snapshot_set_source(wz_capi_c_snapshot_source_fn read,
                                         void (*drop)(void *context), void *context);
/* 1 when a snapshot was taken, 0 when none was due, Z_ENULL for a NULL
 * or closed session. The first call takes one. */
z_result_t wz_capi_c_snapshot_poll(const z_loaned_session_t *session);
/* The most bytes read writes: a record of the build's histogram buckets.
 * A record states its own size and bucket count in its header (bytes 2 to
 * 4), and may carry fewer buckets than the build's; a reader reads the
 * count from there. */
size_t wz_capi_c_snapshot_size(void);
/* Copy the latest snapshot into `out` (`capacity` bytes) and its length
 * into `*length`. Z_EGENERIC before the first snapshot, WZ_CAPI_C_E_FULL
 * when `capacity` is less than wz_capi_c_snapshot_size, Z_ENULL for a
 * NULL `out` or `length`. */
z_result_t wz_capi_c_snapshot_read(uint8_t *out, size_t capacity, size_t *length);

/* The conformance digest of this build, read from the configuration it
 * was built with: "sha256:" and 64 lowercase hex digits, NUL-terminated and
 * static. It is the digest the conformance statement of that configuration
 * holds: the statement says every capability of the ABI and whether the
 * build has it, every limit and every policy value, so a tester holding a
 * statement can tell whether this library is that build.
 * Present in every build. */
const char *wz_capi_c_conformance_digest(void);

/* A NODE'S LIFECYCLE VERBS FROM A CLIENT (revision
 * @abi-revision(lifecycle-doors)): the key a verb is asked by, and the answer
 * read back. In builds with the `lifecycle-doors`
 * feature, which is OFF by default (zenoh-c has no such functions): a client that
 * asks a node's verbs builds the library with it on. Both are pure calls over the caller's
 * memory, with no session and no allocation, and both are the library's one
 * copy: the key is the one a declared node's querier stated with the same
 * words asks (both are checked against one list of keys), and the
 * reading is the one the node's own HOST-WZ-VERDICT line makes.
 *
 *     wz_capi_c_lifecycle_words_t w = { .struct_size = sizeof w,
 *                                       .verb = "close", .of = node_zid,
 *                                       .about = peer_zid };
 *     char key[WZ_CAPI_C_LIFECYCLE_KEY_MAX]; const char *why = NULL;
 *     if (wz_capi_c_lifecycle_key(&w, key, sizeof key, &why) == Z_OK)
 *         ... z_get(session, key, ...), then for each reply's payload:
 *     wz_capi_c_lifecycle_read_t r = { .struct_size = sizeof r };
 *     wz_capi_c_lifecycle_read(bytes, len, &r);
 *     if (r.kind == WZ_CAPI_C_LIFECYCLE_VERDICT) ... r.verdict, r.reason */

/* The bytes a key buffer needs: the longest key (a reset of u64's largest
 * generation between two 32-digit zids) and its NUL. The same in this major. */
#define WZ_CAPI_C_LIFECYCLE_KEY_MAX 110

/* The words a verb's key is made from; every pointer a NUL-terminated C
 * string. `verb` is open, close, reset or status; `of` the zid of the node
 * asked and `about` the zid of the peer, lower-case hex as z_id_to_string
 * prints them; `whatami` client, peer or router (NULL: client); a reset takes
 * `generation` with `has_generation` true, every other verb none; `mode` dial
 * or passive, an open's (NULL: dial). 64 bytes on a 64-bit target, 40 on a
 * 32-bit one. */
typedef struct wz_capi_c_lifecycle_words_t {
  size_t struct_size; /* sizeof this struct, set by the program */
  const char *verb;
  const char *of;
  const char *about;
  const char *whatami;
  const char *mode;
  bool has_generation;
  uint8_t reserved[7]; /* zero */
  uint64_t generation;
} wz_capi_c_lifecycle_words_t;

/* Make the key `@/<of>/<whatami>/session/<verb>/<about>`, with
 * `<generation>/` before `<about>` for a reset and `passive/` for a passive
 * open, into `out` (`out_len` bytes, NUL included). Z_OK; Z_EINVAL when the
 * words make no key, `*refusal` (when not NULL) then naming why with one of
 * no-such-verb, no-such-role, no-such-mode, of-is-no-zid, about-is-no-zid,
 * reset-takes-a-generation, only-reset-takes-a-generation,
 * only-open-is-passive, or NULL for a struct_size short of the base;
 * WZ_CAPI_C_E_FULL, `*refusal` NULL, for a buffer shorter than the key (since
 * revision @abi-revision(no-room-is-full-c)); Z_ENULL
 * for a NULL `words`, `verb`, `of`, `about` or `out`, or a word that is not
 * UTF-8; WZ_CAPI_C_E_UNSUPPORTED for a reserved byte that is not zero, or a
 * member set that this library does not have. Nothing is written to `out` on a
 * refusal. */
z_result_t wz_capi_c_lifecycle_key(const wz_capi_c_lifecycle_words_t *words,
                                   char *out, size_t out_len,
                                   const char **refusal);

/* What an answer was read as. */
typedef uint8_t wz_capi_c_lifecycle_kind_t;
/* No document a node writes: empty, another document, cut short. */
#define WZ_CAPI_C_LIFECYCLE_UNREADABLE ((wz_capi_c_lifecycle_kind_t)0)
/* A verb's verdict on a peer, in band or on the control channel. */
#define WZ_CAPI_C_LIFECYCLE_VERDICT ((wz_capi_c_lifecycle_kind_t)1)
/* The control channel's answer to `whoami`. */
#define WZ_CAPI_C_LIFECYCLE_WHOAMI ((wz_capi_c_lifecycle_kind_t)2)
/* The control channel's answer to a line that is no command. */
#define WZ_CAPI_C_LIFECYCLE_ERROR ((wz_capi_c_lifecycle_kind_t)3)

/* An answer read back. Every `const char *` is a static string this library
 * owns, or NULL where the kind does not carry it: `verdict` the verdict word
 * (opening, closing, resetting, already_closed, not_found, duplicate, status,
 * refused), `reason` a refusal's sentence, byte for byte the vocabulary's
 * `verdicts.reasons`, `error` the control channel's error word. A `has_` flag
 * says whether the number of its name was in the answer: `links` on closing and
 * resetting, `generation` on duplicate, `open` and `closing` (the node's links
 * to the peer) and `intent` on status. `zid` is the node's zid on whoami,
 * NUL-terminated, in the spelling a key and a config's `id` take (lower-case
 * hex, no leading zero, no `+`), and empty otherwise. The same struct, member
 * for member and place for place, is wz_dissect_lifecycle_answer in
 * wz_dissect.h, filled by wz_dissect_lifecycle_read: one reading, for a process
 * that links no session library. 96 bytes on a 64-bit target, 80 on a 32-bit
 * one. Since revision @abi-revision(lifecycle-answer-one-shape-c). */
typedef struct wz_capi_c_lifecycle_read_t {
  size_t struct_size; /* sizeof this struct, set by the program */
  const char *verdict;
  const char *reason;
  const char *error;
  uint64_t generation;
  uint32_t links;
  uint32_t open;
  uint32_t closing;
  wz_capi_c_lifecycle_kind_t kind;
  bool has_links;
  bool has_generation;
  bool has_held; /* open and closing */
  bool has_intent;
  bool intent;
  char zid[33];
  uint8_t reserved[5]; /* zero */
} wz_capi_c_lifecycle_read_t;

/* Read an answer a node gave: a verb's reply payload in band, or one line its
 * control channel answered with (line end cut). `out` is filled from scratch.
 * An answer that is no document a node writes reads as
 * WZ_CAPI_C_LIFECYCLE_UNREADABLE, which is a reading and still Z_OK. Only the
 * node's own spelling is read: its members in the order the node writes them
 * (`verdict` first), with no white space, so the same members in another order
 * are UNREADABLE. Z_ENULL for a NULL `out`, or a NULL `bytes` with a non-zero
 * `len`; Z_EINVAL for a struct_size short of the base, nothing written. */
z_result_t wz_capi_c_lifecycle_read(const uint8_t *bytes, size_t len,
                                    wz_capi_c_lifecycle_read_t *out);

/* THE IDENTITY A CLIENT PRESENTS (revision @abi-revision(identity-make)): a
 * P-256 key and a certificate self-signed over it, made on this computer as a declared
 * node makes its own, and the zid the key names. A pure call
 * over two paths: no session, no runtime. Call it once, before the first
 * session over TLS:
 *
 *     wz_capi_c_identity_t id = { .struct_size = sizeof id };
 *     if (wz_capi_c_identity_make("me.crt", "me.key", &id) == Z_OK)
 *         ... the config names me.crt and me.key as
 *             transport/link/tls/connect_certificate and connect_private_key,
 *             enable_mtls true, and `id` the zid id.zid
 *
 * Neither file there: both are made, the key first and readable by its owner
 * alone (0600), each created exclusively, so nothing is ever replaced. Both
 * there: nothing is made. Only one there: nothing is made, and the missing one
 * is named. Either way the two files are then read back as the TLS link reads
 * them, the key must be the certificate's own and its owner's alone, and the
 * zid is the one a peer computes from the certificate. In builds with the
 * `identity-make` feature, on unix. The feature is OFF by default (the
 * certificate writer it links is large for a function called once): a program
 * that makes its identity builds the library with it on. */

/* The bytes the zid's text takes: at most 32 hex digits and its NUL. The same in
 * this major. */
#define WZ_CAPI_C_IDENTITY_ZID_MAX 33

/* An identity made or found, or why there is none. `made`: this call made both
 * files. `zid`: lower-case hex as z_id_to_string prints it, NUL-terminated,
 * empty on a refusal. On a refusal `file` is "the certificate", "the private
 * key" or "the identity" and `reason` the contract's sentence, static strings
 * this library owns; both NULL otherwise. 64 bytes on a 64-bit target, 52 on a
 * 32-bit one. */
typedef struct wz_capi_c_identity_t {
  size_t struct_size; /* sizeof this struct, set by the program */
  const char *file;
  const char *reason;
  bool made;
  char zid[WZ_CAPI_C_IDENTITY_ZID_MAX];
  uint8_t reserved[6];
} wz_capi_c_identity_t;

/* Make the identity whose certificate is the file `certificate` and whose
 * private key is the file `private_key`, both PEM, unless both are there, and
 * write the zid into `out`, filled from scratch. Z_OK when the identity is
 * there; Z_EIO when it is not, with `file` and `reason` (nothing is made then,
 * and nothing that was there changes); Z_ENULL for a NULL argument; Z_EINVAL
 * for a struct_size short of the base, nothing made or written. */
z_result_t wz_capi_c_identity_make(const char *certificate,
                                   const char *private_key,
                                   wz_capi_c_identity_t *out);

/* ------------------------------------------------------------------ *
 * THE STATEMENTS OF A CALL BEYOND THE ZENOH-C OPTIONS (revision
 * @abi-revision(switch-doors)), in builds with the `switch-doors` feature,
 * which is OFF by default.
 *
 * Four things a call can state that zenoh-c has no field for:
 *
 *   - the links an entity may use (a subscriber, a queryable, a
 *     publisher, a put, a get): `link_mask`, one bit per link slot,
 *     numbered by the row each link came from as wz's zext/links.h
 *     states (ZEXT_LINK_SLOT_DIAL, _LISTENER, _GROUP, and a node's
 *     ZEXT_LINK_SLOT_NODE, which this library gives none). No bit set is no
 *     restriction: every link, as zenoh-c does;
 *   - a retry for a publish that found no link with room: `attempts`
 *     further passes, `delay_ms` apart (255 and 65535 at most);
 *   - an all-or-none publish: it reaches every link it may use or none;
 *   - the one node a get or a querier is addressed to: `target`.
 *
 * They are not fields of the z_* option structs, whose layout is
 * upstream's, so each is made through a function that takes what its
 * z_* twin takes and one more argument, a pointer to the statements.
 * NULL and a struct filled by its _default function state nothing, and
 * a call that states nothing is the call the z_* function makes.
 *
 * EACH STATEMENT IS A POLICY OF THE SESSION MODEL, OFF IN A BUILD MADE
 * AS UPSTREAM IS (entity-link-restriction, publisher-admission-retry,
 * multi-route-atomic-tx, targeted-query). A stated value is refused
 * before anything is sent or declared while its policy is off, with
 * WZ_CAPI_C_E_POLICY_OFF; the same call is taken by a build whose
 * policy is on. Z_EINVAL says the value itself is wrong whatever the
 * build: a retry of no pass, no delay, more than 255 passes or 65535
 * ms, a target of no byte, or a struct_size short of the base.
 * WZ_CAPI_C_E_UNSUPPORTED says the statement sets a reserved byte or a
 * member this library does not have. A refused declaration leaves its
 * out-parameter in the gravestone state; a closure, a payload and the
 * owned fields of the options are consumed on a refusal as on a
 * success, which is what the z_* twins do on every path.
 *
 * A session opened as a router (the `router-node` role) sends by its
 * router's tables on every link they name. It carries a target node as
 * any session does and refuses the other statements with
 * Z_EUNAVAILABLE, whatever the policies: a set of links, a retry and
 * the all-or-none form. Nothing is sent or declared.
 * ------------------------------------------------------------------ */

/* A call stated something this build's policy does not allow. Nothing
 * was sent or declared. Outside zenoh-c's Z_E* range, as
 * WZ_CAPI_C_E_VALUE_TOO_LARGE is. */
#define WZ_CAPI_C_E_POLICY_OFF (-102)

/* What a subscriber or a queryable declaration states: 16 bytes on every
 * target. */
typedef struct wz_capi_c_entity_ext_t {
  size_t struct_size; /* sizeof this struct, set by the program */
#if SIZE_MAX == 0xFFFFFFFFu
  uint32_t reserved_size; /* zero; struct_size takes 8 bytes on every target */
#endif
  uint64_t link_mask;
} wz_capi_c_entity_ext_t;

/* What a put, a delete or a publisher declaration states. `attempts` zero
 * states no retry; `all_or_none` non-zero states the all-or-none form: the
 * publish begins once every link it may use, a multicast group among them, has
 * room for it, or for as much of it as the link's queue holds, and is dropped on all of them while one has
 * not. Once begun it goes on to its end on every link, however long that takes.
 * Where a link it waits for is lost on the way, the others have the publish
 * whole and the node at that link's end may have received none of it: the code
 * is Z_OK, as zenoh-c's put is told of no link that failed, and Z_EGENERIC in a
 * session that states "refuse" at zext/policies/send-without-link. One lost with
 * a short publish still in its stack is not told. 32 bytes on every target. */
typedef struct wz_capi_c_publish_ext_t {
  size_t struct_size; /* sizeof this struct, set by the program */
#if SIZE_MAX == 0xFFFFFFFFu
  uint32_t reserved_size; /* zero; struct_size takes 8 bytes on every target */
#endif
  uint64_t link_mask;
  uint32_t attempts;
  uint32_t delay_ms;
  bool all_or_none;
  uint8_t reserved[7]; /* zero */
} wz_capi_c_publish_ext_t;

/* What a get or a querier declaration states. `has_target`
 * addresses the query to the node whose identity `target` holds, as
 * z_info_zid reports it for a session; `target` is read only then. 40 bytes on
 * every target. */
typedef struct wz_capi_c_query_ext_t {
  size_t struct_size; /* sizeof this struct, set by the program */
#if SIZE_MAX == 0xFFFFFFFFu
  uint32_t reserved_size; /* zero; struct_size takes 8 bytes on every target */
#endif
  uint64_t link_mask;
  bool has_target;
  z_id_t target;
  uint8_t reserved[7]; /* zero */
} wz_capi_c_query_ext_t;

/* Write the statement of nothing: no link restriction, no retry, no
 * all-or-none form, no target; no further than struct_size. NULL is no
 * write. */
void wz_capi_c_entity_ext_default(wz_capi_c_entity_ext_t *this_);
void wz_capi_c_publish_ext_default(wz_capi_c_publish_ext_t *this_);
void wz_capi_c_query_ext_default(wz_capi_c_query_ext_t *this_);

/* z_put, z_delete and z_declare_publisher with a statement (`ext`, NULL
 * for none). Every put and delete on a declared publisher is made as the
 * declaration stated. */
z_result_t wz_capi_c_put_ext(const z_loaned_session_t *session,
                             const z_loaned_keyexpr_t *key_expr,
                             z_moved_bytes_t *payload, z_put_options_t *options,
                             const wz_capi_c_publish_ext_t *ext);
z_result_t wz_capi_c_delete_ext(const z_loaned_session_t *session,
                                const z_loaned_keyexpr_t *key_expr,
                                z_delete_options_t *options,
                                const wz_capi_c_publish_ext_t *ext);
z_result_t wz_capi_c_declare_publisher_ext(const z_loaned_session_t *session,
                                           z_owned_publisher_t *publisher,
                                           const z_loaned_keyexpr_t *key_expr,
                                           z_publisher_options_t *options,
                                           const wz_capi_c_publish_ext_t *ext);

/* z_get and z_declare_querier with a statement (`ext`, NULL for none).
 * Every get on a declared querier is asked as the declaration stated. */
z_result_t wz_capi_c_get_ext(const z_loaned_session_t *session,
                             const z_loaned_keyexpr_t *key_expr,
                             const char *parameters,
                             z_moved_closure_reply_t *callback,
                             z_get_options_t *options,
                             const wz_capi_c_query_ext_t *ext);
z_result_t wz_capi_c_declare_querier_ext(const z_loaned_session_t *session,
                                         z_owned_querier_t *querier,
                                         const z_loaned_keyexpr_t *key_expr,
                                         z_querier_options_t *options,
                                         const wz_capi_c_query_ext_t *ext);

/* z_declare_subscriber and z_declare_queryable limited to the links `ext`
 * names (NULL for no limit): the entity is declared to the nodes behind
 * those links only, and a link that comes up later is declared to only if
 * its slot is named. */
z_result_t wz_capi_c_declare_subscriber_ext(
    const z_loaned_session_t *session, z_owned_subscriber_t *subscriber,
    const z_loaned_keyexpr_t *key_expr, z_moved_closure_sample_t *callback,
    z_subscriber_options_t *options, const wz_capi_c_entity_ext_t *ext);
z_result_t wz_capi_c_declare_queryable_ext(
    const z_loaned_session_t *session, z_owned_queryable_t *queryable,
    const z_loaned_keyexpr_t *key_expr, z_moved_closure_query_t *callback,
    z_queryable_options_t *options, const wz_capi_c_entity_ext_t *ext);

/* Revision @abi-revision(liveliness-entity-links):
 * z_liveliness_declare_token and z_liveliness_declare_subscriber limited to the links `ext` names (NULL
 * for no limit), as an entity above is. A token is announced to the nodes
 * behind those links only, and a multicast group, which no slot names, is
 * not told of it; a liveliness subscriber on the session itself hears it
 * whatever the restriction says. */
z_result_t wz_capi_c_liveliness_declare_token_ext(
    const z_loaned_session_t *session, z_owned_liveliness_token_t *token,
    const z_loaned_keyexpr_t *key_expr,
    const z_liveliness_token_options_t *options,
    const wz_capi_c_entity_ext_t *ext);
z_result_t wz_capi_c_liveliness_declare_subscriber_ext(
    const z_loaned_session_t *session, z_owned_subscriber_t *subscriber,
    const z_loaned_keyexpr_t *key_expr, z_moved_closure_sample_t *callback,
    z_liveliness_subscriber_options_t *options,
    const wz_capi_c_entity_ext_t *ext);

#if defined(Z_FEATURE_UNSTABLE_API)
/* Revision @abi-revision(c-publisher-link-history):
 * What ze_declare_advanced_publisher states beside its options, sized by
 * the program: set struct_size to sizeof(wz_capi_c_advanced_publisher_ext_t)
 * and every other byte to 0, which states nothing.
 *
 * link_history_ms above 0 gates each link that comes up after the
 * declaration on the publisher's cache (the `link-history-gate`
 * capability, off by default): the link takes none of the publisher's
 * puts until the cache's queryable has returned from a query that came
 * over it, or that many milliseconds have passed since it came up. The
 * links that stand at the declaration are not gated. */
typedef struct wz_capi_c_advanced_publisher_ext_t {
  size_t struct_size;
  uint32_t link_history_ms;
  uint8_t reserved[4];
} wz_capi_c_advanced_publisher_ext_t;

/* ze_declare_advanced_publisher with a statement (`ext`, NULL for none).
 * Every code ze_declare_advanced_publisher answers; Z_EINVAL for an `ext`
 * whose struct_size is short of the base, or a gate asked of options
 * whose cache is not enabled; WZ_CAPI_C_E_UNSUPPORTED for a longer `ext`
 * with a member this build lacks, a reserved byte set, a gate asked of a
 * build without `link-history-gate`, or a gate the library does not
 * keep; Z_EUNAVAILABLE for a gate past the session's table of gated
 * publishers. A refused declaration leaves
 * `publisher` in its gravestone state. */
z_result_t wz_capi_c_declare_advanced_publisher_ext(
    const z_loaned_session_t *session, ze_owned_advanced_publisher_t *publisher,
    const z_loaned_keyexpr_t *key_expr, ze_advanced_publisher_options_t *options,
    const wz_capi_c_advanced_publisher_ext_t *ext);
#endif

/* ------------------------------------------------------------------ *
 * Revision @abi-revision(rx-callback-offload): A SUBSCRIBER WHOSE CALLBACK
 * RUNS OFF THE RECEIVE PATH (the `rx-callback-offload` capability, off by default).
 *
 * wz_capi_c_declare_subscriber_offloaded is z_declare_subscriber with
 * one more argument. Every place a sample of the subscription arrives
 * (each link, the session's own puts, a joined group) copies it into
 * ONE bounded lane and returns; the callback runs on a thread of the
 * library's application runtime, one sample after another in the
 * order they were admitted. A slow callback holds up its own lane and
 * nothing else. The lane holds the build's DELIVERY_LANE_EVENTS
 * samples and DELIVERY_LANE_BYTES bytes, the sample being delivered
 * included; the sample handed to the callback is valid for the call
 * only, as z_declare_subscriber's is.
 *
 * What a full lane does is `overload`:
 *   - WZ_CAPI_C_OVERLOAD_REJECT: the new sample is refused and counted.
 *     This is what NULL and the _default function state, in every
 *     build;
 *   - WZ_CAPI_C_OVERLOAD_KEEP_LATEST: the newest samples waiting
 *     behind the one being delivered are taken out until it fits, so
 *     the last sample to arrive is delivered;
 *   - WZ_CAPI_C_OVERLOAD_BLOCK: refused with Z_EUNAVAILABLE. It would
 *     make the receive path wait for room, and this library's receive
 *     path is several threads and the caller's own put, none of which
 *     can wait for a lane;
 *   - WZ_CAPI_C_OVERLOAD_BUILD: the build's subscriber-overload policy,
 *     asked for by name, so Z_EUNAVAILABLE in a build whose policy is
 *     block (the default policy), for the reason above.
 * Any other value is Z_EINVAL, as a struct_size short of the base is; a
 * reserved byte that is not zero, or a member set that this library does
 * not have, is WZ_CAPI_C_E_UNSUPPORTED. A refused declaration leaves
 * `subscriber` in its gravestone state and has consumed `callback`.
 * Undeclaring the subscriber stops the lane: a sample waiting at that
 * moment is not delivered.
 * ------------------------------------------------------------------ */

typedef uint8_t wz_capi_c_overload_t;
#define WZ_CAPI_C_OVERLOAD_BUILD ((wz_capi_c_overload_t)0)
#define WZ_CAPI_C_OVERLOAD_BLOCK ((wz_capi_c_overload_t)1)
#define WZ_CAPI_C_OVERLOAD_REJECT ((wz_capi_c_overload_t)2)
#define WZ_CAPI_C_OVERLOAD_KEEP_LATEST ((wz_capi_c_overload_t)3)

/* 16 bytes on a 64-bit target, 12 on a 32-bit one. */
typedef struct wz_capi_c_offload_options_t {
  size_t struct_size; /* sizeof this struct, set by the program */
  wz_capi_c_overload_t overload; /* WZ_CAPI_C_OVERLOAD_* */
  uint8_t reserved[7];           /* zero */
} wz_capi_c_offload_options_t;

/* A snapshot of an offloaded subscriber's lane. The dropped counts are
 * the samples lost to the lane, refused or taken out, by how they were
 * sent. 96 bytes on every target. */
typedef struct wz_capi_c_offload_stats_t {
  size_t struct_size; /* sizeof this struct, set by the program */
#if SIZE_MAX == 0xFFFFFFFFu
  uint32_t reserved_size; /* zero; struct_size takes 8 bytes on every target */
#endif
  uint64_t queued_events;
  uint64_t event_capacity;
  uint64_t pending_bytes;
  uint64_t byte_capacity;
  uint64_t refused_events_full;
  uint64_t refused_bytes_full;
  uint64_t refused_stopping;
  uint64_t evicted;
  uint64_t dropped_reliable;
  uint64_t dropped_best_effort;
  wz_capi_c_overload_t overload;
  uint8_t reserved[7];
} wz_capi_c_offload_stats_t;

/* Write WZ_CAPI_C_OVERLOAD_REJECT, no further than struct_size. NULL is no
 * write. */
void wz_capi_c_offload_options_default(wz_capi_c_offload_options_t *this_);

/* z_declare_subscriber with its callback behind a lane (`offload`, NULL
 * for the default statement). */
z_result_t wz_capi_c_declare_subscriber_offloaded(
    const z_loaned_session_t *session, z_owned_subscriber_t *subscriber,
    const z_loaned_keyexpr_t *key_expr, z_moved_closure_sample_t *callback,
    z_subscriber_options_t *options,
    const wz_capi_c_offload_options_t *offload);

/* Write a snapshot of the lane of `subscriber`. Z_ENULL for a NULL
 * argument, Z_EINVAL for a subscriber not declared offloaded or a
 * struct_size short of the base; `out` is not written on either. */
z_result_t wz_capi_c_subscriber_offload_stats(
    const z_loaned_subscriber_t *subscriber, wz_capi_c_offload_stats_t *out);

/* Revision @abi-revision(liveliness-get-links): z_liveliness_get limited to
 * the links `ext` names (NULL for no limit), in a build with `liveliness-get` as well. The snapshot
 * is asked of the nodes behind those links only, and a multicast group,
 * which no slot names, is not asked; the session's own tokens are behind
 * no link and answer it whatever the restriction says. */
z_result_t wz_capi_c_liveliness_get_ext(const z_loaned_session_t *session,
                                        const z_loaned_keyexpr_t *key_expr,
                                        z_moved_closure_reply_t *callback,
                                        z_liveliness_get_options_t *options,
                                        const wz_capi_c_entity_ext_t *ext);

/* ------------------------------------------------------------------ *
 * Revision @abi-revision(time-base): A TIME BASE THE PROGRAM SUPPLIES.
 *
 * In builds with the `time-base` feature, which is OFF by default
 * (zenoh-c has no such functions).
 *
 * The clock the timers of a session run on, in place of the system's
 * monotonic clock: a program that runs its sessions on a time of its
 * own (a network simulator's, paused, or faster or slower than the wall
 * clock) hands the library a read of that time, and a session opened
 * from a config given it times its lease, its keep-alive, its
 * handshake, its opens and its other deadlines by it. A deadline then
 * passes when the program's time passes it, however long the wall clock
 * has run. The pico ABI's zext_time_base_* functions are the same time
 * base under that ABI's names.
 *
 * THE READ. now_ns(context) answers the program's time in nanoseconds
 * since an epoch of its choosing. It is called from whichever thread
 * reads a session's clock, possibly several at once, and must be safe
 * to call that way; it must not drop the time base. A reading below one
 * already given is read as the one already given: the time never goes
 * back.
 *
 * TELLING THE LIBRARY THE TIME MOVED. The sessions of this library wait
 * on threads of their own, and such a wait ends only when the program
 * says its time has moved on: wz_capi_c_time_base_advanced. Call it each
 * time the time moves on.
 *
 * WHO OWNS WHAT. The program makes the time base
 * (wz_capi_c_time_base_new_in) in storage of its own and holds it until
 * wz_capi_c_time_base_drop. STORAGE OF THE PROGRAM'S, at the head of this
 * file, says where it may lie, what holds it beside the program and when
 * the storage is free. Beside a config and a session, a bound transfer
 * endpoint holds a time base given to it, until
 * wz_capi_c_transfer_endpoint_drop has returned. The table's
 * drop(context), when it is not NULL, runs once, after the last read, when
 * the last of them let go.
 *
 * NOT A NODE'S. A config that opens a node forwarding between its links
 * (a router, or a peer that keeps its south apart) is not timed by a
 * time base: z_open of such a config that names one is refused with
 * Z_EINVAL rather than run on the system's clock.
 * ------------------------------------------------------------------ */

/* The calls the program supplies. now_ns is required; drop may be NULL. 32
 * bytes on a 64-bit target, 16 on a 32-bit one; the base ends with now_ns. */
typedef struct wz_capi_c_time_base_t {
  size_t struct_size; /* sizeof this struct, set by the program */
  void *context;
  uint64_t (*now_ns)(void *context);
  void (*drop)(void *context);
} wz_capi_c_time_base_t;

typedef struct wz_capi_c_owned_time_base_t { void *_handle; } wz_capi_c_owned_time_base_t;
typedef struct wz_capi_c_loaned_time_base_t { void *_handle; } wz_capi_c_loaned_time_base_t;
typedef struct wz_capi_c_moved_time_base_t { wz_capi_c_owned_time_base_t _this; } wz_capi_c_moved_time_base_t;

/* The bytes of storage a time base takes, wherever the storage starts,
 * written to out (WHO OWNS WHAT). Z_OK; Z_ENULL for a NULL out. Since
 * revision @abi-revision(storage-told-its-length-c). */
z_result_t wz_capi_c_time_base_storage_size(size_t *out);

/* A time base over the calls in time_base, which are copied, lying in the
 * len bytes at storage (WHO OWNS WHAT). this_ holds a gravestone on every
 * error, and storage is then untouched. Z_OK; Z_ENULL for a NULL this_,
 * storage or time_base, or a NULL now_ns; Z_EINVAL for a struct_size short
 * of now_ns, or a len short of what wz_capi_c_time_base_storage_size says;
 * WZ_CAPI_C_E_UNSUPPORTED for a call set that this library does not have.
 * Since revision @abi-revision(storage-told-its-length-c). */
z_result_t wz_capi_c_time_base_new_in(wz_capi_c_owned_time_base_t *this_,
                                      void *storage, size_t len,
                                      const wz_capi_c_time_base_t *time_base);

/* The session opened from config times its deadlines by time_base; a
 * second call replaces the first. The config holds a reference of its
 * own. Z_OK; Z_ENULL for a NULL config, a NULL time base or a
 * gravestone. */
z_result_t wz_capi_c_config_time_base(
    z_loaned_config_t *config, const wz_capi_c_loaned_time_base_t *time_base);

/* The program's time has moved on: every wait of a session on time_base
 * whose time has come by the program's reading now ends. Z_OK; Z_ENULL
 * for a NULL time base or a gravestone. */
z_result_t wz_capi_c_time_base_advanced(
    const wz_capi_c_loaned_time_base_t *time_base);

const wz_capi_c_loaned_time_base_t *wz_capi_c_time_base_loan(
    const wz_capi_c_owned_time_base_t *this_);
wz_capi_c_moved_time_base_t *wz_capi_c_time_base_move(
    wz_capi_c_owned_time_base_t *this_);
void wz_capi_c_time_base_drop(wz_capi_c_moved_time_base_t *this_);
void wz_capi_c_internal_time_base_null(wz_capi_c_owned_time_base_t *this_);
bool wz_capi_c_internal_time_base_check(
    const wz_capi_c_owned_time_base_t *this_);

/* ------------------------------------------------------------------ *
 * Revision @abi-revision(capi-c-program-transport-drive-step):
 * A TRANSPORT THE PROGRAM SUPPLIES, THE APPLICATION'S DRIVE AND ITS STEP.
 *
 * In builds with the `app-transport`, `config-drive` and `session-step`
 * features, each OFF by default (zenoh-c has no such functions). The pico
 * ABI's zext_transport_*,
 * zext_config_set_drive and zext_session_step are the same functions
 * under that ABI's names, with the same numbers.
 *
 * THE TRANSPORT. A program with a network stack of its own gives the
 * session that stack in place of the system's sockets: the session calls
 * open, send and close; the program hands in what arrives
 * (wz_capi_c_transport_received, _received_meta), what happens to a link
 * (wz_capi_c_transport_event, _failed) and the streams it accepts
 * (wz_capi_c_transport_accepted). The session names every link: open is
 * handed the handle of the link it opens, which the transport holds
 * before open is called. A handle is never reused; 0 names none.
 *
 * WHO OWNS WHAT. The program makes the transport
 * (wz_capi_c_transport_new_in) in storage of its own, holds it until
 * wz_capi_c_transport_drop, and names it in every call it makes, so it can
 * hand in bytes while z_open is still running the handshake of a dial.
 * STORAGE OF THE PROGRAM'S, at the head of this file, says where it may
 * lie, what holds it beside the program and when the storage is free: a
 * config (wz_capi_c_config_transport) and a session hold a transport, and
 * nothing else does. The table's drop(context), when it is not NULL, runs
 * once, after the last call of open, send and close, when the last of them
 * let go.
 *
 * WHAT IT CARRIES. A session over the transport opens every connect and
 * listen locator of its config over it. z_open of a config that scouts,
 * or that names no locator, is refused with WZ_CAPI_C_E_UNSUPPORTED; one
 * that names a locator no kind of link carries is refused with Z_EINVAL.
 *
 * THE DRIVE. A session is driven by its read task (the default), or by
 * the application (WZ_CAPI_C_DRIVE_APPLICATION): then the session starts
 * no thread, the thread that opened it is its drive thread, every call
 * into the program's transport for a link of the session is made on it,
 * z_open only begins the first dial, and the program completes the open by
 * stepping the session (wz_capi_c_session_step) until faces_up is above 0.
 * z_close, and a step, made on another thread are refused with
 * WZ_CAPI_C_E_NOT_DRIVE_THREAD. Sessions of either drive may open over one
 * transport, in any order: its calls for two different links may then be
 * made at once, on two threads. A put or a delete made while
 * the session holds no transport (a client's link not up) reaches no
 * node and answers Z_OK, as zenoh-c's does; a session that states "refuse"
 * at zext/policies/send-without-link answers it Z_EGENERIC, and counts it
 * (writes_not_sent) where the application drives it.
 *
 * INSIDE A CALL. The program's open, send, close and drained may call the
 * transport's functions, and any function of the session whose link they
 * are called for: none of those waits there for the call to return. One
 * that would send, declare, ask or close is refused with Z_EGENERIC, a
 * step with WZ_CAPI_C_E_STEP_REENTERED (or, of a session the library
 * drives, one of timeout_ms 0 with nothing to do answers Z_OK, having done
 * nothing), and one that lets go of something leaves it to the session's
 * next step. The session itself is not dropped from inside a call of its
 * own transport.
 *
 * THE STRUCTS. Each carries its size first: struct_size is the
 * program's sizeof. A struct the program hands is read no further than
 * its size, and one the library fills is written no further; a member a
 * later revision appends lies past the size of a program built before it.
 * ------------------------------------------------------------------ */

/* The codes of these functions, outside zenoh-c's Z_E* range as this
 * ABI's other own codes are. */
/* A capability the build or the transport does not carry. */
#define WZ_CAPI_C_E_UNSUPPORTED (-105)
/* A link the transport does not hold. */
#define WZ_CAPI_C_E_LINK_UNKNOWN (-106)
/* A link that is not up yet. */
#define WZ_CAPI_C_E_LINK_NOT_OPEN (-107)
/* A link closing or closed, still held. */
#define WZ_CAPI_C_E_LINK_CLOSED (-108)
/* A call a link of that kind does not take (bytes on a listener). */
#define WZ_CAPI_C_E_LINK_KIND (-109)
/* A link whose queue cannot take the bytes now: drained(context, link)
 * follows once it can. */
#define WZ_CAPI_C_E_LINK_FULL (-110)
/* A step of a session whose read task runs. */
#define WZ_CAPI_C_E_READ_TASK_RUNS (-111)
/* A call off the drive thread of a session the application drives. */
#define WZ_CAPI_C_E_NOT_DRIVE_THREAD (-112)
/* A step made from inside a step or a call into the program's
 * transport. */
#define WZ_CAPI_C_E_STEP_REENTERED (-113)

typedef uint64_t wz_capi_c_link_t;

typedef uint8_t wz_capi_c_link_kind_t;
#define WZ_CAPI_C_LINK_STREAM_DIAL ((wz_capi_c_link_kind_t)0)
#define WZ_CAPI_C_LINK_STREAM_LISTEN ((wz_capi_c_link_kind_t)1)
#define WZ_CAPI_C_LINK_DATAGRAM ((wz_capi_c_link_kind_t)2)
#define WZ_CAPI_C_LINK_GROUP ((wz_capi_c_link_kind_t)3)
#define WZ_CAPI_C_LINK_DATAGRAM_LISTEN ((wz_capi_c_link_kind_t)4)

typedef int8_t wz_capi_c_link_result_t;
#define WZ_CAPI_C_LINK_OK ((wz_capi_c_link_result_t)0)
#define WZ_CAPI_C_LINK_WOULD_BLOCK ((wz_capi_c_link_result_t)1)
#define WZ_CAPI_C_LINK_CLOSED ((wz_capi_c_link_result_t)2)
#define WZ_CAPI_C_LINK_FAILED ((wz_capi_c_link_result_t)3)

typedef uint8_t wz_capi_c_link_event_t;
#define WZ_CAPI_C_LINK_EVENT_CONNECTED ((wz_capi_c_link_event_t)0)
#define WZ_CAPI_C_LINK_EVENT_CLOSED ((wz_capi_c_link_event_t)1)
#define WZ_CAPI_C_LINK_EVENT_WRITABLE ((wz_capi_c_link_event_t)2)

typedef uint32_t wz_capi_c_datagram_facts_t;
#define WZ_CAPI_C_DATAGRAM_FACT_DESTINATION ((wz_capi_c_datagram_facts_t)1)
#define WZ_CAPI_C_DATAGRAM_FACT_INTERFACE ((wz_capi_c_datagram_facts_t)2)

typedef wz_capi_c_link_result_t (*wz_capi_c_transport_open_fn)(
    void *context, wz_capi_c_link_t link, wz_capi_c_link_kind_t kind,
    const char *locator);
typedef wz_capi_c_link_result_t (*wz_capi_c_transport_send_fn)(
    void *context, wz_capi_c_link_t link, const uint8_t *data, size_t len,
    size_t *written);
typedef void (*wz_capi_c_transport_close_fn)(void *context,
                                             wz_capi_c_link_t link);
typedef void (*wz_capi_c_transport_drained_fn)(void *context,
                                               wz_capi_c_link_t link);
typedef void (*wz_capi_c_transport_drop_fn)(void *context);

/* The calls the program supplies. open, send and close are required;
 * drained and drop may be NULL. datagram_facts states what the program
 * hands with every group datagram; reserved is 0. */
typedef struct wz_capi_c_transport_t {
  size_t struct_size;
  void *context;
  wz_capi_c_transport_open_fn open;
  wz_capi_c_transport_send_fn send;
  wz_capi_c_transport_close_fn close;
  wz_capi_c_transport_drained_fn drained;
  wz_capi_c_transport_drop_fn drop;
  wz_capi_c_datagram_facts_t datagram_facts;
  uint32_t reserved;
} wz_capi_c_transport_t;

/* What the program hands with one datagram: the locator it came from,
 * the address it was sent to and the interface it arrived on, each
 * NUL-terminated or NULL. */
typedef struct wz_capi_c_datagram_meta_t {
  size_t struct_size;
  const char *source;
  const char *destination;
  const char *iface;
} wz_capi_c_datagram_meta_t;

typedef uint8_t wz_capi_c_link_cause_kind_t;
#define WZ_CAPI_C_LINK_CAUSE_UNSTATED ((wz_capi_c_link_cause_kind_t)0)
#define WZ_CAPI_C_LINK_CAUSE_REFUSED ((wz_capi_c_link_cause_kind_t)1)
#define WZ_CAPI_C_LINK_CAUSE_RESET ((wz_capi_c_link_cause_kind_t)2)
#define WZ_CAPI_C_LINK_CAUSE_TIMEOUT ((wz_capi_c_link_cause_kind_t)3)
#define WZ_CAPI_C_LINK_CAUSE_UNREACHABLE ((wz_capi_c_link_cause_kind_t)4)
#define WZ_CAPI_C_LINK_CAUSE_CLOSED_BY_PEER ((wz_capi_c_link_cause_kind_t)5)
#define WZ_CAPI_C_LINK_CAUSE_NAME_NOT_FOUND ((wz_capi_c_link_cause_kind_t)11) /* the host name stands for no
                                                  address */
#define WZ_CAPI_C_LINK_CAUSE_SECURE ((wz_capi_c_link_cause_kind_t)12) /* the secure channel was not agreed */
#define WZ_CAPI_C_LINK_CAUSE_NO_SOCKET ((wz_capi_c_link_cause_kind_t)17) /* the host gave no socket, port or
                                             memory for it */
#define WZ_CAPI_C_LINK_CAUSE_OTHER ((wz_capi_c_link_cause_kind_t)255)

/* Why a link went (wz_capi_c_transport_failed): a kind, and the stack's
 * own number (errno, a Winsock code), 0 for none. reserved is 0; a byte of it
 * set is WZ_CAPI_C_E_UNSUPPORTED. */
typedef struct wz_capi_c_link_cause_t {
  size_t struct_size;
  wz_capi_c_link_cause_kind_t kind;
  uint8_t reserved[3];
  int32_t native;
} wz_capi_c_link_cause_t;

typedef struct wz_capi_c_owned_transport_t { void *_handle; } wz_capi_c_owned_transport_t;
typedef struct wz_capi_c_loaned_transport_t { void *_handle; } wz_capi_c_loaned_transport_t;
typedef struct wz_capi_c_moved_transport_t { wz_capi_c_owned_transport_t _this; } wz_capi_c_moved_transport_t;

/* The bytes of storage a transport takes, wherever the storage starts,
 * written to out (WHO OWNS WHAT). Z_OK; Z_ENULL for a NULL out. Since
 * revision @abi-revision(storage-told-its-length-c). */
z_result_t wz_capi_c_transport_storage_size(size_t *out);

/* A transport over the calls in transport, read no further than its
 * struct_size, lying in the len bytes at storage (WHO OWNS WHAT). this_
 * holds the gravestone on every error, and storage is then untouched. Z_OK;
 * Z_ENULL for a NULL this_, storage, transport, open, send or close;
 * Z_EINVAL for a size short of close, an unnamed fact, or a len short of
 * what wz_capi_c_transport_storage_size says; WZ_CAPI_C_E_UNSUPPORTED for a
 * reserved that is not 0. Since revision
 * @abi-revision(storage-told-its-length-c). */
z_result_t wz_capi_c_transport_new_in(wz_capi_c_owned_transport_t *this_,
                                      void *storage, size_t len,
                                      const wz_capi_c_transport_t *transport);

/* The session opened from config opens its links over transport. The
 * config holds a reference. */
z_result_t wz_capi_c_config_transport(
    z_loaned_config_t *config,
    const wz_capi_c_loaned_transport_t *transport);

/* len bytes arrived on link; source is the locator a datagram came from,
 * or NULL. The bytes are copied before this returns. */
z_result_t wz_capi_c_transport_received(
    const wz_capi_c_loaned_transport_t *transport, wz_capi_c_link_t link,
    const uint8_t *data, size_t len, const char *source);

/* wz_capi_c_transport_received with what the program hands with the
 * datagram in meta. */
z_result_t wz_capi_c_transport_received_meta(
    const wz_capi_c_loaned_transport_t *transport, wz_capi_c_link_t link,
    const uint8_t *data, size_t len, const wz_capi_c_datagram_meta_t *meta);

/* event happened to link. */
z_result_t wz_capi_c_transport_event(
    const wz_capi_c_loaned_transport_t *transport, wz_capi_c_link_t link,
    wz_capi_c_link_event_t event);

/* link failed for cause; it is closed as WZ_CAPI_C_LINK_EVENT_CLOSED
 * closes it, the bytes not yet read still read first. */
z_result_t wz_capi_c_transport_failed(
    const wz_capi_c_loaned_transport_t *transport, wz_capi_c_link_t link,
    const wz_capi_c_link_cause_t *cause);

/* The program accepted a stream on listener from remote (a locator);
 * *out_link receives its handle, 0 on every error. */
z_result_t wz_capi_c_transport_accepted(
    const wz_capi_c_loaned_transport_t *transport, wz_capi_c_link_t listener,
    const char *remote, wz_capi_c_link_t *out_link);

const wz_capi_c_loaned_transport_t *wz_capi_c_transport_loan(
    const wz_capi_c_owned_transport_t *this_);
wz_capi_c_moved_transport_t *wz_capi_c_transport_move(
    wz_capi_c_owned_transport_t *this_);
void wz_capi_c_transport_drop(wz_capi_c_moved_transport_t *this_);
void wz_capi_c_internal_transport_null(wz_capi_c_owned_transport_t *this_);
bool wz_capi_c_internal_transport_check(
    const wz_capi_c_owned_transport_t *this_);

typedef uint8_t wz_capi_c_drive_t;
#define WZ_CAPI_C_DRIVE_LIBRARY ((wz_capi_c_drive_t)0)
#define WZ_CAPI_C_DRIVE_APPLICATION ((wz_capi_c_drive_t)1)

/* The session opened from config is driven as drive says. Z_EINVAL for
 * a value that is neither. */
z_result_t wz_capi_c_config_drive(z_loaned_config_t *config,
                                  wz_capi_c_drive_t drive);

/* What a step did and left: when the session is next due, in
 * milliseconds of its clock (UINT32_MAX with nothing due), the datagrams
 * and the writes not sent since the last report, and the links up, in 32
 * bits since revision @abi-revision(one-type-each-family-c). */
typedef struct wz_capi_c_session_step_report_t {
  size_t struct_size;
  uint32_t next_due_ms;
  uint32_t sends_not_made;
  uint32_t writes_not_sent;
  uint32_t faces_up;
} wz_capi_c_session_step_report_t;

/* Step session once on the calling thread, and write what it did and left
 * to report when it is not NULL. How long it waits for input is by the
 * drive (THE DRIVE, above):
 *
 *   WZ_CAPI_C_DRIVE_LIBRARY      at most timeout_ms, and no longer than
 *                                until input comes. While a dial is under
 *                                way timeout_ms bounds the wait for its
 *                                answer; a step with 0 returns at once.
 *   WZ_CAPI_C_DRIVE_APPLICATION  not at all: timeout_ms is not read, and
 *                                every step returns at once. Between two
 *                                steps the program sleeps for the report's
 *                                next_due_ms, or until its own transport
 *                                has input or it has work of its own,
 *                                whichever is first; one that steps again
 *                                without sleeping keeps one core busy. The
 *                                library tells it of no input on the
 *                                system's sockets, so over those it sleeps
 *                                no longer than it can leave input unread.
 *
 * Under either, a reply its callbacks make that its link has no room to
 * take or hold is refused at once. A step made while another thread's step
 * reads the session, or inside a callback, reads nothing and returns Z_OK at
 * once, its report written. WZ_CAPI_C_E_READ_TASK_RUNS while its read task
 * runs;
 * WZ_CAPI_C_E_NOT_DRIVE_THREAD off its drive thread;
 * WZ_CAPI_C_E_STEP_REENTERED from inside a step or a call into the
 * transport; Z_ESESSION_CLOSED for a closed session; Z_EINVAL for a
 * report short of its base. */
z_result_t wz_capi_c_session_step(const z_loaned_session_t *session,
                                  uint32_t timeout_ms,
                                  wz_capi_c_session_step_report_t *report);

/* ------------------------------------------------------------------ *
 * The endpoint of a transfer protocol
 * (revision @abi-revision(transfer-endpoint-capi-c)).
 *
 * In builds with the `transfer-endpoint` feature, which is OFF by default
 * (zenoh-c has no such functions): a participant that moves messages
 * larger than a sample by a transfer protocol builds the library with it
 * on. These are the zext_transfer_endpoint_* functions of the pico ABI
 * (zext.h) under this library's names and result codes, one body behind
 * both: each struct has the layout of its zext_ twin and each number the
 * value of its ZEXT_ twin.
 *
 * A TRANSFER PROTOCOL is how an application moves one message larger than
 * a sample: the channels it puts on (each a key of the program's), the
 * messages it says on them (an offer, the answer, the pieces, the end and
 * the word on it, an abort) and where each number of a message lies. The
 * program hands it over as JSON text; the library holds no protocol of its
 * own.
 *
 * THE ENDPOINT is one node of such a protocol: it offers each message it
 * sends to its receivers, asks a busy one again, cuts the message into
 * pieces for those that took it and asks each whether it has it; it
 * answers an offer it has room for, joins the pieces in a place of the
 * storage the program lends and tells the program of the message whole.
 * It keeps the protocol's times: an answer awaited, a silent transfer
 * given up, a place that still names the transfer of a message given back.
 *
 * THE PROGRAM CARRIES THE SAMPLES. The endpoint opens no session and
 * declares nothing: the program hands it each sample it receives on the
 * key of one of the protocol's channels
 * (wz_capi_c_transfer_endpoint_receive, the channel by its place in the
 * protocol's list, wz_capi_c_transfer_endpoint_find_channel), asks it for
 * each sample it owes (wz_capi_c_transfer_endpoint_next_put), puts that
 * sample on the channel's key, to the node it names when it names one,
 * and says what came of the put (wz_capi_c_transfer_endpoint_settle).
 * Or the program binds the endpoint to a session
 * (wz_capi_c_transfer_endpoint_bind), which then carries its samples and
 * keeps its time, and drives it (wz_capi_c_transfer_endpoint_drive).
 *
 * TIME is the program's: each function that moves one takes now_ms,
 * milliseconds of a clock the program chooses and never sets back, and
 * wz_capi_c_transfer_endpoint_get_next_due says when
 * wz_capi_c_transfer_endpoint_poll next has something to do.
 *
 * WHAT THE PROGRAM IS TOLD is pulled:
 * wz_capi_c_transfer_endpoint_next_event hands out one event at a time,
 * and no function calls into the program.
 *
 * OWNERSHIP. The endpoint is the program's from _new_in until _drop,
 * which leaves the null state; the storage is the endpoint's until the
 * drop returns. A message sent is the caller's and read where it lies, so
 * it is kept unchanged until its WZ_CAPI_C_TRANSFER_EVENT_OVER, or the
 * drop. A message received whole lies in the storage until it is given back
 * (wz_capi_c_transfer_endpoint_give_back). A put's bytes lie in the
 * endpoint's own area until the next put is asked for. Nothing is
 * allocated per sample or per message: what the endpoint holds is
 * allocated once, when it is made. A refusal string is the program's to
 * drop.
 *
 * THREADS. One endpoint may be called from several threads, each
 * function under its lock.
 * ------------------------------------------------------------------ */

/* Nothing of what the function names is there: no such channel, message,
 * place or event. Outside zenoh-c's Z_E* range, as this ABI's other own
 * codes are. */
#define WZ_CAPI_C_E_NOT_FOUND (-114)

/* What a message of a transfer is (wz_capi_c_transfer_put_t's kind). */
typedef uint8_t wz_capi_c_transfer_class_t;
#define WZ_CAPI_C_TRANSFER_CLASS_OFFER ((wz_capi_c_transfer_class_t)0)
#define WZ_CAPI_C_TRANSFER_CLASS_ANSWER ((wz_capi_c_transfer_class_t)1)
#define WZ_CAPI_C_TRANSFER_CLASS_PIECE ((wz_capi_c_transfer_class_t)2)
#define WZ_CAPI_C_TRANSFER_CLASS_END ((wz_capi_c_transfer_class_t)3)
#define WZ_CAPI_C_TRANSFER_CLASS_END_ANSWER ((wz_capi_c_transfer_class_t)4)
#define WZ_CAPI_C_TRANSFER_CLASS_ABORT ((wz_capi_c_transfer_class_t)5)
#define WZ_CAPI_C_TRANSFER_CLASS_ABORT_ANSWER ((wz_capi_c_transfer_class_t)6)

/* Whom a sample is put to. */
typedef uint8_t wz_capi_c_transfer_to_t;
/* whoever subscribes to the channel's key */
#define WZ_CAPI_C_TRANSFER_TO_KEY ((wz_capi_c_transfer_to_t)0)
/* the one node the put names, over the link that reaches it */
#define WZ_CAPI_C_TRANSFER_TO_NODE ((wz_capi_c_transfer_to_t)1)

/* What came of a put (wz_capi_c_transfer_endpoint_settle). */
typedef uint8_t wz_capi_c_transfer_put_outcome_t;
/* the session took it */
#define WZ_CAPI_C_TRANSFER_PUT_SENT ((wz_capi_c_transfer_put_outcome_t)0)
/* no link reaches the node it is for */
#define WZ_CAPI_C_TRANSFER_PUT_UNREACHABLE ((wz_capi_c_transfer_put_outcome_t)1)
/* the session could not take it now; it is asked for again after the next
 * poll. */
#define WZ_CAPI_C_TRANSFER_PUT_LATER ((wz_capi_c_transfer_put_outcome_t)2)

/* What an event tells (wz_capi_c_transfer_endpoint_event_t's kind). */
typedef uint8_t wz_capi_c_transfer_event_kind_t;
/* no event: what a function that found none leaves */
#define WZ_CAPI_C_TRANSFER_EVENT_NONE ((wz_capi_c_transfer_event_kind_t)0)
/* a message was received whole: whole and whole_len, until given back; asks
 * says whether the program is to keep or reject it first with
 * wz_capi_c_transfer_endpoint_judge, told so where the options' judges is set */
#define WZ_CAPI_C_TRANSFER_EVENT_RECEIVED ((wz_capi_c_transfer_event_kind_t)1)
/* a message being received never became whole: failure says why */
#define WZ_CAPI_C_TRANSFER_EVENT_FAILED ((wz_capi_c_transfer_event_kind_t)2)
/* a message sent is over for one of its receivers: end says how */
#define WZ_CAPI_C_TRANSFER_EVENT_RECEIVER_ENDED ((wz_capi_c_transfer_event_kind_t)3)
/* a message sent is over for every receiver: its bytes are the program's */
#define WZ_CAPI_C_TRANSFER_EVENT_OVER ((wz_capi_c_transfer_event_kind_t)4)
/* a transfer is offered and holds place: asks says whether the program is to
 * take or refuse it with wz_capi_c_transfer_endpoint_admit. Told where the
 * options' decides is set. */
#define WZ_CAPI_C_TRANSFER_EVENT_OFFERED ((wz_capi_c_transfer_event_kind_t)5)

/* How a receiver of a message sent came out. */
typedef uint8_t wz_capi_c_transfer_end_t;
/* it said it has the message */
#define WZ_CAPI_C_TRANSFER_END_RELEASED ((wz_capi_c_transfer_end_t)0)
/* every piece was sent, and the protocol has nothing it says to that: the
 * session took them for the links it has, a multicast group's among them,
 * and what a group was given says nothing of who has it */
#define WZ_CAPI_C_TRANSFER_END_SENT ((wz_capi_c_transfer_end_t)1)
/* every piece was sent, and it never said it has the message */
#define WZ_CAPI_C_TRANSFER_END_UNCONFIRMED ((wz_capi_c_transfer_end_t)2)
/* it refused the message: the offer of it, or the message once every piece
 * was sent (its answer to the end was not that it has it) */
#define WZ_CAPI_C_TRANSFER_END_REFUSED ((wz_capi_c_transfer_end_t)3)
/* it never answered the offer */
#define WZ_CAPI_C_TRANSFER_END_UNANSWERED ((wz_capi_c_transfer_end_t)4)
/* it gave the transfer up */
#define WZ_CAPI_C_TRANSFER_END_ABORTED ((wz_capi_c_transfer_end_t)5)
/* no link reaches it */
#define WZ_CAPI_C_TRANSFER_END_GONE ((wz_capi_c_transfer_end_t)6)
/* the program gave the message up, or a number of it outgrew its place */
#define WZ_CAPI_C_TRANSFER_END_CANCELLED ((wz_capi_c_transfer_end_t)7)
/* nothing it was owed could be put for as long as the endpoint allows */
#define WZ_CAPI_C_TRANSFER_END_STALLED ((wz_capi_c_transfer_end_t)8)

/* What a receiver answered an offer, or the end of a transfer, by the
 * protocol's word for it (wz_capi_c_transfer_endpoint_event_t's answer). */
typedef uint8_t wz_capi_c_transfer_answer_t;
/* it answered none, or none the protocol names */
#define WZ_CAPI_C_TRANSFER_ANSWER_NONE ((wz_capi_c_transfer_answer_t)0)
/* "accepted": it took the transfer */
#define WZ_CAPI_C_TRANSFER_ANSWER_ACCEPTED ((wz_capi_c_transfer_answer_t)1)
/* "no_room": no room for the message now */
#define WZ_CAPI_C_TRANSFER_ANSWER_NO_ROOM ((wz_capi_c_transfer_answer_t)2)
/* "busy": as many transfers under way as it takes; asked again */
#define WZ_CAPI_C_TRANSFER_ANSWER_BUSY ((wz_capi_c_transfer_answer_t)3)
/* "unsupported": it takes no message of the target offered */
#define WZ_CAPI_C_TRANSFER_ANSWER_UNSUPPORTED ((wz_capi_c_transfer_answer_t)4)
/* "invalid_size": it can never take a message of that size */
#define WZ_CAPI_C_TRANSFER_ANSWER_INVALID_SIZE ((wz_capi_c_transfer_answer_t)5)
/* "invalid_parameter": the offer broke the protocol */
#define WZ_CAPI_C_TRANSFER_ANSWER_INVALID_PARAMETER ((wz_capi_c_transfer_answer_t)6)
/* "not_held": asked the end of a transfer, it does not hold the message
 * whole; an answer to an end, never to an offer. */
#define WZ_CAPI_C_TRANSFER_ANSWER_NOT_HELD ((wz_capi_c_transfer_answer_t)7)

/* What ended a message being received before it was whole. */
typedef uint8_t wz_capi_c_transfer_failure_t;
/* a piece said the message cannot become whole */
#define WZ_CAPI_C_TRANSFER_FAILURE_BROKEN ((wz_capi_c_transfer_failure_t)0)
/* its sender said it had sent every piece, and one had not arrived */
#define WZ_CAPI_C_TRANSFER_FAILURE_INCOMPLETE ((wz_capi_c_transfer_failure_t)1)
/* its sender gave it up */
#define WZ_CAPI_C_TRANSFER_FAILURE_ABORTED ((wz_capi_c_transfer_failure_t)2)
/* it was silent for longer than it may */
#define WZ_CAPI_C_TRANSFER_FAILURE_LEASE ((wz_capi_c_transfer_failure_t)3)
/* the program gave it up */
#define WZ_CAPI_C_TRANSFER_FAILURE_CANCELLED ((wz_capi_c_transfer_failure_t)4)
/* a piece of it was written in another version of the protocol */
#define WZ_CAPI_C_TRANSFER_FAILURE_VERSION ((wz_capi_c_transfer_failure_t)5)
/* no link reaches its sender any more */
#define WZ_CAPI_C_TRANSFER_FAILURE_GONE ((wz_capi_c_transfer_failure_t)6)
/* the program rejected it whole (wz_capi_c_transfer_endpoint_judge,
 * wz_capi_c_transfer_endpoint_reject) */
#define WZ_CAPI_C_TRANSFER_FAILURE_REJECTED ((wz_capi_c_transfer_failure_t)7)

/* Why an endpoint gives a transfer up, as the abort it sends says, by the
 * protocol's word for it (wz_capi_c_transfer_endpoint_judge's reason). */
typedef uint8_t wz_capi_c_transfer_abort_reason_t;
/* none: the message is kept */
#define WZ_CAPI_C_TRANSFER_ABORT_REASON_NONE ((wz_capi_c_transfer_abort_reason_t)0)
/* "broken": the message cannot become whole, or the program will not take it */
#define WZ_CAPI_C_TRANSFER_ABORT_REASON_BROKEN ((wz_capi_c_transfer_abort_reason_t)1)
/* "lease": silent, or not judged, for longer than it may */
#define WZ_CAPI_C_TRANSFER_ABORT_REASON_LEASE ((wz_capi_c_transfer_abort_reason_t)2)
/* "gone": no link reaches the other side any more */
#define WZ_CAPI_C_TRANSFER_ABORT_REASON_GONE ((wz_capi_c_transfer_abort_reason_t)3)

/* Which numbers of an event a message said (wz_capi_c_transfer_endpoint_event_t's
 * has, bits). */
typedef uint16_t wz_capi_c_transfer_has_t;
#define WZ_CAPI_C_TRANSFER_HAS_SENDER ((wz_capi_c_transfer_has_t)1)
#define WZ_CAPI_C_TRANSFER_HAS_TARGET ((wz_capi_c_transfer_has_t)2)
#define WZ_CAPI_C_TRANSFER_HAS_TOTAL ((wz_capi_c_transfer_has_t)4)
#define WZ_CAPI_C_TRANSFER_HAS_REASON ((wz_capi_c_transfer_has_t)8)
#define WZ_CAPI_C_TRANSFER_HAS_RESULT ((wz_capi_c_transfer_has_t)16)
#define WZ_CAPI_C_TRANSFER_HAS_KEY ((wz_capi_c_transfer_has_t)32)

typedef struct wz_capi_c_owned_transfer_endpoint_t {
  void *_handle;
} wz_capi_c_owned_transfer_endpoint_t;
typedef struct wz_capi_c_loaned_transfer_endpoint_t {
  void *_handle;
} wz_capi_c_loaned_transfer_endpoint_t;
typedef struct wz_capi_c_moved_transfer_endpoint_t {
  wz_capi_c_owned_transfer_endpoint_t _this;
} wz_capi_c_moved_transfer_endpoint_t;

/* How much an endpoint holds at once. */
typedef struct wz_capi_c_transfer_endpoint_shape_t {
  size_t struct_size; /* sizeof this struct, set by the program */
  size_t messages;    /* messages being sent at once */
  size_t receivers;   /* receivers of all of them together */
  size_t places;      /* messages being received at once */
  size_t place_bytes; /* the longest message received, in bytes */
} wz_capi_c_transfer_endpoint_shape_t;

/* How an endpoint conducts its transfers: 104 bytes on every target, with
 * no padding. A time is in milliseconds. */
typedef struct wz_capi_c_transfer_endpoint_options_t {
  size_t struct_size; /* sizeof this struct, set by the program */
#if SIZE_MAX == 0xFFFFFFFFu
  uint32_t reserved_size; /* zero; struct_size takes 8 bytes on every target */
#endif
  uint64_t me;    /* the number this node is known by, sending and receiving */
  uint64_t id;    /* the id its transfers have, their counting bits apart */
  uint64_t first; /* the count of its first transfer's id */
  uint32_t piece_bytes;  /* the most bytes a piece carries: offered by a
                            sender, the most a receiver answers and takes;
                            0 as many as a sample of put_bytes holds. One
                            longer, or other than a size the protocol
                            states, is refused */
  uint32_t answer_ms;    /* how long an answer to an offer is awaited */
  uint32_t offers;       /* how often an offer is made in all */
  uint32_t busy_retries; /* how often a busy receiver is asked again */
  uint32_t retry_min_ms; /* the least time before it is asked again */
  uint32_t retry_max_ms; /* the most time before it is asked again */
  uint32_t end_ms;       /* how long a word on the end is awaited */
  uint32_t ends;         /* how often it is asked for in all; end_ms times
                            ends past a lease_ms not 0 is refused, so a
                            sender asks no longer than a receiver
                            remembers */
  uint32_t lease_ms;     /* how long a transfer may be silent where its
                            sender states no time; 0 for ever. A message
                            of the transfer is taken to arrive within it,
                            or never */
  uint32_t linger_ms;    /* how long a transfer that is over is still
                            named, at least: it is for twice the
                            transfer's lease since the last message of it
                            heard where that is longer. Its place is given
                            to the next transfer that needs one, and keeps
                            its name alone; a place that keeps the name of
                            a failed one still named is not given away
                            again before then, the next told busy. */
  uint32_t put_bytes;    /* the most bytes of one sample it puts; 0 the
                            default, 1400. */
  uint32_t stall_ms;     /* how long a receiver may go with none of its puts
                            taken before it is given up; 0 the default,
                            500. */
  uint32_t decides;      /* nonzero: the program judges each transfer offered
                            that there is room for, told
                            WZ_CAPI_C_TRANSFER_EVENT_OFFERED and answering with
                            wz_capi_c_transfer_endpoint_admit; 0 every one is
                            taken. */
  uint32_t decide_ms;    /* how long the program has to judge one before its
                            sender is told the receiver is busy; 0 the
                            default, 500. */
  uint32_t judges;       /* nonzero: the program judges each message received
                            whole, told WZ_CAPI_C_TRANSFER_EVENT_RECEIVED that
                            asks and answering with
                            wz_capi_c_transfer_endpoint_judge; 0 every one is
                            kept. */
  uint32_t judge_ms;     /* how long the program has to judge one before it
                            is given up and its sender told the reason
                            lease; 0 the default, 500. */
  uint32_t continues;    /* nonzero: first goes on from the ids an endpoint
                            this node had before sent under, and it sends
                            at once; 0 it puts nothing of what it sends,
                            and takes nothing it hears for an answer to
                            it, for three times lease_ms since it is
                            first told the time (by
                            wz_capi_c_transfer_endpoint_poll or another call
                            that says it), by when every word on the
                            former endpoint's transfers has come or
                            never will. */
  uint32_t reserved;     /* zero. */
} wz_capi_c_transfer_endpoint_options_t;

/* One receiver of a message sent: 24 bytes on every target. An element of
 * an array, so it has no struct_size and never grows.
 *
 * A node all zero is one the program does not know. Where the protocol puts
 * samples to nodes, the first node that answers the offer under number is
 * then the receiver's until the message is over, WHATEVER it answers: one
 * that is busy, or refuses, holds the receiver as one that takes it does, so
 * give each node of a deployment a number of its own. What another node says
 * under the number after is not taken, and counted
 * (wz_capi_c_transfer_endpoint_get_counts). */
typedef struct wz_capi_c_transfer_recipient_t {
  uint64_t number; /* the number the protocol knows it by */
  z_id_t node;     /* the node its samples are put to, on a channel whose
                      samples are put to one; all zero, not known */
} wz_capi_c_transfer_recipient_t;

/* A sample to put: 56 bytes on a 64-bit target, 40 on a 32-bit one, with no
 * padding. */
typedef struct wz_capi_c_transfer_put_t {
  size_t struct_size;  /* sizeof this struct, set by the program */
  const uint8_t *bytes; /* its payload, in the endpoint's area until the next
                           put is asked for, or the drop */
  size_t len;
  size_t channel;      /* the channel whose key it is put on, by its place in
                          the protocol's list */
  z_id_t node;         /* the node it is put to, when has_node */
  wz_capi_c_transfer_class_t kind; /* WZ_CAPI_C_TRANSFER_CLASS_* */
  wz_capi_c_transfer_to_t to;       /* WZ_CAPI_C_TRANSFER_TO_* */
  bool has_node;
  uint8_t reserved[5];
} wz_capi_c_transfer_put_t;

/* What came of a message: 112 bytes on a 64-bit target, 104 on a 32-bit one,
 * with no padding. A number that does not apply is 0. A struct_size that ends
 * before key is taken, and key is then not written. */
typedef struct wz_capi_c_transfer_endpoint_event_t {
  size_t struct_size; /* sizeof this struct, set by the program */
#if SIZE_MAX == 0xFFFFFFFFu
  uint32_t reserved_size; /* zero; struct_size takes 8 bytes on every target */
#endif
  uint64_t id;       /* the id of the transfer received; 0 for a protocol
                        that states none */
  uint64_t sender;   /* the number its sender is known by */
  uint64_t target;   /* the number of the message it moved */
  uint64_t total;    /* the bytes it moved */
  uint64_t reason;   /* the reason its sender gave a transfer up for */
  uint64_t bytes;    /* how many bytes of a message that failed had arrived */
  uint64_t receiver; /* the receiver a message sent is over for */
  uint64_t result;   /* what that receiver last said of it */
  uint32_t message;  /* the message sent, by the number its send gave it */
  uint32_t place;    /* the place a message received whole lies in */
  wz_capi_c_transfer_event_kind_t kind; /* WZ_CAPI_C_TRANSFER_EVENT_* */
  wz_capi_c_transfer_end_t end;         /* for _RECEIVER_ENDED */
  wz_capi_c_transfer_failure_t failure; /* for _FAILED */
  wz_capi_c_transfer_answer_t answer; /* for _RECEIVER_ENDED, the receiver's
                                    answer to the offer: a refused one's
                                    cause */
  wz_capi_c_transfer_has_t has; /* WZ_CAPI_C_TRANSFER_HAS_* of the numbers said */
  bool asks; /* for _OFFERED, true when the program is to take or refuse the
                   transfer with wz_capi_c_transfer_endpoint_admit; false for one
                   of a protocol with no offer, opened by its first piece,
                   which is received and given up with
                   wz_capi_c_transfer_endpoint_cancel_received. For _RECEIVED,
                   true when the program is to keep or reject the message with
                   wz_capi_c_transfer_endpoint_judge, which it does not give back
                   until then */
  uint8_t reserved[1];
  const uint8_t *whole; /* the message received whole, in the storage until
                           it is given back; NULL for another event */
  size_t whole_len;
  uint64_t key; /* the key of the instance of the message received */
} wz_capi_c_transfer_endpoint_event_t;

/* What an endpoint counted since it was made: 16 bytes on every target, with
 * no padding. */
typedef struct wz_capi_c_transfer_endpoint_counts_t {
  size_t struct_size; /* sizeof this struct, set by the program */
#if SIZE_MAX == 0xFFFFFFFFu
  uint32_t reserved_size; /* zero; struct_size takes 8 bytes on every target */
#endif
  uint64_t other_answers; /* the answers, words on an end and aborts not
                             taken, as another node had answered first under
                             the number of a receiver whose node the program
                             did not say */
} wz_capi_c_transfer_endpoint_counts_t;

/* The bytes of storage an endpoint of shape takes: places times
 * place_bytes. Z_OK; Z_ENULL for a NULL shape or out; Z_EINVAL for a
 * struct_size short of the base, a size past what one object may span, or
 * more places or messages than a 32-bit number counts. */
z_result_t wz_capi_c_transfer_endpoint_storage_size(
    const wz_capi_c_transfer_endpoint_shape_t *shape, size_t *out);

/* Known by 0, ids counted from 1, samples of 1400 bytes at most and pieces as
 * long as one holds, a receiver none of whose puts is taken for 500 ms given
 * up, an answer awaited 1000 ms and asked for 3 times, a busy receiver asked
 * again 3 times after 100 to 1000 ms, a word on the end awaited 1000 ms and
 * asked for 3 times, a silent transfer given up after 5000 ms, a place named
 * 5000 ms after its message is given back, every transfer offered that there
 * is room for taken (decides 0; 500 ms to judge one where it is set). */
void wz_capi_c_transfer_endpoint_options_default(
    wz_capi_c_transfer_endpoint_options_t *this_);

/* An endpoint of the transfer protocol protocol_json describes, holding as
 * much at once as shape says, the messages it receives in the len bytes at
 * storage (NULL where the shape takes none), made as options says (NULL: the
 * defaults). this_ holds the null state on every error; refusal may be NULL.
 *
 * Z_OK; Z_ENULL for a NULL this_ or protocol_json, or a NULL storage
 * where the shape takes some; Z_EINVAL for text that is not UTF-8, a
 * struct_size short of its base, a shape
 * wz_capi_c_transfer_endpoint_storage_size refuses, or a storage shorter than
 * it says; WZ_CAPI_C_E_UNSUPPORTED for a reserved byte of the options set;
 * Z_EPARSE for a protocol refused, one with no piece, a piece_bytes longer than a
 * piece can be or other than the size the protocol states, a put_bytes
 * shorter than a message of the protocol, an end_ms times ends past a
 * lease_ms not 0, or a decide_ms or judge_ms the program judges by past it,
 * refusal saying why; WZ_CAPI_C_E_FULL when the heap has no room for the
 * endpoint. */
z_result_t wz_capi_c_transfer_endpoint_new_in(
    wz_capi_c_owned_transfer_endpoint_t *this_, uint8_t *storage, size_t len,
    const wz_capi_c_transfer_endpoint_shape_t *shape, const char *protocol_json,
    const wz_capi_c_transfer_endpoint_options_t *options, z_owned_string_t *refusal);

/* The place of the channel called name in the protocol's list, written to
 * out. Z_OK; Z_ENULL for a NULL or dropped endpoint, name or out;
 * Z_EINVAL for a name that is not UTF-8; WZ_CAPI_C_E_NOT_FOUND for a name the
 * protocol has no channel of, out untouched. */
z_result_t wz_capi_c_transfer_endpoint_find_channel(
    const wz_capi_c_loaned_transfer_endpoint_t *this_, const char *name,
    size_t *out);

/* Take payload, a sample received at now_ms on the key of channel, which the
 * node from put (NULL: a node the program does not know). An offer the
 * endpoint has room for is taken; one it has none for is answered busy.
 * While the endpoint keeps as many such answers for its next puts as it has
 * room for, one more is not answered, as if the network had lost it. A piece
 * of a protocol whose order is arrival states no place in its message: a
 * program that hands in its first sample while a message is under way is told
 * the rest of it as whole.
 *
 * Z_OK, a message for another node among them; Z_ENULL for a NULL or
 * dropped endpoint, or a NULL payload with a length; Z_EINVAL for a channel
 * the protocol does not have; Z_EDESERIALIZE for a payload that is no message
 * of the channel, nothing moved. */
z_result_t wz_capi_c_transfer_endpoint_receive(
    const wz_capi_c_loaned_transfer_endpoint_t *this_, size_t channel,
    const uint8_t *payload, size_t len, const z_id_t *from, uint64_t now_ms);

/* Send the len bytes at message, the message the protocol knows by target,
 * to the count receivers at recipients; out_message (may be NULL) receives
 * the number its events name it by. refusal may be NULL. The bytes are not
 * copied: once Z_OK is answered the caller keeps them where they are,
 * unchanged, until the message's WZ_CAPI_C_TRANSFER_EVENT_OVER, or the drop.
 * A protocol whose messages state a key sends with
 * wz_capi_c_transfer_endpoint_send_keyed.
 *
 * Z_OK; Z_ENULL for a NULL or dropped endpoint, or a NULL message or
 * recipients with a length; Z_EINVAL for a message with no bytes or more than
 * the protocol moves, no receiver, one receiver named twice, a number that
 * does not fit its place in the protocol, a receiver whose node is all zero
 * where the protocol puts to a node before an answer to an offer on a key
 * could say which, or a protocol whose messages state a key;
 * WZ_CAPI_C_E_FULL while the endpoint holds as many messages or
 * receivers as its shape does, or a protocol with no id moves the same
 * message already. Nothing is sent on a refusal, and refusal says why. */
z_result_t wz_capi_c_transfer_endpoint_send(
    const wz_capi_c_loaned_transfer_endpoint_t *this_, const uint8_t *message,
    size_t len, uint64_t target, const wz_capi_c_transfer_recipient_t *recipients,
    size_t count, uint32_t *out_message, z_owned_string_t *refusal);

/* wz_capi_c_transfer_endpoint_send of the instance of the message key names, for
 * a protocol whose messages state a key: transfers of one target under two
 * keys are two transfers, under way at once. Returns as
 * wz_capi_c_transfer_endpoint_send does, and Z_EINVAL for a protocol whose
 * messages state no key. */
z_result_t wz_capi_c_transfer_endpoint_send_keyed(
    const wz_capi_c_loaned_transfer_endpoint_t *this_, const uint8_t *message,
    size_t len, uint64_t target, uint64_t key,
    const wz_capi_c_transfer_recipient_t *recipients, size_t count,
    uint32_t *out_message, z_owned_string_t *refusal);

/* Give up the message sent numbered message, telling its receivers reason.
 * Each receiver that may hold some of it is owed that word, a sample put as
 * any other is (wz_capi_c_transfer_endpoint_next_put): the message's
 * WZ_CAPI_C_TRANSFER_EVENT_OVER comes once none is owed one, and at once
 * where nothing of the message was put or the word cannot be (the protocol
 * has none, the receiver's node is not known, reason does not fit its
 * place).
 * Z_OK; Z_ENULL for a NULL or dropped endpoint; WZ_CAPI_C_E_NOT_FOUND for
 * no message of that number, or one that is over. */
z_result_t wz_capi_c_transfer_endpoint_cancel(
    const wz_capi_c_loaned_transfer_endpoint_t *this_, uint32_t message,
    uint64_t reason);

/* Give up, at now_ms, the message being received in the transfer id of the
 * sender known by *sender (NULL: a transfer that names no sender), telling
 * the sender reason. Z_OK; Z_ENULL for a NULL or dropped endpoint;
 * WZ_CAPI_C_E_NOT_FOUND for no such message being received. */
z_result_t wz_capi_c_transfer_endpoint_cancel_received(
    const wz_capi_c_loaned_transfer_endpoint_t *this_, uint64_t id,
    const uint64_t *sender, uint64_t reason, uint64_t now_ms);

/* No link reaches the node *node names any more, at now_ms: every transfer
 * with it is over at once. A message being sent ends for each receiver there
 * (WZ_CAPI_C_TRANSFER_END_GONE); one being received from it fails
 * (WZ_CAPI_C_TRANSFER_FAILURE_GONE). Z_OK; Z_ENULL for a NULL or dropped
 * endpoint or a NULL node; WZ_CAPI_C_E_NOT_FOUND when no transfer was with
 * it. */
z_result_t wz_capi_c_transfer_endpoint_node_gone(
    const wz_capi_c_loaned_transfer_endpoint_t *this_, const z_id_t *node,
    uint64_t now_ms);

/* Let what waited for now_ms happen. Z_OK; Z_ENULL for a NULL or
 * dropped endpoint. */
z_result_t wz_capi_c_transfer_endpoint_poll(
    const wz_capi_c_loaned_transfer_endpoint_t *this_, uint64_t now_ms);

/* When wz_capi_c_transfer_endpoint_poll next has something to do, in the
 * program's milliseconds, written to out. Z_OK; Z_ENULL for a NULL or
 * dropped endpoint or a NULL out; WZ_CAPI_C_E_NOT_FOUND when nothing waits, out
 * untouched. */
z_result_t wz_capi_c_transfer_endpoint_get_next_due(
    const wz_capi_c_loaned_transfer_endpoint_t *this_, uint64_t *out);

/* Write the sample to put next into out. It is the same one until
 * wz_capi_c_transfer_endpoint_settle says what came of it, or what was received
 * meanwhile makes it needless. Z_OK; WZ_CAPI_C_E_NOT_FOUND when there is none,
 * out holding no sample; Z_ENULL for a NULL or dropped endpoint or a
 * NULL out; Z_EINVAL for a struct_size short of the base, nothing written
 * then. */
z_result_t wz_capi_c_transfer_endpoint_next_put(
    const wz_capi_c_loaned_transfer_endpoint_t *this_, wz_capi_c_transfer_put_t *out);

/* Say, at now_ms, what came of the sample wz_capi_c_transfer_endpoint_next_put
 * last wrote (WZ_CAPI_C_TRANSFER_PUT_*); nothing when none is owed. Z_OK;
 * Z_ENULL for a NULL or dropped endpoint; Z_EINVAL for an outcome this
 * library does not know, nothing moved. */
z_result_t wz_capi_c_transfer_endpoint_settle(
    const wz_capi_c_loaned_transfer_endpoint_t *this_,
    wz_capi_c_transfer_put_outcome_t outcome, uint64_t now_ms);

/* Write what the endpoint counted since it was made into out. Z_OK;
 * Z_ENULL for a NULL or dropped endpoint or a NULL out; Z_EINVAL for a
 * struct_size short of the base; nothing is written on an error. */
z_result_t wz_capi_c_transfer_endpoint_get_counts(
    const wz_capi_c_loaned_transfer_endpoint_t *this_,
    wz_capi_c_transfer_endpoint_counts_t *out);

/* Write what came of a message since the last event into out. Z_OK;
 * WZ_CAPI_C_E_NOT_FOUND when there is none, out holding
 * WZ_CAPI_C_TRANSFER_EVENT_NONE; Z_ENULL for a NULL or dropped endpoint or a NULL out; Z_EINVAL
 * for a struct_size short of the base, nothing written then. */
z_result_t wz_capi_c_transfer_endpoint_next_event(
    const wz_capi_c_loaned_transfer_endpoint_t *this_,
    wz_capi_c_transfer_endpoint_event_t *out);

/* The program's word, at now_ms, on the transfer offered that holds place,
 * which a WZ_CAPI_C_TRANSFER_EVENT_OFFERED that asks told:
 * WZ_CAPI_C_TRANSFER_ANSWER_ACCEPTED takes it; any other answer refuses it with
 * that answer, room the bytes there is room for with
 * WZ_CAPI_C_TRANSFER_ANSWER_NO_ROOM and unread otherwise, and the place is free
 * again. Z_OK; Z_ENULL for a NULL or dropped endpoint; Z_EINVAL for
 * WZ_CAPI_C_TRANSFER_ANSWER_NONE, WZ_CAPI_C_TRANSFER_ANSWER_NOT_HELD (an answer to an
 * end) or a value no WZ_CAPI_C_TRANSFER_ANSWER_* is;
 * WZ_CAPI_C_E_NOT_FOUND for a place no transfer awaits the program's word in
 * (none is offered there, the program has said, or its time is over). */
z_result_t wz_capi_c_transfer_endpoint_admit(
    const wz_capi_c_loaned_transfer_endpoint_t *this_, uint32_t place,
    wz_capi_c_transfer_answer_t answer, uint64_t room, uint64_t now_ms);

/* The program's word, at now_ms, on the message received whole in place,
 * which a WZ_CAPI_C_TRANSFER_EVENT_RECEIVED that asks told:
 * WZ_CAPI_C_TRANSFER_ABORT_REASON_NONE keeps it, and its sender is told it is
 * there; any other reason rejects it, it fails
 * (WZ_CAPI_C_TRANSFER_FAILURE_REJECTED) and its sender is told that reason.
 * Z_OK; Z_ENULL for a NULL or dropped endpoint; Z_EINVAL for a value no
 * WZ_CAPI_C_TRANSFER_ABORT_REASON_* is, or a reason the protocol names no value
 * for; WZ_CAPI_C_E_NOT_FOUND for a place no message awaits the program's word in
 * (none is received there, it is not judged, the program has said, or its
 * time is over). */
z_result_t wz_capi_c_transfer_endpoint_judge(
    const wz_capi_c_loaned_transfer_endpoint_t *this_, uint32_t place,
    wz_capi_c_transfer_abort_reason_t reason, uint64_t now_ms);

/* Reject, at now_ms, the message received whole in place, which a
 * WZ_CAPI_C_TRANSFER_EVENT_RECEIVED that asks told, for a reason of the
 * protocol's own: it fails (WZ_CAPI_C_TRANSFER_FAILURE_REJECTED) and its
 * sender is told reason, the value the abort says, whether the description
 * names it or not. Z_OK; Z_ENULL for a NULL or dropped endpoint; Z_EINVAL for
 * a reason its place in the protocol's abort does not hold, the message still
 * to be judged; WZ_CAPI_C_E_NOT_FOUND for a place no message awaits the
 * program's word in. */
z_result_t wz_capi_c_transfer_endpoint_reject(
    const wz_capi_c_loaned_transfer_endpoint_t *this_, uint32_t place,
    uint64_t reason, uint64_t now_ms);

/* Give back, at now_ms, the message received whole in place: its bytes are
 * the endpoint's again. Z_OK; Z_ENULL for a NULL or dropped endpoint;
 * WZ_CAPI_C_E_NOT_FOUND for a place that holds no message received whole, or
 * one the program has still to judge. */
z_result_t wz_capi_c_transfer_endpoint_give_back(
    const wz_capi_c_loaned_transfer_endpoint_t *this_, uint32_t place,
    uint64_t now_ms);

const wz_capi_c_loaned_transfer_endpoint_t *
wz_capi_c_transfer_endpoint_loan(const wz_capi_c_owned_transfer_endpoint_t *this_);
wz_capi_c_moved_transfer_endpoint_t *
wz_capi_c_transfer_endpoint_move(wz_capi_c_owned_transfer_endpoint_t *this_);
/* The storage and every message sent are the program's again once it
 * returns. */
void wz_capi_c_transfer_endpoint_drop(wz_capi_c_moved_transfer_endpoint_t *this_);
void
wz_capi_c_internal_transfer_endpoint_null(wz_capi_c_owned_transfer_endpoint_t *this_);
bool wz_capi_c_internal_transfer_endpoint_check(
    const wz_capi_c_owned_transfer_endpoint_t *this_);

/* An endpoint bound to a session, which carries its samples and keeps its
 * time: the pico ABI's zext_transfer_endpoint_bind and _drive, one body
 * behind both (revision @abi-revision(transfer-endpoint-binding-capi-c)),
 * in every build with the endpoint, with zenoh-c's unstable API or without
 * (revision @abi-revision(capi-c-transfer-binding-stable)). */

/* How an endpoint is bound to its session
 * (wz_capi_c_transfer_endpoint_bind): 16 bytes on every target, with no
 * padding; the layout of zext_transfer_binding_options_t. */
typedef struct wz_capi_c_transfer_binding_options_t {
  size_t struct_size; /* sizeof this struct, set by the program */
#if SIZE_MAX == 0xFFFFFFFFu
  uint32_t reserved_size; /* zero; struct_size takes 8 bytes on every target */
#endif
  const wz_capi_c_loaned_time_base_t *time_base; /* the clock of the
                                                    endpoint's times, held
                                                    while it is bound; NULL:
                                                    the host's monotonic
                                                    clock from the bind */
#if SIZE_MAX == 0xFFFFFFFFu
  uint32_t reserved_tail; /* zero; the pointer takes 8 bytes on every target */
#endif
} wz_capi_c_transfer_binding_options_t;

/* The host's monotonic clock. */
void wz_capi_c_transfer_binding_options_default(
    wz_capi_c_transfer_binding_options_t *this_);

/* Bind the endpoint to session: it receives every sample of its channels'
 * keys, keys[n] the key of the channel at n of the protocol's list (count
 * of them, one for each channel), from the node at the far end of the link
 * it came over, a sample the session made itself left alone; a transport
 * of the session closed ends every transfer with its node; and
 * wz_capi_c_transfer_endpoint_drive puts what it owes, to one node alone
 * where the protocol says so. A sample that came over a multicast group,
 * whose link names no node, is not received; a build with the log says so
 * once, at a warning. A piece put to its key goes to the session's groups
 * too, whose nodes bound as this one is receive none of it: each needs a
 * unicast link to this node. Its times are kept by the clock options names
 * (NULL: the defaults); the functions that hand it samples, puts or a time
 * to act on are refused on it from now on. The binding lasts until
 * the endpoint is dropped. session outlives the endpoint. refusal may be
 * NULL.
 *
 * Z_OK; Z_ENULL for a NULL or dropped endpoint, a NULL or dropped session,
 * keys NULL with a count, a NULL key, or a dropped time base; Z_EINVAL for
 * an endpoint bound already, a count that is not the protocol's number of
 * channels, a key that is not UTF-8 or that no put names (empty, or with a
 * wildcard), or a struct_size short of the base, refusal saying why;
 * WZ_CAPI_C_E_UNSUPPORTED for a reserved byte of the options set, and a
 * time base in a build without the time base; WZ_CAPI_C_E_POLICY_OFF for a
 * protocol that puts to one node on a session whose targeted-publication
 * is off; WZ_CAPI_C_E_FULL when the heap has no room for the binding; the
 * code of a declaration the session refused. Nothing is declared on an
 * error. */
z_result_t wz_capi_c_transfer_endpoint_bind(
    const wz_capi_c_loaned_transfer_endpoint_t *this_,
    const z_loaned_session_t *session, const char *const *keys, size_t count,
    const wz_capi_c_transfer_binding_options_t *options,
    z_owned_string_t *refusal);

/* Drive a bound endpoint at its clock's now: what waited for it happens,
 * and every sample it owes is put; one that finds no room on a link that is
 * up is put again at the next drive, until the receiver has taken none for
 * stall_ms, and one to a node no link of the session reaches is
 * unreachable. A receiver that is given up is told so by the first drive
 * that finds room for it, whose message is over by then, before it is
 * offered the next one. A piece the protocol puts to the key that one link
 * had no room for is put again to the node there alone, and the pieces after
 * it wait for that; a node that takes none for stall_ms is put no more of the
 * message, the others are, and the receiver whose node it is ends stalled, as
 * does each receiver no node was named for in a protocol that says nothing
 * back. next_ms (may be NULL) receives how many milliseconds may
 * pass before it is driven again, UINT64_MAX while nothing waits. Drive it
 * after the session's step, after a send or a cancel, and when next_ms has
 * passed. Z_OK; Z_ENULL for a NULL or dropped endpoint; Z_EINVAL for an
 * endpoint bound to no session. */
z_result_t wz_capi_c_transfer_endpoint_drive(
    const wz_capi_c_loaned_transfer_endpoint_t *this_, uint64_t *next_ms);

#ifdef __cplusplus
}
#endif

#endif /* WZ_CAPI_C_H */
