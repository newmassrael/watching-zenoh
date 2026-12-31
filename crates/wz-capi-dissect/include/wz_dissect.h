/* SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
 * SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
 *
 * The C ABI over wz's dissection surface.
 *
 * MEMORY RULE, and it is the whole contract: every char* this library
 * returns is owned by this library. Release it with wz_dissect_string_free.
 * Nothing else crosses the boundary allocated, no callbacks run, and no
 * handle outlives the call that made it.
 *
 * ABI revision 11 REVISED THAT LAST CLAUSE, and this paragraph is the
 * revision rather than a note beside it. It used to be true without
 * exception; there is now exactly ONE exception and it is named:
 *
 *   - every char* is still owned by this library and still released with
 *     wz_dissect_string_free;
 *   - NO CALLBACKS RUN. Unchanged, and the live function below is built to keep
 *     it: records are written into a buffer YOU own and sized
 *     (wz_dissect_live_drain), never handed to a function pointer of yours
 *     that this library would call. A callback is a piece of your control
 *     flow executing inside this library, on a stack it owns, and that is
 *     what this ABI declines to admit;
 *   - ONE KIND OF HANDLE OUTLIVES ITS CALL (ABI 75 adds two, below): the opaque wz_dissect_live made
 *     by wz_dissect_live_open and released, exactly once, by
 *     wz_dissect_live_close. It is not thread-safe. Use one handle from one
 *     thread at a time, and open a handle per tap rather than sharing one.
 *
 * ABI revision 14 DID NOT REVISE IT AGAIN, and that is stated here rather than
 * left to be inferred, because wz_dissect_live_message_bytes is the first function
 * in this file handing back something that is neither a char* nor a
 * fixed-layout record -- so it is the one a reader would expect to have moved
 * the rule. BYTES ARE NOT A STRING: wz_dissect_string_free is not their shape,
 * and a function that allocated them would have added a second thing to give back.
 * It hands them into a buffer YOU own and sized instead, exactly as
 * wz_dissect_live_drain hands records, so the three clauses above stand word
 * for word. Nothing new crosses this boundary allocated.
 *
 * ABI 54 NAMES A SECOND KIND OF POINTER, and this paragraph is that revision.
 * wz_dissect_lifecycle_read fills a fixed-layout struct in memory YOU own, as
 * the record functions do, and three of its members are `const char *`: a node's
 * verdict word, a refusal's sentence, a control error word. Each points at a
 * STATIC WORD of this library, spelled once in its read-only data: valid for
 * as long as the library is loaded, never freed, never written. Nothing is
 * allocated for it and nothing is retained between calls, so the first clause
 * stands for every char* a function RETURNS; this is a pointer a record CARRIES.
 * The lifetime that refused a borrowed view into a handle (valid "until the
 * next push", which nothing on your side can check) is not this one: a static
 * word lives exactly as long as the functions you call to get it.
 *
 * ABI 75 ADDS TWO KINDS OF HANDLE, and this paragraph is that revision.
 * wz_dissect_proto_schema and wz_dissect_proto_plan outlive the calls that make
 * them, as wz_dissect_live does, each released exactly once by its _close. Unlike
 * wz_dissect_live neither changes once it is made, so threads may share one. A plan
 * keeps the POINTERS of the bytes you lent it, not the bytes: they stay yours, and
 * must live until the plan is closed.
 *
 * THE STRUCTS HERE CARRY NO SIZE, unlike those of wz_capi_c.h and zext.h: a
 * layout in this file never changes under its name, a change to one is a new
 * struct and a new function or a new revision, and comparing
 * wz_dissect_abi_version with WZ_DISSECT_ABI_REVISION is what tells a program
 * its layouts are the library's. The one exception is
 * wz_dissect_lifecycle_answer, which is wz_capi_c.h's struct and is sized as
 * that one is.
 *
 * WHY IT COULD NOT STAY: a live tap is a dissection kept alive between
 * packets. A function that could not keep one would re-read the whole link on
 * every call, which is not a tap, it is a file read repeated. Widening the
 * sentence quietly was never available -- the clause is load-bearing, and
 * the callback half of it is the ground a previously proposed
 * callback-registration function was refused on. So the rule is restated here,
 * and wz_dissect_abi_version moves for the memory rule exactly as it moves
 * for a symbol.
 *
 * THE LIVE RECORDS ARE BINARY, alone among this library's outputs. That is
 * not a retreat from the self-describing-document design below: these
 * records carry no walker output. They are the fixed scalars that say a
 * message arrived -- when, on which flow, which way, how long, what kind --
 * and a live tap renders them at line rate, where a JSON round trip per
 * message is work proportional to the traffic for eight fields. A consumer
 * wanting the field TREE of one message still asks for it by name.
 *
 * THE JSON SHAPE IS NOT FROZEN. Field names are wz's walker names and may
 * gain siblings as walkers are added. Read by name and tolerate unknown
 * keys -- that forward-compatibility is the reason this ABI hands back a
 * self-describing document instead of a struct tree. wz_dissect_abi_version
 * moves when a SYMBOL or the memory rule changes, never when the JSON gains
 * fields.
 *
 * EVERY DOCUMENT SAYS ITS OWN REVISION, and that is a different number from
 * the one above. Each one OPENS with
 *
 *     {"document":{"name":"census","revision":<N>}, ...}
 *
 * so a consumer reads it before parsing the body. A later revision struck a literal `1`
 * from that line: the census had been at revision 4 for two rounds and this
 * example still showed the number it shipped with, which is the same defect
 * every copied number has. ASK the document; the number
 * here would only ever be a copy. (The envelope carries one more key for a
 * document that declares planes -- see the paragraph on planes below.) The names are "census",
 * "fields", "summary", "readable_surfaces", "selector_diagnose", "selector_bind",
 * "declarations_diagnose", "keyexpr_diagnose", "keyexpr_relate", "declarations_match", "declarations_from_proto", "declarations_from_proto_many", "proto_message", "proto_message_list", "e2e_wrap", "e2e_open", "proto_encode", "transport_build", "transport_layout", "session_table", "transfers", "selection", "retention" and "health" -- one per function group, because a consumer calls the
 * function it wants and a single library-wide number would tell a reader of the
 * census that a document it never calls had moved.
 *
 * WHY IT EXISTS: reading by name is safe against ADDED keys and is not safe
 * against a key that is RENAMED or REMOVED, and wz_dissect_abi_version is
 * defined not to move for either. The document revision is the number that
 * does. A key never leaves without the revision before it having emitted it
 * alongside its replacement, so a consumer pinned to a revision always has one
 * revision's notice: read the revision, and refuse -- or re-check -- a value you
 * were not written against.
 *
 * AND IT MOVES FOR A WIDENED VALUE VOCABULARY, which is a second break
 * the two rules above left with no number. Some keys carry a string drawn from
 * a CLOSED SET this library owns, and a consumer switches on it. When that set
 * gains a word, no key is renamed and none is removed, so every rule above is
 * satisfied while the switch falls through to its own default -- on a record the
 * library described perfectly well. Measured: one revision added `not_on_the_wire` as
 * an eighth `payload_decode.state`, REPLACING what had been reported as
 * `no_payload` for SHM records, and nothing moved.
 *
 * WARNING: THE ASYMMETRY IS THE OPPOSITE OF THE KEY SET'S, and reading it the other
 * way round is the mistake to avoid. For KEYS the dangerous direction is
 * removal and an addition is safe. For VALUES the dangerous direction is
 * ADDITION -- a word that leaves only makes one of your arms unvisited, while a
 * word that arrives is one your switch has no arm for. So there is no
 * announce-then-drop dance for values: the revision itself IS the notice, and
 * it moves in the round the word is added.
 *
 * WHICH KEYS THOSE ARE IS A QUESTION YOU CAN ASK. Every such key carries
 *
 *     @values <document> <key>
 *
 * in its own comment block here, and wz_dissect_readable_surfaces reports the
 * same set AT RUNTIME under `value_families`, with the words. A list copied
 * into your own switch ages the moment this one grows, which is the argument
 * `payload_field_types` already makes one surface over; comparing what you were
 * written against with what this build reports is how a program says "there is
 * a state I do not know" instead of discovering it as a fallthrough.
 * `the_header_and_the_library_agree_about_every_value_family` holds both
 * directions, so a family added later cannot arrive undeclared and a marker
 * cannot outlive the family it names.
 *
 * THE CENSUS DOCUMENT'S FIVE, at revision 4 -- which moved for these and for no
 * key, the first revision in this ABI to do so:
 *
 *     `kind`          on an interest row: `subscriber`, `queryable` or
 *                     `liveliness_token`
 *     `mode`          the mode an Interest was asked in: `final`, `current`,
 *                     `future` or `current_future`
 *     `offset_space`  which coordinate the anchors on this row are in:
 *                     `packet` (an index into the file) or `stream_byte` (an
 *                     offset into one direction's reassembled stream). SWITCH
 *                     on it -- the two are not the same number and adding a
 *                     span to the wrong one is silent.
 *     `asker`,        which end of the flow: `a` or `b`
 *     `declarer`
 *     `cause`         on a `keyexprs.unresolved[]` row: WHY the reference did
 *                     not resolve. `no_declaration` -- this capture holds the
 *                     whole session and nothing on it ever declared the id, so
 *                     the gap is real. `no_session` -- this flow showed no
 *                     handshake, so the observer could not say which session
 *                     it belongs to, and a SIBLING LINK of that session may be
 *                     carrying the declaration. `declaration_let_go` (census
 *                     revision 32) -- the reference may be to a key declared by
 *                     a message that is gone, and what it declared was let go
 *                     of to stay inside the byte ceiling. SWITCH on it: they
 *                     send you to different places, and a capture started
 *                     mid-session yields the second in bulk.
 *
 * @values census kind
 * @values census mode
 * @values census offset_space
 * @values census asker
 * @values census declarer
 * @values census cause
 *
 * The field document carries `offset_space` and `direction` with the same two
 * vocabularies, and they are declared SEPARATELY there -- a consumer pins the
 * two documents separately, so each says its own words at its own revision.
 *
 * @values fields offset_space
 * @values fields direction
 *
 * AND WHICH LINK A FLOW WAS READ OFF, at census revision 8 and
 * field-document revision 7 (the SPELLING rule below moved again at census 9 /
 * fields 8; see the second warning). Every flow object in both documents
 * carries
 *
 *     "flow":{"low":{"addr":"30:03:c8:37:25:a1","port":0,"family":null},
 *             "high":{"addr":"aa:bb:cc:dd:ee:ff","port":0,"family":null},
 *             "link":"raweth"}
 *
 *     `link`         which kind of link the two endpoints were read off:
 *                    `tcp`, `udp`, `raweth` (pico's L2 link, whose endpoints
 *                    are MACs and whose ports are always zero), `vsock` (the
 *                    endpoints are context ids) or `serial` (a point-to-point
 *                    line with no addressing at all, whose key is empty in
 *                    every field).
 *
 * WARNING: READ `addr` THROUGH IT. The spelling depends on the link, and there is one
 * rule per kind rather than one rule with exceptions:
 *
 *     `tcp` / `udp`  an IP address -- dotted quad for four bytes, RFC 5952
 *                    text for sixteen (`fe80::1`, `2001:db8::1:0:0:1`).
 *     `raweth`       six colon-separated MAC octets, lower case.
 *     `vsock`        the AF_VSOCK context id in DECIMAL, so `addr` and `port`
 *                    reassemble into the `vsock/<CID>:<PORT>` locator the
 *                    endpoint was configured with.
 *     `serial`       the empty string. A serial line has no addressing, so
 *                    there is no address to spell; `port` is zero for the same
 *                    reason.
 *
 * Before census revision 8 a raweth endpoint's six bytes went through a "not
 * four, therefore IPv6" branch and printed as `3003:c837:25a1`, which reads as
 * a truncated address and is why this key exists. The consumer that asked for
 * it asked specifically that it NOT be inferred from the endpoint shape, and it
 * is not: the library records the link kind where the frame is decapsulated.
 *
 * WARNING: AND `vsock` MOVED AT CENSUS REVISION 9 / FIELD-DOCUMENT REVISION 8, with no
 * key changing. That same inference reached one family over: an 8-byte
 * little-endian context id read as four hex groups, so cid 2 printed
 * `"addr":"200:0:0:0"` -- a well-formed IPv6 address, and therefore the kind of
 * wrong a consumer cannot detect. It now prints `"addr":"2"`. A consumer that
 * parsed the old form has nothing in the key set to notice the change by, which
 * is exactly what the revision number is for: pin it, and refuse a document
 * whose revision you have not read this paragraph for.
 *
 * WARNING: AND AN IPv6 `addr` MOVED AT CENSUS REVISION 14 / FIELD-DOCUMENT REVISION
 * 18, with no key changing. Sixteen bytes were written as eight hex groups
 * with no `::`, so the loopback read `"addr":"0:0:0:0:0:0:0:1"`. They are RFC
 * 5952's text now -- lower case, no leading zeros, the longest run of two or
 * more zero groups written `::` (the first of two that tie), a single zero
 * group written `0` -- which is what zenohd logs: `"addr":"::1"`,
 * `"fe80::1"`, `"2001:db8::1:0:0:1"`. A consumer that JOINS an `addr` to an
 * address it took from a router's own text by string finds the match now; one
 * that STORED the old text holds a spelling no other surface prints. An IPv4
 * endpoint, a MAC and a vsock context id read as before, and an IPv4-mapped
 * address is written in the mixed form (`::ffff:192.0.2.1`), which RFC 5952
 * leaves alone. Nothing in the key set changed, so the revision number is the
 * whole notice.
 *
 * AND `family` ARRIVED AT CENSUS REVISION 15 / FIELD-DOCUMENT REVISION 20: one
 * key on each endpoint, beside `addr` and `port`.
 *
 *     "low":{"addr":"fe80::1","port":43210,"family":"ipv6"}
 *
 *     `family`       `ipv4` or `ipv6` for an endpoint read off a `tcp` or a
 *                    `udp` link, and `null` for one that was not (`raweth`,
 *                    `vsock`, `serial`), which have no address family to name.
 *
 * Why it is on the endpoint: `addr` and `port` are separate keys and joining
 * them is the consumer's, and once an IPv6 address is compressed the join is
 * ambiguous -- `fe80::1` and 7447 written together read as the address
 * `fe80::1:7447`. Both ends of a flow are always the same family, and the word
 * is written on each anyway, so a reader formatting one endpoint does not need
 * the flow around it. READ it rather than inferring it from the colons in
 * `addr`: that would be a second decoder of a fact the library already holds,
 * and a MAC has colons too and is not IPv6. The key is an addition, so a
 * consumer pinned to an earlier revision loses nothing.
 *
 * @values census link
 * @values fields link
 * @values census family
 * @values fields family
 *
 * AND THE FIELD TREE'S OWN DISCRIMINANT, at field-document revision 3:
 *
 *     `kind`          what a walked field holds, and therefore WHICH KEY comes
 *                     with it. `bits`, `flag`, `uint`, `bytes`, `zid`, `text`
 *                     and `label` each carry `value`; `nested` carries
 *                     `fields`, an array of further field objects; `opaque`
 *                     carries NEITHER -- its span is the whole answer, and it
 *                     means this build knows where the structure is and did
 *                     not walk into it, which is not the same as there being
 *                     nothing there.
 *
 * `zid`, at field-document revision 17: a field named `zid` is an
 * IDENTITY and no longer opaque `bytes`. Its `value` is zenoh's spelling of the
 * id -- the little-endian id read as a `u128`, so the wire bytes REVERSED, with
 * a leading zero nibble dropped -- which is what zenohd logs, what a config
 * file's `id` takes, and what the census and the `zid ==` selector now use. Its
 * span is unchanged and still names the RAW WIRE BYTES: highlight the cells the
 * span covers, and read the identity text beside them. A switch on `kind` that
 * was written against the eight earlier words is no longer exhaustive; show an
 * unknown word rather than dropping the field.
 *
 * @values fields kind
 *
 * WARNING: READ THE COMPANION KEY OFF THE WORD, not off the arms that happen to
 * share one. `opaque` is the arm no capture in the wz tree produces, so a
 * consumer whose goldens come from real traffic meets it first in the field --
 * which is how the surface that asked for this vocabulary came to be missing
 * it. It is also why the words are reported from the library's own variant
 * walk rather than from anything observed.
 *
 * WARNING: AND IT IS NOT THE CENSUS `kind`. Same spelling, different closed set,
 * different document: on an interest row the word is `subscriber`, `queryable`
 * or `liveliness_token`.
 *
 * AND THE NAME A SELECTOR GIVES EACH NODE, at field-document revision 56:
 *
 *     `selector_path`   "Frame.qos.priority",
 *                       "Frame.payload.Push.keyexpr.suffix", ... or `null`
 *
 * Every field object carries it, beside `name`, `start` and `end`: the dotted
 * path a selector's path term names this node by, from the root of the tree it
 * is in. (Not `path`, which this document already gives a decoded payload
 * field, a different thing.) Write a filter from a node by writing its
 * `selector_path` (`<path> == <value>`, or the path alone for presence) and do
 * not build it from the `name`s: the
 * selector reads a NORMALISED view, in which an extension entry is named by
 * what it is (`qos`, not `ext`), the `extensions` chain is not a level, and a
 * named entry's header fields stand under `ext` (`Push.qos.ext.encoding`). A
 * path built from the walked names is a second decoder of that view.
 *
 * `null` is an answer: the node is one no path term can single out -- the
 * `extensions` container, or a walked extension body written a second time
 * inside its entry. Offer no filter verb for it.
 *
 * A record a `Frame` carried is judged INSIDE that Frame, with the record alone
 * under `payload`, so a row's node paths name the same nodes in the selection:
 * `Frame.sn == 9` keeps the records of the frame whose `sn` is 9, and a bare
 * tail like `qos.priority` is satisfied by the transport `qos` as well as the
 * network one (write `Frame.qos.priority` or `Push.qos.priority` to mean one).
 * Where the capture keeps no bytes of the Frame, a path that could stand in it
 * is undecided, never `no`.
 *
 * AND THE MESSAGE NAMES, at field-document revision 5. The third
 * near-namesake above used to end this paragraph as an exception -- "the
 * message kind on a record row travels under `name` and is not a member of
 * either family" -- and that sentence was the item. It is now a family of its
 * own.
 *
 * WHY IT COULD NOT BE `name`. A walked message row carries `name`, and so does
 * every node inside its tree, at every depth: `Push` and `keyexpr` and `sn`
 * arrive under one key. That set is open by construction, so no revision could
 * declare it, and a program splitting traffic by message had to test an open
 * set against a list it wrote by hand. Ours was in a crate you cannot link, and
 * it shipped for months missing `Join` -- every witness read a TCP unicast
 * capture and a Join is a multicast announcement, so nothing revealed the hole.
 *
 * WHAT ARRIVES INSTEAD. Every walked message row carries
 *
 *     "carried":[{"message":"Frame","start":0,"end":41,"keyexpr":null},
 *                {"message":"Push","start":3,"end":41,
 *                 "keyexpr":"demo/sensor/temp"}]
 *
 * -- the transport message this row is, then every network message batched
 * inside it, each with the span its bytes occupy in the row's own coordinate
 * space (`start` and `end` are message-relative, exactly as they are inside
 * `fields`; the row's `message_at` or `packet` says where the message itself
 * sits). The word is read from the MID BYTE through the library's own message
 * type, not from the tree's node names.
 *
 *     `message`      which message: `Init`, `Open`, `Close`, `KeepAlive`,
 *                    `Frame`, `Fragment`, `Join`, `Oam` on the transport, and
 *                    `Push`, `Request`, `Response`, `ResponseFinal`,
 *                    `Interest`, `Declare` inside a `Frame` batch. `Oam` is
 *                    both -- it has a transport MID and a network one.
 *                    `Scout` and `Hello` are the SCOUTING space's, each on a
 *                    datagram row of its own (revision 10, below).
 *
 * AND THE KEY THAT MESSAGE TRAVELLED UNDER, at field-document
 * revision 6.
 *
 *     `keyexpr`      the RESOLVED key expression, or `null`.
 *
 * RESOLVED, which is the whole of it. The wire carries `(id, suffix)`, and this
 * build folds every `Declare` of a key id as it walks -- in frame order, ahead
 * of any display cap -- so an entry naming its key by id alone reports the
 * literal that id was bound to. Reading the suffix yourself does NOT give you
 * this: a message carrying both an id and a suffix has the id's base PREPENDED,
 * so the suffix alone reports `/temp` for a record published under
 * `demo/sensor/temp` -- a WRONG key rather than a missing one, which for
 * anything replaying the capture is traffic sent to the wrong topic on a live
 * network.
 *
 * UNCONDITIONAL. It does not depend on declaring a payload format, and until
 * revision 6 it did: the value left this library only inside `payload_decode`,
 * so a consumer with no format to declare could reach it only by handing over a
 * decoder mapping it would never read. A key expression is a property of the
 * message and has nothing to do with how its bytes are encoded.
 *
 * `null` means no key was named on this entry, and there are three ways to get
 * it, all of them honest: the message carries no `WireExpr` at all (an `Init`,
 * a `KeepAlive`); this capture holds no `Declare` binding the id it used, which
 * is what a capture begun mid-session looks like; or the two id spaces bind the
 * same id to different literals, where a guess would be worse than a refusal.
 * It is emitted rather than omitted so a missing key cannot be confused with a
 * build that stopped reporting one.
 *
 * WARNING: Those three were one silence until revision 9, and the key below is what
 * separates them. Do not tell them apart by inspection.
 *
 * AND WHY, at field-document revision 9.
 *
 *     `keyexpr_cause` `"no_declaration"`, `"no_session"`, from field-document
 *                     revision 106 `"declaration_let_go"`, or `null`.
 *
 * Read it whenever `keyexpr` is `null`. `null` here means there was no key to
 * resolve, so nothing failed -- the `Init` and `KeepAlive` case above, and the
 * batching `Frame` two paragraphs down. A WORD means a reference WAS made and
 * this reader refused it:
 *
 *     `no_declaration`  the session is named and nothing on it ever declared
 *                       this id. The declaration is not in this capture: it
 *                       predates the file, or it was in a batch this build
 *                       could not read, or the sender referenced an id it never
 *                       minted.
 *     `no_session`      no session is known for the flow this reference
 *                       travelled on, because this capture never saw its
 *                       handshake. The declaration may well be here, one link
 *                       over -- so RE-CAPTURE from before the session opens
 *                       rather than searching for a missing `Declare`.
 *     `declaration_let_go`  the handle held more than its byte ceiling, and
 *                       what messages it no longer holds declared was let go
 *                       of. This id may have been among them, or may have been
 *                       given another key there, so no key is named; nor is
 *                       one for an id declared as such an id's key and more.
 *                       RAISE `stream_bytes_total`; the wire had nothing
 *                       wrong.
 *
 * The two send you to opposite places, which is why they are not one count.
 * The same enum reaches the census document under `cause`, at its revision 11.
 *
 * @values fields keyexpr_cause
 *
 * AND WHICH ID, at field-document revision 24.
 *
 *     `keyexpr_id`  the numeric id the message referenced, or `null`.
 *
 * It sits on every entry of `carried` and of `above_transport.carried`, beside
 * `keyexpr` and `keyexpr_cause`, and it is a number exactly when
 * `keyexpr_cause` is a word: a key that resolved, and a message that
 * referenced none, have no id to report, and it is `null` for both. It is the
 * id as the message wrote it -- not remapped between the sender's table and
 * the receiver's, and without the suffix a reference may add after it. A list
 * that has no key to print for a row prints this where it would have printed
 * the key (`id 7`), and it comes from this array because every row of such a
 * list does. It is an integer a JSON number could misread, so it takes the rule
 * of the paragraph on integers below. Like `keyexpr` and `keyexpr_cause` it can
 * change in an issued row (see the list of revisable cells).
 *
 * AND WHICH SUFFIX, at field-document revision 58.
 *
 *     `keyexpr_suffix`  the suffix the reference wrote after its id, or `null`.
 *
 * Beside `keyexpr_id`, on the same entries. It is a string exactly when
 * `keyexpr_cause` is a word AND the reference wrote a suffix; a miss that wrote
 * none, a key that resolved (its `keyexpr` already ends with the suffix) and a
 * message that referenced none all write `null`. It is the text as the wire
 * carried it, read against nothing: a sender whose key ids are fixed in
 * advance names `<id>` and `<id>/@sidecar` with one id, and this is what keeps
 * those two references apart. A reader that maps ids to names maps the id and
 * appends this text. Like `keyexpr_id` it can change in an issued row.
 *
 * AND WHAT A PIECE IS, at field-document revision 59.
 *
 * Some senders split a message larger than they put in one sample ABOVE
 * zenoh: each chunk goes out as an ordinary Put on the message's key, behind a
 * small header of their own (where the chunk sits, how large the whole is,
 * which transfer, a check value). A deployment DECLARES that header, because
 * its marks, widths and byte order are the deployment's and this library
 * hard-codes none:
 *
 *     #split-a={"name":"split-a","segments":{
 *        "fields":[{"name":"mark","bytes":2,"order":"little","equals":"0x5A5A"},
 *                  {"name":"origin","bytes":4,"order":"little"}, ...],
 *        "crc":{"field":"check","width":32,"poly":"0x04C11DB7","init":"0xFFFFFFFF",
 *               "refin":true,"refout":true,"xorout":"0xFFFFFFFF",
 *               "cover":["mark","origin", ...,"@chunk"]},
 *        "stream":["origin"],"transfer":"number","total":"size","offset":"at",
 *        "total_max":1048576}}
 *     **=split-a
 *
 * (one line each in a real text). `order` is `big` (the default) or `little`;
 * `equals` is a value a field must hold for a payload to be a piece; `crc`
 * (optional) is the CRC model and its feeding order, fields as they stand on
 * the wire and `@chunk` for the bytes after the header; `stream` names the
 * fields that, with the sender and the key, tell one stream of transfers from
 * another; `transfer` numbers the messages of a stream; `total` and `offset`
 * place the chunk; `total_max` bounds what one transfer may make this library
 * hold (at most 64 MiB). Since field-document revision 66 a piece may ride in
 * a `Reply`'s `put` as well as in a `Push`'s: a responder that answers a query
 * with one piece per reply is joined like a live sender, under the rule that
 * covers the reply's own key, in a stream of its own per query (the request id
 * the `Response` echoes), apart from the sender's live pieces and from every
 * other query's replies, so a transfer number reused across them joins each
 * message apart. The query's `ResponseFinal` lets go of its reply streams:
 * nothing answers the query after it, so a transfer it finds still open can no
 * longer complete, and the final's entry names it (see `ended_transfers`
 * below); a reply piece of that query arriving after the final begins a
 * transfer afresh. The joined message of a reply is decoded as a live one is,
 * and its `e2e` says `unjudged_reason` `reply`. A payload is a piece when it
 * is at least a header long
 * and every `equals` field holds; the CRC is then a verdict, and a profile with
 * no `equals` field is recognised by its CRC alone. The rule `**` covers a
 * reference this capture cannot resolve as well (any other pattern cannot be
 * tested against an unknown key); the sender is the flow and the direction the
 * sample travelled, and the key is the resolved key or the id and suffix.
 *
 *     `segment`  present on a `carried` entry (and an `above_transport.carried`
 *                entry) whose payload is a piece; ABSENT on every other entry.
 *
 *     "segment":{"profile":"split-a","matched_rule":{"index":0,"pattern":"**"},
 *                "header":[{"name":"mark","offset":0,"bytes":2,"value":N},...],
 *                "chunk_bytes":N,"crc_stated":N,"crc_computed":N,"crc_error":false,
 *                "stream":[{"name":"origin","value":N}],
 *                "transfer":N,"begun":{"at":AT},
 *                "whole_bytes":N,"chunk_offset":N,
 *                "unjoined":null,"place":"continuing",
 *                "missing_ranges":[[from,to],...],"out_of_order":false,
 *                "overlap":false,
 *                "ended_transfers":[{"transfer":N,"whole_bytes":N,
 *                                    "received_bytes":N,"evicted":false,
 *                                    "ended_by":"superseded"}],
 *                "joined":null}
 *
 * `header` is every declared field with its offset, width and value; `stream`,
 * `transfer`, `whole_bytes` and `chunk_offset` repeat the fields with those
 * roles. The CRC keys are `null` for a profile with no CRC. `unjoined` is why
 * the piece joined no transfer (`crc_mismatch`, `empty_total`,
 * `total_past_max`, `empty_chunk`, `past_total`, `total_disagrees`) and then
 * `place` is `null`; otherwise `place` is `first` (the first piece of the
 * transfer this capture saw), `continuing`, `closing` (it completed the
 * transfer), `whole` (first and complete at once) or `after_closing`. A piece
 * whose CRC is wrong, or that cannot be placed, moves no state.
 * `missing_ranges` is what of the whole is still missing below the furthest
 * byte its transfer received, after this piece; `out_of_order` says it started
 * behind a piece that arrived first; `overlap` says it overlaps bytes already
 * received (the first copy wins). `ended_transfers` is the transfers this piece
 * ended unjoined: its stream's previous one when a new `transfer` number
 * arrives, and any ended by the bound on bytes held for open transfers
 * (`evicted`). `joined` is the message, on the `closing` or `whole` piece only:
 *
 *     "joined":{"whole_bytes":N,"e2e":{...},"payload_decode":{...}}
 *
 * read by the key's own rule (spans relative to the joined message), with its
 * end-to-end verdict when a profile rule covers the key (`e2e` absent
 * otherwise, as on an entry). A piece is never judged as an end-to-end frame:
 * the counter is judged once per joined message. A transfer that never
 * completes yields no message. `segment` and everything in it can change in an
 * issued row (see the list of revisable cells).
 *
 * WHERE ITS TRANSFER BEGAN, since revision 103 (row-facts 44). A number is used
 * again, so two transfers of one stream can have the same `transfer`; `begun`
 * tells them apart. It is `null` on a piece that joined none (its `unjoined`
 * says why), and on every other the same value on every piece of one transfer,
 * the `begun` a row of the transfers document has:
 *
 *     AT is   {"packet":P,"record":R,"time_ns":T}   the first piece of it seen:
 *             the packet that completed that piece's row, the piece's place in
 *             the row's batch, from 0, and the capture's instant for it
 *             (`null` without one)
 *             {"packet":P,"record":R,"time_ns":T,"seq":S}   from a live handle,
 *             whose rows have numbers: a reading of one file numbers none, so
 *             the two kinds of document agree on the first three
 *             null   where it is not known
 *
 * A transfer whose first piece the capture never held begins at the first it
 * did, and `missing_ranges` says what was before it. Where this reader itself
 * did not have every row before that piece (a ceiling let go of one no walk had
 * read, or its bytes were not to be had) and the piece is not the front of its
 * message, the transfer may have begun there, and `at` is `null`: compare such a
 * piece with nothing. `seq` is the number the row had; it stands when the handle
 * has let go of the row, as a `request_seq` does not. Two transfers of one
 * number that began in two Frames of one packet, each with another between them,
 * have one `at` from a file.
 *
 * WHAT ENDED A TRANSFER, and a query's final, at field-document revision 66.
 * Every ended transfer says what ended it:
 *
 *     `ended_by`  `superseded` (its stream began another transfer), `evicted`
 *                 (the bound on bytes held; the `evicted` boolean beside it
 *                 says the same), or `closed` (its query's `ResponseFinal`)
 *
 * and every `carried` entry gains, after `answers`,
 *
 *     `ended_transfers`  on a `ResponseFinal` read under a declared segment
 *                        rule: the reply transfers of its query it ended
 *                        before they completed, each as above, or `[]` when it
 *                        ended none; `null` on every other entry
 *
 * A final's list is the only place a reply message that will never complete is
 * named: no later piece of that query will end it. Its integers take the same
 * function as a `segment` block's.
 *
 * @values fields place
 * @values fields unjoined
 * @values fields ended_by
 *
 * AND WHAT A MESSAGE MOVED OVER SEVERAL KEYS IS, at field-document revision 100.
 *
 * Some senders announce a large message on one key, put its pieces on another
 * and speak of it by a number. A deployment DESCRIBES how (a `transfer_protocol`
 * and the `transfer_channel` lines that bind keys to it; see
 * wz_dissect_declarations_diagnose).
 *
 *     `transfer_message`  present on a `carried` entry (and an
 *                         `above_transport.carried` entry) whose key is bound
 *                         to a channel; ABSENT on every other entry, and on one
 *                         whose payload has another mark than the channel's
 *
 *     "transfer_message":{"protocol":"handover-a",
 *                "matched_rule":{"index":2,"pattern":"demo/ctl/part"},
 *                "channel":"pieces","class":"piece",
 *                "id_count":N,"id_sender":N,
 *                "roles":[{"role":"id","value":N,"called":null},...],
 *                "begun":{"at":AT},"transfer_row":N,
 *                "answered_as":null,"offer_seen":true,
 *                "target_keyexpr":"demo/pose","target_cause":null,
 *                "fault":null,"place":"continuing",
 *                "missing_ranges":[[from,to],...],"out_of_order":false,
 *                "overlap":false,"ended_transfers":[...],"joined":null}
 *
 * `matched_rule`'s `index` counts the transfer rules. `class` is what the
 * message is, `null` for a payload that is none of the channel's: `offer` (a
 * sender asks a receiver to take a message), `answer`, `piece`, `end` (every
 * piece was sent), `end_answer`, `abort` (either side gives up) or
 * `abort_answer`. `roles` is its numbers by what they mean: `id` (which
 * transfer), `sender`, `receiver`, `target` (which message), `total` (how many
 * bytes it has), `piece_bytes` (how many a piece should have), `lease_ms` (how
 * long the transfer may be silent), `result`, `room` (how many bytes the
 * receiver has room for), `retry_ms` (when to ask a busy one again), `moved`
 * (how many bytes were), `initiator` (which side gave up), `reason`, `index`
 * (which piece, from 0), `offset` (where it starts), `last` (whether it is the
 * last, any value but 0) and `chunk_bytes` (how many bytes it carries); since
 * revision 101 also `key` (which instance of the message) and `version`
 * (of the protocol the message is written in), `role` in the row-facts
 * document since its revision 42 and in the transfers document since its 2.
 * `called` is the name the protocol gives a number (a result, a reason, the
 * key of a target). `fault` is what is wrong with it:
 * it does not read as the channel describes (`short`, `malformed`,
 * `no_class`), states another length than its chunk has (`length_mismatch`),
 * announces or belongs to a message that cannot be (`empty_total`,
 * `total_past_max`), carries no bytes (`empty_chunk`), bytes past the end
 * (`past_total`) or an end elsewhere than announced (`total_disagrees`), is of
 * another length than its transfer's pieces (`piece_length`), or stands at a
 * multiple of a first piece this capture did not see
 * (`first_piece_missing`). A piece with a fault joins nothing. `place` to
 * `ended_transfers` read as in a `segment`; only a piece has them, but for the
 * transfer an offer ended by beginning it anew.
 *
 * Since revision 102 (row-facts 43) the block also says what its numbers come
 * to. `id_count` and `id_sender` are the two halves of the `id`: the number its
 * counting bits hold, and the one the other bits hold, which are the sender's
 * own. Both are `null` on a message that states no id, and `id_sender` for a
 * protocol that leaves the sender no bits. `answered_as` is what an `answer` or
 * an `end_answer` comes to, whatever the protocol calls its result: `accepted`,
 * `busy` (to be asked again) or `refused` (any other result, among them one the
 * protocol does not name); `null` on every other class. An `end_answer` is never
 * `busy`, and one whose protocol states no result in it is `accepted`.
 * `offer_seen` is whether an offer of the message's transfer had been seen,
 * itself among them: `false` says this capture did not see one, `null` that the
 * protocol has none (or that the payload is no message of the channel).
 * `target_keyexpr` is the key the transfer's message is read under as far as
 * the rows up to this one say, or `null` with its `target_cause` as in `joined`
 * below; both are `null` where the protocol names no targets.
 *
 * Since revision 103 (row-facts 44) it says which transfer the message is of.
 * `begun` is where that transfer began, in the shape a `segment`'s has: the
 * `begun` of its row in the transfers document (wz_dissect_pcap_transfers,
 * wz_dissect_live_transfers_since), value for value, on every message of it
 * whichever side sent it. `offer_seen` `false` says what went before is not
 * known. `transfer_row` is the `transfer_row` of that row: join on it and not on
 * the number and the place between two ends. It is `null` once the table has let
 * the row go (its `let_go` counts those), and `begun` stands; a row written
 * while the table had it keeps the number, which then names a row the table
 * tells `gone`. Both are `null` on a message of no transfer: a payload that is
 * none of the channel's, and one that names another sender than its offer did or
 * answers nothing seen.
 *
 * A transfer is told by the flow its messages travelled, the direction its
 * sender's did, the protocol and the number. `joined` is the message, on the
 * piece that completed it:
 *
 *     "joined":{"target":257,"target_keyexpr":"demo/pose","target_cause":null,
 *               "whole_bytes":N,"e2e":{...},"payload_decode":{...}}
 *
 * read under the key the number it was announced by has in the protocol's table
 * (under the pieces' own key, for a protocol that announces none), with its
 * end-to-end verdict when a profile rule covers that key: a selector's `e2e`
 * terms read that verdict on the same entry. Where the key is not known,
 * `target_keyexpr` is `null` and `target_cause` says why: `unannounced` (this
 * capture saw no message that says which it is) or `target_unknown` (the table
 * has no such number). A later announcement changes nothing already written. A
 * piece's own `payload_decode` says `segment_piece`, its `profile` the
 * protocol. The verdicts of a live handle are made once, in capture order.
 *
 * @values fields class
 * @values fields answered_as
 * @values fields role
 * @values fields fault
 * @values fields target_cause
 *
 * AND WHERE THE KEY CAME FROM, at field-document revision 61.
 *
 * A sender whose key ids are fixed in advance never declares them on the wire,
 * so every reference it writes is a miss. A declaration text may FIX an id:
 *
 *     #%7=demo/sensor
 *
 * (`%` and the decimal id; a `key_binding` line of the declaration verdict,
 * verdict revision 5). A reference the wire's tables do not answer and whose id
 * is fixed is then READ under the fixed key with the reference's suffix
 * appended (`7` and `/@sidecar` read as `demo/sensor/@sidecar`), and every rule
 * applies to that key: `payload_decode`, `e2e`, a segment rule's pattern and
 * the `joined` message's own decode. A reference the wire does answer is the
 * wire's, whatever is fixed.
 *
 *     `keyexpr_source`  `wire` (the tables answered), `fixed_id` (they did
 *                       not, and a declaration fixed the id), or `null` (no
 *                       key).
 *
 * On every entry, after `keyexpr_suffix`. On a `fixed_id` entry `keyexpr` is
 * the fixed key, and `keyexpr_cause`, `keyexpr_id` and `keyexpr_suffix` still
 * say what the wire did not answer, so a reader can tell a key it was told from
 * a key the capture showed. The census document counts what the wire did not
 * answer and reads no declarations, so it is unchanged. Like `keyexpr` it can
 * change in an issued row.
 *
 * @values fields keyexpr_source
 *
 * AND HOW THE WIRE CARRIED THE KEY, at field-document revision 65.
 *
 *     `keyexpr_carriage`  `whole_key` (the `WireExpr` named no declared id: its
 *                         suffix is the whole key), `id` (a declared id alone),
 *                         `id_and_suffix` (a declared id and a suffix written
 *                         after it), or `null` (no key).
 *
 * On every entry, after `keyexpr_source`, and on a resolved entry as on a miss:
 * `keyexpr_id` and `keyexpr_suffix` are written only on a miss, so before this
 * a reader holding a resolved key and no tree (the row-facts document) could not
 * tell how it travelled. It is read off the message's bytes, so unlike the keys
 * before it it does not change in an issued row.
 *
 * @values fields keyexpr_carriage
 *
 * AND WHAT THE WIRE WROTE, at field-document revision 89.
 *
 *     `keyexpr_wire_id`      the id the reference named, or `null` (a whole
 *                            key, or no key).
 *     `keyexpr_wire_suffix`  the suffix it wrote, verbatim (at scope 0 the
 *                            whole key), or `null` when it wrote none.
 *     `keyexpr_mapping`      whose table the id is an entry of: `sender` (the
 *                            `M` flag set: the side that sent the message
 *                            declared it) or `receiver` (clear); `null` when
 *                            `keyexpr_wire_id` is, and for the key a
 *                            `DeclareKeyExpr` declares, whose header carries
 *                            no `M` flag.
 *
 * On every entry, after `keyexpr_carriage`, and on a resolved entry as on a
 * miss. `keyexpr_id` and `keyexpr_suffix` keep their meaning: they say what
 * the tables did NOT answer and are `null` on a resolved entry, so a reader
 * that tells a miss by them reads the same document. On a miss the wire cells
 * repeat them. The same id number names different keys in the two tables, so
 * a reader that shows a resolved key with the id it travelled as needs the
 * mapping beside the id. All three are read off the message's bytes and do not
 * change in an issued row.
 *
 *     "keyexpr":"x/space/n","keyexpr_id":null,"keyexpr_suffix":null,
 *     "keyexpr_carriage":"id_and_suffix","keyexpr_wire_id":5,
 *     "keyexpr_wire_suffix":"/n","keyexpr_mapping":"sender"
 *
 * `keyexpr_wire_id` takes the rule of the paragraph on integers below.
 *
 * @values fields keyexpr_mapping
 *
 * WARNING: REVISION 9 ALSO MOVED WHICH REFERENCES RESOLVE AT ALL, under a stationary
 * `keyexpr`, and no `value_families` row can say so. Until it, this document
 * folded a keyexpr id space PER FLOW, while a zenoh session with
 * `transport/unicast/max_links` above 1 spreads one id space over several
 * 5-tuples: a `Declare` that went out on the first link left every reference on
 * the second reported as `null`. They now share the capture's one space, keyed
 * by the session the handshakes named. If you cached "this id is unresolvable
 * in this capture" from revision 8 or earlier, that negative may be wrong --
 * the value can only have gone from `null` to a literal, never the other way.
 *
 * A transport message that BATCHES gets `null` here even when the records
 * inside it name keys: those keys belong to the records, each of which has its
 * own entry. One `Frame` can carry several messages that share no key.
 *
 * AND WHAT THE MESSAGE SAYS ABOUT ITS PAYLOAD, at field-document revision 28.
 *
 *     `payload`  {"start":N,"end":N,"encoding":"...","shm_descriptor":false},
 *                or `null`
 *
 * It follows the key on every entry of `carried` and of
 * `above_transport.carried`, WHATEVER YOU DECLARED: it needs no format. `null`
 * means the message has no payload slot at all -- a delete, a query with no
 * body, a declaration, and every transport message. Otherwise `start` and
 * `end` are the payload's byte range in the entry's own coordinates (the joined
 * buffer's, for a record of a reassembled chain), so the bytes are
 * `[start, end)` of the same buffer the entry's own `start` and `end` index.
 * `encoding` is the encoding the sample itself carried, spelled as zenoh prints
 * one -- `application/json`, `application/protobuf;pkg.Msg` with a schema,
 * `unknown(N)` for an id this build's table does not hold -- and `null` when
 * the message carried none, which on the wire means the default `zenoh/bytes`;
 * a sample that names `zenoh/bytes` explicitly says so, and is not `null`.
 * `shm_descriptor` is true when the range holds an SHM descriptor, an address
 * and not content: the data it stands for never crossed this wire (compare the
 * `not_on_the_wire` state below). A payload sent as slices reports the range of
 * its first descriptor when it has one, and of all its slices otherwise.
 *
 * It is on the ENTRY and not on the row because a row is one transport message
 * and a `Frame` batches several network messages that need not share a key, a
 * payload or an encoding; the entry is the smallest object that names ONE
 * message, so its key, its cause and its payload are read from it together. A
 * transport message's own entry says `null`: what a `Frame` carries is its
 * records', and a `Fragment`'s bytes are a piece of a batch and not
 * application data. The range is derived from the message's bytes and does not
 * change in an issued row.
 *
 * AN ENCODING'S SCHEMA THAT IS NOT UTF-8, at field-document revision 67:
 * `payload.schema_hex`, after `encoding`, written only then. The schema is
 * bytes on the wire and zenoh accepts any; `encoding` names the id alone for
 * such a schema, and `schema_hex` is its bytes in lower-case hex. Where there
 * is no `schema_hex` the schema, if any, is the part of `encoding` after `;`.
 *
 * AND WHAT THE RANGE IS THE SPAN OF, at field-document revision 64:
 * `payload.span_of`, the last key of the object.
 *
 *     `span_of`  `payload`, `slices` or `shm_descriptor`
 *
 * THE CONTRACT: `start` and `end` are EXACTLY the span of the tree node this
 * word names, in the entry's own coordinates, on every entry of `carried` and
 * of `above_transport.carried`. `payload` is the message body's `payload` leaf
 * -- the payload's bytes and nothing else -- and a body that has that leaf
 * always answers `payload` with its span. `slices` is the `slices` group of a
 * payload a shared-memory marker made sliced when none of its slices is an SHM
 * descriptor: each slice's kind and length lie between the bytes, so the range
 * is NOT the payload's bytes. `shm_descriptor` is an `shm_descriptor` leaf: the
 * first SHM slice of a sliced payload, or the descriptor an `Err` carries in
 * place of its payload; `shm_descriptor` is then `true`, and on the other two
 * words `false`. A body with no `payload` leaf and no slices or descriptor has
 * `payload: null`, as does a row's own entry. So a reader that builds on a
 * payload's bytes (an end-to-end frame, a decode) builds on the range exactly
 * when the word is `payload`.
 *
 * @values fields span_of
 *
 * AND THE FACTS AN ENTRY'S MESSAGE STATES, at field-document revision 64.
 *
 *     `declared_id`      N, or `null`
 *     `timestamp_ntp64`  N, or `null`
 *
 * On every entry of `carried` and of `above_transport.carried`, after
 * `payload_size`. `declared_id` is the id a declaration body declares -- the
 * `id` of a body that holds both an `id` and a `keyexpr` (`DeclareKeyExpr`,
 * `DeclareSubscriber`, `DeclareQueryable`, `DeclareToken`) -- and `null` on
 * every other entry, an undeclaration among them. `timestamp_ntp64` is the
 * NTP64 time of the sample's own timestamp, the one its `Put` or `Del` body
 * carries (a `Reply`'s nested one included), and `null` when the body is
 * unstamped or is not a sample; a timestamp in an extension chain (a query's, a
 * network message's) is not this one. Both are `null` on a row's own entry
 * when the row is split into records, which then state their own. Both take
 * the integer rule above, and an NTP64 time is past its line on every stamped
 * sample, so it is a decimal string there.
 *
 * AND THE ROW'S TRANSPORT HEADER AND UNNAMED EXTENSIONS, at field-document
 * revision 64. On every walked row (not on a declined one), after `name` and
 * `fields`:
 *
 *     `transport_header`    {"sn":N,"reliable":true,"more":null}, or `null`
 *     `unnamed_extensions`  [N, ...]
 *
 * `transport_header` is a `Frame` or `Fragment` row's header as the wire wrote
 * it: its sequence number (the integer rule above applies), its `R` flag and,
 * on a `Fragment`, its `M` flag (more fragments follow); `more` is `null` on a
 * `Frame`, whose header has no such flag. It is `null` on every other row.
 * `unnamed_extensions` is the `ext_id` of every extension in the row's tree
 * that this library names no extension for -- over the transport header's
 * chain, every network message's and every body's -- in walk order, each
 * extension once, and empty when there is none. A completed chain's records
 * are not in it: their trees are `above_transport`'s.
 *
 * AND HOW LARGE THE CENSUS SAYS THAT PAYLOAD IS, at field-document revision 55.
 *
 *     `payload_size`  {"size_verdict":"measured","bytes":N,"at_most_bytes":null}
 *                     {"size_verdict":"elsewhere","bytes":null,"at_most_bytes":null}
 *                     {"size_verdict":"unresolved","bytes":null,"at_most_bytes":N}
 *                     or `null`
 *
 * It follows `payload` on every entry of `carried` and of
 * `above_transport.carried`. It is the census's answer for the message the
 * entry names -- the same function the census's keyexpr plane sums -- so do
 * not size a payload from `end - start` and `shm_descriptor`: that is a second
 * rule, and it disagrees with the census exactly where the census cannot
 * measure. `measured` gives the application bytes in `bytes`; `elsewhere` says
 * the bytes went through shared memory and nothing on this wire sizes them;
 * `unresolved` says the bytes are here but could not be separated (a query
 * value whose length prefix will not read or disagrees with the bytes behind
 * it), and `at_most_bytes` bounds them. `null` means the census sizes no
 * payload for this entry: the message has none it sizes (a delete, a query
 * with no value, a declaration, every transport message, and the row's own
 * entry), or the session parsed no message at the entry's place and so the
 * census did not count it.
 *
 * The contract, over one capture and a selector that admits everything: for
 * each key, the `bytes` of the `measured` entries add up to that keyexpr row's
 * `payload_bytes` in the census, and the entries whose `size_verdict` is
 * `elsewhere` or `unresolved` number its `unsized_payloads`.
 *
 * A key of its own and not a member of `payload`, because `payload` is the
 * walk's reading of the slot and this is the census's reading of the message:
 * a query value's slot includes the length prefix the census does not count,
 * and a value whose encoding the walk cannot read has no slot at all and still
 * has a census answer. Derived from the message's bytes; it does not change in
 * an issued row.
 *
 * @values fields size_verdict
 *
 * `size_verdict` is a closed family: `measured`, `elsewhere`, `unresolved`. The
 * word decides the values and not which keys arrive -- `bytes` and
 * `at_most_bytes` are on every word, `null` where the word gives no number.
 *
 * AND WHICH BODY THE MESSAGE CARRIES, at field-document revision 33.
 *
 *     `body`  the name of the body the message carries, or `null`
 *
 * It follows `message` on every entry of `carried` and of
 * `above_transport.carried`. `message` is the OUTER message; the body it
 * carries is what tells two entries of one message apart,
 * above all a declaration that names no key (`decl_final`,
 * `undecl_subscriber`), which no other key of the entry distinguishes. Until
 * revision 33 the body was a branch of the row's `fields` tree and nowhere in
 * the entry.
 *
 * The value is the NAME of the direct branch of the message's own node of the
 * `fields` tree that carries the message's own `mid` -- the same word the tree
 * prints, since the tree is built with the vocabulary this key is declared
 * from, not a second table beside it. Every message that has a body says one of
 * these:
 *
 *     `Push`       `put`, `del`
 *     `Request`    `query`, and `put` or `del` where the request carries one
 *     `Response`   `reply`, `err`
 *     `Declare`    `decl_kexpr`, `undecl_kexpr`, `decl_subscriber`,
 *                  `undecl_subscriber`, `decl_queryable`, `undecl_queryable`,
 *                  `decl_token`, `undecl_token`, `decl_final`
 *
 * THE NAME IS THE BRANCH'S AND NOTHING FINER. A `Response` that carries a reply
 * says `reply`; the `put` or `del` that reply carries is a branch of the
 * `reply` branch, and this key does not look into it. The branch an `Interest`
 * nests under the name `body` in the tree (its restriction) is not a body in
 * this sense, because it carries no `mid`.
 *
 * `null` for a message with no such branch: every transport message (a
 * `Frame`, a `Fragment`, an `Init`, an `Open`, a `KeepAlive`, a `Close`, a
 * `Join`, a `Scout`, a `Hello`), a `ResponseFinal`, an `Oam`, and an
 * `Interest`. The key is on EVERY entry, as `keyexpr` and `payload` are, so a
 * `null` here says the message has no body and cannot be a build that stopped
 * reporting one; a document of revision 32 or earlier has no `body` key at all,
 * and the revision tells that apart. Nor does the message word decide whether
 * the key arrives: `message` stays a passenger in the `carries` axis below.
 *
 * PER ENTRY, so a `Frame` that batches a `Declare` and an `Interest` gives each
 * of them its own answer, and the same in both lists. The entry of the `Frame`
 * itself says `null`. No existing key moves, and the word is derived from the
 * message's bytes, so it does not change in an issued row.
 *
 * @values fields body
 *
 * AND WHAT THE END-TO-END JUDGE MADE OF A FRAME, at field-document revision 35
 * (the block arrived at 34; 35 added what a frame was judged AGAINST and a
 * closed word for a payload that is not a frame, described below).
 *
 * A payload that carries an end-to-end protection header -- a length, an
 * identifier, a CRC, a counter, in a layout YOU describe -- is read and judged
 * when a rule binds its key to a profile you registered (the declaration
 * spelling is under wz_dissect_pcap_fields_with_payloads below). The verdict
 * is one more key on the entry of the `Push` that carried it:
 *
 *     `e2e`  an object, ABSENT on every entry no profile rule covers
 *
 *     "e2e":{"profile":"demo-a","matched_rule":{"index":0,"pattern":"..."},
 *            "body_schema":"pkg.Pose",
 *            "opened":true,"payload_offset":16,"payload_bytes":4,
 *            "header":[{"name":"crc","offset":0,"bytes":4,"raw":N,"value":N},
 *                      {"name":"ident","offset":8,"bytes":4,"raw":N,"value":N,
 *                       "parts":[{"name":"domain","value":3}, ...]}, ...],
 *            "crc_computed":N,"crc_error":false,
 *            "length_field":20,"length_expected":20,
 *            "length_matches_frame":true,
 *            "counter":7,
 *            "counter_error":false,"timeout_error":false,
 *            "counter_reason":"none","silence_ms":12,
 *            "previous_counter":6,"first":false,"counter_step":1,
 *            "max_gap":3,"timeout_ms":100,"unjudged_reason":null,
 *            "slot":{"keyexpr":"demo/a","zid":"...",
 *                    "identity":[{"name":"ident","value":N}]}}
 *
 * It is on the ENTRY, for the reason `payload` is: a `Frame` batches several
 * messages and a counter is a fact about one. A message that arrived as
 * fragments is judged where its chain completed, and its block is on the
 * entry under `above_transport.carried`. A `Push` carrying a `put` and, since
 * field-document revision 66, a `Response` whose `Reply` carries a `put` are
 * read; a key a rule covers whose payload is not a frame says why:
 * `"opened":false`, a `why` (a sentence for a person) and an
 * `unopened_reason` (a closed word for a machine: `payload_shorter_than_header`
 * or `payload_not_contiguous`), and the keys that need a frame are absent.
 * The first word also brings `payload_bytes`, how long the payload was, and the
 * second never does.
 *
 * A REPLY'S FRAME, at field-document revision 66. A reply is matched against
 * the rules by its OWN key, as the wire wrote it, exactly as a `Push` is: a
 * responder that answers `demo/a/@sidecar` writes that key, a `**` after `demo`
 * does not cover a verbatim `@` chunk, and a rule whose pattern covers the
 * reply's key is the one that applies. Nothing in the key is stripped or interpreted. Its
 * frame is read, and its CRC and length are judged (they are properties of its
 * bytes); its counter and its timeout are NOT, because a responder answering
 * from what it holds sends frames it published before, which are not the live
 * stream. Its block says so in a closed word, on every opened block after
 * `timeout_ms`:
 *
 *     `unjudged_reason`  `reply` (the frame came in a reply), `sender_unknown`
 *                        (there is no slot: `slot.zid` is `null`), or `null`
 *                        (the counter was judged)
 *
 * On a `reply` block every key the no-slot case makes `null` is `null` too,
 * `slot` names the slot the frame's key, sender and identity select, and that
 * slot does not move: the live frames after an answer are judged as if it had
 * not come.
 *
 * @values fields unjudged_reason
 *
 * WHAT A FRAME WAS JUDGED AGAINST (field document 35). `previous_counter` is
 * the counter the frame's slot had last ACCEPTED before it: a CRC error and a
 * repetition accept nothing, so after either it is unchanged, and a step past
 * the allowed gap is accepted, so it becomes the next frame's. `first` is
 * `true` exactly while the slot has accepted none, which is how a first frame
 * is told from a frame whose packet carried no timestamp (`silence_ms` is
 * `null` for both). `counter_step` is the step from `previous_counter` to
 * `counter` in the counter's own width, the number the counter verdict is
 * reached from, so a reader does not redo the wrapping subtraction. `max_gap`
 * and `timeout_ms` are the limits of the profile the slot's judge applied.
 * All five are `null` when there is no slot to judge against; `counter_step`
 * is also `null` while `first` is `true` and for a frame whose CRC did not
 * match (its counter is not read), and `timeout_ms` for a frame whose packet
 * carried no timestamp (no timeout was judged).
 *
 * `crc_error`, `counter_error` and `timeout_error` are the three booleans of
 * the protocol's receiver. A frame whose CRC does not match is NOT judged for
 * its counter and moves no state. `counter_reason` is `none`, `repeat` (the
 * counter did not move) or `out_of_range` (it moved past the profile's
 * allowed gap), for analysis; `silence_ms` is the silence the timeout was
 * judged against. THE THREE LENGTH KEYS ARE INFORMATION AND NOT PART OF THE
 * CRC VERDICT: the CRC is taken over the length field as it stands on the
 * wire, so a sender that counts the length by another rule than the profile's
 * shows as `length_matches_frame: false` beside a clean CRC, and damage shows
 * as `crc_error: true`.
 *
 * THE COUNTER IS JUDGED PER SLOT. A slot is the key expression the frame was
 * published under, the sender, and the values of the profile's `slot.message`
 * fields (none by default); `slot` names it. The sender is the zid the
 * capture saw announced on the link, never a field of the header. Two senders
 * of one key do not share a counter unless the profile says `by_zid: false`.
 *
 * `null` MEANS NOT JUDGED, and `false` means judged and fine. When the
 * profile separates senders and the capture never saw this sender's
 * handshake, `slot.zid` is `null` and `counter_error`, `counter_reason` and
 * `timeout_error` are `null`: the CRC needs no state and is judged, the
 * counter would have to share a slot with every other unnamed sender and is
 * not. `timeout_error` and `silence_ms` are also `null` for a frame whose
 * packet carried no timestamp; `silence_ms` is `null` for the first frame a
 * slot received. `zid` is absent when the profile does not separate senders,
 * and `identity` when it names no message field. Frames are judged in CAPTURE
 * ORDER over the whole capture, at the capture's own instants -- never the
 * host's clock (field-document revision 71). The judgement is the payload
 * plane's, made once and read by this document's blocks and by a selector's
 * `e2e` terms alike, so the two cannot disagree about a frame. A slot whose
 * frames arrive over two flows (one sender and key over two links, or a slot
 * that pools its senders over two connections) has each frame judged against
 * the frame the tap took before it, whichever flow that was. Before revision 71
 * this document judged one flow and then the next, which differs on such a
 * slot only.
 *
 * STATE-DEPENDENT, so every cell under `e2e` is among the cells an issued row
 * may read differently later (see the list below): a zid learned late turns a
 * `null` verdict into one. A live handle keeps one judge per declaration text,
 * which goes on across a front trim, so a frame a ceiling has since taken was
 * still met. A since-door (wz_dissect_live_fields_since) writes rows judged
 * against every frame before them, the ones its cursor passes over included.
 *
 * @values fields counter_reason
 * @values fields unopened_reason
 *
 * AND WHEN A RECORD WAS CAPTURED, AND IN WHAT ORDER ROWS COME, at
 * field-document revision 31, selection-document revision 3, census revision 17
 * and retention revision 3.
 *
 * A RECORD'S TIME is the capture time of the packet that carried its FIRST BYTE:
 * the byte its row's `first_byte` names (on a byte stream, `message_at`). It is
 * not when the record was completed and not when this library got round to
 * decoding it. A record that spans two packets reports the first packet's
 * instant; a record decoded from bytes that waited behind a hole in a TCP stream
 * (until the hole filled, or was stepped over, or the capture ended) reports the
 * instant it was captured at, and not the instant the capture ended, which is
 * what every such record reported until revision 31. Two messages of one batch
 * differ only when the batch crosses a packet boundary between them. A record
 * whose bytes were decompressed out of an lz4 batch has no byte of its own on
 * the wire and takes its batch's instant. A datagram is one packet. A record
 * that begins in the bytes a hole took is never produced: the hole is announced
 * to the reader, which drops what it holds on the near side and scans for a
 * boundary, so no record's first byte is ever in a hole.
 *
 * THE CLOCK KEEPS THE NANOSECOND. What a push gave is what comes back, to the
 * digit: a classic pcap's microsecond fraction is carried (its nanosecond digits
 * are zero because the file never had them), a pcapng's `if_tsresol` is applied
 * exactly, and wz_dissect_live_push takes nanoseconds and keeps them. Every
 * figure that was in milliseconds is that divided by one million, rounded down,
 * so the two readings of one instant never differ: an `elapsed` term and every
 * `*_ms` key are milliseconds and keep their values (a `time` term compares at
 * the clock of the row's packet, see THE CAPTURE'S OWN RESOLUTION below); `ts_ns`,
 * `last_seen_ts_ns` and `oldest_ts_ns` are nanoseconds and now carry the digits
 * they used to drop (they ended in six zeros). `halves[].last_seen_ts_ns` is the
 * instant of the LATEST record the direction produced, so a record captured out
 * of order does not make a direction look to have gone quiet.
 *
 * THE ORDER OF ROWS, for a stream flow, is CAPTURE order: ascending by the
 * packet that holds the row's first byte (`first_byte.packet`), then by the
 * row's place in that packet. It was the order the session decoded the messages
 * in, which is the order their last bytes arrived in; the two parted whenever a
 * message completed after one that began later, as a unit spanning packets does
 * after a unit of the other direction that sat wholly inside one of them. The key
 * is total -- no two rows of a flow share a packet and a place -- so the order is
 * deterministic and does not depend on how many calls the rows arrived in. A row
 * whose first byte no packet can be named for takes the packet of the row before
 * it that had one, which keeps it beside its neighbours. A datagram flow's rows
 * were always in capture order, a flow's scouting rows follow its transport
 * rows, and flows are listed stream flows first, then datagram flows; the
 * packet is global to the capture, so rows of different flows merge on it. The
 * selection document's rows are the field document's, in the same order, and a
 * `max_messages_shown_per_flow` ceiling keeps the first rows of this order. `seq`
 * is NOT in this order: it is the order the handle first issued a row in, and
 * promises no position.
 *
 * AND WHICH TABLE A KEY EXPRESSION'S ID INDEXES, at field-document revision 30.
 *
 * A key expression on the wire is `(id, suffix)`, and the id means nothing
 * until you know whose table it indexes. zenoh puts that choice in ONE BIT of
 * the header of the message that carries the key: M set names the ids the
 * SENDER declared, M clear the ids the RECEIVER declared. The field tree
 * records it under a `keyexpr` node:
 *
 *     `mapping`   `1` when the M bit is set (the sender's table), `0` when it
 *                 is clear (the receiver's)
 *
 * It is the bit as written -- not a name, and not inverted -- and the `m` flag
 * on the same header is that bit read as a flag. It is present on Push,
 * Request, Response and the subscriber, queryable and token declarations,
 * whose headers have the bit, and on the `wire_expr` extension of an
 * undeclaration, which carries it in its own flags byte.
 *
 * WARNING: A DeclareKeyExpr HAS NO M BIT. Bit 6 of its header is reserved, so its
 * `keyexpr` node holds `id`, `suffix_len` and `suffix` and NO `mapping`: the
 * wire does not say which table the scope of a declared key expression
 * indexes, and the two upstream implementations answer it differently (zenoh
 * reads it as the receiver's, zenoh-pico as the sender's), so any value there
 * would be a decoder's choice reported as a measurement. Until revision 30 the
 * tree carried `mapping: 1` on it, beside `m: false`. The `m` flag stays on a
 * DeclareKeyExpr as the raw value of the reserved bit, which a conforming
 * sender leaves clear and which means nothing.
 *
 * The `keyexpr` a `carried` entry reports for a DeclareKeyExpr is the key it
 * declares, with a non-zero scope resolved out of WHICHEVER table knows that
 * id -- the sender's or the receiver's -- and `null` when neither does, or
 * when both do under different literals. That is the rule that binds the id
 * the declaration mints, so the row and every later reference to the id
 * agree. Both upstream implementations declare with scope 0, where none of
 * this arises. Until revision 30 the row read the scope in the declarer's
 * table only: `null` for a scope that only the other side held, and a literal
 * for one that both held differently.
 *
 * The restricted key of an Interest is held to it too, at field-document
 * revision 72: its `mapping` is bit 6 of the Interest's options byte (the byte
 * after `interest_id`, which holds `restricted` and `n` -- not the Interest
 * header, whose bit 6 is `future`), the bit upstream names
 * `MAPPING`. Until revision 72 it read `1` whatever that bit
 * held, and the key was resolved in the sender's table even when the bit named
 * the receiver's, so a `keyexpr` the capture reported for such an Interest
 * (a `carried` entry's, the census's) could be `null` or another key's. An
 * Interest whose bit is set reads as it did.
 *
 * WHICH HALF IS `a`. Wherever a document or a record says `direction` -- a
 * row's, a record's, a `halves` entry's, a conduit's, a selector's `dir` -- the
 * two words are the two halves of a flow and nothing more:
 *
 *     `a`  the half that travels from `flow.low` to `flow.high`
 *     `b`  the half that travels from `flow.high` to `flow.low`
 *
 * `low` is the lesser of the flow's two endpoints, comparing the address bytes
 * as the capture stores them (a vsock context id is stored little-endian, so
 * its lowest byte decides first) and then the port, so the pair is the same
 * whichever packet was read first and a half keeps its word for the whole of
 * its flow. THE WORD IS A FACT ABOUT THE ENDPOINTS AND NOT ABOUT WHO OPENED THE
 * CONNECTION. A router on port 7447 and a client on a high port of the same
 * host give `a` to the ROUTER's half; a client bound below the router's port,
 * or sitting on a lower address, gives it to the client's. This header used to
 * call it
 * "conventionally the initiator", which is true of one arrangement of ports
 * and false of its mirror: nothing in the library ever assigned it by role.
 *
 * To learn who played which role, read the handshake: an `Init` whose `a`
 * flag is clear is the initiator's InitSyn and one whose flag is set is the
 * acceptor's InitAck, so the half that sent each is the half that played that
 * role. The rule above holds for the `tcp`, `udp`, `raweth` and `vsock` flows
 * these documents render (a serial line is rendered by none of them).
 *
 * WARNING: AN EMPTY `carried` IS A STATEMENT. A transport MID this build does not name
 * walks as the `Unknown` group -- the row says so under `name` -- and gets no
 * entry here, because `Unknown` is not a message and putting it in this
 * vocabulary would make the set something other than what the wire constants
 * define. The two facts are held to be the same set over all thirty-two values
 * a MID can take, by `the_message_vocabulary_is_the_one_the_dispatchers_produce`.
 *
 * @values fields message
 *
 * AND WHAT THE SESSION MADE OF THE FRAME, at field-document
 * revision 12.
 *
 * Every row now carries `above_transport`, whose `carried_state` is the
 * session's own verdict on that frame's payload. It exists because two facts
 * are unreachable by walking the row's bytes a second time, which is all this
 * document did before:
 *
 *   - `reassembled` -- the frame COMPLETED a fragment chain, and the records
 *     it carried are under `above_transport.carried` with an
 *     `above_transport.fields` tree beside them. Their bytes were never
 *     contiguous on the wire, so no second walk over this row could reach
 *     them, and until this revision a reader could not tell "this traffic
 *     carried nothing" from "five messages travelled and are not described".
 *   - `undecompressible` -- the session negotiated compression and could not
 *     open this body. The walk has no lz4 and halts at whatever record first
 *     fails, reporting a MID word indistinguishable from one this build's
 *     wire vintage does not know; this word is what separates them.
 *
 *     MOVED FROM A FRAME TO A BATCH. Compression wraps the whole
 *     batch behind a one-byte header, once each side has sent its Open; it
 *     never wraps one Frame's payload, which is where this reader used to look.
 *     A batch whose header says lz4 is now opened before any message is read
 *     -- this library is built with lz4 -- and its messages arrive as ordinary
 *     rows whose `first_byte` is `null` (no packet byte holds a decompressed
 *     message). `undecompressible` is left for a batch that does not open: ONE
 *     row stands for it, since no message inside it can be located, and its
 *     own walk is declined. A clear header is stepped over and the batch read
 *     as the wire carried it.
 *
 * The other four (`batch`, `nothing`, `fragment`,
 * `fragment_without_resolution`) arrive alone in their object, which is what
 * makes the key a DISCRIMINANT. A scouting row has no session frame and
 * carries `"above_transport":null`.
 *
 * WARNING: THE SPANS UNDER `reassembled` ARE NOT CAPTURE OFFSETS. They index the
 * buffer the chain was joined in, which exists only inside the reader, and the
 * row's own `offset_space` is untouched -- it still says where the FRAGMENT
 * stands, which stays measured. Do not add the two.
 *
 * Since field-document revision 22 each entry of `above_transport.carried`
 * also carries the `payload_decode` a row's own message carries, under the
 * same rule: present whenever a format was declared, in whichever state the
 * decode lands, and absent for a reader who declared nothing unless the
 * record's payload never crossed the wire (an SHM descriptor). It is decided
 * per RECORD, from that record's own subtree, so a chain that joined two
 * messages decodes each under its own key. A row's OWN `payload_decode` names
 * the first message of that row that has both a key and a payload, so on a row
 * carrying several it does not speak for the rest; the entries here are
 * per record. The spans inside a decoded payload index the joined buffer, in
 * the space of the entry's `start` and `end`, and are not capture offsets
 * either. Like the entry's `keyexpr`, the block starts from the resolved key,
 * so a live handle may write it differently once a declaration is decoded
 * late; see the list of cells a later document may rewrite. The document's own
 * `payload_mapping` and `payload_refusals` are fed by the decodes it performs,
 * so from revision 22 they count these records too: a capture whose only
 * refused samples were reassembled used to write both arrays empty.
 *
 * AND A FRAGMENT CHAIN READ WITH NO RING, at field-document revision 32 and
 * census revision 18. A flow whose capture holds no InitAck (`context.sn_mask`
 * is `null`, ordinarily because the capture began after the handshake) does not
 * know the size of the sequence-number ring. The ring decides one thing about a
 * chain: whether the step from one fragment to the next is consecutive across a
 * wrap. A step of plain `+1` is consecutive on every ring, so the chains of such
 * a flow are FOLLOWED. Until revision 32 they were not: every Fragment of the
 * flow read `fragment_without_resolution`, its `chain` was `null` and nothing was
 * reassembled. The rules are these.
 *
 *   - A continuation is accepted when its sequence number is exactly the
 *     previous fragment's plus one, as plain integers. A fragment of a chain
 *     that proceeds reads `carried_state: fragment` and a `chain.outcome` of
 *     `begun` or `continued`; the fragment that closes it reads `reassembled`,
 *     and its `above_transport.fields` and `above_transport.carried` are those of
 *     any reassembled message, as on a flow with a ring.
 *   - A step that is not `+1` is one only the ring could judge: a wrap, a gap
 *     or a repeat. The chain ENDS. The fragment that showed the step reads
 *     `carried_state: fragment_without_resolution`, because it could not be
 *     placed, and its `chain` is `{"outcome":"aborted","reason":"unresolvable",
 *     "chain_id":N}` with the identity of the chain it ended. `unresolvable` is
 *     never `out_of_order`: that word is the verdict on a ring the reader
 *     knows, and a flow carries one or the other. The chain's earlier fragments
 *     keep what they read when they arrived, and the fragments after the
 *     ending START FRESH, by the rule below.
 *   - WHAT A CHAIN'S START IS. The chain boundary markers (the `first` and
 *     `drop` extensions) are enforced only when the negotiated patch level says
 *     so, and a flow with no Init has no patch level: they are not enforced.
 *     A fragment that finds no chain open for its (direction, reliability,
 *     priority) then begins one, whatever it carries. So a capture that joined in
 *     the middle of a chain begins a chain at the first fragment it holds, and
 *     the message its close delivers does not begin at a message; the rest of a
 *     chain that ended `unresolvable` is the same. Such a close reads
 *     `reassembled` and its tree is whatever those bytes parse as, which is
 *     usually a halted batch and no message. Where only the InitSyn was seen the
 *     patch level is known and the markers ARE enforced: a fragment with no
 *     `first` that finds no chain open is `refused` with `missing_start_marker`,
 *     and the ring is still unknown.
 *   - `sn.verdict` is UNCHANGED and stays `without_resolution`. Following a
 *     chain says a continuation was the next integer; it does not say the frame
 *     arrived in order relative to a ring this reader never saw, and no verdict
 *     is claimed.
 *   - Where the ring IS known (an InitAck was seen) nothing here applies, and
 *     the rows read as they did at revision 30.
 *
 * The census follows the rows. For a flow with no InitAck, `unresolvable_fragments`
 * (in `exchanges.unread`, `payloads.gaps`, `keyexprs.gaps` and the throughput
 * gaps) counts the fragments that ended a chain this way, which are the rows
 * that read `fragment_without_resolution`, and no longer every fragment of the
 * flow. `fragment_chains` gains `aborted_unresolvable`, the same endings read as
 * chains, and its `begun`, `continued` and `completed` count the chains of such a
 * flow, which they did not. The messages those chains reassembled are in the
 * keyexpr totals (`puts` and the rest), the exchange plane and the payload plane,
 * and a selector's `kind == put` is `yes` on the rows that close them. The top
 * level `reassembly` group counts a chain of such a flow that was still open at
 * the end. A consumer pinned to an earlier revision that took
 * `fragment_without_resolution`, or a nonzero `unresolvable_fragments`, to mean
 * "this flow missed its handshake" must read `context.sn_mask` for that.
 *
 * AND WHICH END OF A DISCOVERY FLOW A NODE SENT FROM, at census revision 20. A
 * Scout or a Hello is one node speaking to a group or to whoever asked, so the
 * flow that carries one has no row in the node plane's `links`: that array
 * lists a flow only where both ends opened a handshake, and every row names
 * both. The node was under the right flow in `nodes[].flows` and no key said
 * which END of the flow it was. The node plane now carries a second array
 * beside `links`:
 *
 *     "ends":[{"node":2,"sender_end":"low","flow":{...}},
 *             {"node":3,"sender_end":"high","flow":{...}}]
 *
 *   - A row says: the node `nodes[node]` SENT a message that named it, from the
 *     `sender_end` of `flow`. `sender_end` is `low` or `high`, the two keys a
 *     flow object is indexed by, so `flow[sender_end]` is the endpoint it sent
 *     from. It is not called `end`: that key exists in this document as a
 *     number (see the ambiguity report), and one name must not carry both.
 *     Direction `a` is the half sent from the low endpoint (address first, then
 *     port), so the sender of an `a` message is `low` and the sender of a `b`
 *     message is `high`: the same halves the field document's `direction`
 *     names.
 *   - Three messages seat a sender. A Hello always does, because it always
 *     names its sender. A Scout does when it carries its optional zid; a Scout
 *     that leaves the zid out names no node and seats none. A multicast Join
 *     does. An Init does not: it is half of a handshake, its two ends are what
 *     `links` is for, and a flow that shows one Init and not the other has no
 *     row in either array.
 *   - THE RECEIVING END HAS NO ROW AND NO PLACEHOLDER. No message names it.
 *     Not the multicast group, which is not a node, and not the asker a Hello
 *     answers: the Hello went to that address, and nothing in it says a node
 *     lives there. A consumer asking who is at the other end gets no answer
 *     from this array, by design, and must not infer one from the flow's
 *     address.
 *   - A row is what was seen and not a verdict. Several nodes may be seated at
 *     one end of a flow (listeners share the scouting port), one node may be
 *     seated at both ends of one flow, and a flow whose two hosts each answer
 *     the other holds a row for each sender. There is one row per (node, end,
 *     flow), in the order they were first met: the Joins of the message lists
 *     first, then the datagram flows in their table order.
 *   - The array is always present, and is empty when no message named its
 *     sender. Every other key reads as it did at revision 19: `links`,
 *     `nodes[].flows` and the evidence counts do not change. The node plane is
 *     not narrowed by a selector, so every census function and the live handle
 *     carry the same array.
 *
 * @values census sender_end
 *
 * WARNING: AN INTEGER A JSON NUMBER WOULD MISREAD IS A STRING (field document 23, and
 * the same rule in the other documents below). A 64-bit integer that this
 * library reads off the wire or off a clock is written as a bare number while
 * every JSON reader holds it exactly, which is up to 2^53 - 1 (9007199254740991),
 * and as the same digits in a string beyond that. A reader on doubles (a
 * JavaScript `JSON.parse`, a `toDouble()`) loses the low bits above 2^53, and
 * one on `int64` falls back to its default above 2^63; both are silent, and a
 * wrong number is worse than a missing one. The line is 2^53 - 1 and not 2^63
 * because it has to be safe for the narrowest reader. A cell that can reach it
 * is therefore either a number or a string, and a consumer asks which before
 * it reads; a cell below the line is a number exactly as before.
 *
 * It applies to a `uint` (and a `bits`) field's `value` in every field tree;
 * to the `missing` of a row's `sn` and of the summary's `sequence` group; to
 * the `filled_sn` and `hole_remaining` of a row's `sn` (keys that exist from
 * field document 90 and take the rule from their first appearance: an SN and a
 * count of a hole's SNs are as wide as the session's ring); to the
 * `unfilled`, `pending` and `untracked` of the summary's `sequence` group
 * (keys that exist from summary revision 12 and take the rule from their first
 * appearance: each is a sum of SNs, as `missing` is); to
 * the `id` and `solicited_by` values the census and the summary write for a
 * declaration, an interest request and an unresolved alias; to the
 * `keyexpr_id` of a `carried` entry (a key that exists from field document 24
 * and takes the rule from its first appearance); to the `lease_ms` and
 * `last_seen_ts_ns` of a flow's `halves` (keys that exist from field document
 * 25 and take the rule from their first appearance: the lease is a wire
 * field's value and the instant is a clock's); to the `raw` and `value` of an
 * `e2e_wrap` or `e2e_open` field and the `value` of each of its `parts`, to
 * the `crc_computed` and `length_field` of an `e2e_wrap` or `e2e_open`
 * document and to the `length_expected` of an `e2e_open` document (those
 * documents take the rule from their first revision: a field of seven or eight
 * bytes can pass the line and one of six or fewer cannot, and the width is the
 * profile's, so a consumer knows from its own profile which cells to ask
 * about); to the integer `value` of a field in the `body` listing of an
 * `e2e_open` document (a key that exists from e2e_open 2 and takes the rule from
 * its first appearance: an int64, a uint64 or a fixed64 passes the line, and a
 * negative value is a string past -(2^53 - 1)); to the `expected` and `found`
 * of a difference in the `expectation` of an `e2e_open` document (keys that
 * exist from e2e_open 3 and take the rule from their first appearance: each is
 * the logical value of a header field or of one of its parts, which can be 64
 * bits wide); to the `crc_computed`, `length_field`, `length_expected`, `counter`
 * and `silence_ms` of an `e2e` block and the `value` of each entry of its
 * `slot.identity` (keys that exist from field document 34 and take the rule
 * from their first appearance: the block's `header` fields are the cells the
 * stateless functions' fields are, and a CRC or a counter of eight bytes can pass
 * the line); to the `previous_counter`, `counter_step`, `max_gap` and
 * `timeout_ms` of an `e2e` block (keys that exist from field document 35 and
 * take the rule from their first appearance: a counter of eight bytes can pass
 * the line, and so can the step between two of them); to the `min_ns`, `max_ns`, `mean_ns` and `total_ns` of a census
 * latency object (keys that exist from census revision 17 and take the rule
 * from their first appearance: `total_ns` is a SUM, and 2^53 nanoseconds is 104
 * days of summed latency, which a long capture of many exchanges reaches); to
 * the `messages`, `trimmed` and `unobserved` of a census's `observed` object
 * (keys that exist from census revision 25 and take the rule from their first
 * appearance: a live handle's census counts every message since its planes
 * began, the ones a ceiling took included, so no bound on what the host holds
 * bounds them); to
 * the `value`, `min`, `max`, `stored` and `ring_max` of a `transport_build` or
 * `transport_layout` layout row (those documents take the rule from their first
 * revision: a sequence number or a lease can be eight bytes, and the top of a
 * nine-byte VLE is 2^64 - 1); to the `first_seen_ts_ns` and `last_seen_ts_ns` of a
 * `session_table` row (that document takes the rule from its first revision:
 * they are clock instants, nanoseconds since 1970, which on a real clock are
 * past the line); to the integer `value` of each entry of a flow's
 * `context.parameters` and of its halves' `parameters` (keys that exist from
 * field document 45 and take the rule from their first appearance: `sn_mask`
 * can pass the line, and a lease is a wire field's value); to the `at_least`
 * and `stated` of an `sn_mask` or `batch_size` entry of a flow's
 * `context.parameters` (keys that exist from field document 47 and take the
 * rule from their first appearance: the floor and the stated value of an
 * `sn_mask` are rings that can pass the line, and one writer serves both
 * entries); to every integer of a `segment` block (keys that exist from field
 * document 59 and take the rule from their first appearance: a header field of
 * a declared segment profile is up to eight bytes wide) and of a
 * `transfer_message` block (from field document 100, likewise), but for the
 * `transfer_row` and, of a `begun`, all but the `time_ns`, which count; to the `expected_sn`
 * and `received_sn` of a row's `chain` (keys that exist from field document 62
 * and take the rule from their first appearance: a sequence number is as wide
 * as the session's ring); to the `first_sn`, `last_sn` and `keyexpr_id` of a
 * flow's `ended_chains` entry (keys that exist from field document 63 and take
 * the rule from their first appearance, for the same reasons); to the
 * `declared_id` and `timestamp_ntp64` of a `carried` entry and to the `sn` of a
 * row's `transport_header` (keys that exist from field document 64 and take the
 * rule from their first appearance: an NTP64 time is past the line for every
 * date after 1900, and an id and a sequence number are wire values); to the
 * `initial_sn` of a flow's `halves` (a key that exists from field document 70
 * and takes the rule from its first appearance: a ring origin is as wide as
 * the session's ring); to the instants of a flow's `tcp` (`start_ns`,
 * `end_ns`, `last_ack_ns` and an event's `at_ns`, keys that exist from field
 * document 78 and take the rule from their first appearance: nanoseconds since
 * 1970 are past the line); to the instants of a flow's `handshake` (a
 * WebSocket control frame's `at_ns`, a key that exists there from field
 * document 79 and takes the rule from its first appearance, for the same
 * reason); to the instants of the document's `dns` (`query_ns` and
 * `answer_ns`, keys that exist from field document 80, for the same reason);
 * to the `keyexpr_wire_id` of a `carried` entry (a key that exists from field
 * document 89 and takes the rule from its first appearance: it is the wire
 * value `keyexpr_id` is);
 * to every integer of a
 * record's `segment` in the values document (that document takes the rule from
 * its revision 2, where the key arrives: the same header fields) and of its
 * `transfer_message` (from revision 6, likewise); to
 * the `id`, `receiver`, `target` and `longest_silence_ns` of a `transfers`
 * row, the `time_ns` of its places and the `value` of its `roles`; and to
 * `oldest_ts_ns` in the retention document. It does NOT apply to counts,
 * offsets, sizes and millisecond spans this library measures: those count
 * things the host holds, and stay bare numbers. Revisions: fields 23, census
 * 16, summary 5, retention 2, e2e_wrap 1, e2e_open 1, transport_build 1,
 * transport_layout 1, session_table 1, field_values 2, transfers 1.
 * The gap total saturates at the top of `u64` instead of wrapping.
 *
 * @values fields carried_state
 *
 * AND THE SESSION'S PER-FRAME VERDICTS, at field-document
 * revision 14. Every key below is emitted on every row (or flow) it can occur
 * on, and is `null` where it does not apply -- never absent.
 *
 * Per ROW:
 *
 *   "sn":{"verdict":..,"missing":N|null,
 *         "hole":N|null,"filled_sn":N|null,"hole_remaining":N|null,
 *         "conduit":{"direction":"a"|"b","priority":..,"reliable":bool}}
 *
 *     The sequence-number verdict, judged against the previous frame on the
 *     SAME conduit -- zenoh numbers each (priority, reliability) pair
 *     separately, per direction, so a lane keyed on anything less reads every
 *     interleave as a gap. `missing` is filled for `gap` only. `null` on every
 *     message that carries no SN (handshake, keepalive, close). A Fragment's
 *     priority is its `ext_qos` band like a Frame's; `priority` is the band's
 *     NAME, never its number.
 *
 *     `verdict` is one of `baseline` (first frame on the conduit),
 *     `continuous`, `gap`, `duplicate`, `out_of_window` (behind, or past the
 *     forward half-window -- a participant drops these, so they are not loss),
 *     `reordered` (field document 90: behind the previous frame, with an SN an
 *     earlier `gap` on the same conduit skipped -- the frame was not lost, it
 *     arrived late), or `without_resolution` (no InitAck seen, so the ring is
 *     unknown).
 *
 *     `hole`, `filled_sn` and `hole_remaining` (field document 90) pair the
 *     two. A `gap` row's `hole` names the hole its skipped SNs make: the gap's
 *     place among its direction's gaps, from 1. A `reordered` row's `hole` names
 *     the hole it fills, `filled_sn` is the SN it filled and `hole_remaining`
 *     what that hole still lacks after it, so a row of `hole_remaining` 0 closes
 *     its gap. Pair them by `conduit.direction` and `hole`. Every other word
 *     carries the three as `null`, and `filled_sn` and `hole_remaining` are
 *     `null` on a `gap` row. An SN is filled once: a second copy of it is
 *     `out_of_window`. A row is never revised, so a `gap` row's `missing` still
 *     counts the SNs that arrive later. A hole is followed while the conduit's
 *     last frame is less than the ring's backward window past it and while a
 *     direction has no more than eight runs of open SNs (a fill in the middle of
 *     a hole makes two); past that its oldest SNs leave tracking, and a frame
 *     carrying one reads `out_of_window`. The summary's `sequence` group counts
 *     what became of every SN a gap skipped: `reordered` frames filled one,
 *     `unfilled` SNs saw their hole close for good, `pending` ones may still
 *     be filled and `untracked` ones left tracking past that bound; the four sum
 *     to `missing`. That
 *     word stays on a Fragment whose chain IS followed without the ring (see
 *     the fragment chain paragraph above): following a chain is not a verdict.
 *     On a multicast group (field-document revision 48) the ring is the one
 *     the frame's SENDER stated in its `Join`, and the `Join` also states
 *     where that sender's SNs start: the first frame after it is judged
 *     against the `Join`'s `next_sn` (per priority under QoS), so it reads
 *     `continuous` or `gap` and not `baseline`, and a frame lost right after
 *     the `Join` is counted. Only a frame before its sender's first `Join` is
 *     `without_resolution`. A later `Join` of the same sender moves nothing (a
 *     frame lost before it is counted by the next frame); one that names
 *     another zid, ring, role, lease or QoS starts the sender again.
 *     `priority` is one of `Control`, `RealTime`, `InteractiveHigh`,
 *     `InteractiveLow`, `DataHigh`, `Data`, `DataLow`, `Background`.
 *
 * @values fields verdict
 * @values fields priority
 *
 *   "chain":{"outcome":..,"reason":..|null,"chain_id":N|null,
 *            "index":N|null,"offset":N|null,"length":N|null,
 *            "expected_sn":N|null,"received_sn":N|null,
 *            "held_fragments":N|null,"held_bytes":N|null,
 *            "displaced":"superseded"|"evicted"|null}
 *
 *     What the reassembly router did with a Fragment row, and an identity
 *     shared by every row of one chain (unique within the flow, counted from 0
 *     in the order chains began). The identity names ROWS; where the row's
 *     bytes went is the next three keys.
 *
 *     WHERE THE BYTES WENT, at field-document revision 62. `index` is the
 *     fragment's place among the fragments its chain staged (from 0), `offset`
 *     where its first byte sits in the chain's joined buffer and `length` how
 *     many bytes it added; the closing row's `offset + length` is the joined
 *     message's size. They are `null` on a fragment the router did not stage
 *     (`aborted`, `refused`) and on a continuation of a chain this capture never
 *     saw begin, whose earlier bytes it does not have.
 *
 *     WHAT AN ABORT MISSED, at field-document revision 62. On an `aborted` row
 *     `received_sn` is the sequence number this fragment carried and
 *     `expected_sn` the one its chain expected next (the last staged one plus
 *     one, on the flow's ring when `context.sn_mask` is known); `held_fragments`
 *     and `held_bytes` are what the chain had staged, which the abort lost. The
 *     four are `null` on every other row, and `expected_sn` and the two counts
 *     are `null` on an abort that met no chain this capture followed (a first
 *     fragment too large to stage). The two SNs take the integer rule.
 *     `reason` is filled for `aborted` and `refused`; `chain_id` is `null` for
 *     `refused`, which allocates no chain. `null` on every non-Fragment row.
 *     (Until field-document revision 32 it was also `null` on every Fragment of
 *     a flow read before any InitAck, where no router ran: the router runs on
 *     those now, and `carried_state: fragment_without_resolution` is the
 *     fragment that ended a chain as `unresolvable`.) `superseded` is declared
 *     under `reason` and not emitted there: a restart's own outcome is its NEW
 *     chain's (`begun`, or `reassembled` when it is its whole chain), and the
 *     chain it stranded is named by `displaced` below.
 *
 *     THE OTHER CHAIN A FRAGMENT ENDED, at field-document revision 69. One
 *     fragment can decide two chains, and `outcome` is its own. `displaced` is
 *     the router's word for the other: `superseded` on a `First` that
 *     restarted the chain open on its key, whose stranded chain is the flow's
 *     `ended_chains` entry with `ending` `superseded`; `evicted` on a start
 *     that took the slot of the oldest open chain, which a router built to
 *     evict says and this library's capture readers, whose routers refuse
 *     such a start instead, do not produce. `null` on a fragment that ended no
 *     other chain. The census's `fragment_chains.aborted_superseded` counts
 *     the same restarts (census revision 24).
 *
 *     `outcome` is one of `begun`, `continued`, `reassembled`, `aborted`,
 *     `refused`. `reason` is one of `out_of_order`, `capacity_overflow`,
 *     `sender_dropped`, `superseded`, `unresolvable` (with `aborted`) or
 *     `peer_quota`, `pool_exhausted`, `missing_start_marker` (with `refused`).
 *     `unresolvable` is the router's refusal to judge a step it has no ring for
 *     and `out_of_order` its verdict on a ring it knows; a flow carries one or
 *     the other.
 *
 * @values fields outcome
 * @values fields reason
 * @values fields displaced
 *
 *   "first_byte":{"packet":N,"payload_offset":N,"frame_offset":N|null,
 *                 "section":N|null,"interface_id":N|null}
 *   "l2":{"src":"aa:bb:cc:dd:ee:ff","dst":"..","frame_offset":0,"length":14}|null
 *
 *     The capture packet holding the row's first byte, where that byte sits
 *     in the packet's transport payload, and where it sits in the CAPTURED
 *     FRAME (link header included) -- so a packet view can highlight it
 *     without parsing a header. `frame_offset` is `null` where one packet's
 *     bytes cannot place it (a payload rebuilt from IP fragments, a vsock
 *     record). `first_byte` is `null` on a WebSocket flow: the row's
 *     coordinate names the ws frame header, and the message sits past it,
 *     masked. `l2` is the Ethernet II header of that packet, `null` on any
 *     other link.
 *
 *     Since field-document revision 99 (row_facts 40) `first_byte` names the
 *     capture interface THAT PACKET was read off: `section`, the pcapng
 *     section counted from 0, and `interface_id`, its id within that section,
 *     the `section` and `id` of one of the document's `capture_interfaces`.
 *     A classic pcap's packets are section 0, id 0. Each row names its own
 *     packet's, so a flow captured on two interfaces (two taps of one link)
 *     names, row by row, the one each came in on, where `network.interface_ids`
 *     names the flow's. Both are `null` where the library keeps no interface
 *     for the packet: the serial line, and a packet a bounded live handle let
 *     go of before the row was written.
 *
 *     Since field-document revision 21 `l2` also PLACES the header: its
 *     `frame_offset` (where it begins in the captured frame, the start) and
 *     its `length` (how many bytes it spans, fourteen), so a packet view that
 *     draws the header in the frame's bytes counts no link header of its own.
 *     `frame_offset` here means what it means on `first_byte`: an offset from
 *     the frame's first byte. The span is the header proper -- destination,
 *     source and the two-byte EtherType field -- and holds NO VLAN or QinQ tag.
 *     Each tag is four bytes that follow the span, the EtherType field then
 *     reads the tag's protocol id, and this object does not place the tags.
 *
 *   "packet_comments":[{"text":"slow reply","utf8":true}]|null
 *
 *     (field-document revision 81, row_facts 21) Every comment the pcapng
 *     block of that same packet carries (`opt_comment`, what a capture tool
 *     stores when a person comments a packet), in the block's order, repeats
 *     included. `text` is the comment as stored when it is UTF-8; when it is
 *     not, `utf8` is `false` and `text` is its decoding with each invalid
 *     sequence replaced by U+FFFD. Nothing is trimmed or interpreted. `[]` for
 *     a packet with none, which every classic pcap record is. `null` when the
 *     packet is not in hand: `first_byte` is `null`, or the packet could not be
 *     re-read from the bytes this call was given, which includes a stream row
 *     whose bytes the byte ceiling has since discarded. Only the packet holding the
 *     row's FIRST byte is read, so every row of a packet carries its comments
 *     and a packet that holds no row's first byte (a bare acknowledgement, a
 *     message's middle segment) is on no row: the summary's `comments` counts
 *     every commented packet, so a reader can tell the capture has comments
 *     without walking the rows. Such a packet's comments are its flow's
 *     `unrowed_comments` (below).
 *
 * Per FLOW, beside `flow`:
 *
 *   "unrowed_comments":[{"packet":N,"comments":[{"text":..,"utf8":bool}]}]|null
 *
 *     (field-document revision 85, row_facts 25) The comments of every packet
 *     of the flow whose pcapng block carries one and which carries the first
 *     byte of none of the flow's messages this library holds: a bare
 *     acknowledgement, a segment holding the middle or only the length prefix
 *     of a message, a datagram that decoded to nothing, the packet of an lz4
 *     batch (its messages name no packet). In packet order; `packet` is the
 *     number a row's `first_byte.packet` uses, and each comment is as in
 *     `packet_comments`. With the rows' `packet_comments` every comment on a
 *     packet of the flow is carried exactly once. Which packets carry a first
 *     byte is read off the messages held, not off the rows a cap or a window
 *     writes, so every document of one capture lists the same; a message a
 *     retention ceiling gave up no longer holds its packet. A packet is the
 *     flow's when it decapsulates to the flow's addresses and ports; a piece of
 *     a fragmented IP datagram is no flow's and is in no list (the summary
 *     counts it). `[]` when there is none; `null` when the bytes this call was
 *     given could not be read again (`capture_reread` false). Written last in
 *     the flow's object.
 *
 *   "context":{"phase":..,"negotiated":bool,"lowlatency":bool|null,
 *              "compression":bool|null,"qos":bool|null,"patch":N|null,
 *              "sn_mask":N|null,"batch_size":N|null,"version":N|null}
 *
 *     What the handshake this flow carried negotiated, as of its end. The
 *     three capabilities are `null` until BOTH Inits were seen, rather than
 *     the `true` a half-folded negotiation starts from. `sn_mask` is the ring
 *     every `sn.verdict` on the flow was judged at; `null` there is why they
 *     all say `without_resolution`. It can reach 2^63-1: read it as a 64-bit
 *     integer, not a double.
 *
 *     Since field-document revision 22 the flow also says its protocol
 *     `version`, which used to be readable only from the `Init` row's tree.
 *     It is the version of the InitAck when one was observed and of the
 *     InitSyn until then, and `null` when no Init was -- a different fact from
 *     a version of 0. The two agree on any session that comes up, because the
 *     acceptor refuses an InitSyn whose version is not its own and answers
 *     with its own; the choice decides only what a refused session, or one
 *     joined mid-handshake, reports. `context` is the flow's value at the END
 *     of the document and is not a row, so the promise about issued rows does
 *     not cover it.
 *
 *     `phase` is one of `unseen`, `half_init`, `init_complete`,
 *     `established`, `closed`.
 *
 *     Since field-document revision 74 (row_facts 14) the context says, after
 *     `version`, what the handshake said about SHARED MEMORY, message by
 *     message:
 *
 *       "shm":{"init_syn":bool|null,"init_ack":bool|null,
 *              "open_syn":W|null,"open_ack":W|null,"established":bool|null}
 *
 *     zenoh sets shared memory up inside the four handshake messages, each
 *     carrying a `Shm` extension (id 0x2) or not: the opener names its segment
 *     in the InitSyn, the acceptor answers in the InitAck only when it could
 *     open that segment, the opener answers the acceptor's challenge in the
 *     OpenSyn only when it could open the acceptor's segment, and the acceptor
 *     acknowledges in the OpenAck only when the challenge held. `init_syn` and
 *     `init_ack` say whether that Init carried the extension. `open_syn` and
 *     `open_ack` say how that Open's was encoded, `W` one of `absent` (it
 *     carried none), `unit`, `z64`, `zbuf` or `reserved`. Each is `null` until
 *     the first such message was read, which is the only one recorded.
 *
 *     The Open's encoding is what tells two releases of one protocol version
 *     apart: release 1.9.0 declares the Open's extension an integer, written
 *     `z64`, and the release this library is pinned to a buffer, written
 *     `zbuf`. The Init's extension is a buffer in both and does not tell them
 *     apart. `established` is `true` when both Opens carried the extension in
 *     one encoding, `false` when a message of the exchange carried none or the
 *     two Opens' encodings differ (two releases that cannot set shared memory
 *     up together), and `null` while the messages read leave it open.
 *
 *     Whether one message's payload IS a descriptor into shared memory is said
 *     per message, by the `shm_descriptor` of its `carried` entry's `payload`:
 *     the Put or Err carried the body extension that marks it. A descriptor
 *     sent without that mark reads as payload bytes, and nothing on the wire
 *     tells it from data.
 *
 * @values fields open_syn
 * @values fields open_ack
 *
 *     Since field-document revision 26 -- WHAT `negotiated` MEANS, and what a
 *     flow that did not see its handshake says. `negotiated` is `true` once
 *     BOTH Inits of the handshake were observed, the InitSyn and the InitAck,
 *     one in each direction; it stays `true` through the `Open` exchange and
 *     through a `Close`, and it is `true` at `init_complete`, before any
 *     `Open`. The Init exchange is what fixes the session's parameters: the
 *     three capabilities, the patch level and the size parameters. The `Open`
 *     exchange carries none of them, so the Open adds nothing to a negotiation
 *     and its absence withholds nothing from one.
 *
 *     `negotiated` is `false` for a flow whose handshake was not observed: a
 *     capture that begins at or after the Open (a `Close` alone, Frames and
 *     Fragments then a `Close`), and a capture that saw one Init and then
 *     nothing or a `Close`. `phase` is no evidence of a negotiation: it says
 *     where the session IS, and `closed` is what a `Close` makes it from any
 *     state, so `"phase":"closed"` with `"negotiated":false` is the ordinary
 *     reading of a flow that began at its `Close`.
 *
 *     `lowlatency`, `compression` and `qos` are `null` whenever `negotiated`
 *     is `false`. When it is `true`, each is `true` only if BOTH sides offered
 *     it, and `false` otherwise: `null` is "not known", a different answer
 *     from `false`. `sn_mask` and `batch_size` are the InitAck's answer and
 *     are `null` until one was observed. On a link with no handshake (UDP
 *     multicast, raweth) they are what the senders' `Join`s state, from
 *     field-document revision 48: the protocol defaults for a `Join` with its
 *     S flag clear, and `null` where two senders on one flow state different
 *     values, whose frames are each judged on their own sender's ring.
 *     `patch` and `version` are what the Inits seen announced: with one Init
 *     seen they are that Init's announcement and not yet the session's
 *     agreement, and `negotiated` says whether both were seen. A cell that does not follow from an observed
 *     message is `null`, never a default.
 *
 *     The values that moved at revision 26: a flow that began at its `Close`,
 *     or joined after the handshake and ended in one, or saw one Init and a
 *     `Close`, used to read `"negotiated":true` with the capabilities the
 *     fold starts from (`true`), and now reads `false` and `null`. A flow
 *     whose Init pair was seen reads as it always did. How messages are READ
 *     did not move at that revision: a flow joined mid-session decodes its
 *     Frames, and read its Fragments as `fragment_without_resolution`, exactly
 *     as before. The Fragments moved at revision 32 (see the fragment chain
 *     paragraph above).
 *
 *     Since field-document revision 29 -- WHAT `qos` MEANS. `qos` is `true`
 *     only if BOTH Inits offered QoS. An Init offers it in either of the two
 *     encodings Zenoh writes, the unit extension (id 1, no body) and the z64
 *     extension on the same id (header 0x21, the one an endpoint with priority
 *     or reliability metadata sends), in any combination of the two across the
 *     pair. A z64 extension offers QoS by its BODY and not by its header: a
 *     body of 0 is Zenoh's "no QoS", so an Init carrying one offers nothing,
 *     and neither does a chain Zenoh refuses (both encodings at once, or a body
 *     that is no state). The cell says what the Inits offered, not whether the
 *     exchange then succeeded: a band the acceptor's own configuration rules
 *     out ends the handshake before any `Open`, and `qos` still reads what the
 *     two Inits offered.
 *
 *     The values that moved at revision 29: a session whose Inits carried the
 *     z64 encoding read `"qos":false` beside `"negotiated":true`, and now
 *     reads `true`. A flow whose Inits both carry the unit encoding, one whose
 *     Inits carry neither, and one whose Init pair was not seen read as they
 *     always did.
 *
 * @values fields phase
 *
 *     Since field-document revision 45 -- EACH VALUE BESIDE ITS GROUNDS. The
 *     context also carries
 *
 *       "parameters":{"compression":{"value":"lz4"|"off"|null,"basis":B,
 *                                    "evidence":null|{"halves":[
 *                       {"direction":"a","headed_units":N,"plain_units":N,
 *                        "headed_resyncs":N,"plain_resyncs":N},
 *                       {"direction":"b", ...the same five keys...}]}},
 *                     "lowlatency":{"value":bool|null,"basis":B},
 *                     "qos":{"value":bool|null,"basis":B},
 *                     "patch":{"value":N|null,"basis":B},
 *                     "sn_mask":{"value":N|null,"basis":B[,"at_least":N]
 *                                [,"evidence":{"stated":N,"at_least":N}]},
 *                     "batch_size":{"value":N|null,"basis":B[,"at_least":N]
 *                                [,"evidence":{"stated":N,"at_least":N}]},
 *                     "version":{"value":N|null,"basis":B}}
 *
 *     where `basis` is `stated` (the handshake the capture holds said it),
 *     `inferred` (the capture holds no Init, and the bytes showed it: a
 *     reading so far, which later bytes can overturn), `conflicting` (the
 *     capture holds no Init, and the two directions' bytes showed values that
 *     cannot both hold; `value` is `null`), or `absent` (nothing says it;
 *     `value` is `null`). The flat cells above say what the handshake said
 *     and `null` otherwise, so they cannot tell a compressed session joined
 *     after its handshake, whose batches the halves read `inferred` headed,
 *     from one nothing is known of; `parameters` can.
 *
 *     Only `compression` is read from the bytes today. A batch header means
 *     the session negotiated compression (`lz4`); a batch that reads whole
 *     with no header means it did not (`off`), because a lowlatency link sends
 *     no batches and a batching link of a compressed session heads every batch
 *     after its `Open`. `evidence` is written exactly when the basis is
 *     `inferred` or `conflicting`, the two the bytes decided, and is `null`
 *     under `stated` and `absent`: per direction, `headed_units` and `plain_units` are
 *     the units that read whole in only one of the two readings, and
 *     `headed_resyncs` and `plain_resyncs` the times a stream's framing was
 *     found again on a chain of boundaries all in one reading. The other
 *     entries are `stated` or `absent`; `patch` and `version` are carried by
 *     no message after the Init pair. The integers follow the integer rule
 *     (a bare number up to 2^53 - 1 and a string of the same digits above
 *     it), which `sn_mask` can reach. Each half carries the same shape for
 *     its own `lease_ms` (see `halves` below).
 *
 *     Since field-document revision 47 the bytes bound `sn_mask` and
 *     `batch_size` from BELOW, which is not the value and is never written
 *     as one. Where the basis is `absent`, `at_least` says the value is no
 *     less than N: for `batch_size` the longest framing unit either direction
 *     sent (a unit that read whole and holds no Init or Open: those are sent
 *     before the batch is agreed; a stream unit's length prefix is not
 *     counted), and for `sn_mask` the narrowest ring a session can negotiate
 *     that holds the largest sequence number either direction sent, which is
 *     one of 127, 16383, 268435455 and 2^63 - 1 and is NOT written at 127,
 *     which every session holds. `at_least` takes the integer rule as `value`
 *     does (a string past 2^53 - 1). Where the capture holds a handshake
 *     that stated a value the bytes exceed, the basis is `conflicting`,
 *     `value` is `null` and `evidence` is `{"stated":N,"at_least":N}`: the
 *     handshake's value and the floor the bytes put above it, neither taken.
 *     Under `stated` neither key is written, and `evidence` is absent there
 *     (not `null`) for these two entries. A floor is a lower bound the
 *     capture proves only as far as it holds the sender's units: a unit lost
 *     from the capture lowers it and never raises it.
 *
 * @values fields basis
 *
 * Also per FLOW, beside `context`, and since field-document revision 25 --
 * WHAT EACH DIRECTION'S SENDER HAS DONE:
 *
 *   "halves":[{"direction":"a","lease_ms":N|null,"last_seen_ts_ns":N|null,
 *              "close_seen":bool,"fin_seen":bool|null,"rst_seen":bool|null,
 *              "batch_header":"absent"|"negotiated"|"inferred",
 *              "initial_sn":N|null,
 *              "initial_sn_derivation":"derived"|"not_derived"|null,
 *              "parameters":{"lease_ms":{"value":N|null,"basis":B}}},
 *             {"direction":"b", ...the same ten keys...}]
 *
 *     Two entries, `a` then `b`, with the `direction` the rows carry. The
 *     context says what the handshake settled for the SESSION; whether a
 *     sender has gone quiet, and how it stopped, are facts about each SENDER,
 *     so the unit here is the direction. `lease_ms` is the lease that
 *     direction's sender announced in its own `Open`, in milliseconds, and
 *     `null` until that `Open` was read; it is the figure that judges THIS
 *     direction going quiet. `last_seen_ts_ns` is the capture instant of the
 *     last message record the direction produced, decodable or not (the latest
 *     instant any of its records carried, from revision 31), in the unit
 *     and on the clock a drained record's `ts_ns` uses; `null` when nothing was
 *     read with a clock, a different fact from 0. `close_seen` is whether the
 *     direction carried a `Close`, whichever scope the Close asked for (the
 *     Close row says). `fin_seen` and `rst_seen` are whether a TCP FIN or RST
 *     was observed on the direction, and `null` on a flow that is not TCP,
 *     where the flag does not exist. `batch_header` (revision 44) is whether
 *     the direction's batches open with a BatchHeader: `negotiated` by the Init
 *     pair the capture holds, `inferred` when the capture holds no Init and the
 *     bytes showed a header (a compressed session joined after its handshake:
 *     a unit read whole only behind a header byte, or the stream's framing was
 *     found again on boundaries that open with one; the direction's rows are
 *     read headed until the bytes show otherwise), or `absent`. `parameters`
 *     (revision 45) is `lease_ms` again in the context's `parameters` shape:
 *     `stated` by the direction's own `Open`, or `absent`.
 *
 *     THE RING ORIGIN, at field-document revision 70. `initial_sn` is the
 *     origin the direction's own `Open` announced (the integer rule), `null`
 *     until that `Open` was read. `initial_sn_derivation` says whether it is
 *     zenoh's derivation: SHAKE128 over the sender's zid then the receiver's,
 *     both as their `Init` stated them, masked to the session's ring.
 *     `derived` when it is, `not_derived` when it is not, `null` when either
 *     `Init` or the ring is unknown. It describes the SENDER and is not a
 *     fault: zenoh derives the origin, zenoh-pico draws it at random, and a
 *     constant is legal on the wire, so only a zenoh sender is expected to
 *     read `derived`.
 *
 * @values fields initial_sn_derivation
 *
 * @values fields batch_header
 *
 *     EVERY CELL IS AN OBSERVATION AND NONE IS A VERDICT. Whether a direction
 *     has expired is arithmetic the reader does on `lease_ms`,
 *     `last_seen_ts_ns` and its own clock; nothing here computes it. The two
 *     instants-and-leases follow the integer rule: a bare number up to
 *     2^53 - 1 and a string of the same digits above it, and
 *     `last_seen_ts_ns` is past that on a real clock. Like `context`, `halves`
 *     is the flow's value at the END of the document and is not a row.
 *
 * And at the TOP LEVEL, `"reassembly":{"expired_chains":N,
 * "abandoned_at_end":N,"abandoned_on_eviction":N}` -- the chains that ended
 * with NO row: past their deadline, still open when the capture stopped, or on
 * a flow the cap evicted. A `chain_id` with a `begun` row and no closing one is
 * one of these. The same group the command line's capture report carries.
 *
 * AND WHICH CHAINS, at field-document revision 63. Every flow carries, after
 * `omitted` (after `disagreements` on a datagram flow),
 *
 *   "ended_chains":[{"chain_id":N,"ending":"expired","reason":null,
 *                    "conduit":{"direction":..,"priority":..,"reliable":bool},
 *                    "fragments":N,"bytes":N,"first_sn":N|null,"last_sn":N|null,
 *                    "starts_at_message":bool,"message":"Push"|null,
 *                    "keyexpr":".."|null,"keyexpr_id":N|null,
 *                    "keyexpr_suffix":".."|null}, ...]
 *
 *     every fragment chain of the flow that ended WITHOUT being reassembled and
 *     still has a row held, in the order they ended. `chain_id` is the identity
 *     its rows carry. `ending` is `aborted` (a row ended it; `reason` is that
 *     row's), `superseded` (a fragment restarting a chain on its key ended it;
 *     no row says so), `expired` (its deadline passed) or `abandoned_at_end`
 *     (the capture ended); `reason` is `null` but on `aborted`. `fragments` and
 *     `bytes` are what it had staged and lost; `first_sn` is its first
 *     fragment's, `last_sn` its last staged one's (`null` when none was).
 *     `starts_at_message` says whether its first fragment began a message: it
 *     carried the `First` marker, or the chain before it on the same key closed.
 *     Only then are `message` (the name of the first network message in its
 *     bytes) and the key it names read: a `Push`, `Request` or `Response` names
 *     one right after its header, written as on a `carried` entry (`keyexpr`
 *     resolved by the tables as they stand at the flow's last row, or by a key a
 *     declaration fixed, with its `keyexpr_id` and `keyexpr_suffix`). A chain the
 *     flow cap evicted leaves with its flow and is counted only above. The
 *     integer rule applies to `first_sn`, `last_sn` and `keyexpr_id`.
 *
 * @values fields ending
 *
 * AND A SCOUTING DATAGRAM IS A ROW, at field-document revision 10.
 *
 * A datagram flow's `messages` now also holds its SCOUT and HELLO datagrams.
 * Until this revision they were not rendered at all: a discovery capture
 * reached this document as `"messages":[]` with no disagreement named, while
 * the summary beside it counted `"scouting":N`. If you read an empty listing
 * on a scouting flow from revision 9 or earlier as "nothing was said", that
 * reading was wrong.
 *
 * Such a row carries the keys every walked row carries. Its `carried` holds one
 * entry, `Scout` or `Hello`, read off the MID byte in the SCOUTING space -- and
 * that space reuses the transport space's numbers: `0x01` is `Scout` here and
 * `Init` on a session. So the WORD, never the byte, tells you which space a
 * row was read in, and no word belongs to both. `keyexpr` and `keyexpr_cause`
 * are `null` on it, because a scouting message references no key.
 *
 * ORDER: a flow lists its transport messages first and its scouting messages
 * after them, each row with its own `packet`. Merge on `packet` when you need
 * one timeline.
 *
 * AND A DOCUMENT SAYS WHICH OF ITS TOP-LEVEL KEYS ARE PLANES, which is
 * a third question neither number above can answer. A PLANE is an independent
 * fold over the capture that this build may be unable to feed at all; when it
 * cannot, the key is emitted as
 *
 *     "exchanges":null
 *
 * rather than as an empty table, because `{"rows":[]}` would say the CAPTURE
 * held no queries when the truth is that this BUILD cannot see one. Read the
 * two apart: `null` means "no answer", an empty table means "the answer is
 * none".
 *
 * WARNING: THE TRAP THIS CLOSES, and a consumer had already fallen into it: `null`
 * carries no keys, so nothing inside an absent plane says it is one. Every
 * plane this build CAN feed carries `narrowed_by_selector`, and reading that as
 * "the mark of a plane" works right up to the build that cannot feed it. What
 * was left was the guess "a top-level null is an absent plane" -- true of this
 * library, promised by nothing, and it would stop being true the day a
 * non-plane key went null.
 *
 * SO THE DOCUMENT CARRIES THE LIST. Its envelope reads
 *
 *     {"document":{"name":"census","revision":32,
 *                  "planes":["exchanges","interests","keyexprs","nodes",
 *                            "payloads"]}, ...}
 *
 * A key in that list is a plane: `null` means this build cannot feed it. A key
 * NOT in it is not a plane and is NEVER null. In the document rather than
 * behind a second function on purpose -- what this function hands you is an owned
 * string you may store, forward or compare against one you took earlier, and a
 * plane list fetched separately could be paired with a document from another
 * build with nothing able to notice. Here the list and the revision travel
 * together.
 *
 * A document that declares no plane OMITS the key rather than carrying an empty
 * list, and that silence is safe to read for the same reason: no document may
 * emit a PLANE it has not declared, in either shape you would recognise one by
 * -- a top-level `null`, or a top-level object carrying `narrowed_by_selector`
 * -- so a document with no `planes` key can never hand you an ambiguous one.
 * `every_top_level_null_is_a_declared_plane` holds that over all six.
 *
 * A later revision widened this sentence and the arm behind it in the same change. It read
 * "may emit a top-level `null`", which is the narrower of the two shapes, so
 * the contract promised more than the gate checked.
 *
 * @planes census exchanges
 * @planes census interests
 * @planes census keyexprs
 * @planes census nodes
 * @planes census payloads
 *
 * `the_header_and_the_library_agree_about_every_plane` holds both directions,
 * so a plane added later cannot arrive unmarked and a marker cannot outlive the
 * plane it names.
 *
 * AND WHICH KEYS ARRIVE BESIDE A VALUE, which is the third axis and the
 * one the two above are each blind to.
 *
 * The key set is a UNION over the whole document, so it cannot say "sometimes
 * absent": `value` is in the field document's key set whether the object that
 * would carry it opened or not. The vocabulary sees the WORD and stops there.
 * So the sentence you actually need -- IF `kind` IS `opaque`, DO NOT LOOK FOR
 * `value` -- was expressible in neither, and every consumer of this ABI was
 * reading it off whatever the rendering happened to do. One of them lost
 * `opaque` to exactly that.
 *
 * Every family in `value_families` now carries a `carries` axis:
 *
 *     {"name":"fields","revision":106,"key":"kind","values":[...],
 *      "carries":[{"word":"bits",
 *                  "shapes":[["end","name","selector_path","start","value"]]},
 *                 {"word":"opaque",
 *                  "shapes":[["end","name","selector_path","start"]]}, ...]}
 *
 *     {"name":"census","revision":32,"key":"mode","values":[...],
 *      "carries":null}
 *
 * `null` is a VALUE here and not an absence: it says the word is a PASSENGER --
 * it decides nothing about the object it sits in, which is a record whose shape
 * something else fixes, and where an inapplicable companion arrives as `null`
 * rather than as a missing key. A list says the word is a DISCRIMINANT, and
 * gives every SHAPE that word's object is emitted in.
 *
 * WARNING: A LIST OF SHAPES AND NOT ONE SHAPE, because a word does not always fix the
 * whole object. `fields[].offset_space == "stream_byte"` arrives in two shapes,
 * with `payload_decode` and without, because that plane is present only when
 * you supplied a format map -- so the word decides `message_at` and does not
 * decide `payload_decode`, and both are true at once. A key in EVERY shape of a
 * word is one you may read unconditionally; a key in some of them is one to
 * test for.
 *
 * @carries census asker passenger
 * @carries census cause passenger
 * @carries census declarer passenger
 * @carries census family passenger
 * @carries census kind passenger
 * @carries census link passenger
 * @carries census mode passenger
 * @carries census offset_space passenger
 * @carries census sender_end passenger
 * @carries fields announced_version passenger
 * @carries fields answer passenger
 * @carries fields answered_as passenger
 * @carries fields basis passenger
 * @carries fields batch_header passenger
 * @carries fields body passenger
 * @carries fields carried_state discriminant
 * @carries fields check passenger
 * @carries fields chosen_by passenger
 * @carries fields class passenger
 * @carries fields client passenger
 * @carries fields completed passenger
 * @carries fields control passenger
 * @carries fields counter_reason passenger
 * @carries fields declined_by passenger
 * @carries fields direction passenger
 * @carries fields displaced passenger
 * @carries fields ended_by passenger
 * @carries fields eps_basis passenger
 * @carries fields fault passenger
 * @carries fields family passenger
 * @carries fields ending passenger
 * @carries fields initial_sn_derivation passenger
 * @carries fields keyexpr_carriage passenger
 * @carries fields keyexpr_cause passenger
 * @carries fields keyexpr_mapping passenger
 * @carries fields keyexpr_source passenger
 * @carries fields kind discriminant
 * @carries fields link passenger
 * @carries fields message passenger
 * @carries fields offset_space discriminant
 * @carries fields open_ack passenger
 * @carries fields open_syn passenger
 * @carries fields outcome passenger
 * @carries fields phase passenger
 * @carries fields place passenger
 * @carries fields priority passenger
 * @carries fields q_basis passenger
 * @carries fields qtype passenger
 * @carries fields rcode passenger
 * @carries fields reason passenger
 * @carries fields recognized_by passenger
 * @carries fields request_kind passenger
 * @carries fields role passenger
 * @carries fields retransmit passenger
 * @carries fields selected passenger
 * @carries fields size_verdict passenger
 * @carries fields span_of passenger
 * @carries fields state discriminant
 * @carries fields strength passenger
 * @carries fields target_cause passenger
 * @carries fields under passenger
 * @carries fields unjoined passenger
 * @carries fields unjudged_reason passenger
 * @carries fields unopened_reason discriminant
 * @carries fields unreachable passenger
 * @carries fields verdict passenger
 * @carries fields what passenger
 * @carries fields witness passenger
 * @carries fields wrong passenger
 * @carries fields zenoh passenger
 *
 * `the_header_and_the_library_agree_about_every_carries_axis` holds both
 * directions, so a family reclassified later cannot arrive unmarked and a
 * marker cannot outlive the family it names.
 *
 * WARNING: THE CENSUS'S FIVE ARE PASSENGERS BECAUSE ITS ROW EMITTERS ARE
 * STRAIGHT-LINE, not because nobody looked: every row writes every key and puts
 * `null` where a value does not apply. That is a measured property of this
 * build, held by `the_declared_carries_axis_is_the_one_the_emitters_render`
 * over rendered documents, and a row emitter that started choosing keys by a
 * word fails there rather than reaching you.
 *
 * THE FIRST RENAME TO USE THAT NOTICE, so the paragraph above is now
 * a description of something that happened rather than a promise. At census
 * REVISION 2 the node rows carried two keys for one value:
 *
 *     "offset_space":"stream_byte","first_anchor":43,"first_packet":43
 *
 * `first_packet` was the old name and it was WRONG on a stream link, where
 * the value is a byte offset -- `offset_space` beside it has said so since the
 * revision before. `first_anchor` is the name, and it is the one the
 * throughput rows already used.
 *
 * AND REVISION 3 DROPPED IT, which is the whole dance run once end to
 * end: announced where a consumer could see it, then removed a revision later.
 * A program written against revision 1 or 2 that reads `first_packet` gets
 * nothing from revision 3, which is what the notice was for. Read
 * `first_anchor`.
 *
 * Revision 3 also ADDS `anchor_intervals` to each throughput row -- one extent
 * per coordinate space that contributed, with the record count in each. A row
 * folds every flow and both directions, so `anchors_exact:false` says the
 * pair covers only part of it; the intervals say which parts there are and
 * how much of the row each holds.
 *
 * REVISION 10 GIVES THE NODE ROWS THE SAME PAIR, and this one is worth
 * a paragraph because of what it lets you ask:
 *
 *     "offset_space":"packet","first_anchor":4,"last_anchor":9,
 *     "anchors_exact":true
 *
 * `last_anchor` is the anchor of the LAST message that named this node. The
 * node plane is CUMULATIVE -- a node that goes away is never removed from it --
 * so with a first anchor alone "this node is gone" could not be asked of this
 * document at all, and comparing two censuses could not answer it either: the
 * earlier node set is always a subset of the later one. A node whose
 * `last_anchor` stops moving while the census around it goes on growing is one
 * that stopped appearing. How long a silence means something is YOUR
 * threshold, but it is now measured against a coordinate this library gave
 * you rather than one you had to invent.
 *
 * `anchors_exact` is the same warning it is on a throughput row, reached the
 * same way: a node is named on many flows, an anchor is a coordinate in ONE
 * space, and a node seen both on a UDP flow and inside a TCP stream has two
 * numbers that cannot bound one interval. `false` means the pair covers only
 * the observations in the space `offset_space` names -- so treat the pair as an
 * interval only when this is `true`.
 *
 * WARNING: Revision 10 also CHANGES A VALUE without moving its key. `offset_space` on
 * a node first named by a HELLO used to report whichever space the reader's
 * last message list was in; it now reports `"packet"`, which is what a
 * scouting datagram's anchor has always been. A consumer that stored node
 * anchors from revision 9 or earlier and compared them across a discovery-only
 * node was comparing coordinates it could not have known were mislabelled.
 *
 * REVISION 11: A KEYEXPR ID SPACE IS KEYED BY SESSION, AND AN
 * UNRESOLVED REFERENCE SAYS WHY.
 *
 * A zenoh session may hold more than one link (`transport/unicast/max_links`).
 * Until this revision the observer keyed each id space by the FLOW, so a
 * `DeclKexpr` sent on the link that was dialled first and a record referencing
 * that alias sent on the second landed in different tables and NEITHER
 * resolved. It never cross-resolved -- the error was always in the safe
 * direction -- but on a two-link session every reference published after the
 * second link came up was reported unresolved.
 *
 * The unit is now the session, grouped by the zid pair the handshake named.
 * That pair IS the session rather than an approximation: zenoh keys its
 * established unicast transports by zid, so a second link with a zid it
 * already holds joins that transport instead of making a new one. Two DIFFERENT
 * sessions still get separate spaces, so their colliding ids stay unrelated.
 *
 * WARNING: SO VALUES MOVE UNDER STATIONARY KEYS, and on a multilink capture they move
 * a lot: rows appear in `keyexprs.rows[]` that revision 10 reported as
 * unresolved, and `unresolved_records` falls. If you stored counts from an
 * earlier revision, they are not comparable across this boundary.
 *
 * Each `keyexprs.unresolved[]` row now carries `cause`:
 *
 *     {"space":"a","id":7,"references":41,"cause":"no_session"}
 *
 * `no_declaration` -- the session was named and nothing on it declared the id.
 * The gap is real: look for a lost batch, or a capture that began after the
 * declaration.
 *
 * `no_session` -- the flow this reference travelled on never showed a two-sided
 * handshake, so the observer could not attribute it to a session at all. It
 * still resolves that flow's OWN declarations, exactly as before, but a
 * sibling link of the same session is a space it cannot join. This is what a
 * capture started mid-session looks like, and it is the arm that says "start
 * capturing earlier", not "hunt for a missing declaration".
 *
 * `declaration_let_go` (census revision 32) -- the byte ceiling took what messages
 * no longer held declared, and this id may have been among it, or was declared as the
 * key of one that may have been, and more. It is said only of a handle opened with a
 * ceiling.
 *
 * Folded into one `unresolved` count -- which is all revision 10 could give
 * you -- those two are indistinguishable, and the consumer report that asked
 * for this had derived exactly that: the acceptance is not that multilink
 * resolves, it is that what STILL does not resolve says which of the two it is.
 *
 * A KEY ID USED BEFORE ITS DECLARATION (census revision 27). Each row also says
 * where its first miss went past and whether the id was declared after it:
 *
 *     {"space":"a","id":7,"references":1,"cause":"no_declaration",
 *      "first_reference_packet":4,"declared_at_packet":5}
 *
 * `first_reference_packet` is the capture-global packet of the first reference
 * that missed. `declared_at_packet` is the packet of the first declaration of
 * that id, in that space, that went past AFTER it, and `null` while none did.
 * A number there is a use seen before its declaration: the shape a session
 * over two links shows when a reference on one link overtakes the declaration
 * sent on the other, or a reconnection reuses an id before declaring it again.
 * The reference stays unresolved, because a declaration does not name a
 * reference that came before it, so `cause` reads as it did. The packets name
 * the links: each packet is of one flow.
 *
 * A REQUEST ID IS THE SESSION'S (census revision 27, field document 75). A
 * session over several links mints one sequence of request ids, so the
 * `Response` to a `Request` sent on one link may come back on another. On a
 * session the capture names, every link reaches the same open exchange, and
 * such a reply pairs with its request where it was an orphan before:
 * `orphan_responses` and `unclosed` fall by those, the latency samples gain
 * them, and the field document's `answers` and the reply's and the final's
 * entries name the request. Where a flow's session is not named the exchange
 * stays scoped to the flow, and the exchange plane counts what that leaves
 * unpaired:
 *
 *     "maybe_other_link":{"orphan_responses":N,"unclosed":M}
 *
 * the replies and finals whose request was not found, and the requests never
 * seen closed, on such flows: their other end may be on another link of the
 * session. A part of `gaps.orphan_responses` and of `unclosed`.
 *
 * wz_dissect_transport_message is the one function with no such revision, and
 * deliberately: its document is a FIELD TREE whose keys are the walkers' own
 * names, generated per protocol element, so there is no fixed key set for a
 * revision to be about. wz_dissect_transport_message_in returns the same tree
 * and has none for the same reason.
 *
 * The live function emits no document at all, so it is outside this scheme
 * rather than an omission from it. A field read by OFFSET cannot be read by
 * name and cannot tolerate an unknown one, so ONCE A LAYOUT HAS SHIPPED, a
 * layout change is a new struct and a new function, never a quiet
 * reinterpretation of the old one. That rule stands.
 *
 * ABI revision 12 USED AN EXCEPTION TO IT, ONCE, AND THIS PARAGRAPH IS THE
 * RECORD OF WHY -- because an exception nobody wrote down is read by the next
 * person as a precedent, and this one is not.
 *
 * The struct's name ended in _v1 for one day. ABI revision 12 renamed it to
 * wz_dissect_record and widened it in place rather than adding a _v2 beside
 * it. The conditions that permitted that, all measured on 2026-08-25 rather
 * than assumed:
 *
 *   - this repository has ZERO tags and ZERO releases, and its latest-release
 *     endpoint answers 404, so no layout here has ever been published as a
 *     release artifact;
 *   - the struct under its first name reached origin at 15:46 that same day;
 *   - the only known downstream consumer's own report predates that push and
 *     says its integration begins by moving its pin AFTER a push, so it had
 *     not taken the struct.
 *
 * NONE OF THAT WILL BE TRUE OF THE NEXT LAYOUT CHANGE. If any of those three
 * has stopped holding when you read this, the rule above applies unmodified:
 * add a new struct and a new function.
 *
 * WHAT ACTUALLY CARRIES COMPATIBILITY IS THE NUMBER, not a suffix on a name.
 * wz_dissect_abi_version() is the instrument: a consumer pinned to 11 meets 12
 * and parts company there, which is the whole mechanism. A version suffix on
 * the type was a SECOND marker for the same fact, and two markers for one fact
 * are two things that can disagree -- which is why the suffix is gone rather
 * than incremented.
 *
 * THREE KINDS OF NOT-KNOWING, AND THEY ARE DIFFERENT ANSWERS.
 *
 * The KIND family below has said for a while that WZ_DISSECT_KIND_UNDECODABLE
 * (this reader failed) and WZ_DISSECT_KIND_UNKNOWN (a MID this build does not
 * recognise) are both answers and neither is the absence of one. There is a
 * THIRD, it belongs to every family here, and until this paragraph it was
 * nowhere:
 *
 *   1. THIS READER FAILED -- a value the library reports because it could not
 *      decode. `WZ_DISSECT_KIND_UNDECODABLE`. About wz.
 *   2. THE WIRE CARRIED SOMETHING THIS BUILD DOES NOT KNOW -- a value the
 *      library reports because the traffic was strange.
 *      `WZ_DISSECT_KIND_UNKNOWN`. About the network.
 *   3. YOUR SWITCH FELL THROUGH TO ITS DEFAULT -- the library reported a value
 *      THIS HEADER does not list, because the library is NEWER than the header
 *      you compiled against. About the two of us, and about nothing else.
 *
 * WARNING: THE THIRD MUST NOT BE FOLDED INTO THE SECOND. Reporting "the wire sent
 * something strange" about an ordinary message whose only fault is being newer
 * than your header is a confident wrong answer, and a confident wrong answer
 * is worse here than silence.
 *
 * WHICH OF THESE APPLIES IS PER FAMILY, and each family says so in its own
 * comment block, in a form a gate reads:
 *
 *     @unknown <FAMILY> <policy>
 *
 * with `policy` one of `newer-build`, `ignore-bits`, `caller-supplied` or
 * `not-an-enumeration`; and, where a family ALSO reports not-knowing as a
 * VALUE (only KIND does today),
 *
 *     @unknown-sentinel <FAMILY> <MEMBER>
 *
 * The library's own checks hold every family to a marker
 * and every marker to its consequence -- contiguity, powers of two, a named
 * refusal code -- so a family added later cannot arrive unclassified.
 *
 * @unknown H not-an-enumeration
 */
#ifndef WZ_DISSECT_H
#define WZ_DISSECT_H

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

/* Success. One value, and there is no second one to come: a function either did
 * what it was asked or returns one of the negative codes below.
 *
 * @unknown OK not-an-enumeration */
#define WZ_DISSECT_OK 0

/* THE ERROR CODES, and what a code you do not recognise means.
 *
 * They are contiguous downward from -1 for the same reason the KIND numbers
 * are contiguous upward: a code added later takes the next one, so a consumer
 * that does not know it lands on its own default rather than on a neighbour's
 * case. A code this header does not list means the LIBRARY IS NEWER THAN THIS
 * HEADER -- it does NOT mean the call did something exotic. Treat it exactly
 * as you would treat a failure you do know: non-zero is a failure, and the
 * specific codes are for telling one failure from another.
 *
 * @unknown ERR newer-build */
#define WZ_DISSECT_ERR_INVALID_ARG (-1)
#define WZ_DISSECT_ERR_BAD_CAPTURE (-2)
#define WZ_DISSECT_ERR_DECODE (-3)
/* The selector did not compile. Its own code and not
 * INVALID_ARG, because the two are answered by different people: an invalid
 * argument is the caller's bug, a selector is text an operator typed. */
#define WZ_DISSECT_ERR_SELECTOR (-4)
/* A payload declaration did not install. Its own code for the
 * reason SELECTOR is not INVALID_ARG: a selector and a format declaration
 * are two different texts a person writes, and a UI that could not tell
 * which box to send them back to would be answering neither. Call
 * wz_dissect_declarations_diagnose to learn which line and why. */
#define WZ_DISSECT_ERR_DECLARATION (-5)
/* The message's bytes are GONE from this reader. A retention ceiling
 * let go of them while its record and rows stay, the list was evicted, or the record names a message this
 * handle no longer holds. POSITIONAL: a NEWER message of the same list still
 * answers, so grey this one out and carry on. */
#define WZ_DISSECT_ERR_BYTES_RETIRED (-6)
/* This message's list NEVER hands back bytes, and the difference from
 * the code above is the one a caller acts on: retry versus never. Two lists
 * are in it, each for a stated reason -- one anchors to a PACKET index, so you
 * are already holding the bytes (`anchor` is your own push ordinal and
 * `unit_offset` the place inside it), and one was recovered from an encrypted
 * transport, walked while the plaintext was alive and never retained. */
#define WZ_DISSECT_ERR_NO_BYTE_SOURCE (-7)
/* A container handed to wz_dissect_live_follow came back SHORTER than
 * what the handle has already read from it. Its own code and not BAD_CAPTURE,
 * because the bytes are not the problem: a container only a writer appends to
 * cannot shrink, so this says you handed over a DIFFERENT buffer -- a reopened
 * file, a truncated one, a length taken from the wrong place. Folded into the
 * capture error it would send you to inspect a capture that is fine. */
#define WZ_DISSECT_ERR_CONTAINER_SHRANK (-8)
/* This RECORD did not complete a fragment chain, so
 * wz_dissect_live_reassembled_bytes has no joined buffer for it. Per record,
 * unlike NO_BYTE_SOURCE, which refuses a whole list: another record of the
 * same list may answer. Unlike BYTES_RETIRED, asking again never will. */
#define WZ_DISSECT_ERR_NOT_REASSEMBLED (-9)
/* The container bytes handed to wz_dissect_pcap_frame_bytes hold NO
 * packet with that number. Its own code and not BAD_CAPTURE, because nothing is
 * wrong with the container: it reads as far as it goes, and the number is not
 * among the packets it holds -- one past the last, a prefix cut inside the
 * record that would hold it, or a prefix shorter than the one the number was
 * issued against. A bad capture sends you to the file; this sends you to the
 * length you passed. A LONGER prefix of a growing capture may hold the packet,
 * which is what separates it from BYTES_RETIRED's "gone from this reader". */
#define WZ_DISSECT_ERR_NO_SUCH_PACKET (-10)

/* (ABI 42) A long call was STOPPED by the callback set with
 * wz_dissect_live_set_progress: it returned zero when asked how the call was going.
 * No string is handed back and the handle is whole. Its own code, because nothing
 * is wrong with the arguments or the capture: the caller asked for the call to end,
 * and this is the answer to that. What the stopped call had folded or written is not
 * kept, so the next call of the same function begins that work again. */
#define WZ_DISSECT_ERR_CANCELLED (-11)

/* LIMIT PRESETS, for the functions that take one as an argument.
 *
 * An int and not a struct: a struct across this boundary would freeze wz's
 * DissectionLimits layout into the ABI, so the next axis it bounds would be a
 * break rather than an edit. An int grows by gaining VALUES, and a consumer
 * that does not know a new one simply never passes it.
 *
 * NONE is zero so a zero-initialised argument reads a file the way every function
 * here read one before presets existed. An UNKNOWN value is
 * WZ_DISSECT_ERR_INVALID_ARG and never a quiet fall back to unbounded -- a
 * caller that believes it asked for a ceiling must not be given none.
 *
 * So this family's not-knowing runs the OTHER WAY from every other one
 * here. You PASS these; the library does not report them. A preset this build
 * does not know is refused with WZ_DISSECT_ERR_INVALID_ARG, and a preset YOU
 * do not know is simply one you never pass. There is nothing for a `default`
 * to mean.
 *
 * @unknown LIMITS caller-supplied */
#define WZ_DISSECT_LIMITS_NONE 0
#define WZ_DISSECT_LIMITS_LIVE_TAP 1

/* THE REVISION AS A MACRO, beside the function that
 * reports it. wz_capi_c.h has carried this pair for longer; this header did
 * not, so a consumer of these functions had one shape available and it was the
 * wrong one.
 *
 * HOW TO USE THE PAIR. The macro is what you COMPILED against; the function is
 * what you are RUNNING against. They differ only when a build is linked to a
 * library it was not compiled for -- a prebuilt library handed in from
 * elsewhere, with this header taken from a different checkout -- which is the
 * one failure a header cannot detect on its own:
 *
 *     if (wz_dissect_abi_version() != WZ_DISSECT_ABI_REVISION) { ... }
 *
 * Without the macro a consumer can only keep its OWN copy of the number. That
 * copy answers "is this the revision I adopted" and never "is this the library
 * my header describes", and it goes stale with no signal when the library
 * moves. A consumer reported exactly that: its hand-held constant was the only
 * shape this header allowed, and a stale literal was the failure twice in one
 * day -- once in that consumer's tree, once in this crate's own C test.
 *
 * Adding the macro does NOT move the revision. A define is compiled in, not
 * linked, and the revision moves for a SYMBOL or for the memory rule. It moves
 * WITH the function and never on its own: a check of the library's reads this
 * define, calls the function, and refuses when the two disagree.
 *
 * @unknown ABI not-an-enumeration */
#define WZ_DISSECT_ABI_REVISION 76

/* Symbol/memory-contract revision. Not a JSON-shape revision. This is the
 * revision the LOADED library reports; the block above says why it exists
 * beside a macro that carries the same number. */
int wz_dissect_abi_version(void);

/* Release a string this library returned. Null is a no-op. */
void wz_dissect_string_free(char *s);

/* Dissect ONE transport message. `base` is the coordinate spans are
 * reported in: pass the message's offset within a capture for capture
 * offsets, or 0 for message-relative ones.
 *
 * This function reads a message with NO session. A bare network message of a
 * session that negotiated LowLatency -- every data message after its
 * handshake -- is therefore a MID the transport space does not name, and reads
 * as `Unknown`; hand such a message, with its flow's `context`, to
 * wz_dissect_transport_message_in below. */
int wz_dissect_transport_message(const unsigned char *bytes, size_t len,
                                 size_t base, char **out);

/* ABI 27 -- ONE message, read in the light of the session it came out of.
 *
 * THE GAP. wz_dissect_transport_message has no session, and that is its
 * contract. It is wrong for exactly one kind of message. On a session that
 * negotiated LowLatency there is no Frame around the data, so the first byte of
 * a message after the handshake is a NETWORK header; read as a transport header
 * it is a MID the transport space does not name, and the answer is the
 * `Unknown` group: `header`, `mid`, `z` and the rest of the message as one
 * `body`. That is accurate and it is not usable, because the keyexpr, the put
 * and the payload are then one blob. Init, Open, KeepAlive and Close read
 * without a session, and so do the Frame and Fragment messages of a session
 * that did not negotiate LowLatency. The session's field document reads the
 * same bytes in full, because it knows the context. This function takes the context
 * and gives the same answer.
 *
 * `context_json` is the `context` object of one flow of the field document
 * (wz_dissect_pcap_fields and its siblings), as that document writes it,
 * NUL-terminated UTF-8:
 *
 *     {"phase":"closed","negotiated":true,"lowlatency":true,...}
 *
 * WHAT IT READS FROM THE CONTEXT. Two keys: `negotiated` (a boolean) and
 * `lowlatency` (a boolean or null). Both must be present and of that type.
 * Every other key is ignored whatever its value or type, so a context that has
 * grown a key, or retyped one this function does not use, still opens.
 *
 *   negotiated true, lowlatency true
 *       A message whose first byte is a NETWORK MID (the low five bits are
 *       0x19 to 0x1F: Interest, ResponseFinal, Response, Request, Push, Declare,
 *       Oam) is read as the network message it is, with its whole field tree.
 *       Any other first byte is read as a transport message, which is how Init,
 *       Open, Close and KeepAlive read from the same context as the data. The
 *       MID alone decides: the transport and network MID spaces do not overlap.
 *
 *   lowlatency false or null, or negotiated false
 *       UNKNOWN to this function, and the reading is wz_dissect_transport_message's,
 *       byte for byte. A capability nobody agreed is not assumed, so a `true`
 *       beside `negotiated: false` -- what a half-seen handshake would fold to
 *       -- is not an agreement.
 *
 * WHAT THE OTHER KEYS DO TO A MESSAGE: NOTHING. `compression` wraps a whole
 * BATCH (a batch header byte, then lz4 when its bit 0 is set), and this function is
 * handed one message that is already out of its batch: it opens no batch, and a
 * batch header is not part of a message. `qos`, `patch`, `sn_mask`,
 * `batch_size`, `version` and `phase` judge a message (a priority is
 * meaningful, a size was exceeded, a number has a gap); none of them decides
 * which bytes belong to which field.
 *
 * WHAT THE ANSWER IS. The same node wz_dissect_transport_message returns, and
 * for a message the session document walked it is identical to that row's
 * `fields`: names, kinds, values and spans, the spans in `base`'s coordinate.
 * A message of a lowlatency session after its handshake is one unit holding ONE
 * message, so a network message followed by more bytes is
 * WZ_DISSECT_ERR_DECODE -- the decline the document gives that row -- and not a
 * prefix rendered as a message.
 *
 * WHERE IT PARTS FROM THE DOCUMENT. A first byte in NEITHER MID space, or a
 * transport MID that no lowlatency link carries after its handshake (Frame,
 * Fragment, Join, Oam), is read as a transport message here, as the
 * context-free function reads it. The document knows the message came after its
 * direction's Open and declines such a row; a single message carries no Open to
 * be after.
 *
 * ERRORS. A null `context_json`, `bytes` or `out` is WZ_DISSECT_ERR_INVALID_ARG,
 * and so is a context that is not UTF-8, not JSON, not an object, or whose
 * `negotiated` or `lowlatency` is absent or of another type. A context is
 * produced by code -- the field document writes it -- so a malformed one is the
 * caller's bug and not text an operator typed, which is what separates it from
 * WZ_DISSECT_ERR_SELECTOR. Bytes that do not decode are WZ_DISSECT_ERR_DECODE.
 * Neither hands back a string.
 *
 * Like wz_dissect_transport_message it has no document revision: the answer is
 * a FIELD TREE, not a fixed key set. The memory rule is the usual one: release
 * the string with wz_dissect_string_free. */
int wz_dissect_transport_message_in(const char *context_json,
                                    const unsigned char *bytes, size_t len,
                                    size_t base, char **out);

/* Dissect a classic pcap file held in memory, returning a per-flow SUMMARY.
 * Deliberately a summary: a capture holds an unbounded number of messages
 * and one string carrying all of them is a shape that works for a test and
 * fails for a session. Walk the flows, then expand the messages you want
 * with wz_dissect_transport_message.
 *
 * (summary revision 6) CHECKSUMS, in `health.streams`. Each packet's checksums
 * are counted on three axes: `ip_checksum_*` (the IPv4 header),
 * `transport_checksum_*` (the TCP or UDP checksum) and `tunnel_checksum_*` (a
 * GRE carrier's). Every axis has `valid`, `invalid` and `absent`; the transport
 * axis has a FOURTH key, `transport_checksum_partial`. `absent` means there was
 * nothing to judge: IPv6 has no header checksum, and a UDP datagram over IPv4
 * whose field is zero declined to compute one (RFC 768). The counts are
 * reported and never acted on: a packet that fails still yields its messages.
 *
 * PARTIAL IS A TRANSPORT SEGMENT WHOSE FULL VERIFICATION FAILED AND WHOSE
 * CHECKSUM FIELD EQUALS ITS OWN PSEUDO-HEADER SUM, FOLDED TO 16 BITS AND NOT
 * COMPLEMENTED -- the sum of the source and destination addresses, the
 * protocol and the segment length (RFC 793 for IPv4, RFC 8200 section 8.1 for
 * IPv6). That is the value a sending host leaves in the field when its network
 * card is to finish the checksum, so a capture taken on the sending host
 * (loopback, or any interface whose card does the checksums) holds it in nearly
 * every segment that host sent. The rule is the same for IPv4 and IPv6, for TCP
 * and UDP, and for a segment inside a tunnel.
 *
 * `partial` MEANS NOT VERIFIABLE AT CAPTURE TIME, AND NOTHING ELSE. It is not
 * "good": a segment damaged after the stack wrote the field carries the same
 * value as one that left intact, and no reader of the capture can tell them
 * apart, so it is never counted `valid`. It is not "bad" either, so it is never
 * counted `invalid`, and it is not `absent`. `transport_checksum_invalid`
 * therefore counts only a failing segment whose field is some OTHER value --
 * the evidence of a damaged or forged segment -- and a capture that held real
 * corruption still counts it there. A segment whose genuine checksum happens to
 * equal that sum verifies and is `valid`: the full verification is tried first.
 * A field that is zero, a complemented sum, or a sum over a length other than
 * the one the capture holds is not recognised and reads `invalid`; in
 * particular a segment cut short by a snap length reads `invalid`, as before.
 * Only the Linux loopback shape over IPv4 and TCP has been seen in a real
 * capture; the other families follow the same rule and are tested on built
 * packets.
 *
 * `health.uncorroborated_layers` names the layers on which nothing verified. A
 * LAYER IS UNCORROBORATED WHEN NO CHECKSUM ON IT VERIFIED (`valid` is 0) AND AT
 * LEAST ONE WAS JUDGED, either failed (`invalid`) or `partial`; `absent` counts
 * on neither side. So a capture of a host's own transmit path, in which every
 * segment is `partial`, names `transport`: nothing on it corroborates a
 * payload, which is as true of it as of a capture whose every segment failed.
 * `partial` segments add nothing to `valid` and take nothing from `invalid`, so
 * a layer is judged by its verified and its failing segments as it was before
 * the state existed. The live handle's health document (wz_dissect_live_health)
 * and the command-line report read this one rule and cannot disagree.
 *
 * The revision moved because `transport_checksum_partial` arrived and because
 * `transport_checksum_invalid` stopped counting what is now `partial`. A
 * consumer that read `invalid` as "this reader could not verify it" adds the
 * two. A capture that held no such segment reads exactly as before, with a zero
 * under the new key.
 *
 * (summary revision 8, health revision 5) AN UNREAD INTERFACE, in
 * `health.skips`. A packet on a link type this build does not decapsulate is
 * skipped and the file is still read: the other interfaces' packets are
 * dissected, and every packet keeps the number the file gives it, so a skip
 * moves no later coordinate. `unsupported_link_type` counts those packets and
 * `link_types` lists their link types. `link_type_interfaces` says where they
 * were: one object per interface whose link type is not read, as
 *
 *     {"interface":1,"link_type":147,"packets":3}
 *
 * in the container's own interface numbering (per section in a pcapng; a
 * classic pcap is interface 0), ordered by interface. The `packets` summed are
 * `unsupported_link_type`, and summed over one link type they are that link
 * type's share. Two pcapng sections that both declare the same interface number
 * with the same link type are one entry. The live handle's health document
 * carries the same group from the same emitter.
 *
 * (ABI 57) A pcapng's Decryption Secrets Blocks are READ: the TLS flows the
 * keys they carry reach are decrypted before the summary is written, so their
 * `frames` count the zenoh messages inside. See wz_dissect_pcap_session_table
 * for the pass and what it does not reach.
 *
 * (summary revision 9) THE CAPTURE'S COMMENTS, after `health`:
 *
 *     "comments":{"commented_packets":2,"packet_comments":3,"not_utf8":0,
 *                 "sections":[{"section":0,"text":"lab bench","utf8":true}]}
 *
 * `commented_packets` counts the pcapng packet blocks (Enhanced and the
 * obsolete Packet Block) carrying at least one `opt_comment`, and
 * `packet_comments` the comments over them, repeats included: whether the file
 * holds comments is answered here without walking a row. Each packet's own
 * comments are its rows' `packet_comments` in the field document.
 * `not_utf8` counts the packet comments whose bytes were not UTF-8.
 * `sections` carries every Section Header Block comment in file order, with
 * the section it heads counted from 0 as `capture_interfaces` counts it; such
 * a comment describes the whole capture, and no row or interface holds it. An
 * interface's comments are its `capture_interfaces` entry's. Read from the
 * container's blocks by their length rules, so a block cut short at the end of
 * the bytes and everything after a block that breaks them is not counted. All
 * zeros and `[]` for a classic pcap, which has no options.
 *
 * SUBSUMED BY wz_dissect_pcap_summary_keyed -- that function takes the limits
 * preset and a key log as ARGUMENTS, and with WZ_DISSECT_LIMITS_NONE and no key
 * log it writes this document byte for byte. Kept and still linkable. */
int wz_dissect_pcap_summary(const unsigned char *bytes, size_t len, char **out);

/* ABI revision 2 -- the same summary, read under BOUNDED memory.
 *
 * wz_dissect_pcap_summary states no caps, so nothing in its
 * health.dropped_by_limits group can ever be non-zero however large the
 * capture is. This one reads under wz's live-tap preset, which is the
 * configuration whose caps bite, so a caller whose memory is finite has a
 * function -- and what the bound cost is reported through that same group rather
 * than discarded quietly.
 *
 * A NAMED PRESET and not a limits struct: this ABI hands back a
 * self-describing document instead of a struct tree precisely so that the
 * next axis wz bounds is a preset edit rather than an ABI break.
 *
 * And the group carries a `caps` object naming the CEILING each
 * loss was measured against: frames_per_flow, stream_bytes_per_direction,
 * skipped_packets, max_flows_per_table, max_scout_askers. `null` on an axis
 * with no ceiling, never a number and never omitted, so an unbounded run and
 * a bounded one no longer render identically. Before this a `0` said nothing
 * about whether a cap existed to bite, which is the whole distinction this
 * bounded function was added to make. Reading a loss beside its ceiling is also
 * how you tell which cap is NEAREST without waiting for one to bite.
 *
 * (ABI 64) -- and `caps` names `chain_bytes`, after
 * `stream_bytes_per_direction`: the bytes one fragment chain may join into a
 * message. Never `null`, because a chain always has a ceiling: 65,536 unless
 * a live handle was opened with another (wz_dissect_live_open_with). A message
 * whose fragments come to more is not reassembled, and its chain is counted
 * under the census's `fragment_chains.aborted_capacity_overflow`. Census 28,
 * fields 83, summary 10, session_table 16, selection 8, retention 5, health 6,
 * selection_since 6 and row_facts 23 carry it.
 *
 * (ABI 67) -- and `caps` names `stream_bytes_total`, between
 * `stream_bytes_per_direction` and `chain_bytes`: the reassembled bytes
 * every TCP flow keeps together, or `null` for none. The bytes it takes are
 * counted in `dropped_by_limits.stream_bytes` with the per-direction
 * ceiling's, so read that against both. Census 30, fields 86, summary 11,
 * session_table 17, selection 9, retention 6, health 7, selection_since 7 and
 * row_facts 26 carry it.
 *
 * AND WHAT IT TOOK FROM MESSAGES YOU STILL HAVE: `bodies`, how many messages
 * whose rows stay had their bodies let go of to stay inside
 * `caps.stream_bytes_total`, and `body_bytes`, the bytes that went with them.
 * These two are what you lost. `stream_bytes` is not: it counts what the
 * reassembled streams stopped holding, and a message whose stream has gone is
 * still read from the bytes the handle keeps for it. A message joined out of
 * fragments is counted at its fragments and not a second time. Census 31,
 * fields 104, summary 13, session_table 19, selection 10, retention 9,
 * health 9, selection_since 8, transfers 6 and row_facts 45 carry them.
 *
 * And the group counts `scouting`: the SCOUT and HELLO datagrams a
 * `frames_per_flow` ceiling evicted from a flow's scouting list. It shares
 * that ceiling with `frames` and is counted apart from it, so a discovery
 * flow the bound trimmed no longer reads as a flow that lost nothing. It
 * arrived at census revision 12, field-document revision 11 and summary
 * revision 4 -- every document that embeds this group.
 *
 * And `caps` names `frames_total`, the ceiling over every flow: the number
 * of decoded messages kept in all, or `null` for none. It is written always,
 * beside `frames_per_flow`, so a bounded run and an unbounded one differ by
 * a value and never by a missing key. `dropped_by_limits.frames` counts what
 * EITHER the per-flow or the total ceiling took, so read it against both. It
 * arrived at census revision 21, field-document revision 39, summary
 * revision 7, health revision 4, retention revision 4, selection revision 5,
 * selection_since revision 3 and session_table revision 2 -- every document
 * that embeds this group.
 *
 * SUBSUMED BY wz_dissect_pcap_summary_keyed -- the preset this function
 * hard-codes is an argument there; with WZ_DISSECT_LIMITS_LIVE_TAP and no key
 * log it writes this document byte for byte. Kept and still linkable. */
int wz_dissect_pcap_summary_bounded(const unsigned char *bytes, size_t len,
                                    char **out);

/* (ABI 57) -- THE SUMMARY, WITH A KEY LOG BESIDE THE CAPTURE.
 *
 * The document wz_dissect_pcap_summary writes, read under the preset `limits`
 * names (WZ_DISSECT_LIMITS_NONE or WZ_DISSECT_LIMITS_LIVE_TAP; another value
 * is WZ_DISSECT_ERR_INVALID_ARG), after the decryption pass has opened every
 * TLS and QUIC flow the keys reach. `keylog` is the BYTES of an NSS key log,
 * the text an SSLKEYLOGFILE holds, `keylog_len` long: read the file the user
 * picked and hand its contents over. NULL with a `keylog_len` of 0 is no key
 * log; NULL with any other length is WZ_DISSECT_ERR_INVALID_ARG. Keys the
 * capture carries in its Decryption Secrets Blocks are used too, and the two
 * are merged.
 *
 * What a key moves here is counts: a decrypted flow's `frames` are the zenoh
 * messages read out of its plaintext, and `health` covers them. The shape does
 * not move. The pass, what it reaches and what it does not, is described once,
 * at wz_dissect_pcap_session_table.
 *
 * THE KEYS GO NOWHERE: they are parsed in this call and dropped with it, and
 * no document, refusal or error code carries a byte of them. The string is
 * released by wz_dissect_string_free.
 *
 * @bound limits work-ceiling -- it bounds the WALK, and what the walk dropped
 * is reported in dropped_by_limits. */
int wz_dissect_pcap_summary_keyed(const unsigned char *bytes, size_t len,
                                  int limits, const unsigned char *keylog,
                                  size_t keylog_len, char **out);

/* ABI revision 3 -- the ANALYSIS planes, which this ABI could not
 * reach at all: the keyexpr plane (which keys carry the traffic, with
 * subtree rollups and the declarations still unresolved), the node plane
 * (the capture keyed by zid, and the links where both ends named
 * themselves), the query plane (requests matched to their replies, with the
 * first-reply delay and the ones never answered), and the payload plane
 * (what the samples carry, judged against their own declaration). A later revision
 * added the INTEREST plane (who declared what, and what their declarations
 * cover) and did not reach this paragraph, which is why a later revision struck the
 * cardinal that stood here: ask the document, whose envelope carries the
 * plane list under `planes`.
 *
 * They were never missing from the library -- every one was compiled in and
 * had no symbol. What was
 * missing is the function, and a capability a consumer cannot call is one it
 * does not have.
 *
 * The summary above answers the TRANSPORT question and does not carry any
 * of this; ask for the one you want. Four walks of every frame is what this
 * costs, which is why it is a call and not part of the summary.
 *
 * `exchanges` and `payloads` are `null` -- not an empty table -- in a build
 * whose decoder cannot see the records they correlate. A plane that cannot
 * be fed is absent rather than empty, and `{"rows":[]}` would tell you this
 * capture had no queries in it.
 *
 * SUBSUMED BY wz_dissect_pcap_census_where_limited -- that function takes the
 * selector and the limit preset as ARGUMENTS, so it answers this question and
 * two more. This symbol is kept, not withdrawn: a published symbol is one a
 * consumer already links. New code should reach for the current shape.
 * (Checked against the library's own list of its functions and their
 * successors, so this line cannot go stale unnoticed.) */
int wz_dissect_pcap_census(const unsigned char *bytes, size_t len, char **out);

/* ABI revision 7 -- the same planes, read under BOUNDED memory.
 *
 * The pairing wz_dissect_pcap_summary_bounded made for the transport
 * document, made here for the analysis one, and this is the half a live tap
 * needs: the census above reads with every cap set to none, which is right
 * for a file that ends and wrong for a link that does not. A framework
 * watching a running system could bound the document it did not need and
 * not the one it did.
 *
 * The same live-tap preset, for the same reason: a preset is an edit and a
 * limits struct across this boundary would be a break.
 *
 * The census document carries dropped_by_limits as of this revision -- the
 * same group the summary reports, from the same emitter -- so a plane made
 * short by an evicted flow says so instead of reading as a quiet network.
 * That key is present through BOTH census functions; behind this one it can be
 * non-zero.
 *
 * wz_dissect_pcap_census_where stays unbounded. Bounding a narrowed census
 * is a separate decision and is not improvised here.
 *
 * SUBSUMED BY wz_dissect_pcap_census_where_limited -- the preset this function
 * hard-codes is an argument there, which is what stopped a `_bounded` twin
 * being added per document. Kept and still linkable. */
int wz_dissect_pcap_census_bounded(const unsigned char *bytes, size_t len,
                                   char **out);

/* THE SELECTOR LANGUAGE -- its fields, and how a `zid` value is read.
 *
 * Every function that takes a selector takes this language, and
 * wz_dissect_selector_diagnose says where a text goes wrong. A term is
 * `field op value`; terms join with and / or / not and parentheses. These are
 * the FIXED fields, written once, in the order wz_dissect_selector_fields lists
 * them. That list is built from the table the parser reads, so it cannot name
 * a field the parser refuses or omit one it accepts, and a test holds this
 * table to the same one:
 *
 *   key          a keyexpr pattern                           == !=
 *   dir          a or b, either case                         == !=
 *   kind         put del query reply err                     == !=
 *   bytes        an integer                                  == != < <= > >=
 *   time         ms, a date or a clock time (see below)      == != < <= > >=
 *   elapsed      ms or 1.5s (see below), since the start     == != < <= > >=
 *   offset       an integer, bytes into the framing unit     == != < <= > >=
 *   delay        ms or 1.5s, from the source's stamp         == != < <= > >=
 *   zid          the sender's zid, or a prefix of it         == !=
 *   replies      an integer                                  == != < <= > >=
 *   errs         an integer                                  == != < <= > >=
 *   first_reply  ms or 1.5s                                  == != < <= > >=
 *   completion   ms or 1.5s                                  == != < <= > >=
 *   closed       yes or no (y or n)                          == !=
 *   value        the payload's bytes: "text" or 0x and bytes contains == !=
 *   node         the sender's name, bound before the functions   == !=
 *   msg          a message name the row rode in              == !=
 *   src          the sending end's address                   == !=
 *   dst          the receiving end's address                 == !=
 *   addr         either end's address                        == !=
 *   sport        an integer, the sending end's port          == != < <= > >=
 *   dport        an integer, the receiving end's port        == != < <= > >=
 *   port         an integer, either end's port               == != < <= > >=
 *   link         tcp udp raweth serial vsock                 == !=
 *   flow         an integer, the flow's list_id              == != < <= > >=
 *   packet       an integer, the row's packet                == != < <= > >=
 *   zenoh        the flow's word: yes no undecided           == !=
 *   e2e          ok error unjudged none                      == !=
 *   e2e.crc      ok error                                    == !=
 *   e2e.counter  none repeat out_of_range unjudged           == !=
 *   e2e.timeout  ok error unjudged                           == !=
 *   row          an integer, the row's place, from 0         == != < <= > >=
 *   zids         either end's zid, or a prefix of it         == !=
 *   session      the two ends' zids, a/b, either order       == !=
 *   iface        an interface name, any of the row's         == !=
 *   iface.all    an interface name, every one of the row's   == !=
 *
 * THE END-TO-END JUDGE'S VERDICT. A Push carrying a put under a key a profile
 * rule covers is a FRAME, and so (since field-document revision 66, selection
 * revision 7, selection_since revision 5 and census revision 23) is a Reply
 * carrying a put, read by the rule its own key falls to: its CRC is judged and
 * its counter and timeout read `unjudged`, as its block's `unjudged_reason`
 * `reply` says. The four `e2e` fields read what the judge that
 * writes the field document's `e2e` block made of it: `e2e.crc` is its
 * `crc_error`, `e2e.counter` its `counter_reason`, `e2e.timeout` its
 * `timeout_error`, and `e2e` all three (`error` when any part was an error or
 * the payload is shorter than the profile's header). `unjudged` is a part the
 * judge could not judge, and is not a failure: the counter of a slot's first
 * frame and of a frame whose CRC did not match, every part but the CRC for a
 * sender the capture never named, the timeout of a frame whose packet carried
 * no time, and `e2e` itself for a payload that is not one run of bytes. Select
 * failures with `e2e == error` or `e2e.crc == error`. A record that carries no
 * frame (no profile rule covers its key, a del, a query, a request's put, an
 * error) is
 * `e2e == none`, decided, and carries no part: `e2e.crc == ok` is `no` over it
 * and `e2e.crc != ok` is `yes`. A frame's verdict depends on the frames of its
 * slot before it, so the payload plane judges every sample it walks, in capture
 * order, under the declarations the function was handed. Over a function that takes
 * none (wz_dissect_live_selection, wz_dissect_live_selection_since, the census
 * functions) every `e2e` term over a published sample or a reply carrying a put is
 * UNDECIDED, and so it is over a sample whose key did not resolve; a function that
 * takes declarations (the field documents, and since ABI 58
 * wz_dissect_live_selection_declaring and
 * wz_dissect_live_selection_since_declaring) decides them.
 *
 * `zenoh` reads the word WHETHER A FLOW IS ZENOH (wz_dissect_pcap_session_table
 * describes it) gives the flow a row is in, as the flow's evidence stands when
 * the selector is judged: `zenoh == yes` is `yes` on every row of a flow whose
 * sequential test crossed its threshold for zenoh, and `no` on every row of any
 * other. It is the flow's word and not the message's: a KeepAlive row of a flow
 * that is zenoh is `yes`. A row whose flow has no word (a plane handed no node
 * census of its lists) is UNDECIDED, `!=` and `not` with it, and never `no`.
 * Because the word moves as evidence arrives, a row a cursor has passed can read
 * another word later, and wz_dissect_live_selection_since names it in
 * `revised`. The word is evidence of the flow, not a count of how
 * its units read: that is `unit_readings`, on the field document's flow and the
 * session table's rows, and no selector field reads it.
 *
 * (ABI 44, the document revisions named below) THE ROW'S OWN FACTS. `msg` is
 * every message the row rode in, so a Push in a Frame answers `yes` to
 * `msg == Frame` and to `msg == Push`: the words are the field document's own
 * message names (Init Open Close KeepAlive Frame Fragment Join Oam Push Request
 * Response ResponseFinal Interest Declare Scout Hello Unknown). An address is
 * an IPv4 or IPv6 address with an optional /prefix (10.0.0.0/8), a MAC as six
 * hex pairs, or a vsock context id in decimal; it names an end only on a link
 * of its family, and a serial line has no address and no port, so an address
 * or a port term is `no` there. `src` and `sport` are the end that SENT the
 * row. `addr`, `port` and `msg` name more than one thing on one row, and `!=`
 * on them is the negation of `==`: `addr != 10.0.0.1` is `no` on every row
 * with 10.0.0.1 at either end. `flow` is the number the document gives the
 * row's flow, printed as `list_id` on the flow object (a live handle's own
 * numbering; a file's flows are numbered by position, stream flows first).
 * `packet` is the packet the document numbers the row by: a datagram row's
 * `packet`, a stream row's `first_byte.packet`, from 0.
 *
 * (selector_fields revision 7) `row` is the ROW'S OWN NUMBER, where `packet` is its packet's and
 * the rows of one packet share it: the row's place, from 0, in the order the
 * selection document writes its rows, which is the field document's rows flow
 * after flow (THE ORDER OF ROWS, at the field document, gives it). Every row a
 * list ever produced holds its place, so a ceiling that takes the front of a
 * list moves no row's number, and a max_messages_shown_per_flow moves none
 * either; where no ceiling has taken a row, a row's number is its index in the
 * selection document's `rows`. A row's number moves when a flow written before
 * it gains a row; a live handle's `seq` is the number that never moves. Every
 * function that takes a selector reads a `row` term against the capture as it is
 * when the function is called, once and before any row is judged: the field
 * documents, wz_dissect_live_selection and its siblings,
 * wz_dissect_live_selected_packets, and (census revision 29, values-document
 * revision 4) the census functions and the values functions, which write no rows of
 * their own and judge each record by the place of the row that carried it. A
 * function that keeps a memory between calls (wz_dissect_live_selection_since,
 * wz_dissect_live_census, the values functions) begins it again when the rows a
 * `row` term picks have changed, which a selector like `row > 5` does at
 * every call that brought a row, so such a selector costs a whole walk a call.
 * A row of a list no document writes (a recovered QUIC stream, a serial line)
 * has no place and is UNDECIDED.
 *
 * (ABI 60, selector_fields revision 8) TIME AS A PERSON WRITES IT. `time` takes
 * milliseconds since the Unix epoch, and also:
 *
 *     - an ISO 8601 date and clock time, `2026-11-23T12:04:00`, with `T` (or
 *       `t`, or a space inside quotes) between them, the seconds and up to nine
 *       digits of a fraction optional, and an offset optional: `Z`, `+09:00`,
 *       `+0900` or `+09`. A date alone is its midnight.
 *     - a clock time alone, `12:04`, `12:04:00`, `12:04:00.250` or
 *       `12:04:00.000250` (the hour in one digit or two), with an offset optional. Its day is THE CAPTURE'S: the
 *       day a clock at the offset reads the capture's first instant in, so
 *       `time > 12:04` over a capture that began at 12:04:30 is every row after
 *       12:04 of that day. One day and not the nearest: a time past a midnight
 *       the capture crossed is written with its date. It is UNDECIDED wherever
 *       `elapsed` is.
 *     - A LITERAL WITH NO OFFSET IS READ IN UTC, by every function. The zone a list
 *       shows times in is the reader's and not the capture's: to have such
 *       literals read in yours, pass the selector through
 *       wz_dissect_selector_bind_in_zone, which writes your offset onto each,
 *       or, for a zone that goes forward and back, wz_dissect_selector_bind_in_tz.
 *     - (ABI 65, selector_diagnose revision 13) A ZONE RULE in brackets after
 *       the time, inside quotes: `time > "12:04[CET-1CEST,M3.5.0,M10.5.0/3]"`.
 *       The rule is a POSIX TZ string (wz_dissect_selector_bind_in_tz gives
 *       its grammar). A date is read at the offset the rule puts in force at
 *       that local time, and one the clock skips where it goes forward or
 *       shows twice where it goes back is refused at the value, as is a rule
 *       that does not read and a time that also carries an offset. A clock
 *       time is read on the capture's day at the offset in force on that day,
 *       and is UNDECIDED on a day that skips or repeats it.
 *
 * (selector_diagnose revision 15, selector_fields revision 11) THE CAPTURE'S
 * OWN RESOLUTION. A literal names the UNIT of its last digit, not a point: a
 * time written to the millisecond or coarser (and an integer, and a date
 * alone) names a millisecond, `.000250` a microsecond, `.000000250` a
 * nanosecond. A row's packet was stamped with a tick of its interface's clock
 * (pcapng `if_tsresol`; a classic pcap's magic, microseconds or nanoseconds;
 * nanoseconds for wz_dissect_live_push), and happened somewhere in that tick.
 * The comparison is exact, in integers: `time == L` is `yes` when the whole
 * tick lies in L's unit and `no` when none of it does; `time < L` asks whether
 * the tick ends by L's start, `time <= L` by L's end, `time > L` whether it
 * starts at or after L's end, `time >= L` at or after L's start; `!=` is the
 * negation of `==`. So two packets of a microsecond clock inside one
 * millisecond are told apart by a literal to the microsecond, and both are
 * `time == 12:04:00`, the millisecond that literal names. Against a clock COARSER than the literal a row is
 * UNDECIDED where its tick straddles a bound the comparison reads, and decided
 * elsewhere: on a millisecond clock `time < 12:04:00.000250` is undecided for
 * the packet stamped 12:04:00.000. A row whose packet the library keeps no
 * clock for (the serial line) is compared at the nanosecond it was timed at.
 * A tenth digit of a fraction names an instant finer than the nanosecond the
 * library keeps, and is refused, as are a date before 1970 and a day the month
 * does not have; a value that opens with a digit and is no integer, no date and no
 * clock time is refused at the value as one `time` does not admit. `elapsed`,
 * `delay`, `first_reply` and `completion` take a number and a unit besides an
 * integer of milliseconds: `250ms`, `1.5s`, `2min`, `1h`, `2000us`,
 * `3000000ns`. The value must come to a whole number of milliseconds: `0.5ms`
 * and `1.0005s` are refused, never rounded.
 *
 * BOTH ENDS. `zid` is the sender's zid. `zids` is EITHER end's: `zids == X` is
 * every message node X sent and every message sent to it. `session == X/Y` is
 * every message between X and Y, either way and on every link of theirs: two
 * zids joined by a slash, in either order, naming two nodes. Each is read as a
 * `zid` value is, a prefix included, and an ambiguous one is reported under
 * `ambiguous_zid_prefixes` with the span of its own digits. The receiver's zid
 * is known where the sender's is, from a handshake the capture saw. With an end
 * unknown the answer is UNDECIDED unless the other end settles it (`zids == X`
 * is `yes` when the known end is X, `session == X/Y` is `no` when the known
 * end is neither), and `!=` and `not` are undecided with it, as for `zid`.
 *
 * (selector_diagnose revision 14, selector_fields revision 10) THE CAPTURE
 * INTERFACES. `iface == eth0` is `yes` on a row when the interface the
 * row's packet was read off (the one its `first_byte` names by `section` and
 * `interface_id`) is named eth0, by the name the capture's interface
 * descriptions give it (the field document's `capture_interfaces`). Since
 * selector_diagnose revision 15 it is the PACKET'S interface and not the
 * flow's: a flow captured on two interfaces answers row by row. `iface.all`
 * reads the same one interface, so `iface.all == eth0` is `iface == eth0`.
 * `!=` is the negation of `==`. `iface in {eth0, eth1}` is any of the
 * names, and `iface.all` takes no list. A name is compared byte for byte;
 * quote one that is not a word. Ids restart in each pcapng section, so an id
 * is read with its section. An interface the capture cannot name leaves a row
 * UNDECIDED, and `!=` and `not` with it: a description that states no name,
 * one described twice with two names, a classic pcap or a file with no
 * descriptions, and a serial line. The names are read against the capture as
 * it is when the function is called; a packet's interface is described before
 * the packet, so a function that keeps a memory between calls goes on.
 *
 * `value` compares the application payload of a Put, a Reply or an Err as the
 * publisher put it: after the transport has decompressed and reassembled the
 * message, and before any encoding is applied. `value == "42"` is the two bytes
 * 0x34 0x32 whatever the record's encoding calls them. `contains` is a byte
 * substring test; `==` and `!=` compare the whole payload.
 *
 *     - A text literal is quoted, with either quote. Inside it, \" \' and \\
 *       stand for the character and \xNN (two hex digits) for one byte, so a
 *       payload that is not text can be written. Any other backslash is refused
 *       AT the backslash. The escapes are the lexer's, so every field reads
 *       them; a quoted value that is not UTF-8 is a value a text field does not
 *       admit.
 *     - Bytes are 0x and an even, non-zero number of hex digits, either case.
 *       An unquoted word that is neither is refused at the value rather than
 *       read as text.
 *     - UNDECIDED, and never false, where the capture cannot say what the
 *       payload was: a Del carries none, a Query carries a value only in an
 *       extension this reader may not be able to open, and a payload that rides
 *       shared memory is a descriptor on this wire and not the data. `!=` and
 *       `not` over such a record are undecided too. A payload this term sees is
 *       always a whole one: a message cut before its payload ended is not a
 *       record the planes produce.
 *
 * `node` names a node the way the application's own list does
 * (node == "front camera"). A record carries no node name, only the zid its
 * sender announced, so the name is resolved to a `zid` term by
 * wz_dissect_selector_bind BEFORE any function is asked, and a selector that still
 * holds a `node` term is refused by every other function as a selector that does not
 * compile (the diagnosis puts `at` on the term and says the name is unbound).
 *
 * (ABI 44) ANY OTHER WORD IS A PATH into the record's DISSECTION, the tree the
 * field document shows: `qos.priority == Data`, `put.encoding.id == 5`,
 * `source_info.zid == a1b2c3d4...`, `Push.put.payload contains "x"`. The names
 * are the dissection's own, joined by dots, and three of the tree's levels are
 * read the way a person asks rather than the way the wire is laid out: an
 * extension is named by what it is (`qos`, `source_info`, `attachment`, not
 * `ext`), the extension chain is not a level, and a NAMED extension's own
 * header fields stand under `ext` (`qos.ext.encoding` is the extension's
 * two-bit body encoding). A path may be written from its message
 * (`Push.qos.priority`) or as any tail of one (`qos.priority`), and a tail names
 * every field it ends. wz_dissect_selector_fields lists every path, from its
 * message, with its kind.
 *
 *     - A path is resolved when the selector is parsed. A word that names no
 *       fixed field and no path is refused at its first byte, and the message
 *       names at most five names NEAREST it. A tail that ends fields of more
 *       than one KIND is refused (`encoding` alone ends a group and a two-bit
 *       field) and the message names the longer tails that tell them apart.
 *     - A path ALONE is a presence test: `qos and kind == put`.
 *     - A path's kind decides what it takes. `uint` and `bits`: the six
 *       comparisons over an integer, decimal or 0x hex. `flag`: == != yes / no.
 *       `label`: == != one of its words, and a word it cannot carry is refused
 *       (`qos.priority == Fast`). `text`: == != a word or quoted text. `bytes`:
 *       == != what `value` takes. `zid`: == != what `zid` takes, whole.
 *       `nested` and `opaque`: only the presence test and len().
 *     - ABSENT IS DECIDED, NOT UNDECIDED. A message this library walked whole
 *       and that does not carry the field answers `no` to ==, and `yes` to !=,
 *       which is the negation of ==. Write `p and p != v` for "present and
 *       different". A record whose message the plane could not walk (its bytes
 *       not held whole) is UNDECIDED for every path, as for any fact the
 *       capture does not carry.
 *     - (selector_fields revision 9) A DEFAULT THE PROTOCOL FIXES IS SHOWN. A
 *       DeclareQueryable whose chain does not carry the queryable_info
 *       extension is read by every zenoh receiver as an incomplete queryable
 *       at distance 0, and its tree says so: `queryable_info` stands under
 *       the declaration with `complete` false, `distance` 0 and
 *       `from_default` true, spanning no bytes at the declaration's end, so
 *       len() of it reads 0. `complete` and `distance` are the paths the sent
 *       extension has, at the same kinds, and one term reads a queryable
 *       whether its sender wrote the extension or left it out.
 *       `from_default` is written only for the default: where the extension
 *       was on the wire it is absent, and
 *       `queryable_info.from_default == yes` answers `no`.
 *     - A path that occurs more than once in a message (a repeated extension,
 *       a slice) answers `yes` when ANY occurrence satisfies the term.
 *     - The planes judge a record by ITS OWN message's tree. A Request and the
 *       ResponseFinal that closes it answer every record term as the request
 *       does, a path included: the tree is the Request's.
 *
 * (ABI 44) FOUR OPERATORS MORE, on paths and fixed fields alike:
 *
 *     - `f in {a, b}` is `f == a or f == b`, and `f not in {a, b}` its
 *       negation. Values are separated by commas, spaces or both; a value that
 *       holds a comma is quoted. Every field takes it but `node`.
 *     - `contains`: a byte substring, of `value`, of `key` (its resolved text)
 *       and of a text, label or bytes path.
 *     - `matches "re"`: a regular expression SEARCHED for (unanchored; write ^
 *       and $ to anchor) in `key`, `value` or a text, label or bytes path,
 *       over bytes. The syntax is the Rust `regex` crate's. It exists only in
 *       a build with the library's `filter-regex` feature, and the field list
 *       says whether this one has it (`matches`); a build without it refuses
 *       `matches` at the operator, never answering it.
 *     - `len(p) op n`: the WIRE width of path p in bytes. For a text that is
 *       its UTF-8 BYTE count, which is also what a display filter's len()
 *       counts, and not its characters. A bits, flag or label field has no
 *       width of its own (it is read out of a byte another field owns) and is
 *       refused.
 *
 * `zid` is read against THE CAPTURE the selector is judged in. A value of
 * eight or more hexadecimal digits that does not spell, in full, a zid that
 * capture names is read as a PREFIX:
 *
 *     - the digits are compared with the zid's WRITTEN SPELLING, the one every
 *       document prints: zenoh's, the little-endian id read as a u128. Zenoh
 *       drops one leading zero nibble when it prints a zid, so a node whose top
 *       byte is below 0x10 is written without that zero, and the digits to copy
 *       are the first of THAT text and not of its 32-digit padded form. Either
 *       case is read;
 *     - a prefix that begins exactly ONE zid the capture names selects as if
 *       that zid had been written whole. A value that spells a zid of the
 *       capture in FULL names it whatever else it is a prefix of, so a selector
 *       written before prefixes existed keeps its meaning;
 *     - a value of fewer than eight digits is a whole zid and nothing else,
 *       exactly as before;
 *     - a prefix that begins TWO OR MORE zids of the capture is AMBIGUOUS.
 *
 * AMBIGUOUS means the reader may have meant either node, so no row can be
 * called a miss: the selector judges NOTHING in that capture, and the terms
 * beside the ambiguous one do not rescue it. In the selection document every
 * row reads `unjudged`; in the census every plane that narrows counts its
 * records `undecided`. The refusal reaches the consumer in the same document,
 * as a top-level key that is ABSENT whenever nothing was ambiguous:
 *
 *     "ambiguous_zid_prefixes":[{"start":7,"end":15,"prefix":"cbf383be",
 *                                "candidates":["cbf383be...","cbf383be..."]}]
 *
 * one object per ambiguous term, in the order the selector writes them.
 * `start` and `end` are the BYTE span of the value in the selector (a quoted
 * value's span includes its quotes), the unit of the verdict's `at` and token
 * spans, so a caret lands on the term. `prefix` is the digits typed, in lower
 * case. `candidates` are the zids it begins, in the spelling the documents
 * print and in the order the capture first named them, which is the order of
 * its nodes plane. The key is on the census document from revision 19 and on
 * the selection document from revision 4.
 *
 * THE UNIT OF THE JUDGEMENT IS THE CAPTURE. The same selector can be ambiguous
 * in one capture and name one node in another, because the zids a prefix is
 * compared with are the ones that capture names. A live handle's capture is
 * what it has read so far, so a prefix that names one node now can become
 * ambiguous when a second node with the same leading digits joins, and the
 * question is asked again each time a document is rendered.
 *
 * The field document (wz_dissect_pcap_fields_where_limited and
 * wz_dissect_live_fields_where) reads each row `unjudged` under an ambiguous
 * prefix as well and does not carry the key: ask the selection or the census
 * function which prefix was ambiguous. */

/* ABI revision 4 -- the same census, NARROWED by a selector in wz's own
 * filter language: `field op value` terms (key == robot/pose, kind == query,
 * bytes > 100, delay >= 10, ...) joined with and / or / not and parentheses.
 * The key term takes zenoh's own keyexpr wildcards; they are not spelled out
 * here because a slash followed by a star ends a C comment.
 * An EMPTY selector selects everything, so this is the identity of the call
 * above rather than a way to get nothing.
 *
 * THREE planes narrow and the NODE plane does not -- a node is not a record
 * the selector's terms describe, which is the same choice the command-line
 * analyzer's selector makes. Read `narrowed_by_selector` off each plane rather
 * than
 * inferring it from surviving rows; that inference is the one way to get
 * this wrong.
 *
 * Each narrowed plane carries `selection`: matched, rejected and UNDECIDED.
 * The third is why counts are reported beside the rows -- a keyexpr whose
 * declaration went past before the tap started cannot be judged, and without
 * it a short total reads as a whole one.
 *
 * A selector that does not compile returns WZ_DISSECT_ERR_SELECTOR and no
 * string. For the position, call wz_dissect_selector_diagnose.
 *
 * SUBSUMED BY wz_dissect_pcap_census_where_limited -- same selector, plus the
 * ceiling this function cannot take. A narrowed census over a link that does not
 * end is the case this one leaves unserved. */
int wz_dissect_pcap_census_where(const unsigned char *bytes, size_t len,
                                 const char *selector, char **out);

/* ABI revision 8 -- the census with BOTH axes as arguments, and the shape
 * every read function that needs a ceiling takes from here on.
 *
 * Boundedness is orthogonal to everything else a read function varies, so a
 * `_bounded` twin per document multiplies: the summary got one, the census got
 * one, and a narrowed census under a ceiling would have been the fourth name
 * for the fourth combination. The preset is a parameter instead, so the fifth
 * combination needs no fifth name.
 *
 * An EMPTY selector selects everything, so ("", NONE) is
 * wz_dissect_pcap_census, ("", LIVE_TAP) is wz_dissect_pcap_census_bounded and
 * (expr, NONE) is wz_dissect_pcap_census_where. Those three keep their symbols
 * -- a published symbol is one somebody links -- and are not deprecated; they
 * are simply not the pattern a new combination follows.
 *
 * The document carries dropped_by_limits through every one of them, so a plane
 * made short by an evicted flow says so instead of reading as a quiet network.
 *
 * A bad selector is WZ_DISSECT_ERR_SELECTOR; an unknown preset is
 * WZ_DISSECT_ERR_INVALID_ARG. Neither hands back a string.
 *
 * @bound limits work-ceiling -- it bounds the WALK, and what the walk
 * dropped is reported in dropped_by_limits. */
int wz_dissect_pcap_census_where_limited(const unsigned char *bytes, size_t len,
                                         const char *selector, int limits,
                                         char **out);

/* wz_dissect_pcap_session_table (ABI 33) -- THE CAPTURE READ AS SESSIONS: one
 * row per zenoh session, in the cells a sessions editor shows.
 *
 * Every other document is keyed by a FLOW or by a NODE. A session is the unit a
 * person asks about, and getting one meant joining the census to the field
 * document and deciding on the consumer's side what the join leaves open: two
 * links of one session, a capture that began after the handshake, a transport
 * that is encrypted. They are decided here, once, and a consumer maps cells.
 *
 * `limits` is WZ_DISSECT_LIMITS_NONE or WZ_DISSECT_LIMITS_LIVE_TAP, as for
 * wz_dissect_pcap_census_where_limited, and for the reason that function gives it is
 * an argument and not a `_bounded` twin. An unknown value is
 * WZ_DISSECT_ERR_INVALID_ARG. There is NO selector: a selector narrows the
 * messages a plane is folded from, and a table whose totals moved with one would
 * state a count of what was selected as if it were what happened.
 *
 * This function reads a capture container. A handle that is being fed packets
 * answers the same question through wz_dissect_live_session_table, with the
 * same document; its limits are the handle's, chosen at open.
 *
 *     {"document":{"name":"session_table","revision":19},"ok":true,
 *      "sessions":[{"initiator":"a1a1a1a1","acceptor":"b2b2b2b2","link":"tcp",
 *                   "phase":"established","encrypted":"clear",
 *                   "first_seen_ts_ns":"1700000000000000000",
 *                   "last_seen_ts_ns":"1700000000000015000",
 *                   "frames":10,"bytes":64,"zenoh":"yes",
 *                   "announced_version":"own",
 *                   "zenoh_evidence":{"log2_lr_millibits":64363,
 *                     "log2_lr_no_millibits":96414,
 *                     "yes_at_millibits":20000,"no_at_millibits":-20000,
 *                     "model":7,"crossed_at_packet":2,
 *                     "log2_lr_max_millibits":64363,"log2_lr_min_millibits":0,
 *                     "log2_lr_no_max_millibits":96414,
 *                     "log2_lr_no_min_millibits":0,
 *                     "checks":[{"check":"cookie_echo","strength":"handshake",
 *                                "confirmed":1,"violated":0,"millibits":63998,
 *                                "no_millibits":64001,
 *                                "q_basis":"derived","eps_basis":"measured"},
 *                               {"check":"unit_reading","strength":"unit",
 *                                "confirmed":8,"violated":0,
 *                                "millibits":365,"no_millibits":32413,
 *                                "q_basis":"measured",
 *                                "eps_basis":"measured"}]},
 *                   "unit_readings":{"explained":{"units":10,"bytes":44},
 *                                    "residual":{"units":0,"bytes":0},
 *                                    "undecoded":{"units":0,"bytes":0}},
 *                   "unstated":[],
 *                   "flows":[{"flow":{"low":{...},"high":{...},"link":"tcp"},
 *                             "encrypted":"clear","decryption":null,
 *                             "key_source":null,"bytes":64,
 *                             "zenoh":"yes","announced_version":"own",
 *                             "zenoh_evidence":{...},
 *                             "unit_readings":{...},
 *                             "direction_basis":"endpoints",
 *                             "stream_anomalies":{
 *                               "low_to_high":{"retransmits":0,
 *                                 "out_of_order":0,"partial_overlaps":0},
 *                               "high_to_low":{"retransmits":0,
 *                                 "out_of_order":0,"partial_overlaps":0}},
 *                             "unstated":[{"cell":"decryption",
 *                                          "reason":"not_encrypted"},
 *                                         {"cell":"key_source",
 *                                          "reason":"not_encrypted"}]}]}],
 *      "excluded":[{"why":"multicast_group","count":0},
 *                  {"why":"scouting_only","count":0}],
 *      "dropped_by_limits":{...},
 *      "evicted_stream_anomalies":{"retransmits":0,"out_of_order":0,
 *                                  "partial_overlaps":0}}
 *
 * A SESSION IS A PAIR OF ZIDS. The flows whose handshake named the same two
 * nodes (an Init in each direction, naming two different nodes: the node plane's
 * own rule for a link) are ONE row, whichever end dialled and whatever kind of
 * link each is on. A flow whose pair is not known is a row of its own. Rows come
 * in the order the dissection first met each: stream flows, then datagram flows,
 * then the serial line.
 *
 * A TAP HAS NO LOCAL SIDE, so there is no "local" and no "remote". The role a
 * passive observer can state is the OBSERVED INITIATOR. The cells of a row:
 *
 *   `initiator`  the zid of the end that sent the InitSyn, lowercase hex as the
 *                census writes it (`nodes[].zid`), or null.
 *   `acceptor`   the zid of the end that sent the InitAck, or null.
 *   `link`       `tcp`, `udp`, `raweth`, `vsock` or `serial`: the word a field
 *                document's flow carries. A QUIC connection is `udp` and a TLS
 *                one `tcp`; `encrypted` says which are encrypted. A session over
 *                links of different kinds is null (`mixed`).
 *   `phase`      the words of a field document's `context.phase`. A session is
 *                `closed` only when EVERY flow of it is: one link closing while
 *                another carries on is not the session closing. Otherwise it is
 *                as far as the furthest flow still open.
 *   `encrypted`  see below.
 *   `first_seen_ts_ns`, `last_seen_ts_ns`
 *                the capture instants of the earliest and the latest PACKET of
 *                any flow of the row (the smallest and the largest, not the first
 *                and last in file order). The clock is the container's own and
 *                never this host's: nanoseconds since the Unix epoch as the file
 *                stores them (a classic pcap holds seconds and microseconds or
 *                nanoseconds, a pcapng ticks of the interface's resolution). An
 *                instant is a number up to 2^53 - 1 and a string of its digits
 *                beyond it (see the integer paragraph above), so on a real clock
 *                it is a string. A packet with no timestamp contributes nothing,
 *                and a session none of whose packets had one is null.
 *   `frames`     how many transport messages this reader produced for the session
 *                in all, summed over its flows. They are counted as they are
 *                decoded and not from what is still held, so a retention ceiling
 *                moves the count not at all: the oldest messages leave the list
 *                first and the count is a counter. A `Frame` that carries ten
 *                network messages is ONE; a fragment is one per fragment; a unit
 *                this reader could not decode, or whose MID it does not know, is
 *                one. On a stream a retransmitted segment and an out-of-order one
 *                are reassembled and counted once, and messages lost in a hole of
 *                the capture are not counted (wz_dissect_live_health says how
 *                much was lost). On a datagram link every arrival is a message,
 *                so a duplicated datagram is two.
 *   `bytes`      the bytes the flows carried, summed: for a stream flow the
 *                reassembled byte stream of both directions (TCP payload,
 *                retransmissions once; for TLS and WebSocket the ciphertext and
 *                the frame headers too); for a datagram flow the UDP payload of
 *                every datagram, a duplicate counted again; for the serial line
 *                the bytes of the line as captured. Never the Ethernet, IP or
 *                transport headers. A count this library measures: a bare number.
 *   `zenoh`, `announced_version`, `zenoh_evidence`  whether the bytes are zenoh,
 *                what their version-bearing messages announced, and the test
 *                behind the word (session_table revision 5, model 3 from
 *                revision 7); see WHETHER A FLOW IS ZENOH below. A row of a
 *                pair is a test of its own over what its flows observed after
 *                each named the pair.
 *   `unit_readings`  how the framing units READ (session_table revision 4); see
 *                HOW A FLOW'S UNITS READ below. A row's tallies are its flows'
 *                together.
 *   `unstated`   one {"cell":...,"reason":...} for each cell that is null; see
 *                below.
 *   `flows`      the flows the row is made of, each with the flow object every
 *                other document carries (so a consumer can join), its `encrypted`
 *                finding, its `decryption` and `key_source` (session_table
 *                revision 13; see WHAT THE PASS MADE OF A FLOW below), its
 *                own `bytes`, its own three zenoh keys, its own
 *                `unit_readings`, its `direction_basis` (session_table
 *                revision 15; see DIRECTION BASIS below), its
 *                `stream_anomalies` (session_table revision 11; see STREAM
 *                ANOMALIES below) and its own `unstated`, which names a null
 *                cell of the flow as the row's names one of the row.
 *
 * DIRECTION BASIS (session_table revision 15). Every flow object carries
 * `direction_basis`, how the flow's two halves `a` and `b` were told apart:
 *
 *   `endpoints`        the flow's two endpoints, as WHICH HALF IS `a` above
 *                      says: every `tcp`, `udp`, `raweth` and `vsock` flow.
 *   `handshake`        the serial line, whose capture held a wire per
 *                      interface, and a serial handshake frame named the
 *                      interface the initiator sent on: its frames are `a`.
 *   `interface_order`  the serial line, a wire per interface, and no
 *                      handshake frame settled which is which: the first
 *                      interface the capture holds is `a`, a convention and not
 *                      a measurement.
 *   `unknown`          the serial line, both wires in one interface (a classic
 *                      pcap, or a pcapng with one): nothing separates the
 *                      directions, every message reads `a`, and the initiator
 *                      and acceptor cells read as a session whose Inits went
 *                      one way.
 *
 * A word this header does not list means the library is newer than your
 * header; show the flow's direction as unattributed. See
 * wz_dissect_live_open_with for how a serial line is declared and where else
 * it appears.
 *
 * STREAM ANOMALIES. A TCP flow's `stream_anomalies` holds, for each direction
 * of its flow key, what that direction's reassembler counted:
 *
 *   {"low_to_high":{"retransmits":R,"out_of_order":O,"partial_overlaps":P},
 *    "high_to_low":{"retransmits":R,"out_of_order":O,"partial_overlaps":P}}
 *
 *   `low_to_high`       segments sent from the flow object's `low` endpoint;
 *   `high_to_low`       from its `high` endpoint;
 *   `retransmits`       segments that carried only bytes already delivered;
 *   `out_of_order`      segments that arrived ahead of the expected sequence
 *                       number and were held until the gap filled or was given
 *                       up on;
 *   `partial_overlaps`  segments that repeated some delivered bytes and carried
 *                       new ones as well.
 *
 * They count EVENTS, not segments: a segment held out of order and later
 * absorbed with an overlap is counted under both, so the three are not a
 * partition and their sum is not a segment count. They are the counters the
 * health document's `streams` group sums (wz_dissect_live_health,
 * `health.streams` in wz_dissect_pcap_summary), read from the same
 * reassemblers, and a retention ceiling moves none of them. A TLS flow is a
 * TCP flow and states them whatever its encryption. A link that numbers no
 * bytes on the wire cannot show a segment repeated or early, so `udp` (QUIC
 * included), `raweth` and `serial` flows, and `vsock` flows (whose stream this
 * reader numbers itself as it arrives), are null with the reason
 * `no_sequence`, never zeros. A row has no sum of them: the flows of one
 * session need not share a `low` end.
 *
 * `evicted_stream_anomalies` is the same three counts, both directions
 * together, over every flow the table's ceiling evicted (counted in
 * `dropped_by_limits.flows`): an evicted flow has no row, and its counts are
 * kept rather than lost. So within one document
 *
 *   the sum over every flow of both directions + evicted_stream_anomalies
 *     = the health counters `retransmits`, `out_of_order`, `partial_overlaps`
 *
 * of the same dissection, counter by counter. A live handle's health document
 * agrees with the table when no packet was pushed between the two calls.
 *
 * WHETHER A FLOW IS ZENOH. Arbitrary bytes decode as zenoh transport messages:
 * a datagram on any port is read as one, and a few bytes make a KeepAlive or a
 * Frame. So a row, a flow and a node are evidence of nothing by existing, and
 * one message is weak evidence: a DNS id of 0x6109 writes a Join header of
 * version 0x09. `zenoh` is a SEQUENTIAL TEST over what the flow's messages keep
 * that other protocols rarely keep by chance, on every row and flow here and on
 * every flow object of the field document (revision 43). It keeps TWO sums in
 * millibits (model 7, field-document revision 68 and session_table revision
 * 13; model 6 was revisions 54 and 10, model 5 revisions 53 and 9, model 4
 * revisions 50 and 8, model 3 revisions 49 and 7):
 * the `yes` sum is the log2 of an e-process against "another protocol", the `no`
 * sum of one against "zenoh". Each hypothesis leaves rates unknown; the one a
 * sum rejects is taken at a bound on its likeliest over what the corpus allows
 * of it, the other is mixed over a prior fixed in advance, and every term is
 * rounded toward the side its sum rejects. Ville's inequality bounds the chance
 * that a sum EVER crosses its threshold, so the word is the FIRST crossing:
 *
 *   `yes`        at the first crossing the `yes` sum (`log2_lr_millibits`) was
 *                at or above `yes_at_millibits` (20000: an error rate of 2^-20
 *                against the protocols the corpus holds) and the `no` sum was not
 *                at or below its threshold;
 *   `no`         at the first crossing the `no` sum (`log2_lr_no_millibits`) was
 *                at or below `no_at_millibits` (-20000) and the `yes` sum was not
 *                at or above its threshold;
 *   `undecided`  no sum has crossed, or both crossed at once. A flow starts
 *                here, and one Init, Join, Scout or Hello alone leaves it here.
 *
 * The word latches where it was first reached and does not move after;
 * `crossed_at_packet` is the capture-global index of that packet (the axis of a
 * record's `packet`), null while no sum has crossed. The two sums stay the sums
 * NOW, so a latched word can stand beside a sum back under its threshold, and
 * the four extremes say how far each sum went. A ROW of a pair is a test of its
 * own over what its flows observed from the packet after each named the pair; a
 * row of one flow that names no pair is that flow's. The port is not evidence.
 * What the version-bearing messages said is its own answer:
 *
 *   `announced_version`  `own` (version 0x09 only), `foreign` (another version
 *                        only), `mixed` (both) or `none` (no Init, Join, Scout
 *                        or Hello read whole).
 *
 * `zenoh_evidence` is the test, so a consumer can show what the word rests on:
 *
 *   {"log2_lr_millibits":L,"log2_lr_no_millibits":M,"yes_at_millibits":20000,
 *    "no_at_millibits":-20000,"model":7,"crossed_at_packet":P,
 *    "log2_lr_max_millibits":L1,"log2_lr_min_millibits":L0,
 *    "log2_lr_no_max_millibits":M1,"log2_lr_no_min_millibits":M0,
 *    "checks":[{"check":"init_roles","strength":"handshake","confirmed":1,
 *               "violated":0,"millibits":992,"no_millibits":1000,
 *               "q_basis":"derived","eps_basis":"measured"},...]}
 *
 * `checks` holds one entry per check that observed anything, `L` is the sum of
 * their `millibits` and `M` of their `no_millibits`, and `model` names the
 * model. `P` is null or a packet index; `L1` and `M1` are at least zero and
 * `L0` and `M0` at most zero. The checks:
 *
 *   `cookie_echo`     an OpenSyn carried the cookie the other direction's InitAck
 *                     issued (strength `handshake`; 8 bits a byte up to 64), or
 *                     another cookie (a violation);
 *   `init_roles`      the two directions' Inits are an InitSyn and an InitAck
 *                     (`handshake`), or two of one kind (a violation);
 *   `sn_follows`      a Frame or a Fragment took the SN after the previous one on
 *                     its conduit (`state`), judged without the ring when no
 *                     InitAck gave one, or did not (a violation);
 *   `version_header`  an Init, Join, Scout or Hello of version 0x09 out of a unit
 *                     read whole (`header`), or of another version (a violation,
 *                     from model 2). Every sender of this wire writes 0x09, so
 *                     from model 5 another version is an alteration on the way,
 *                     bounded as a foreign `wire_front` is: its `eps_basis` is
 *                     `derived`, and bytes whose checksum failed are not
 *                     weighed;
 *   `unit_reading`    a unit read `explained` (`unit`), or `residual` or
 *                     `undecoded` (a violation): see HOW A FLOW'S UNITS READ;
 *   `stream_framing`  a TCP direction the capture holds from its SYN framed a
 *                     unit before this reader lost its framing (`unit`), or
 *                     lost it first (a violation: bytes that are not zenoh's
 *                     framing), from model 2. A direction joined after its SYN
 *                     is not judged: a tap that joins a zenoh stream inside a
 *                     unit loses its framing too. A hole the capture reported
 *                     judges nothing, and a datagram link has no framing.
 *   `wire_front`      a batch's first byte has its low five bits at one of the
 *                     fifteen ids a sender of this wire may write there
 *                     (`header`): the eight transport message ids, or the seven
 *                     network ones a lowlatency link writes bare (from model 5;
 *                     model 4 counted those foreign). Or it does not (a
 *                     violation). The batch is a UDP or raweth datagram (from
 *                     model 4), or, from model 5, a unit of a TCP direction
 *                     the capture holds from its SYN, read on a chain of length
 *                     prefixes unbroken since that start: its first byte past
 *                     the prefix; or, from model 6, a WebSocket message on such
 *                     a direction whose deframer never lost its framing since
 *                     the upgrade: its first payload byte, unmasked. A zenoh
 *                     sender writes nothing else there, so
 *                     a foreign front is an alteration on the way, of chance at
 *                     most 2^-24 where the transport checksum of the packet that
 *                     carried it verified and 2^-10 where none did; its
 *                     `eps_basis` is `derived`. Bytes whose checksum failed are
 *                     not weighed. A datagram or message whose front is foreign
 *                     is not weighed again by `unit_reading`, nor a direction whose
 *                     first front is by `stream_framing`. This is what makes a
 *                     `no`: the test rejects zenoh of THIS wire (version 0x09).
 *
 * `q_basis` and `eps_basis` say where the two probabilities a weight is computed
 * from come from: `derived` from the widths of the fields compared, `measured`
 * on the real captures of the repository's calibration corpus
 * (`captures/corpus/`: a bound on each protocol's share), `assumed` until a
 * measurement replaces it. A weight is a statement against the protocols its
 * basis covers and no others. Model 1 (field-document revisions 43 to 45)
 * wrote `generated` and `none` here.
 *
 * @values fields zenoh
 * @values fields announced_version
 * @values fields check
 * @values fields strength
 * @values fields q_basis
 * @values fields eps_basis
 *
 * ZENOH OF ANOTHER VERSION (field-document revision 73, row_facts 13). The
 * test above rejects zenoh of THIS wire, so a zenoh 0.x deployment (protocol
 * version 0x08: a DDS bridge of an older release, a router never upgraded)
 * reads `foreign` in `announced_version` and `undecided` or `no` in `zenoh`,
 * like bytes that are not zenoh at all. Every flow object of the field
 * document carries, after `zenoh_evidence`, the answer to that other question:
 *
 *   `foreign_zenoh`  null, or
 *       {"version":8,"recognized_by":"answered",
 *        "witnesses":[{"witness":"init_syn","direction":"a","packet":3},
 *                     {"witness":"init_ack","direction":"b","packet":4}]}
 *
 * The Init, Join, Scout and Hello of version 0x08 have the layout of 0x09's and
 * differ in their extensions, which state their own length, so this library
 * reads such a message to its end and keeps one fact of it: whether it took
 * its whole framing unit alone. Nothing of it is folded, as before. One such
 * message is never enough, and the flow is recognised by the first of four
 * exchanges it shows, which latches (`recognized_by`):
 *
 *   `answered`        an InitSyn of version V in one direction, then an
 *                     InitAck of V in the other;
 *   `refused`         an InitSyn of V in one direction, then a Close read whole
 *                     in the other: an acceptor refusing an offer of a version
 *                     not its own (the Close says nothing about the version of
 *                     the side that sent it);
 *   `answered_scout`  a Hello of V on a datagram addressed to an endpoint the
 *                     capture saw send a Scout; its one witness is the Hello,
 *                     the Scout being a message of another flow;
 *   `repeated`        a Join, or a Scout naming its asker, of V twice from the
 *                     same zid in the same direction.
 *
 * `version` is V. `witnesses` are the exchange's messages on this flow in
 * arrival order: `witness` is `init_syn`, `init_ack`, `join`, `scout`, `hello`
 * or `close`, `direction` the half it travelled and `packet` its capture-global
 * packet index. `null` says no exchange was seen, which is also what a flow of
 * another version joined after its handshake reads. Recognition only: no body
 * of another version is decoded, and `zenoh` is not moved by it. Counted at
 * ingest, so a retention ceiling does not move it.
 *
 * @values fields recognized_by
 * @values fields witness
 *
 * THE NETWORK'S WORD ABOUT A FLOW (field-document revision 76, row_facts 16).
 * ICMP, ICMPv6 and IGMP packets are not a transport, and `health.skips` still
 * counts them under `not_transport`; what they say about the flows is read
 * beside that count. Every flow object carries, after `foreign_zenoh`,
 *
 *   "icmp_errors":{"errors":[{"unreachable":"port","packet":12,
 *                             "from":"10.0.0.2","mtu":null}],"more":0}
 *
 * the ICMP and ICMPv6 destination-unreachable and packet-too-big errors whose
 * quote names a packet of this flow, in capture order: `unreachable` is
 * `port`, `host`, `network`, `protocol`, `fragmentation_needed`, `prohibited`
 * or `other`; `packet` the capture-global packet that carried the error;
 * `from` its sender (the host for a closed port, a router on the way for the
 * others); `mtu` the MTU a `fragmentation_needed` stated, `null` otherwise. The
 * first 64 are listed and `more` counts the rest. An error whose quote is too
 * short to name both ports names no flow and lands on none. The document
 * carries, after `reassembly`,
 *
 *   "membership":{"events":[{"what":"query","packet":3,"from":"10.0.0.1",
 *                            "groups":[]}],"more":0}
 *
 * the IGMP and MLD messages in capture order (`events`, and not `messages`,
 * which names a flow's zenoh messages): `what` is `query`, `report` or
 * `leave`; `groups` the groups it names, none for a general query and each
 * group record's for a version 3 report. A switch that stops forwarding a
 * multicast group is how scouting on 224.0.0.224 fails without a word from
 * zenoh, and these say whether a querier asked and whether members answered.
 * `more` counts the control messages, errors and membership alike, past the
 * capture's bound of 1024.
 *
 * @values fields unreachable
 * @values fields what
 *
 * WHETHER A NAME RESOLVED (field-document revision 80, row_facts 20). The
 * document carries, after `capture_interfaces`, `dns`: every A, AAAA and SRV
 * question asked by a UDP datagram on port 53 (DNS) or 5353 (multicast DNS),
 * in the order first sent, with what answered it. An endpoint named by host
 * is looked up before any session; when the name does not resolve no SYN
 * follows, and this is the only place the capture says why.
 *
 *   "dns":{"queries":[{"name":"router.lan","qtype":"a","mdns":false,
 *                      "asker":{"addr":"10.0.0.1","port":40001},
 *                      "server":{"addr":"10.0.0.53","port":53},
 *                      "query_packet":0,"query_ns":T,"sent":1,
 *                      "answered":true,"answer_packet":1,"answer_ns":T,
 *                      "rcode":"nxdomain","rcode_number":3,"addresses":[],
 *                      "addresses_more":0}],
 *          "more":0,"unmatched_answers":0}
 *
 * `qtype` is `a`, `aaaa` or `srv`; other questions are not read. `sent` counts
 * the query and its resends (the same id, endpoints and question).
 * `answered` is `false`, with `answer_packet`, `answer_ns`, `rcode` and
 * `rcode_number` `null`, when no response came: no answer, not an error.
 * `rcode` is `noerror`, `formerr`, `servfail`, `nxdomain`, `notimp`,
 * `refused` or `other`, its number beside it. A DNS response answers the
 * query of its id sent from the endpoint it is addressed to; a multicast DNS
 * response, addressed to the group, answers the oldest unanswered multicast
 * query whose name and type one of its records names.
 *
 * `addresses` are the response's records about the name and about the
 * targets of its SRV records: an A or AAAA record's `addr` (`target` and
 * `port` `null`), an SRV record's `target` and `port` (`addr` `null`), each
 * with `ttl_s`. `connected` is, for an address, the first TCP SYN the capture
 * holds to it (and to the SRV record's port, when the question was SRV) sent
 * after the answer, as `syn_packet` and `port`; `null` when there was none.
 * The first 16 records, `addresses_more` past them; the first 256 queries,
 * `more` past them; `unmatched_answers` counts the responses that answered no
 * query the capture held. DNS over TCP is not read. The datagrams on those
 * ports also take the path every UDP datagram takes.
 *
 * @values fields qtype
 * @values fields rcode
 *
 * WHAT A HANDSHAKE SAID (field-document revision 79, row_facts 19). Every flow
 * object carries, after `tcp`, `handshake`: `null` for a flow that carried no
 * TLS, WebSocket or QUIC, and otherwise an object whose three members are each
 * `null` but the one the flow carried:
 *
 *   "handshake":{"tls":{"sni":"router.local","version":771,"client":"a",
 *                       "completed":"no",
 *                       "alerts":[{"direction":"a","level":2,
 *                                  "description":48}],"alerts_more":0,
 *                       "certificate":{"subject":"CN=router,O=Acme",
 *                                      "issuer":"CN=Acme CA",
 *                                      "not_before":"2026-01-01T00:00:00Z",
 *                                      "not_after":"2027-01-01T00:00:00Z"}},
 *                "websocket":null,"quic":null}
 *
 * TLS: `sni` the server name the ClientHello asked for; `version` the number
 * the ServerHello chose (771 is TLS 1.2, 772 TLS 1.3, from its
 * `supported_versions` when it carries one); `client` the direction of the
 * ClientHello; `completed` `yes` when application data flowed both ways after
 * the handshake, `no` when a fatal alert was read, `undecided` otherwise
 * (and for a capture without the ServerHello). `alerts` each with the
 * `direction` that sent it, its `level` (1 warning, 2 fatal) and its
 * `description`, the alert number (RFC 8446 section 6: a client that does not
 * trust the server's CA sends 48 `unknown_ca` or 42 `bad_certificate`); the
 * first 8, `alerts_more` past them. `certificate` the server's first
 * certificate: its `subject` and `issuer` as `KEY=value` pairs in the order
 * the certificate writes them (CN, O, OU, C, ST, L by name, any other
 * attribute by its dotted OID), its validity as `YYYY-MM-DDTHH:MM:SSZ`; `null`
 * when it was not read. Under TLS 1.2 these are all in the clear. TLS 1.3
 * encrypts its certificate and every alert after the ServerHello: they are
 * read only out of the records a key log opened (a keyed function's, or one
 * wz_dissect_live_add_keylog added), so
 * without one a TLS 1.3 refusal reads `completed` `undecided` and no alert.
 *
 * WebSocket: `halves`, one per direction, `a` then `b`, each with
 * `opening_seen` whether its HTTP opening was in the capture, `status` the
 * response's status code (`null` for the request's half), `subprotocols` the
 * `Sec-WebSocket-Protocol` values in order (what the request offered, what
 * the response chose), and `controls` its Ping and Pong frames, each with its
 * `control` word (`ping` or `pong`), the `packet` that carried its first byte
 * and that packet's `at_ns`; the first 64, `more` past them. `client` is a
 * direction word, `a` or `b`, as `direction` is.
 *
 * QUIC: `client` the direction of the first Initial; `answered` whether the
 * other direction sent a packet after it; `initial_resends` how many more
 * Initials the client sent before that answer (in all, when none came). Why a
 * QUIC connection closed is inside its protected packets and is not read.
 *
 * @values fields completed
 * @values fields client
 * @values fields control
 *
 * WHAT A TCP CONNECTION DID (field-document revision 78, row_facts 18). Every
 * flow object carries, after `network`, `tcp`: `null` for a flow that is not
 * TCP, and otherwise
 *
 *   "tcp":{"attempts":[{"syn_packet":0,"syns":1,"syn_gaps_ns":[],
 *                       "answer":"syn_ack","answer_packet":1,
 *                       "syn_to_answer_ns":180000,"answer_to_ack_ns":40000,
 *                       "port_reuse":false}],"attempts_more":0,
 *          "halves":[{"direction":"a","window_scale":7,"mss":1460,
 *                     "zero_window":{"spans":[{"start_packet":9,"start_ns":T,
 *                                              "end_packet":12,"end_ns":T}],
 *                                    "count":1},
 *                     "window_full":0,"dup_acks":0,"last_ack_ns":T,
 *                     "retransmits":{"timeout":0,"fast":1,"spurious":0,
 *                                    "probe":0,
 *                                    "events":[{"retransmit":"fast",
 *                                               "packet":15,"at_ns":T,
 *                                               "since_sent_ns":2000000,
 *                                               "dsack":false}],
 *                                    "dsacked":{"timeout":0,"fast":0,
 *                                               "spurious":0,"probe":0}},
 *                     "ack_gap_ns":{"samples":1,"median":40000000,
 *                                   "max":40000000},"more":0,
 *                     "folded_copies":0,"copies_given_up":0,
 *                     "send_bursts":{"bursts":[{"packet":5,"at_ns":T,
 *                                               "idle_ns":300000000,
 *                                               "flights":[{"segments":10,
 *                                                           "bytes":14480},
 *                                                          {"segments":20,
 *                                                           "bytes":28960}],
 *                                               "flights_more":0}],
 *                                    "count":3,"one_flight":2,"more":0}},
 *                    {"direction":"b",...}]}
 *
 * Each ATTEMPT to connect: `syn_packet` its first SYN, `syns` how many it took
 * and `syn_gaps_ns` the gaps between them (the first eight); `answer` is
 * `syn_ack`, `rst` (no listener, or a filter) or `none` (nothing the capture
 * saw), with its `answer_packet`; `syn_to_answer_ns` from the last SYN to the
 * answer and `answer_to_ack_ns` from the SYN/ACK to the opener's ACK, both at
 * the tap: a tap beside the opener shows the round trip in the first and
 * almost nothing in the second, one beside the acceptor the reverse.
 * `port_reuse` marks an attempt on a four-tuple an earlier attempt of the
 * capture used (a new SYN of another initial sequence number). Eight
 * attempts are listed; `attempts_more` counts the rest.
 *
 * Each DIRECTION: `window_scale` the shift its windows are read under (its
 * SYN's Window Scale when both SYNs offered one, 0 when either did not) and
 * `null` when a SYN was not seen, `window_full` then `null` too ("unstated",
 * not zero): otherwise the data segments that reached the edge of the window
 * the peer last advertised. `mss` its SYN's. `zero_window` the spans from a
 * segment advertising a window of 0 to the next advertising more (`end_*`
 * `null` while it stayed 0) and their `count`. `dup_acks` the segments with no
 * data and no SYN, FIN or RST that repeated the previous acknowledgement and
 * window while the peer had data outstanding. `last_ack_ns` the last
 * acknowledgement. `retransmits` by kind: `spurious` when the peer had
 * already acknowledged the data, `fast` when the peer sent two or more
 * duplicate acknowledgements of its start, the last within 20 ms, as
 * Wireshark's TCP analysis draws it, `timeout` otherwise; a keep-alive is
 * none of them (field-document revision 98 times each resend and adds
 * `probe`, below). Its `events` list each with its `packet` and `at_ns`. `ack_gap_ns` the gap from
 * a small segment (shorter than the receiver's stated MSS, 536 without its
 * SYN) to the acknowledgement covering it, over `samples`: Nagle's algorithm
 * meeting a delayed acknowledgement shows as gaps near 40 or 200 ms. `more`
 * counts the events and spans past the lists' bound of 64. Instants are the
 * capture's nanoseconds, `null` for a packet with no clock. A connection that
 * never got its SYN/ACK has no zenoh session and so no session-table row; its
 * flow object here is where it is.
 *
 * (field-document revision 87, row_facts 27) Each direction also carries,
 * last, `send_bursts`: how its congestion window grew round trip by round
 * trip, as a window restarted after an idle (RFC 5681, section 4.1) shows as
 * flights of 10, then 20 segments. A BURST begins at the direction's first
 * data after the handshake (`idle_ns` `null`; a capture that missed the SYNs
 * has none) and at each new data segment sent after an idle of 200 ms or more
 * (Linux's smallest retransmission timeout) while the peer had acknowledged
 * everything; `idle_ns` is that idle, from the direction's previous data
 * segment, so a reader that holds the sender to a longer timeout skips the
 * shorter ones. `packet` and `at_ns` are the segment that began it. A FLIGHT
 * is one round trip: it begins with a new data segment and ends when the peer
 * acknowledges that segment; the next new data segment begins the next. Each
 * flight counts its new data `segments` and their payload `bytes` (a
 * retransmission or a keep-alive is in none; `bytes` tells a capture taken
 * before segmentation offload, whose one segment was several on the wire).
 * Sixteen flights a burst, `flights_more` the rest. The list holds the first
 * sixteen bursts that reached a second flight; `count` is every burst,
 * `one_flight` those that ended (or so far stand) within one flight and are
 * not listed, `more` the bursts of two flights or more past the list.
 *
 * (field-document revision 92, row_facts 32) Each direction also carries,
 * after `more`, `folded_copies`: its segments read again off another capture
 * interface (the pcapng interface ids `network.interface_ids` lists), the same
 * sequence number, length, flags, acknowledgement, window and payload bytes as
 * a segment already read off a different interface. A copy is the same packet
 * seen twice, not the sender sending it again: it is counted here and in no
 * other member of `tcp`, adds nothing to `health.streams.retransmits` and
 * gives the stream no bytes, so a connection captured on two interfaces reads
 * as it reads captured on one. A segment read again off the SAME interface is
 * a retransmission, and a SYN read again there a retried SYN, as before. Each
 * direction remembers its last 64 distinct segments, so a copy that trails
 * the segment it repeats by more is counted as a retransmission.
 *
 * (field-document revision 93, row_facts 33) Each direction also carries,
 * after `folded_copies`, `copies_given_up`: the segments it gave up
 * remembering, to stay within those 64, while a copy of them could still be
 * read off another interface (an interface the direction was read off had
 * seen the segment fewer times than another had). A copy of one of them read
 * later is counted as a transmission, so `folded_copies` may be short by as
 * many and the retransmissions and retried SYNs long. Always 0 on a capture
 * of one interface.
 *
 * (field-document revision 98, row_facts 39) A retransmission is timed from
 * the first transmission of the data it resends, and one sooner than 200 ms
 * (Linux's smallest retransmission timeout) is no timer's expiry: a timer
 * runs out at least one timeout after the oldest unacknowledged data was
 * first sent (RFC 6298, section 5), and that is the data it resends. Such a
 * resend is `fast` when the peer had sent any duplicate acknowledgement of
 * its start, and otherwise the word `probe`, which `retransmit` and
 * `retransmits` gain: what a tail loss probe (RFC 8985, section 7) resends.
 * Both counted as `timeout` before. Each event also carries
 * `since_sent_ns`, from that first transmission (`null` when the direction
 * no longer remembers it, past its last 64 unacknowledged segments, or a
 * clock is missing), so a reader that holds the sender to a lower floor
 * (FreeBSD's default is 30 ms) reads a timeout from there; and `dsack`,
 * `true` once a later D-SACK from the peer (RFC 2883: a first SACK block
 * that begins below the acknowledgement or lies inside the second block)
 * reported the resent bytes received twice, so the resend was not needed. A
 * D-SACK marks the most recent of the direction's last 16 retransmissions
 * that holds its block and that none marked before. `retransmits` carries,
 * after `events`, `dsacked`: the retransmissions so marked, by kind, those
 * past the list included.
 *
 * @values fields answer
 * @values fields retransmit
 *
 * WHAT THE IP HEADERS AND THE FRAMES SAID (field-document revision 77,
 * row_facts 17). Every flow object carries, after `icmp_errors`, one entry per
 * direction, `a` then `b`:
 *
 *   "network":[{"direction":"a","packets":40,"ttl":{"min":64,"max":64},
 *               "rst_ttl":null,"vlan_ids":[10],"interface_ids":[0],
 *               "vlan_ids_more":false,"interface_ids_more":false,
 *               "ip_checksum":{"valid":40,"invalid":0,"absent":0},
 *               "transport_checksum":{"valid":40,"invalid":0,"absent":0,
 *                                     "partial":0},
 *               "reassembled":0,"over_mtu":0},{"direction":"b",...}]
 *
 * `ttl` is the range of the TTL (IPv4) or hop limit (IPv6) over the direction's
 * packets, read from the innermost IP header of a tunnelled one, and `rst_ttl`
 * the range over its TCP segments that carried RST: a reset whose TTL is not
 * the peer's came from something between the two. Each is `null` with no such
 * packet; a datagram reassembled from IP fragments has no one header and
 * gives no TTL. `vlan_ids` are the VLAN ids of the outermost 802.1Q or 802.1ad
 * tags and `interface_ids` the capture interfaces the packets were read off,
 * four of each at most, `vlan_ids_more` and `interface_ids_more`
 * (field-document revision 94, row_facts 34) saying their own list left one
 * out: a fifth VLAN moves `vlan_ids_more` and not `interface_ids_more`. Their
 * union `ids_more`, which said either, was announced at revision 95 (row_facts
 * 35) and dropped at 96 (row_facts 36). The two
 * checksum objects count each packet's verdict, as `health.streams` counts the
 * capture's (`partial` is a transport checksum left to the sender's offload).
 * `reassembled` counts the datagrams that arrived as IP fragments; `over_mtu`
 * the packets whose IP header stated more than 1500 bytes, which a capture
 * taken on the sending host before segmentation offload shows. Counted at
 * ingest. The document carries, after `membership`,
 *
 *   "capture_interfaces":[{"section":0,"id":0,"link_type":1,"name":"eth0",
 *                          "ts_resolution":6,"ts_offset_s":0,"comments":[],
 *                          "section_first_packet":0}]
 *
 * every interface a pcapng capture's IDBs describe, in file order: `section`
 * counts Section Header Blocks from 0 and `id` restarts in each; `name` is
 * `if_name` or `null`; `ts_resolution` the raw `if_tsresol` byte (a power of
 * ten, or of two with the high bit set; 6 is microseconds); `ts_offset_s` the
 * `if_tsoffset` seconds. Since field-document revision 91 (row_facts 31) a
 * classic pcap is listed too: one entry per file header, so one for a single
 * file and one per file for files joined end to end (see "CLASSIC PCAP FILES
 * JOINED END TO END" at wz_dissect_live_follow), each with `id` 0, its link
 * type, `name` `null`, `ts_resolution` 6 or 9 as its magic says microseconds
 * or nanoseconds, `ts_offset_s` 0 and `comments` `[]`. And every entry carries
 * `section_first_packet`, the number the first packet of its section takes,
 * or `null` while the section holds none: a row's `packet` is in the section
 * with the greatest `section_first_packet` not above it. A frame snapped shorter than
 * it was sent is counted capture-wide only, in `health.skips.truncated` when it
 * could not be read at all. Since field-document revision 81 (row_facts 21)
 * each entry carries `comments`, the IDB's own `opt_comment` values in order,
 * each `{"text":..,"utf8":..}` as a row's `packet_comments` writes one; `[]`
 * when it has none.
 *
 * A message of the four announcing another version is not read past that byte
 * (since field-document revision 41 and session_table revision 3): its row is a
 * decode error naming the version, it names no node and no initiator or
 * acceptor, and it folds nothing into the flow's `context`. And an Init, a Join,
 * a Scout or a Hello names a node, an initiator or an acceptor only out of a
 * unit read whole: that and the version byte are what keep arbitrary bytes from
 * becoming a node with a zid and a role.
 *
 * HOW A FLOW'S UNITS READ. A session the capture joined after its handshake
 * reads, unit after unit, as messages that account for every byte, and
 * arbitrary bytes mostly do not. `unit_readings` keeps that count, on every row
 * and flow here and on every flow object of the field document (revision 42):
 *
 *   {"explained":{"units":N,"bytes":B},
 *    "residual":{"units":N,"bytes":B},
 *    "undecoded":{"units":N,"bytes":B}}
 *
 * A unit is a datagram, or a stream's length-prefixed unit; a scouting datagram
 * is a unit of one message. The three tallies PARTITION the flow's units, each
 * unit in exactly one:
 *
 *   `explained`   every message of the unit decoded and every byte of it is
 *                 accounted for by a message (the rule `version_header` reads a
 *                 version under);
 *   `residual`    the unit opens with a message this reader decoded and knows,
 *                 and the walk stopped before the unit's end: bytes remain that
 *                 no message accounts for;
 *   `undecoded`   the unit's front did not decode (a decode error, a message of
 *                 another protocol version, an lz4 batch that does not
 *                 decompress), or is a message this reader cannot name.
 *
 * `bytes` is the bytes of those units as the reader read them: for a stream
 * unit without its length prefix, and for an lz4 batch the decompressed length.
 * Both numbers are counted at ingest, so a retention ceiling that discards the
 * messages does not move them. A stream whose framing this reader lost counts no
 * unit for the bytes it skipped while it resynchronised: those are not units.
 *
 * THIS IS EVIDENCE AND NOT A VERDICT. A one-byte datagram is a KeepAlive and
 * reads `explained`; a compressed zenoh session whose batches this reader
 * cannot decompress reads `undecoded`. The units weigh in `zenoh_evidence` as
 * the `unit_reading` check, beside the others; a consumer must not draw its own
 * verdict from the tallies.
 *
 * EVERY CELL IS PRESENT ON EVERY ROW AND EVERY FLOW. A value this reader cannot
 * state is `null` and the `unstated` of the row or flow it sits in names it with
 * a REASON, so a cell is null exactly when it is named there:
 *
 *   `not_in_capture`  the message that would state it is not in what was read (a
 *                     capture that began after the handshake);
 *   `encrypted`       the flow is an encrypted transport and no key was applied;
 *   `no_matching_key` the flow is an encrypted transport, key material was
 *                     handed to the decryption pass, and none of it named the
 *                     flow's connection (session_table revision 12): see THE
 *                     DECRYPTION PASS;
 *   `no_clock`        no packet of the session carried a timestamp;
 *   `mixed`           the evidence disagrees: the row's flows differ, or one
 *                     flow's own Inits do (two InitSyns and no InitAck);
 *   `no_sequence`     the link numbers no bytes on the wire (session_table
 *                     revision 11): see STREAM ANOMALIES.
 *   `not_encrypted`   the flow is not TLS or QUIC (its `encrypted` is `clear`
 *                     or `unknown`; the serial line's always is), so there is
 *                     nothing to decrypt (session_table revision 13). Nothing
 *                     to do.
 *   `not_yet_known`   the decryption verdict is still pending (session_table
 *                     revision 13): see WHAT THE PASS MADE OF A FLOW. Ask again
 *                     after more of the capture, or after the handle has ended.
 *   `not_opened`      the pass did not open the flow, so no secret opened it
 *                     from anywhere (session_table revision 13); its
 *                     `decryption` says why.
 *
 * The reasons a cell can carry:
 *   `initiator`, `acceptor`            `not_in_capture`, `encrypted`,
 *                                      `no_matching_key`, `mixed`
 *   `link`                             `mixed`
 *   `phase`, `frames`                  `encrypted`, `no_matching_key`
 *   `first_seen_ts_ns`, `last_seen_ts_ns`   `no_clock`
 *   `stream_anomalies` (a flow's)      `no_sequence`
 *   `decryption` (a flow's)            `not_encrypted`, `not_yet_known`
 *   `key_source` (a flow's)            `not_encrypted`, `not_opened`,
 *                                      `not_yet_known`
 * An `evicted` reason does not exist: a flow the table's ceiling evicted has no
 * row, so no cell could say it. That loss is stated for the whole document, by
 * dropped_by_limits, and its anomaly counts by `evicted_stream_anomalies`.
 *
 * `encrypted` is `clear` (zenoh messages of a kind this reader knows were
 * decoded from the flow's own bytes), `encrypted_unreadable` (a TLS or QUIC
 * flow, nothing decrypted), `decrypted_tls` or `decrypted_quic` (the session was
 * recovered by a decryption pass), `unknown` (nothing was understood and nothing
 * says the flow is encrypted: it may be zenoh this reader could not read, or
 * something else) or `mixed` (the row's flows differ). The detection is the
 * summary document's (its `encrypted` group), not a second one.
 *
 * (ABI 57) THE DECRYPTION PASS. Every function of this library that dissects a
 * capture runs it before it walks what it read, with the keys the capture
 * carries in its pcapng Decryption Secrets Blocks; wz_dissect_pcap_summary_keyed
 * and wz_dissect_pcap_session_table_keyed add an NSS key log a caller hands in,
 * and wz_dissect_live_add_keylog adds one to an open handle. It is the pass
 * the command-line analyzer runs over a key log, from one implementation. With
 * no key anywhere it
 * does not run for TLS, and every TLS flow stays `encrypted_unreadable`.
 *
 *   TLS 1.3   A flow is matched to its keys by its ClientHello's random; every
 *             record it kept is opened, the application data is read as the
 *             zenoh stream it carries, and the row says `decrypted_tls` when
 *             every record opened.
 *   QUIC      A flow is opened from the capture's own packets: the Initial
 *             space needs no key, the later spaces need the connection's
 *             secrets, and the row says `decrypted_quic` when a stream or a
 *             datagram was recovered. A document function reads the packets from
 *             the capture it is handed; a live handle opens each as it takes
 *             it in (push, follow and replay alike) and frames what it
 *             recovered in the same call, so a handle and a document function
 *             read one capture to the same rows. What a handle keeps for a
 *             key that has not arrived is at wz_dissect_live_add_keylog.
 *
 * (session_table revision 12) KEYS GIVEN AND NONE MATCHED. The `encrypted` cell
 * stays `encrypted_unreadable`: nothing was read. What moves is the REASON the
 * row's unstated cells (`initiator`, `acceptor`, `phase`, `frames`) give:
 *
 *   `no_matching_key`  key material reached the pass -- a key log handed to a
 *                      keyed function or to wz_dissect_live_add_keylog, or the
 *                      capture's own Decryption Secrets Blocks -- and none of
 *                      it named this TLS flow's connection (its ClientHello
 *                      random). Fetch the key log of THIS connection.
 *   `encrypted`        no key material reached the pass at all, or what reached
 *                      it matched and the flow still did not open: a capture
 *                      with no ClientHello to match a key by, a direction no key
 *                      covers, a record that did not open under the matching
 *                      keys (most often a key change the log does not cover),
 *                      or a record the stream no longer held. Those finer
 *                      findings reach the flow's own `decryption` cell from
 *                      session_table revision 13 (see WHAT THE PASS MADE OF A
 *                      FLOW); the role cells keep the coarse reason.
 *
 * A QUIC flow the keys did not open gives `encrypted` for those cells; its
 * finer finding is likewise its `decryption` cell. A row whose flows give
 * different reasons gives `encrypted` for `phase`, and `mixed` for the role
 * cells as for any disagreement. The count of connections
 * wz_dissect_live_add_keylog returns says the other thing a consumer tells a
 * user: zero means the bytes held no key log at all.
 *
 * (session_table revision 13) WHAT THE PASS MADE OF A FLOW. Every flow object
 * carries two more cells, null where they cannot be stated and then named in
 * the flow's `unstated` like any other cell:
 *
 *   `decryption`  what the decryption pass made of a TLS or QUIC flow, a finer
 *                 verdict than `encrypted`;
 *   `key_source`  for a flow the pass opened, where the secrets that opened it
 *                 came from.
 *
 * `encrypted` and `decryption` answer different questions. `encrypted` =
 * `decrypted_tls` means the opener ACCEPTED the flow's keys; `decryption` says
 * whether anything has opened yet, so a flow whose keys were accepted and whose
 * first protected record has not arrived reads `decrypted_tls` beside a null
 * `decryption` with the reason `not_yet_known`. A consumer showing why a flow
 * is unread reads `decryption`. Its words, each with the remedy it names:
 *
 *   `opened`                 the pass opened the flow: for TLS the keys were
 *                            accepted and at least one record opened, for QUIC
 *                            a stream or a datagram was recovered (the test
 *                            `decrypted_quic` is read by). Nothing to do.
 *   `no_keys`                no key material reached the pass at all, neither
 *                            the capture's own Decryption Secrets Blocks nor a
 *                            key log handed in. Hand in a key log.
 *   `no_matching_key`        key material reached the pass and none of it names
 *                            this connection. Fetch the key log of THIS
 *                            connection.
 *   `keys_refused`           this connection's keys were found and a record
 *                            (TLS) or a packet (QUIC) did not open under them,
 *                            most often a key change the log does not cover.
 *                            Fetch a key log that holds the later secrets.
 *   `key_for_one_direction`  this connection's keys were found and cover one
 *                            of its two directions (a key log written by one
 *                            peer). Fetch the other peer's key log.
 *   `handshake_not_seen`     the capture holds no handshake to match a key
 *                            by: a TLS flow with no ClientHello random or no
 *                            client direction, a QUIC flow with no ClientHello
 *                            read and no identity adopted. Capture from the
 *                            connection's start.
 *   `not_supported`          the flow uses a protocol this pass does not
 *                            open: a TLS ServerHello that negotiated a suite
 *                            other than TLS_AES_128_GCM_SHA256 (0x1301),
 *                            TLS_AES_256_GCM_SHA384 (0x1302) or
 *                            TLS_CHACHA20_POLY1305_SHA256 (0x1303) -- the
 *                            TLS 1.2 suites and the two CCM suites -- or a
 *                            QUIC version the opener has no key schedule for.
 *                            Decided before any key is asked about; no key
 *                            log helps.
 *   `record_not_held`        a TLS record the pass had to open was no longer
 *                            held. A reading of a bound, not of the keys.
 *
 * `key_source` is `capture` (every secret of the connection came from the
 * capture's own Decryption Secrets Blocks), `key_log` (every one came from a
 * key log handed in: a keyed function, or wz_dissect_live_add_keylog) or `both`. A
 * secret given twice for one connection and label is the later one's, with its
 * route; a document function reads the capture's blocks first and the key log
 * after them. It is read when the pass takes the connection's secrets, so a
 * handle that opened a flow keeps the answer it gave then.
 *
 * An outcome this library cannot know yet is never folded into a word: it is
 * null with `not_yet_known`. `key_source` is null with `not_opened` where
 * `decryption` is stated and is not `opened`, with `not_yet_known` where
 * `decryption` is, and both are null with `not_encrypted` on a flow that is not
 * TLS or QUIC.
 *
 * A TLS flow takes the FIRST of these that holds:
 *
 *   1. its ServerHello negotiated a suite outside the three: `not_supported`;
 *   2. no pass has judged it: `not_yet_known` where key material reached a pass
 *      (a pass over a live handle judges it in the call that brings its next
 *      packet), `no_keys` where none ever did;
 *   3. the pass refused it: the word of its first refusal -- no key material
 *      `no_keys`, no ClientHello random or client direction
 *      `handshake_not_seen`, no key for its random `no_matching_key`, a record
 *      that did not open `keys_refused`, a direction no key covers
 *      `key_for_one_direction`, a record no longer held `record_not_held`;
 *   4. its keys were accepted: `opened` once a record of either direction
 *      opened, `not_yet_known` until then.
 *
 * A QUIC flow takes the FIRST of these that holds:
 *
 *   1. a long header declared a version the opener does not open, and none
 *      declared one it does (a Version Negotiation packet's version 0 chooses
 *      nothing and does not count): `not_supported`;
 *   2. a stream or a datagram was recovered: `opened`;
 *   3. no ClientHello was read and no identity adopted: `not_yet_known` on a
 *      live handle that has not ended, `handshake_not_seen` otherwise;
 *   4. no key material reached the pass: `no_keys`;
 *   5. the key log holds no secret for the connection's random:
 *      `no_matching_key`;
 *   6. a packet of a space whose keys came from the key log (0-RTT, Handshake,
 *      1-RTT) did not open under them: `keys_refused`;
 *   7. one direction lacked a key for a packet's space while the other opened
 *      a packet past its Initial space: `key_for_one_direction`;
 *   8. otherwise: `not_yet_known`.
 *
 * A live handle and a document function write the same two cells for the same
 * packets once the handle has ended (wz_dissect_live_end, or a replay function,
 * which ends what it reads): rule 3 of QUIC is the one place a handle still
 * being fed says less than the file does, and it says `not_yet_known` there.
 *
 * An encrypted flow is a row because zenoh over TLS or QUIC cannot be told from
 * other TLS or QUIC without keys, so a capture of a whole network lists every
 * flow and one with bytes and nothing understood is `unknown`, not hidden:
 * filter the capture to the deployment's ports for a table of sessions. An
 * encrypted row states what it can (link, bytes, the instants) and nothing
 * inside.
 *
 * A FLOW THAT IS NOT A ROW. A multicast group has no handshake and no pair: a
 * peer announces itself to the listeners with a Join, and the node plane records
 * that as an END of a flow and never as a link, so a row would invent a pair.
 * The test is the dissector's own, whether the link has a handshake (a multicast
 * destination, or pico's raweth). A flow that carried only Scout or Hello is not
 * a session either. Both are counted, by reason, in `excluded`, which always
 * names both:
 *
 *   `multicast_group`  the link has no handshake;
 *   `scouting_only`    only discovery messages were decoded from the flow.
 *
 * A CONTAINER THAT DOES NOT READ is a refusal and not an error code, because it
 * is a diagnosis of the bytes the caller holds (the census functions return
 * WZ_DISSECT_ERR_BAD_CAPTURE and no string for the same bytes; this function follows
 * the refusal-as-a-value convention of the diagnosing functions):
 *
 *     {"document":{...},"ok":false,"refusal":"truncated","message":"..."}
 *
 * with `not_a_capture` (the bytes are not a pcap or a pcapng), `truncated` (the
 * container ends inside a header or a record) or `damaged` (its own lengths do
 * not hold together). A caller bug -- a null `bytes` or `out`, or an unknown
 * `limits` -- is WZ_DISSECT_ERR_INVALID_ARG and no string. Memory is as for every
 * function: the document is a `char*` released by wz_dissect_string_free, nothing is
 * retained between calls and no callback runs.
 *
 * @values session_table cell
 * @values session_table decryption
 * @values session_table encrypted
 * @values session_table family
 * @values session_table key_source
 * @values session_table link
 * @values session_table phase
 * @values session_table reason
 * @values session_table refusal
 * @values session_table why
 * @values session_table zenoh
 * @values session_table announced_version
 * @values session_table check
 * @values session_table strength
 * @values session_table q_basis
 * @values session_table eps_basis
 * @values session_table direction_basis
 * @carries session_table announced_version passenger
 * @carries session_table cell passenger
 * @carries session_table check passenger
 * @carries session_table decryption passenger
 * @carries session_table direction_basis passenger
 * @carries session_table encrypted passenger
 * @carries session_table eps_basis passenger
 * @carries session_table family passenger
 * @carries session_table key_source passenger
 * @carries session_table link passenger
 * @carries session_table phase passenger
 * @carries session_table q_basis passenger
 * @carries session_table reason passenger
 * @carries session_table refusal passenger
 * @carries session_table strength passenger
 * @carries session_table why passenger
 * @carries session_table zenoh passenger
 *
 * SUBSUMED BY wz_dissect_pcap_session_table_keyed -- that function takes a key log
 * beside everything this one takes, and with none it writes this document
 * byte for byte. Kept and still linkable.
 *
 * @bound limits work-ceiling -- it bounds the WALK, and what the walk dropped is
 * reported in dropped_by_limits. */
int wz_dissect_pcap_session_table(const unsigned char *bytes, size_t len,
                                  int limits, char **out);

/* (ABI 57) -- THE SESSION TABLE, WITH A KEY LOG BESIDE THE CAPTURE.
 *
 * The document wz_dissect_pcap_session_table writes, after the decryption pass
 * described there has opened every TLS and QUIC flow the keys reach: a flow
 * the keys opened reads `decrypted_tls` or `decrypted_quic` and states the
 * session inside it, and one they do not reach reads `encrypted_unreadable`.
 * Each flow's `decryption` says what the pass made of it and, where it opened
 * the flow, `key_source` says whether the secrets came from this key log
 * (`key_log`), from the capture's own Decryption Secrets Blocks (`capture`) or
 * from both (session_table revision 13; see WHAT THE PASS MADE OF A FLOW
 * there).
 *
 * `keylog` is the BYTES of an NSS key log, the text an SSLKEYLOGFILE holds,
 * `keylog_len` long: read the file the user picked and hand its contents over.
 * NULL with a `keylog_len` of 0 is no key log, and the document is the older
 * function's byte for byte; NULL with any other length is
 * WZ_DISSECT_ERR_INVALID_ARG. Keys the capture carries in its Decryption
 * Secrets Blocks are used too, and the two are merged. Everything else --
 * `limits`, the refusals, the errors and the memory rule -- is the older
 * function's.
 *
 * THE KEYS GO NOWHERE: they are parsed in this call and dropped with it, and
 * no document, refusal or error code carries a byte of them.
 *
 * @bound limits work-ceiling -- it bounds the WALK, and what the walk dropped is
 * reported in dropped_by_limits. */
int wz_dissect_pcap_session_table_keyed(const unsigned char *bytes, size_t len,
                                        int limits, const unsigned char *keylog,
                                        size_t keylog_len, char **out);

/* (ABI 72) -- THE TRANSFERS OF A CAPTURE: one row for each message an
 * application moved over several samples, as `declarations` describes it (a
 * `transfer_protocol` and its `transfer_channel` lines; see
 * wz_dissect_declarations_diagnose). The field document's `transfer_message`
 * says of each message which transfer it is of; this says of each transfer
 * what became of it:
 *
 *     {"document":{"name":"transfers","revision":6},"ok":true,
 *      "transfers":[{"flow":{...},"sender_end":"a","protocol":"handover-a",
 *         "id":N,"transfer_row":N,"state":"released","begun":{"at":AT},"last":{"at":AT},
 *         "offer":SAID,"offer_seen":true,
 *         "receivers":[{"receiver":N,"offer_seen":true,
 *                       "ended_as":"released","reopened":0,
 *                       "answer":SAID,"end_answer":SAID,
 *                       "abort":null,"abort_answer":null},...],
 *         "unlisted":0,"end":SAID,"abort":null,
 *         "judged":{"pieces":N,"repeated_pieces":N,"faulty_pieces":N,
 *            "received_bytes":N,"missing_ranges":[[from,to],...],
 *            "joined":{"at":AT,"whole_bytes":N,"target":257,
 *                      "target_keyexpr":"demo/pose","target_cause":null},
 *            "longest_silence_ns":N,"past_lease":false}},...],
 *      "let_go":0,"dropped_by_limits":{...}}
 *
 *     AT is   {"packet":P,"record":R,"time_ns":T}
 *     SAID is {"at":AT,"times":N,"roles":[{"role":"id","value":N,
 *              "called":null},...]}, or `null` where nothing said it
 *
 * ONE ROW is one transfer: the messages of one id and one protocol on one flow
 * whose sender is at `sender_end` (`a`, the flow's `low` end, or `b`). Rows
 * stand in the order the transfers began. An `id` is `null` for a protocol
 * whose messages state none, and a number used again is another row.
 * `transfer_row` (since revision 5) is the name the field document's
 * `transfer_message` blocks give this row, for the same capture under the same
 * declarations: the row's place, from 1, in the order the transfers began, those
 * let go of counted. `begun` is the same value there.
 *
 * WHAT WAS SAID AND WHAT IS JUDGED are kept apart. `offer`, `receivers`, `end`
 * and `abort` are the messages' own words: `at` is where the last of them
 * stands, `times` how many there were (an offer repeated to a busy receiver is
 * one offer said again), `roles` the last one's numbers as a
 * `transfer_message` writes them, a result or a reason under the name the
 * protocol `called` it. A receiver is one a message named; `receiver` is
 * `null` where none names it. An abort says which side spoke first,
 * `given_up_by` `sender` or `receiver`; the row's own `abort` is the sender's
 * with no receiver named. `unlisted` counts the messages that named a receiver
 * past the 64 a row keeps. `judged` is this library's: which bytes came and
 * which are missing, the message they made (read under `target_keyexpr`, or
 * `target_cause` says why under no key: `unannounced` or `target_unknown`), the
 * longest time between two messages of the transfer while it was open, and
 * whether that, or the time since its last one, is longer than the lease its
 * messages state (`null` where they state none).
 *
 * WHAT A RECEIVER'S PART CAME TO is one word, `ended_as`, since revision 3,
 * read off the machine a sender keeps for each receiver:
 *
 *     `open`        nothing yet
 *     `busy`        it was busy and has not been offered the transfer again
 *     `refused`     it refused the transfer
 *     `not_received` it said at the end that it does not have the message
 *                   (since revision 4; until then `refused`)
 *     `aborted`     the transfer was given up with it, by either side
 *     `released`    it said it has the message
 *     `sent`        the sender said it sent every piece, in a protocol whose
 *                   receivers do not answer that
 *
 * It is the first word that ended the part, and `answer` and `end_answer` each
 * hold the last one said, so neither of them tells which end this is. `busy` is
 * the one a later message moves: a receiver that then takes the transfer is
 * `open` again and comes to another end. `reopened` counts how often it was
 * offered the transfer again after it was busy, 0 where never; an answer that
 * says another such offer was not seen counts it. Every other end is the one
 * end of that receiver in that row: an offer, under the same id, of a transfer
 * every receiver refused, to one of them, is another row, unless the sender
 * repeated it before it can have heard the refusal. That is told by the round
 * trip the flow's TCP opening took; on a flow whose opening this capture
 * did not see, over UDP and without packet times the two are not told apart, and
 * the offer begins another row. A time that ran out and a link that went are the
 * sender's own to know, so a receiver lost that way stays `open`.
 *
 * `offer_seen` is whether this capture saw an offer, of the transfer on the row
 * and to that receiver (by its number, or naming none) on each receiver:
 * `false` says it saw none, so what went before its first message is unknown,
 * and `null` that the protocol has no offer.
 *
 * `state` is how far it came, one word:
 *
 *     `offered`     offered or answered, and no piece seen
 *     `moving`      pieces seen, and not all
 *     `whole`       every piece seen
 *     `ended`       the sender said it has sent every piece
 *     `released`    every receiver that took it has answered that; nothing
 *                   said later changes it
 *     `aborted`     given up with every receiver still in it
 *     `superseded`  begun anew under its id before it was over
 *
 * The joined message itself is on the row of the field document that completed
 * it, at `judged.joined.at`. The table keeps the 4096 transfers most lately
 * heard of; `let_go` counts the ones it let go of to do so.
 *
 * `declarations` is the NUL-terminated text of the field functions; "" is
 * none, and a document with no row. `limits`, `keylog` and `keylog_len` are
 * wz_dissect_pcap_session_table_keyed's. WZ_DISSECT_ERR_DECLARATION for a text
 * that does not install, WZ_DISSECT_ERR_BAD_CAPTURE for a container that does
 * not read, WZ_DISSECT_ERR_INVALID_ARG for a caller's bug, and no string with
 * any of them. The document is a `char*` released by wz_dissect_string_free.
 *
 * @values transfers ended_as
 * @values transfers family
 * @values transfers given_up_by
 * @values transfers link
 * @values transfers role
 * @values transfers sender_end
 * @values transfers state
 * @values transfers target_cause
 * @carries transfers ended_as passenger
 * @carries transfers family passenger
 * @carries transfers given_up_by passenger
 * @carries transfers link passenger
 * @carries transfers role passenger
 * @carries transfers sender_end passenger
 * @carries transfers state passenger
 * @carries transfers target_cause passenger
 *
 * @bound limits work-ceiling -- it bounds the WALK, and what the walk dropped is
 * reported in dropped_by_limits. */
int wz_dissect_pcap_transfers(const unsigned char *bytes, size_t len,
                              const char *declarations, int limits,
                              const unsigned char *keylog, size_t keylog_len,
                              char **out);

/* ABI revision 4 -- compile a selector and say what is wrong with it,
 * without a capture.
 *
 * Returns WZ_DISSECT_OK for any readable text and writes a JSON verdict:
 * {"ok":true}, or {"ok":false,"at":N,"message":"..."} where `at` is a BYTE
 * offset into the selector. A refused selector is a successful DIAGNOSIS,
 * not an error, which is why the memory rule is untouched: OK means a string
 * you own, an error means none.
 *
 * `at` is the byte that is wrong, with ONE exception. A selector that ENDS
 * UNFINISHED (`demo`, `kind ==`, `kind == `) is refused at its byte LENGTH,
 * just past its last byte, which is where the next character belongs: 4, 7 and
 * 8 for those three. So 0 <= at <= the selector's byte length, and the
 * `tokens` spans below are unchanged by it: `demo` is still one word spanning
 * 0 to 4. From verdict revision 3; before it the position was the byte where
 * the LAST TOKEN began (`demo` was 0), and a caret drawn from it sat on a word
 * that was complete. When the refusal is an unknown field, its `message` lists
 * the fields of THE SELECTOR LANGUAGE above, `zid` included.
 *
 * From verdict revision 4 that list also holds `value` and `node`, the escapes
 * of a quoted value are read, and a `node` term reads {"ok":false} with `at`
 * on the term's first byte: only a selector a name table has resolved
 * (wz_dissect_selector_bind) is one the functions take. The `tokens` classes did
 * not move: `contains` is a `word`, an operator only where one stands.
 *
 * From verdict revision 13 a `time` value may carry a zone rule in brackets
 * (THE SELECTOR LANGUAGE), and a date with one that its clock skips or shows
 * twice, or a rule that does not read, is refused at the value with a
 * `message` saying which.
 *
 * The useful moment to ask "is this valid, and if not where" is while the
 * expression is being typed -- before there is a capture to run it against,
 * and long before a caller would want to pay four walks of a file to find
 * out.
 *
 * From verdict revision 2, BOTH branches close with the lexer's
 * own tokens:
 *
 *     ...,"tokens":[{"start":0,"end":3,"kind":"word"},
 *                   {"start":4,"end":6,"kind":"operator"}, ...]}
 *
 * `start` and `end` are BYTE offsets, `end` exclusive, in the unit `at`
 * uses, so a caret and a colour run are placed by one rule. A consumer
 * colouring the selector as it is typed reads these instead of keeping a
 * lexer of its own, which would disagree with this one eventually about
 * where a token begins. On a LEXICAL failure (an unclosed quote, a stray
 * character) the list holds every token before the failure and none after
 * it; on a parse failure every token is there. `kind` is one of:
 *
 *     `word`      an unquoted run: a field name or a value alike -- which of
 *                 the two it is, is the parser's knowledge, and the parser
 *                 may never reach a token the lexer produced
 *     `quoted`    a quoted value, the span including both quotes
 *     `operator`  a comparison: == != < <= > >=
 *     `not`       `not` or `!`      (the span says which was typed)
 *     `and`       `and` or `&&`
 *     `or`        `or` or `||`
 *     `open`      (
 *     `close`     )
 *     `open_brace`   {   the list of an `in`   (since revision 5)
 *     `close_brace`  }
 *
 * `in`, `contains` and `matches` are `word`s: each is an operator only where
 * one stands, so `key == in` still names the chunk.
 *
 * From verdict revision 7 a token also carries `role`, what the PARSER read it
 * as, which is what a colouring wants where `kind` cannot say:
 *
 *     ...,"tokens":[{"start":0,"end":4,"kind":"word","role":"field"},
 *                   {"start":5,"end":7,"kind":"word","role":"operator"}, ...]}
 *
 *     `field`     a fixed field: key, kind, zid, msg, ...
 *     `path`      a path into a record's dissection
 *     `operator`  a comparison, `in`, `contains`, `matches`, and BOTH tokens of
 *                 `not in`
 *     `value`     a value: after an operator, and each token inside `{ }`
 *     `function`  `len`
 *     `logic`     `and`, `or`, and a `not` (or `!`) that negates what follows
 *     `group`     a bracket: ( ) of a group or of `len`, { } of a list
 *
 * `role` is ABSENT, not null, on a token the parser did not reach: every
 * token after the place a selector is refused, every token of a selector the
 * LEXER refused (the parser never runs over one), and a word in a field's
 * place that names neither a field nor a path. A value the field then
 * refuses (`kind == frobnicate`) still has `role` `value`. `kind` does not
 * move: `in` is a `word` with `role` `operator`.
 *
 * @values selector_diagnose kind
 * @carries selector_diagnose kind passenger
 * @values selector_diagnose role
 * @carries selector_diagnose role passenger */
int wz_dissect_selector_diagnose(const char *selector, char **out);

/* (ABI 35) -- RESOLVE A SELECTOR'S `node` TERMS to the zids your own list of
 * named nodes gives them, and get back the selector to pass on.
 *
 * `node == "front camera"` names a node the way YOUR list does, and a record
 * carries only the zid its sender announced. The table is yours (only you know
 * what you call a node), so it crosses as text: `names_json` is ONE JSON object,
 * each key a node name and each value that node's zid as a string, in zenoh's
 * spelling (the one the documents print; either case):
 *
 *     {"front camera":"ff0eedd0c0b0a0908070605040302011","lidar":"a1b2c3d4"}
 *
 * A null `names_json` is a table with no names. A name given twice with the
 * SAME zid is that node; given twice with DIFFERENT zids it stands for two
 * nodes, and the term that uses it is refused (below) while the table's other
 * names stay usable. Comments and trailing commas are read (JSON5).
 *
 * Returns WZ_DISSECT_OK for any readable text, and writes a JSON verdict, a
 * successful DIAGNOSIS exactly as wz_dissect_selector_diagnose is, so the memory
 * rule is untouched: OK means a string you own, an error means none. It opens
 * with its own revision:
 *
 *     {"document":{"name":"selector_bind","revision":2},"ok":true,
 *      "selector":"kind == put and zid == ff0e..."}
 *
 * `selector` is the text to hand every other function. Each `node` term is replaced
 * by the `zid` term its name stands for (`==` and `!=` are kept) and every other
 * byte of your text is exactly as you wrote it. Every other function refuses a
 * selector that still holds a `node` term as one that does not compile
 * (WZ_DISSECT_ERR_SELECTOR; wz_dissect_selector_diagnose puts `at` on the term),
 * so a name that was never resolved is never read as a miss.
 *
 * A refusal carries `"ok":false`, `"refusal"`, a human `"message"`, and the keys
 * the word decides. None is ever written as null; a key a word does not carry
 * is absent:
 *
 *     `table`           names_json is not a table: not JSON, not an object, a
 *                       value that is not a string, or a zid that is not one.
 *                       `message` names the entry. No position: the fault is
 *                       not in the selector.
 *     `selector`        the selector does not compile. `start` and `end` are
 *                       the one caret wz_dissect_selector_diagnose would give
 *                       (its `at`), so a span of no width.
 *     `unknown_node`    a `node` term names something the table does not hold.
 *                       `name`, and `start` and `end`: the BYTE span of the
 *                       whole term, field to value, end exclusive.
 *     `ambiguous_node`  the name stands for two or more zids. `name`, the span,
 *                       and `candidates`: the zids, in the spelling the
 *                       documents print, in the order the table gave them.
 *
 * (revision 2) Three more, which only wz_dissect_selector_bind_in_tz writes:
 *
 *     `zone`            the zone rule does not read. `message` names the byte
 *                       of the rule and why. No position, as for `table`.
 *     `skipped_time`    a date the rule's clock skips where it goes forward,
 *                       which no instant shows. `start` and `end`: the BYTE
 *                       span of the value, quotes included.
 *     `repeated_time`   a date the rule's clock shows twice where it goes
 *                       back, so two instants. `start` and `end` as above.
 *
 * The first refusing term is the one reported. The table is judged before the
 * selector, so a bad table is reported whatever the selector says.
 *
 * WARNING: A bound term is an ordinary `zid` term, and a `zid` of eight or more digits
 * that does not spell a node of the capture in full is read as a PREFIX (see THE
 * SELECTOR LANGUAGE). A zid zenoh generated is 32 digits and cannot be one; a
 * shorter id you configured yourself is read as a prefix when its node is absent
 * from the capture and another node's id begins with the same digits.
 *
 * @values selector_bind refusal
 * @carries selector_bind refusal discriminant */
int wz_dissect_selector_bind(const char *selector, const char *names_json,
                             char **out);

/* (ABI 60) -- wz_dissect_selector_bind, AND THE ZONE YOUR LIST SHOWS TIMES IN.
 *
 * A `time` literal that carries no offset (`time > 12:04`,
 * `time >= 2026-11-23T09:00`) is read in UTC by every function (THE SELECTOR
 * LANGUAGE), because the zone a reader's clock shows is not a fact a capture
 * carries. A list that shows times in another zone hands its offset here, and
 * the selector it gets back carries the offset in its text: each such literal
 * gains it right after its last character (inside the quotes of a quoted one),
 * as `+09:00`, `-05:30` or `+00:00`. No function takes a zone, and the text means
 * the same instant wherever it is read again.
 *
 * `utc_offset_minutes` is the offset east of UTC in minutes: 540 for +09:00,
 * -330 for -05:30, 0 for UTC. Past 23:59 either way (1439) is
 * WZ_DISSECT_ERR_INVALID_ARG and no string. An offset and not a zone name: it
 * is the offset the list shows that is written, and this library carries no
 * table of zones; a capture that crosses a change of summer time is read at
 * the one offset given.
 *
 * Everything else is wz_dissect_selector_bind's: `names_json`, the document
 * (`selector_bind`, the same revision, the same refusals, with every position
 * in the text you passed and not in the text with offsets written), and the
 * memory rule. A literal that carries an offset, and an integer of
 * milliseconds, are left as written. A zone that goes forward and back is
 * wz_dissect_selector_bind_in_tz's. */
int wz_dissect_selector_bind_in_zone(const char *selector,
                                     const char *names_json,
                                     int utc_offset_minutes, char **out);

/* (ABI 65) -- wz_dissect_selector_bind, AND A ZONE THAT GOES FORWARD AND BACK.
 *
 * The sibling of wz_dissect_selector_bind_in_zone for a zone one offset
 * cannot state. `tz` is a POSIX TZ rule, the string a `TZ` environment
 * variable holds, read by this library with no zone database:
 *
 *     std offset [dst [offset] [,start[/time],end[/time]]]
 *
 *     CET-1CEST,M3.5.0,M10.5.0/3       Central Europe
 *     AEST-10AEDT,M10.1.0,M4.1.0/3     Eastern Australia (summer across the new year)
 *     <+0530>-5:30                     a zone that never changes
 *
 *   - a NAME is three or more letters, or three or more letters, digits, `+`
 *     or `-` between `<` and `>`;
 *   - an OFFSET is [+|-]hh[:mm[:ss]] and counts WEST of UTC (`CET-1` is an
 *     hour ahead); the summer offset defaults to an hour ahead of the
 *     standard one;
 *   - a DATE is Jn (1 to 365, February 29 never counted), n (0 to 365,
 *     counting it) or Mm.w.d (weekday d of week w of month m, Sunday 0, week
 *     5 the last); a TIME is the local time of the change in the clock in
 *     force before it, [+|-]hh[:mm[:ss]] with the hours from -167 to 167,
 *     02:00:00 when it is left out.
 *
 * Two things POSIX leaves to an implementation are refused rather than
 * guessed: a rule that names a summer zone and gives no dates (an
 * implementation's default dates are not text the selector can be read again
 * by), and an offset that is not whole minutes or is past 23:59 (an offset a
 * time literal cannot spell).
 *
 * WHAT IS WRITTEN. A date gains the offset the rule puts in force at that
 * local time: `time > 2026-01-15T12:00` becomes `...12:00+01:00` and
 * `time > 2026-07-15T12:00` becomes `...12:00+02:00` under the rule above. A
 * clock time has no day until a capture gives it one, so it gains the rule in
 * brackets, quoted: `time > 12:04` becomes
 * `time > "12:04[CET-1CEST,M3.5.0,M10.5.0/3]"`, which every function reads on the
 * capture's day at the offset in force there (THE SELECTOR LANGUAGE). A rule
 * that never changes its clock writes its one offset instead, as
 * wz_dissect_selector_bind_in_zone does. A literal that carries an offset or
 * a rule, and an integer of milliseconds, are left as written.
 *
 * A TIME THE CLOCK SKIPS OR REPEATS IS REFUSED, NOT RESOLVED. On the day the
 * clock goes forward the skipped hour is shown by no instant, and on the day
 * it goes back the repeated hour by two; a date in either names no single
 * instant, and picking one would select rows the person who typed it did not
 * mean. Such a date is the refusal `skipped_time` or `repeated_time` with
 * the value's span in the text you passed; write its offset to say which. A
 * clock time is judged per capture, so on a capture whose day skips or repeats
 * it, it is UNDECIDED rather than refused.
 *
 * A rule that does not read is the refusal `zone`, judged after `names_json`
 * and before the selector, a verdict and not an error code, as a table that
 * does not read is `table`. Everything else is wz_dissect_selector_bind's:
 * the document (`selector_bind`, revision 2 for these refusals), every
 * position in the text you passed, and the memory rule. A null `selector`,
 * `tz` or `out`, or text that is not UTF-8, is WZ_DISSECT_ERR_INVALID_ARG and
 * no string. */
int wz_dissect_selector_bind_in_tz(const char *selector, const char *names_json,
                                   const char *tz, char **out);

/* (ABI 52) -- THE SELECTOR A NODE OF THE FIELD DOCUMENT OFFERS: filter by the
 * field it shows, add it to the selector typed, or exclude it.
 *
 * Writing `<selector_path> == <value>` is the selector grammar's work and not
 * yours: which tail of the path to write, how a value of each kind is spelled
 * (the quotes and their escapes, bytes as hex, a zid in zenoh's spelling, a
 * flag as `yes`), and how the sentence joins a selector already typed. A
 * consumer that does it holds a second copy of the grammar. Hand this function the
 * node and the verb instead:
 *
 *   `node`      ONE field object of a field document, as you read it (field
 *               document revision 56 or later, which carries `selector_path`):
 *               {"name":"sn","start":1,"end":2,"selector_path":"Frame.sn",
 *                "kind":"uint","value":9}
 *               Only `selector_path`, `kind` and `value` are read; `fields` and
 *               the span may be there or not.
 *   `verb`      WZ_DISSECT_TERM_FILTER (0), WZ_DISSECT_TERM_ADD (1) or
 *               WZ_DISSECT_TERM_EXCLUDE (2). Any other number is
 *               WZ_DISSECT_ERR_INVALID_ARG and no string.
 *   `selector`  the selector typed, or null or empty for none. FILTER ignores
 *               it. A `node` term in it is kept for wz_dissect_selector_bind.
 *
 * Returns WZ_DISSECT_OK for any readable text and writes a verdict, so the
 * memory rule is wz_dissect_selector_bind's: OK means a string you own, an
 * error means none.
 *
 *     {"document":{"name":"selector_term","revision":1},"ok":true,
 *      "term":"Frame.sn == 9",
 *      "selector":"(kind == put or kind == del) and Frame.sn == 9"}
 *
 * `term` is the node's sentence alone; `selector` is the text to hand the functions:
 * `term` for FILTER (and for ADD with nothing typed), `<typed> and <term>` for
 * ADD, `<typed> and not <term>` for EXCLUDE (`not <term>` with nothing typed).
 * A typed selector whose top level is an `or` is put in brackets.
 *
 * WHAT THE SENTENCE SAYS. Over the record whose tree holds the node it is
 * `yes`, and its exclusion is `no` there; the library's own tests hold that over
 * every node of every record of its test captures and of seeded noise over
 * every message id.
 *
 *   * A node with a value: `<tail> == <value>`.
 *   * A group (`nested`) or a body this build does not walk (`opaque`) has no
 *     value: the sentence is the presence test, `<tail>` alone.
 *   * The tail is the shortest that names the node's field and no other field:
 *     `Frame.sn` stays whole because `sn` also ends `Fragment.sn`, and a record's
 *     field under `Frame.payload` is written from where it is one field
 *     (`Push.put.payload`), which names it under a Frame and alone alike.
 *
 * A refusal carries `"ok":false`, `"refusal"`, a human `"message"`, and the keys
 * the word decides. None is ever written as null; a key a word does not carry is
 * absent:
 *
 *     `node`        the text is not a field object: not JSON, not an object, no
 *                   `selector_path` (a document older than revision 56) or
 *                   `kind`, or a `value` its `kind` does not carry.
 *     `unnamed`     `selector_path` is null: the node is the extension chain or
 *                   a body shown under its entry, and names no field.
 *     `unjudged`    `path`: the node is a field of a scouting datagram, and the
 *                   selector judges no scouting row (they read `unjudged`).
 *     `unwritable`  `path`: the grammar cannot spell the path or the value in
 *                   this build (a path its declared shape does not hold).
 *     `selector`    the selector typed does not compile. `start` and `end` are
 *                   the caret wz_dissect_selector_diagnose would give (its
 *                   `at`), a span of no width.
 *
 * A verb you did not get from these names is WZ_DISSECT_ERR_INVALID_ARG and
 * never a quiet fall back to FILTER: a caller that believes it asked to exclude
 * must not be handed the sentence that selects.
 *
 * @values selector_term refusal
 * @carries selector_term refusal discriminant
 * @unknown TERM caller-supplied */
#define WZ_DISSECT_TERM_FILTER 0
#define WZ_DISSECT_TERM_ADD 1
#define WZ_DISSECT_TERM_EXCLUDE 2
int wz_dissect_selector_term(const char *node, int verb, const char *selector,
                             char **out);

/* (ABI 44) -- EVERY FIELD A SELECTOR CAN NAME, with the operators each one
 * admits and, where its values are a closed set, the words.
 *
 * Complete against this list and check a selector against it before you send
 * it; do not keep your own copy of the vocabulary, which ages the moment the
 * dissection learns a field. The unknown-field refusal names only the few names
 * nearest the one typed: the whole list is here. It takes no input (the list is
 * this BUILD's, not a capture's), returns WZ_DISSECT_OK and a string you free
 * with wz_dissect_string_free:
 *
 *     {"document":{"name":"selector_fields","revision":11},
 *      "matches":true,
 *      "fields":[{"name":"key","operators":["==","!=","in","contains","matches"]},
 *                {"name":"dir","operators":["==","!=","in"],"words":["a","b"]},
 *                ...],
 *      "paths":[{"path":"Push.qos.priority","kind":"label","len":false,
 *                "operators":["==","!=","in","contains","matches"],
 *                "words":["Control","RealTime",...,"Background"]},
 *               {"path":"Push.put.payload","kind":"bytes","len":true,
 *                "operators":["==","!=","in","contains","matches"]},
 *               ...],
 *      "renamed":[]}
 *
 *   `matches`    whether this build compiles `matches` patterns (the library's
 *                `filter-regex` feature). Where it is false, NO operator list
 *                carries `matches`, so offering what the lists offer offers
 *                nothing the parser refuses.
 *   `fields`     the fixed fields of THE SELECTOR LANGUAGE's table, in its
 *                order. `words` only for those with a closed set: `dir`, `kind`,
 *                `closed`, `msg`, `link`, `zenoh`, and the four `e2e` fields.
 *   `paths`      every path into a record's dissection, written from its
 *                message root. A selector may write any tail of one. `kind` is
 *                the dissection's own kind word and DECIDES the object: a
 *                `label` carries `words`, the closed set it is one of, and no
 *                other kind carries `words` at all. `len` says whether len()
 *                reads the field (its wire width in bytes; for a text, UTF-8
 *                bytes and not characters). `operators` never lists `not in`,
 *                which every `in` admits, nor the presence test, which every
 *                path admits.
 *   `renamed`    (revision 5) every rename of a path since paths were first
 *                published, oldest first: {"from":<full path before>,
 *                "to":<full path now>,"since":<the field document revision
 *                whose shape first carried "to">}. Empty today. A PATH ONCE
 *                PUBLISHED IS NEVER TAKEN BACK: a saved selector that writes a
 *                former name, or any tail of one, is read as the field it names
 *                now and keeps selecting what it selected, so a stored filter
 *                does not break when a name moves. Rewrite the text you store
 *                by this list when you want it spelled as today; you need not.
 *                The library holds itself to the rule: every path, kind and
 *                label word it has published is in a registry that only grows,
 *                and a test refuses a shape that drops one without a rename. A
 *                field whose kind changes takes a new name, so a former name
 *                never becomes a comparison of another kind. The first rename
 *                moves this document's revision, which pins the entry's keys.
 *
 * The same network message appears under its own root (`Push...`) and under a
 * Frame's batch (`Frame.payload.Push...`); a record term reads the first, and
 * both are listed because a tail matches either.
 *
 * @values selector_fields kind
 * @carries selector_fields kind discriminant */
int wz_dissect_selector_fields(char **out);

/* ABI revision 5 -- THE FIELD LAYER: every message in the capture,
 * dissected into the byte ranges it was decoded from.
 *
 * The summary above tells you to "walk the flows, then expand the messages
 * you want" with wz_dissect_transport_message. That walk was not possible:
 * the summary reports per-flow frame COUNTS, and a stream message's bytes
 * live in the REASSEMBLED per-direction stream, which exists only inside
 * this library -- so a caller holding the capture file cannot slice one out.
 * This call does the walk where the reassembly is and hands back the trees.
 *
 * Spans inside a tree are MESSAGE-RELATIVE. Where the message sits is on the
 * row: a stream row carries `message_at`, a byte offset into that
 * direction's retained stream, so a span added to it is a capture
 * coordinate; a datagram row carries `packet`, an INDEX, which must not be
 * added to anything. `offset_space` says which -- they are small numbers all
 * round and cannot be told apart by looking.
 *
 * Every row is a tree OR a `declined` string with the reason. The walk is
 * checked against the session that framed the message, so a coordinate that
 * does not name the message the session framed yields a refusal rather than
 * a confident tree about other bytes. A message whose body was let go of to
 * stay inside the byte ceiling declines too, and says so: since field-document
 * revision 104 (row-facts 45) `declined_by` stands beside every `declined`,
 * `retired` for that cause and `null` for any other. `retired` is one word in
 * every document: `undecided_by` of a selection and `state` of a field-values
 * record say the same thing with it. Such a row is a loss of this reader and
 * says nothing against the capture. A datagram row is read out of the container
 * you hand in, so it has its walk whatever the handle let go of, but for the row
 * that completed a message joined out of fragments, which declines.
 *
 * @values fields declined_by
 *
 * max_messages_shown_per_flow: 0 is UNBOUNDED, matching the command line's
 * default, and a capture holds an unbounded number of messages -- pass a
 * bound if you have a screen to fill. Each flow reports `shown` and
 * `omitted`, so a held-back listing is never mistaken for a capture that
 * ended. `capture_reread` reports whether the datagram half could read the
 * file a second time, which it must do to reach a datagram message's bytes.
 *
 * SUBSUMED BY wz_dissect_pcap_fields_where_limited -- ABI revision 17 moved this line,
 * because a function has ONE current shape and the field family's moved on. That
 * function takes the DISSECTION ceiling this one has no way to state (the bound
 * here trims the listing after the whole walk is already built) AND a
 * selector, so it answers this question and two more. Kept and still
 * linkable.
 *
 * @bound max_messages_shown_per_flow trims-output -- the whole walk is paid
 * for and only the DOCUMENT is shortened; each flow's `shown` and `omitted`
 * report the trim. (The old spelling promised a ceiling
 * this argument has never enforced.) */
int wz_dissect_pcap_fields(const unsigned char *bytes, size_t len,
                           size_t max_messages_shown_per_flow, char **out);

/* ABI revision 6 -- THE FIELD LAYER WITH THE APPLICATION PAYLOADS DECODED,
 * under a mapping you declare.
 *
 * The command line decoded payloads first, and this ABI could
 * not: the decoders lived in that binary, which this library must not depend
 * on. They moved beside the map; this is the function.
 *
 * declarations: one per line, NUL-terminated, in the spelling the command
 * line's two flags already write --
 *
 *     demo/temp=protobuf         a format rule: which decoder reads this
 *                                topic's payload
 *     demo/temp:1=temperature    a field name: protobuf's wire format
 *                                carries none, so a deployment that has a
 *                                schema declares it
 *     #profile=c:u16be,f:u8      a format DEFINITION: a record this
 *                                library does not carry, described so a rule
 *                                can name it like any other format
 *     #demo-a={...}              field-document revision 34 -- an end-to-end
 *                                protection PROFILE: the JSON description
 *                                wz_dissect_e2e_open takes, on ONE line,
 *                                registered under a name that must be its
 *                                own `name`. A value that opens with a brace
 *                                is a profile; a record layout never does.
 *     demo/pose=demo-a           a rule that names a profile: the frames
 *                                published under this key are read and judged
 *                                under it (the `e2e` block described above)
 *     demo/pose=demo-a@pkg.Pose  the same, naming the BODY SCHEMA the bytes
 *                                after the header are an instance of. It is
 *                                carried to the row as `body_schema`, and the
 *                                body is READ by it when the text also
 *                                carries the schema's files (the next two
 *                                lines); the `message` of
 *                                wz_dissect_e2e_wrap's `@body` member and of
 *                                wz_dissect_e2e_open_body's description is the
 *                                same name
 *     #@pose.proto="syntax ..."  field-document revision 57 -- a .proto FILE:
 *                                `#@`, the name other files import it by,
 *                                and the file's text as ONE JSON string, so
 *                                the line stays a line.
 *                                wz_dissect_declarations_from_proto writes
 *                                these lines for you
 *     demo/pose=protobuf@pkg.Pose  a protobuf rule naming the message the
 *                                payload is an instance of: the payload is
 *                                READ by the types the declared files give
 *                                it instead of walked by the wire
 *     #@std_msgs/msg/String.msg="string data"
 *                                a ROS message DEFINITION, declared as a
 *                                .proto file is; its name says what it
 *                                defines (see READING CDR below)
 *     demo/chatter=cdr@std_msgs/msg/String
 *                                a CDR rule: the payload is READ as an
 *                                instance of that ROS type
 *
 * READING BY THE SCHEMA, at field-document revision 57. The files are read
 * together, once per call, when the first rule naming a message is installed;
 * a file may import one declared anywhere in the text, and the same file
 * declared twice with the same text is one declaration. A rule is REFUSED
 * (WZ_DISSECT_ERR_DECLARATION, and wz_dissect_declarations_diagnose says why)
 * when the text carries schema files and none defines its message, when the
 * name is an enum's, when the files are not a schema the reader accepts (the
 * message names the file and line), or when `@` follows a format that reads
 * no schema (`json@...`). A text that carries NO schema file and a rule that
 * names a message installs as a profile rule always has: the name is
 * carried, the payload is walked by the wire, and the row says so.
 *
 * READING CDR BY A ROS DEFINITION. A ROS 2 publisher's payload is CDR, which
 * says nothing about its own fields, so it is read only by the definition of
 * its type. A definition is the type's `.msg` file, or a service's `.srv`
 * file, as ROS installs them (`share/<package>/msg/<Type>.msg`): the source a
 * person has at hand, where the generated `.idl` adds nothing the wire needs.
 * Each is declared on one line, `#@<name>="<text>"`, the text one JSON
 * string, and its NAME says what it defines: `<package>/msg/<Type>.msg` the
 * type `<package>/msg/<Type>`, and `<package>/srv/<Type>.srv` the two types
 * a service's samples carry, `<package>/srv/<Type>_Request` and
 * `<package>/srv/<Type>_Response`, with the two types rosidl derives from them:
 * `<package>/srv/<Type>_Event`, the message a service's introspection
 * publishes (`info`, a `service_msgs/msg/ServiceEventInfo`, then `request`
 * and `response`, each a sequence of at most one), read like any message, and
 * `<package>/srv/<Type>` itself, which is never a payload and has a type hash.
 * A field naming another type (`geometry_msgs/Point`, or `Point` within the
 * file's own package) is found among every declared definition, wherever in
 * the text it is. Constants, defaults and comments are passed over, as
 * nothing of them is on the wire. `builtin_interfaces/msg/Time` and
 * `service_msgs/msg/ServiceEventInfo`, which ROS fixes and every service's
 * event names, are defined by this library: declare them or not, and a
 * declared one that defines other fields is refused.
 *
 * An ACTION is declared by its `.action` file,
 * `#@<package>/action/<Type>.action="..."` (its goal, a line `---`, its
 * result, a line `---`, its feedback), and defines, every name under
 * `<package>/action/`, what rosidl derives from it: `<Type>_Goal`,
 * `<Type>_Result` and `<Type>_Feedback` as written; `<Type>_SendGoal_Request`
 * (`goal_id`, a `unique_identifier_msgs/msg/UUID`, then `goal`) and
 * `<Type>_SendGoal_Response` (`accepted`, a `bool`, then `stamp`, a
 * `builtin_interfaces/msg/Time`); `<Type>_GetResult_Request` (`goal_id`) and
 * `<Type>_GetResult_Response` (`status`, an `int8`, then `result`); the two
 * services' `_Event` messages; `<Type>_FeedbackMessage` (`goal_id`, then
 * `feedback`), what an action's feedback topic carries; and the types that
 * are hashed and never a payload, `<Type>_SendGoal`, `<Type>_GetResult` and
 * `<Type>`. `unique_identifier_msgs/msg/UUID` (`uint8[16] uuid`) is defined
 * by this library as the two above are. So
 * `demo/goal=cdr@<package>/action/<Type>_SendGoal_Request` reads a goal.
 *
 * (Declaration-verdict revision 6) A definition file is read when its line is
 * declared, so one that cannot be read refuses the text at its own line
 * (WZ_DISSECT_ERR_DECLARATION; wz_dissect_declarations_diagnose names the
 * file and line), whether or not a rule names one of its types. It used to
 * install until a rule did.
 *
 * `<keyexpr>=cdr@<package>/msg/<Type>` reads the key's payload as that type.
 * The rule is REFUSED (WZ_DISSECT_ERR_DECLARATION) when the text declares no
 * definition file, when a definition cannot be read (the message names the
 * file and the line), when the type, or a type one of its fields names, is
 * defined by none, when a type contains itself, and for a bare `cdr`. The
 * `.proto` files of the same text are read by their own reader, unaffected.
 *
 * The bytes are plain CDR (XCDR version 1), what ROS 2 publishers send: the
 * four-byte encapsulation header, `00 01` little-endian or `00 00`
 * big-endian, then the fields in order, each primitive aligned to its size
 * from the end of the header. A `decoded` block names `format` `cdr`,
 * `schema` the type, `typed` true, and its `fields` start with the message
 * itself at path `$` (its `type` the type's name), then a row per field
 * under its parent's path by NAME (`$.pose.position.x`), its `name` the
 * definition's, its `type` as the definition spells it (`float64`,
 * `string<=8`, `geometry_msgs/msg/Point[3]`). An array or a sequence is a
 * row, `typed_value` `null`, with each element a row under it by index
 * (`$.points.0`), except a run of `uint8`, `byte` or `char`, which is one
 * row whose `typed_value` is its bytes in base64. A message with no fields
 * holds the one `uint8` rosidl gives it, `structure_needs_at_least_one_member`.
 * `typed_value` follows the mapping above (an integer past 2^53 - 1 as its
 * digits in a string). Spans count from the payload's first byte, the header
 * included.
 *
 * Where the definition and the bytes disagree the block is `refused` and its
 * `why` names the field's path and the byte: the payload ending inside a
 * field, a string not NUL-terminated or not UTF-8, a string or a sequence
 * longer than its bound, a count the bytes left cannot hold, a `bool` other
 * than 0 or 1, more bytes after the message than the three of padding a
 * serializer may append, and (at byte 0) an encapsulation identifier that is a
 * parameter list of XCDR version 1 (`PL_CDR`, 0x0002 and 0x0003) or that no
 * CDR representation has.
 *
 * PAST XCDR VERSION 1. The encapsulation identifier is read, and the three
 * representations of XCDR version 2 (XTypes 1.3) are read as well:
 * `PLAIN_CDR2` (0x0006 big-endian, 0x0007 little-endian), `DELIMITED_CDR2`
 * (0x0008, 0x0009) and `PL_CDR2` (0x000a, 0x000b). In all three an 8-byte
 * primitive aligns to 4, not 8, and an array or a sequence whose elements are
 * not primitives (strings, wide strings, messages) is preceded by a DHEADER,
 * a 4-byte count of its bytes, which must count them exactly. A ROS definition
 * declares no extensibility, so the identifier is taken as the writer's
 * statement of it and applied to EVERY structure of the payload, nested ones
 * included: under `PLAIN_CDR2` a structure is its members (final); under
 * `DELIMITED_CDR2` a DHEADER precedes each structure (appendable), members a
 * newer definition appended are passed over to the end it counts, and members
 * that run past it are refused; under `PL_CDR2` (mutable) a DHEADER precedes
 * each structure and an EMHEADER each member, naming it by its member id, its
 * place in the definition from 0. Members are then read in the order they
 * arrive; an id the definition has no member for is passed over unless its
 * must-understand flag is set, which is refused, as is a member that appears
 * twice or one that reads a length other than its EMHEADER gives; a member
 * that does not appear has no row. Rows and spans are as above in every
 * representation; a structure's row spans from its first member's first byte,
 * its headers not included.
 *
 * A `wstring` is read as rmw_zenoh's Fast-CDR type support writes it: a
 * 4-byte count of UTF-16 code units, then each code unit as a 4-byte unsigned
 * integer, with no terminator; its `typed_value` is the text. A bounded
 * `wstring<=N` holds at most N code units. A code unit above 0xFFFF and a
 * surrogate that is not half of a pair are refused, `why` naming the field
 * and the code unit's byte, as is a wide string longer than its bound or one
 * whose count the bytes left cannot hold.
 *
 * THE TYPE HASH (field-document revision 84, row_facts 24). A `cdr` rule's
 * `decoded` block carries `type_hash`, the type's RIHS01 hash as rosidl
 * computes it and a ROS 2 key carries it beside the type name
 * (`RIHS01_` and 64 lowercase hex digits): SHA-256 over the type's canonical
 * description, which holds every field's name, type number, capacities and
 * nested type, of the type and of every type it reaches, defaults, constants
 * and comments excluded. Compare it with the hash in a publisher's key: a
 * different hash is a different definition, under the same name or not. It is
 * computed for every type a declared file defines, a service's derived and
 * own types included (wz_dissect_declarations_diagnose lists them per file).
 *
 * A `decoded` block then carries
 *
 *     `typed`   true when the fields were read by a type: a body schema whose
 *               files are declared, a described record (#name=layout), or
 *               (field-document revision 82) a `json`, `cbor` or `text`
 *               reading, whose wire says each value's type
 *     `schema`  the body schema the rule names, or `null`. With `typed` it
 *               tells three cases apart: none named; named and read; named
 *               and not read, because the text carries no schema file
 *     `type_hash`  (field-document revision 84) the body schema's type hash
 *               where one is computed: the RIHS01 hash of a `cdr` rule's ROS
 *               type, written after `schema`; `null` for every other
 *               reading
 *
 * and every entry of its `fields`
 *
 *     `type`         the schema's scalar keyword (`sint32`), an enum's or a
 *                    message's full name, `map<K, V>` for a map entry, or a
 *                    described record's type (`u16le`)
 *     `typed_value`  the value in protobuf's JSON mapping, as
 *                    wz_dissect_e2e_open_body writes it: a number (its digits
 *                    in a string past 2^53 - 1), "NaN", "Infinity" and
 *                    "-Infinity", true or false, a string, standard base64
 *                    for bytes, an enum value's name (its number when the enum
 *                    names none)
 *     `enum_number`  an enum value's number, beside its name
 *
 * each `null` where it does not apply: a message and a map entry have a type
 * and no value (their fields are the entries after them, a path deeper), a
 * field the schema does not know has neither, and every field walked by the
 * wire has none of the three. `value` KEEPS ITS MEANING, the text a person
 * reads (`-3` where the wire walk says `varint 5`): read a number from
 * `typed_value` and never parse `value`. Read by a schema, a packed run is one
 * entry per element under one `path`, a map entry holds `key` (`.1`) and
 * `value` (`.2`), and `name` is the schema's, unless a field-name line names
 * the path. An empty payload is a message whose every field is absent and
 * decodes to no fields; bytes that are not the message are a `refused` block
 * whose `why` names the schema field and the byte.
 *
 * A profile rule competes with the other rules like any rule: the first one
 * that covers a key decides, so a `json` rule ahead of it keeps that key out
 * of the block. The body after the header is also walked as protobuf, so
 * `payload_decode` shows its fields (spans in payload coordinates). A profile
 * is registered ONCE per call, with the declarations text every function below
 * takes, and its judgement state lives for that call: pass the same text to
 * every call of a live handle.
 *
 * THE DEFINITION IS WHY THIS FUNCTION TAKES TEXT AND NOT A FUNCTION POINTER.
 * A deployment with its own profile table used to have to build this
 * workspace to see its own payloads; the obvious remedy -- register a decoder
 * callback -- would have voided the memory rule at the top of this header,
 * which says no callbacks run. Data can be versioned, diagnosed before there
 * is a capture, and refused by line. Code cannot.
 *
 * A layout is `<name>:<type>` items separated by commas, read in order from
 * byte zero. Types are fixed-width integers and floats with their endianness
 * in the spelling, `bytesN` for N raw bytes, and `rest` -- legal only last --
 * for a variable tail. Ask wz_dissect_readable_surfaces for the spellings
 * this build reads rather than copying a list into your own notes. A field's
 * declared NAME is the path it is reported under.
 *
 * Bytes the layout does not account for are a FINDING and not a quiet
 * success: a short description over a long record decodes every field it
 * names and none of them are wrong, which is the worst way to be looking at
 * the wrong record.
 *
 * A definition may appear before or after the rules that use it, and it may
 * not take a name this build already ships -- redefining one would change
 * what every other config file's rules mean on this run alone.
 *
 * A topic whose own name carries `:` or `=` (or a leading `#`) is written
 * with a backslash before it.
 *
 * Patterns are zenoh's own keyexpr dialect, so a wildcard chunk covers a
 * subtree -- deliberately not spelled here, because that token cannot be
 * written inside a C block comment. ONE dialect for both surfaces, so a rule
 * tried in a terminal and then moved into a config file is not re-spelled.
 * An EMPTY text declares nothing, which makes this the same question
 * wz_dissect_pcap_fields answers.
 *
 * A declaration this build cannot install -- an unknown format name, a
 * pattern this build's matcher has no arm for, a line that is not a
 * declaration -- returns WZ_DISSECT_ERR_DECLARATION and no document. Not
 * skipped: a map quietly smaller than the text that built it leaves a reader
 * blaming the traffic for their own rule.
 *
 * Every walked row gains `payload_decode`, an object whose `state` is
 * `decoded`, `refused`, `encoding_mismatch`, `no_rule`, `segment_piece`,
 * `keyexpr_unresolved`, `not_on_the_wire` or `no_payload`. The last three are
 * ANSWERS, not
 * omissions: a rule that
 * never fired and a rule that fired and found nothing send you to opposite
 * places, and `keyexpr_unresolved` is the ordinary shape of a capture that
 * began after the declarations went past. A decoded field's start/end are in
 * the MESSAGE's coordinate space, like every other span on the row.
 *
 * `not_on_the_wire` is the eighth state, and it
 * exists because the seventh was giving a FALSE answer in its place. A record
 * whose payload slot holds an SHM descriptor refers to data shared out of
 * band, so this capture never held it; that used to be reported as
 * `no_payload`, which is not a silence but a confident wrong statement about a
 * record that does carry a payload slot. It additionally carries
 * `descriptor_bytes`, an integer: the descriptor's own length, which is the
 * one quantity this plane genuinely has. Nothing is claimed about the data --
 * no decode, no corroboration, no refutation -- because it was never seen.
 *
 * `segment_piece` is the ninth state, at field-document revision 59: a segment
 * rule covers the key and its profile recognised the payload as a PIECE of a
 * message its sender split over several samples. The key's format rule is not
 * applied, because these bytes are a header and a chunk and not the message it
 * describes. It carries `keyexpr`, `matched_rule` (the segment rule, its
 * `index` counting the segment rules) and `profile`. The message is read once
 * its pieces are joined: on the `carried` entry of the piece that completed
 * it, under `segment.joined.payload_decode` (see the `segment` block below).
 * Since revision 100 a piece of a described transfer reads so too, its
 * `matched_rule` a transfer rule and its `profile` the protocol; its message is
 * under `transfer_message.joined.payload_decode`.
 *
 * It is reported whether or not the reader declared any format. The fact does
 * not depend on the rules, so it is not gated behind them: a consumer that
 * declared no payload mapping still gets this state, where every other
 * non-`decoded` state above presupposes a rule.
 *
 * @values fields state
 *
 * `encoding_mismatch` is the sample's OWN declared encoding
 * disagreeing with the rule, and it carries `declared` rather than `why`.
 * Told apart from `refused` because the two send you to opposite places:
 * that one says the bytes are not this format, this one says the bytes are
 * exactly what their publisher said and the MAPPING is wrong. Folding the
 * two would send an operator to a wire with nothing to answer for.
 *
 * `encoding_mismatch` additionally carries
 * `declaration_checked`, a boolean, and it is the difference between a
 * finding and a default. `true` means the bytes were inspected and they bear
 * the publisher's label out, so the mapping really is the thing that is
 * wrong. `false` means the label is BINARY or unknown -- `application/cdr`,
 * which is what every ROS 2 publisher declares -- so nothing could weigh it
 * and the veto is this reader's policy rather than a measurement. The
 * outcome is the same either way and the warrant is not: an operator whose
 * CDR traffic is being withheld under a protobuf rule can now see that
 * nothing checked the label it is being withheld on. An ADDED key, so a
 * consumer that does not read it is unaffected.
 *
 * A `decoded` block additionally carries `despite_encoding`: the
 * name the publisher declared when the rule was applied OVER that
 * declaration, and `null` on an ordinary decode. It is non-null exactly
 * where the publisher's own bytes refute its own label -- your rule was
 * right and the topic is mislabelled -- because a declaration this reader
 * can prove false must not veto the rule. Always present, never omitted: a
 * consumer that had to test for the key would read its absence as "nothing
 * was overridden", which is the assumption the field exists to stop.
 *
 * READ BY THE SAMPLE'S OWN ENCODING (field-document revision 82, row_facts
 * 22). A rule whose format is the word `encoding`,
 *
 *     demo/sensor=encoding       an ENCODING RULE
 *
 * reads a sample by the built-in its declared encoding names: `json` for
 * `application/json` and `text/json`, `cbor` for `application/cbor`,
 * `protobuf` (the walk of the wire) for `application/protobuf`, and `text`
 * for `text/plain`, `zenoh/string` and every other entry of the encoding
 * table whose bytes are UTF-8 text. It is consulted ONLY for a key no other
 * rule covers, in whichever order the lines are written: your rule for a key
 * is your statement about it and always wins, and a label that vetoes your
 * rule is not overridden by it. A sample that declared no encoding, an id
 * this build cannot name, or an encoding no built-in reads (`zenoh/bytes`,
 * `application/octet-stream`, `application/cdr`) is `no_rule` under it.
 * Nothing is read by its encoding without such a line, as nothing is decoded
 * without a rule; one line whose pattern covers every key turns it on for a
 * whole capture. The word is not a format: a definition may not take it, and
 * wz_dissect_readable_surfaces does not list it.
 *
 * Every `decoded` and `refused` block carries, after its other keys,
 *
 *     `chosen_by`        `rule` when a rule covering the key named the
 *                        format; `encoding` when an encoding rule read the
 *                        sample by its declared encoding, `matched_rule`
 *                        then naming the encoding rule
 *     `encoding_schema`  the schema suffix of the sample's declared encoding
 *                        (what follows its `;`, as `pkg.Reading` in
 *                        `application/protobuf;pkg.Reading`), the name a
 *                        publisher gives its message type; `null` when it
 *                        declared none, or one that is not UTF-8 (the carried
 *                        entry's `payload.schema_hex` holds that one)
 *
 * The `text` format reads a payload as one UTF-8 string: one field, path `$`,
 * its `value` the text quoted, its `type` `string` and its `typed_value`
 * the string. Bytes that are not UTF-8 are a `refused` block whose `why`
 * names the first byte that is not; an empty payload is the empty string.
 *
 * TYPED JSON AND CBOR, at the same revision. A `json` or `cbor` decoding is
 * `typed`, and every entry of its `fields` carries `type`: `object`,
 * `array`, `string`, `number`, `bool` or `null` for JSON; for CBOR
 * `number` (an integer or a float), `string`, `bytes`, `array`, `map`,
 * `tag`, `bool`, `null`, `undefined` or `simple`. An entry holding one
 * value carries it as `typed_value` in the mapping a schema's typed value
 * uses: a number (its digits in a string past 2^53 - 1; "NaN", "Infinity" and
 * "-Infinity" for a CBOR float that is one), a string, true or false, null,
 * and standard base64 for CBOR bytes. A container, a tag, an indefinite-length
 * CBOR string, `undefined` and an unassigned simple value have a `type` and
 * a `null` `typed_value`. Plot a JSON or CBOR leaf from `typed_value` as
 * you would a schema's, and never parse `value`.
 *
 * @values fields chosen_by
 *
 * WHICH RULE WON, at field-document revision 28. The states that asked your
 * rules (`decoded`, `refused`, `encoding_mismatch` and `no_rule`) carry
 *
 *     `matched_rule`  {"index":N,"pattern":"..."}, or `null` in `no_rule`
 *
 * The rules are tried in the order you declared them and the FIRST that covers
 * the key wins. `index` is that rule's position among the format rules, from
 * 0, in that order, and `pattern` is its key expression as you mean it (quotes
 * removed). It is NOT a line number: a field-name declaration or a format
 * definition between two rules does not move it. wz_dissect_declarations_diagnose
 * reports the same number as `rule_index` on the line that installed the rule,
 * so a row joins to its line by equality. Two overlapping rules of one format
 * gave byte-identical rows in either order, and a row could not say which had
 * decided it. `null` in `no_rule` is "no rule won", written where the winner is
 * read from; the four states that never asked the rules (`keyexpr_unresolved`,
 * `no_payload`, `not_on_the_wire` and `no_rules`) carry no `matched_rule` at
 * all. Each entry of `payload_mapping` and `payload_refusals` carries the same
 * object, so the rule a finding says to fix is named.
 *
 * HOW A DECODED FIELD IS NESTED, at the same revision. Each entry of a
 * `decoded` block's `fields` also carries
 *
 *     `depth`   0 for a top-level field, 1 for one inside it, and so on
 *     `parent`  the `path` of the field it is nested in, or `null` at depth 0
 *
 * so a consumer drawing a tree never reads the path grammar to indent one. A
 * protobuf message has no root row, so its first-level fields are depth 0; a
 * JSON or CBOR document is rooted at `$`, so the document's own row is depth 0
 * and its members depth 1. Where a field repeats, every occurrence reports the
 * same `path` and the same `parent`; the spans tell them apart.
 *
 * The document additionally carries `payload_mapping`, a
 * top-level array summarising what your rules MET. Both findings above are
 * per message, and a capture where one mapping is wrong for every sample on a
 * topic reports it once per row -- in the listing you bound because it is
 * that long. Each entry is one (`keyexpr`, `format`, `declared`) triple with
 * `samples`, and `wrong` says which side to go fix:
 *
 *     `rule`         the publisher declared an encoding your decoder is not
 *                    for AND its bytes bear that out, so nothing was decoded
 *                    and your rule is what is wrong
 *     `publisher`    its declaration contradicts your rule and its own bytes
 *                    refute the declaration, so the rule won, the fields are
 *                    good, and the topic is mislabelled
 *
 * @values fields wrong
 *
 * `note` carries the same sentence the command line prints, so a consumer
 * that only forwards findings does not have to compose one. Always present,
 * empty array when nothing is misbound -- the same rule despite_encoding
 * follows, for the same reason. The tally counts the messages this listing
 * WALKED, so a bound you passed bounds it too; each flow's `omitted` is what
 * makes that legible. The SET is complete for what was walked.
 *
 * And `payload_refusals` beside it, the THIRD finding: a rule
 * that was actually applied and whose decoder then REFUSED the bytes. Neither
 * side is caught out by the other there, so it is not a misbinding and does
 * not appear in the array above; until this round it existed only per message,
 * once per row in a listing you bound because it is that long. Each entry is
 * one (`keyexpr`, `format`) pair with `samples`, one sample's reason as
 * `example`, a `note`, and `under` -- what the publisher had said, which is
 * what decides where to look:
 *
 *     `corroborated`  the publisher declared an encoding your rule IS for and
 *                     the decoder still refused; both claims agree and the
 *                     bytes are the odd one out, so look at the capture
 *     `unclaimed`     nothing was declared that this reader could weigh, so
 *                     your rule is the only claim and the traffic contradicts
 *                     it; check the rule first
 *     `refuted`       the publisher declared something its own bytes refute,
 *                     your rule was applied over that label, and it refused
 *                     too -- both are wrong about this traffic
 *
 * @values fields under
 *
 * Always present, empty array when nothing refused, and bounded by the same
 * walk: `payload_mapping_counts_exact` covers BOTH tallies, because being a
 * floor is a property of the walk rather than of either finding.
 *
 * SUBSUMED BY wz_dissect_pcap_fields_where_limited -- ABI revision 17 moved this line
 * for the reason the one above it moved: the family has one current shape.
 * That function takes the same declarations text, the dissection ceiling, and a
 * selector, so it is this call with the things it cannot say. Kept and still
 * linkable.
 *
 * @bound max_messages_shown_per_flow trims-output -- as above: the walk is
 * paid for in full and `shown`/`omitted` report what the document left
 * out. */
int wz_dissect_pcap_fields_with_payloads(const unsigned char *bytes, size_t len,
                                         size_t max_messages_shown_per_flow,
                                         const char *declarations, char **out);

/* ABI revision 10 -- THE FIELD LAYER UNDER A CEILING, with both of its
 * other axes as arguments.
 *
 * The summary has had a bounded form since ABI 2 and the census since ABI 7.
 * The field layer had none, and it is the plane that walks EVERY MESSAGE of
 * the capture -- so it is the one a live tap can least afford unbounded.
 * max_messages_shown_per_flow is not a ceiling: it trims the OUTPUT after the whole
 * dissection has been built, so asking for ten messages still costs you the
 * whole file.
 *
 * ONE function and not two more twins, on the shape
 * wz_dissect_pcap_census_where_limited settled: an EMPTY declarations text
 * declares nothing, so ("", NONE) is wz_dissect_pcap_fields and
 * (text, NONE) is wz_dissect_pcap_fields_with_payloads. Both of those stay
 * exported -- a symbol this ABI has published is one you may already link.
 *
 * limits is WZ_DISSECT_LIMITS_NONE or WZ_DISSECT_LIMITS_LIVE_TAP. An unknown
 * value is WZ_DISSECT_ERR_INVALID_ARG and never a quiet fall back to
 * unbounded.
 *
 * The field document gained `dropped_by_limits` in the same round -- the same
 * five counters the summary's health object and the census document carry --
 * so a listing made short by an evicted flow says so instead of reading like
 * a capture that ended. Present with every counter zero when no ceiling was
 * asked for, so "no caps" and "caps that did not bite" are distinguishable.
 *
 * THE TWO BOUNDS ON THIS FUNCTION ARE NOT THE SAME KIND, which is the whole
 * reason it takes both:
 *
 * @bound max_messages_shown_per_flow trims-output -- the DOCUMENT is
 * shortened after the walk; `shown`/`omitted` report it.
 * @bound limits work-ceiling -- the WALK is bounded; dropped_by_limits
 * reports it.
 *
 * SUBSUMED BY wz_dissect_pcap_fields_where_limited -- that function takes a
 * SELECTOR beside everything this one takes, so it answers this question and
 * one more: which of the rows a reader asked for actually matched. This
 * symbol is kept, not withdrawn: a published symbol is one a consumer
 * already links. New code should reach for the current shape.
 * (Checked against the library's own list of its functions and their successors,
 * so this line cannot go stale unnoticed.) */
int wz_dissect_pcap_fields_limited(const unsigned char *bytes, size_t len,
                                   size_t max_messages_shown_per_flow,
                                   const char *declarations, int limits,
                                   char **out);

/* ABI revision 17 -- THE FIELD DOCUMENT OVER THE MESSAGES A SELECTOR PICKS,
 * with each row saying which way it went.
 *
 * The join of the two functions above it. The census functions took a selector and
 * answered with COUNTS; the field functions emitted rows and took none. A
 * consumer wanting "show me the messages this selector matches" had one
 * option left, which was to take every row back and apply the selector again
 * on its own side -- a second implementation of this library's selector
 * language, living in the caller, disagreeing with this one eventually.
 *
 * Given a selector, each message object gains a "selected" key with ONE OF
 * FOUR WORDS, and they are four because two of them would otherwise be one:
 *
 *   `yes` / `no`  the row's records were judged and folded. Any match makes
 *                 the row a match; all misses make it a miss.
 *   `undecided`   records were judged and this capture does not carry what
 *                 deciding needs -- a keyexpr that never bound, an absent
 *                 clock, a body the byte ceiling took before the selector was
 *                 first asked. For that last cause, and no other, a row of the
 *                 selection documents has `undecided_by` `retired` after its
 *                 `selected` (selection revision 10, selection_since 8), and a
 *                 row of these its `declined_by`: the message was in the
 *                 capture and this reader no longer has it, so a later look at
 *                 it here will not decide either.
 *   `unjudged`    the row's message did not decode, so it carries nothing a
 *                 term can read; and EVERY row, whatever it carries, when the
 *                 selector is AMBIGUOUS in this capture (see THE SELECTOR
 *                 LANGUAGE): a `zid` prefix that begins two or more of its zids
 *                 has no meaning to judge a row by.
 *
 * EVERY OTHER ROW IS JUDGED (since field-document revision 40, selection
 * revision 6, selection_since revision 4; before them the rows below read
 * `unjudged` under every selector). A row that carries NO RECORD -- Init, Open,
 * Close, KeepAlive, Join, a Fragment, a transport Oam, and inside a Frame a
 * Declare, an Interest or a network Oam -- answers its own facts (dir, zid,
 * time, elapsed, offset, msg, the endpoints, the ports, link, flow, packet, and
 * the paths into its own dissection) as a record does, and a term ABOUT A
 * RECORD (key, kind, bytes, value, delay, the outcome terms) as a field it does
 * not carry: `no`, and `yes` under `!=` or `not`. So `kind == put` is `no` on a
 * Declare's row and `msg == Declare` is `yes` there. A batch whose walk stopped
 * part way adds one undecided record to its row: the bytes after the stop may
 * hold the record asked for. A path into the dissection of a transport message
 * on a DATAGRAM flow (an Init over UDP) is undecided: this library does not
 * keep a datagram's bytes, the caller does.
 *
 * A caller asking "why did my selector miss this" must be able to tell the
 * last two apart, because only "undecided" is about the selector. The one
 * `unjudged` that is about the selector too is the ambiguous one, and the
 * selection document names it in `ambiguous_zid_prefixes`.
 *
 * WHAT A ROW'S `kind` IS (since field-document revision 27 and
 * selection-document revision 2; before them the rows named below read
 * `unjudged` under every selector). The selector's kind words are put, del,
 * query, reply and err, and a row's kind is the kind of what it carries:
 *
 *   Push           put or del, by its body.
 *   Request        its body's kind. Upstream Zenoh's request body is a query
 *                  and nothing else, so this is `query`; a Request this
 *                  library decodes with a put or a del body, which no peer
 *                  sends, takes that kind.
 *   Response       `reply` when it carries a Reply, WHATEVER the reply carries
 *                  (a reply carrying a put is `reply`, not `put`; ask
 *                  `kind == reply and bytes > 0` for the ones with a payload),
 *                  and `err` when it carries an Err.
 *   ResponseFinal  no kind of its own: it FOLLOWS ITS EXCHANGE. It closes the
 *                  Request with the same request id and answers every selector
 *                  as that Request does: `kind == query` is `yes` and
 *                  `kind == put` is `no` when the request was a query, and
 *                  every record term (key, dir, zid, bytes, time, elapsed,
 *                  offset, delay) is the request's, not the close's. Its ROW
 *                  facts (msg, packet, the endpoints) are its own.
 *                  When the capture does not hold the request (it began
 *                  mid-exchange) every record term is `undecided`, never
 *                  `no`, and `dir` is the requester's, the end it travels back
 *                  to (unjudged before the revisions above).
 *
 * A Request and its ResponseFinal are judged as the EXCHANGE they are, once, at
 * its close: the outcome terms (replies, errs, first_reply, completion, closed)
 * decide on those two rows, as they do in the census's exchange plane. On any
 * other row they are `undecided`, because a push has no outcome.
 *
 * WHICH REQUEST A ResponseFinal CLOSED IS SAID ON ITS `carried` ENTRY (since
 * field-document revision 37), whether or not a selector was given. EVERY
 * `carried` entry has a `closes` key, as every entry has a `body`, so the word of
 * `message` decides nothing about which keys arrive. Three answers:
 *
 *     "closes":{"request_kind":"query","request_seq":41,"request_record":0,
 *               "completion_ns":900000}                   paired
 *     "closes":{"request_kind":null,"request_seq":null,"request_record":null,
 *               "completion_ns":null}    not in this capture (an orphan)
 *     "closes":null                          the entry is not a ResponseFinal
 *
 * `completion_ns` (since field-document revision 51) is the request to the
 * final in nanoseconds, null when an end had no clock or the two read backwards.
 *
 * WHICH REQUEST A Response ANSWERED is said the same way, on every entry's
 * `answers` key (since revision 51), with the round trip on the first reply:
 *
 *     "answers":{"request_kind":"query","request_seq":41,"request_record":0,
 *                "first_reply":true,"round_trip_ns":575000,
 *                "since_request_ns":575000}                 the first reply
 *     "answers":{...,"first_reply":false,"round_trip_ns":null,
 *                "since_request_ns":612000}                 a later reply
 *     "answers":{"request_kind":null,"request_seq":null,"request_record":null,
 *                "first_reply":null,"round_trip_ns":null,
 *                "since_request_ns":null}               not in this capture
 *     "answers":null                          the entry is not a Response
 *
 * The first reply is the exchange's first Response (a Reply or an Err), with a
 * clock or not; `round_trip_ns` is null on it when an end had no clock or the
 * two read backwards. Both intervals are the ones the census's `exchanges`
 * distributions take, by the same rule: over a capture whose exchanges all
 * closed and a selector that admits them, the first replies' `round_trip_ns`
 * add up to `first_reply.total_ns` and the finals' `completion_ns` to
 * `completion.total_ns`. A row says its interval as soon as it is read and
 * whatever the selector says; the census counts the completed exchanges the
 * selector admits.
 *
 * `since_request_ns` (since field-document revision 88, row_facts 28) is the
 * request to THIS response in nanoseconds, on every paired response, first or
 * later, a Reply or an Err: on the first it equals `round_trip_ns`, and on a
 * later one, where `round_trip_ns` is null, it says how far into the exchange
 * the response arrived. It is null as `round_trip_ns` is: on the orphan, and
 * when an end had no clock or the two read backwards. The final's
 * `completion_ns` is the request to the final, so a reader holds both ends of
 * the exchange and where each response fell between them.
 *
 * It is on the ENTRY and not the row because a row is a transport message that can
 * batch several records, and `carried` has an entry for each: two finals in one
 * Frame each name their own request. `request_kind` is the request's kind in the
 * selector's words (put, del, query, reply, err; in practice query),
 * `request_seq` is the `seq` of the row that carried the request (null when the
 * caller numbers no rows, a capture function, or that row is no longer held) and
 * `request_record` is the request's place among that row's batched records.
 * The orphan is the census's: the capture began mid-query, or the list was trimmed
 * past the request. It is the exchange plane's own pairing, so `closes` and the
 * census cannot disagree about which request a final closed, and it is the same
 * under every selector, including one that rejects the exchange. A final or a
 * response inside a REASSEMBLED chain (`above_transport.carried`) is paired the
 * same way since field-document revision 52 (it read `null` before): the chain's
 * records belong to the fragment row that completed it, so a request that arrived
 * in a chain is named by that row's `seq`, and `request_record` is its place in
 * that row's `above_transport.carried`. In the whole-document function a held final's `closes`
 * can change between two documents only if its request stops being held (a front
 * trim), and the since function does NOT report that as `revised`: it keeps the
 * pairing across the trim and the row it wrote keeps naming the request (see AFTER
 * A FRONT TRIM at wz_dissect_live_fields_since).
 *
 * THE UNIT OF A TIME TERM IS THE MILLISECOND, and stays it (see "WHEN A RECORD
 * WAS CAPTURED" above): `time`, `elapsed`, `delay`, `first_reply` and
 * `completion` compare against whole milliseconds, each end of an interval
 * truncated to its millisecond before the subtraction, so a term does not read a
 * record's sub-millisecond digits. The census exchange plane's latency objects
 * carry the unrounded figures beside the millisecond ones:
 *
 *     "first_reply":{"count":N,
 *                    "min_ms":N|null,"max_ms":N|null,"mean_ms":N|null,"total_ms":N,
 *                    "min_ns":N|null,"max_ns":N|null,"mean_ns":N|null,"total_ns":N}
 *
 * since census revision 17, and the same for `completion`, in every row and in
 * the totals. The `*_ms` keys are what they were. The `*_ns` keys are the SAME
 * samples measured as the difference of the two ends' nanosecond readings, with
 * nothing truncated, so a round trip of 0.575 ms is `575000` in `total_ns`
 * wherever in a millisecond it fell, where `total_ms` is 1 or 0 by where it
 * fell. `mean_ns` is `total_ns` over `count`, truncated to a whole nanosecond,
 * and is the mean to take: a mean of `*_ms` figures is a mean of whole numbers
 * each wrong by up to a millisecond. They are `null` (and `total_ns` is 0) when
 * nothing was sampled, exactly as the `*_ms` keys are, and they follow the
 * integer rule above. An interval whose reply is stamped before its request
 * inside one millisecond is a 0 ms sample and a 0 ns one; one whose reply reads
 * an EARLIER millisecond than its request is not sampled and is counted in
 * `gaps.non_monotonic`, as it was.
 *
 * THE TWO PLANES AGREE. For any selector, on a capture where each row carries
 * one record, the number of `yes` Request rows is the census exchange plane's
 * `requests` and the number of `yes` ResponseFinal rows is its `completed`.
 * Those are different counts and the rows keep them apart: an exchange the
 * capture never saw close has its Request row and no close row.
 *
 * AN EMPTY SELECTOR IS THE IDENTITY, as it is for every census function: it
 * selects everything and asks nothing, so the document that comes back is the
 * one wz_dissect_pcap_fields_limited returns for the same cap, declarations
 * and limits, byte for byte, and no row carries a "selected" key -- a verdict
 * answers a question and none was asked. Absence of the key is the fourth
 * answer, and it is not the same as "unjudged". Whitespace is the same
 * selector as nothing. (An empty selector once wrote "yes" and
 * "unjudged" on every row, against this paragraph. A test now holds every
 * function this header marks SUBSUMED to the same bytes as its successor.)
 *
 * @values fields request_kind
 *
 * `request_kind` (inside `closes`, since field-document revision 37) is declared
 * as a closed family too: the words of the selector grammar's `kind` field,
 * put, del, query, reply and err, though a request carries a query in practice.
 *
 * @values fields selected
 *
 * The key and its four words are declared from field-document
 * revision 13. Until then they were written and declared nowhere, so a
 * consumer switching on them had no revision to pin -- a closed vocabulary
 * this header had not marked, which the value-vocabulary rule above forbids.
 *
 * The verdict is per ROW and not per record: a row may carry several
 * records, and a reassembled record's span exists only inside this library,
 * so a row per record would have to invent a coordinate for each.
 *
 * `selector` is the same language wz_dissect_pcap_census_where_limited
 * takes, and it is refused the same way -- WZ_DISSECT_ERR_SELECTOR, with
 * wz_dissect_selector_diagnose available to say where. `declarations` and
 * `limits` behave exactly as they do for the function above.
 *
 * @bound max_messages_shown_per_flow trims-output -- the DOCUMENT is
 * shortened and the walk is not: every message is still dissected and still
 * judged by the selector, so the verdict counts a reader could derive from
 * the rows shown are a floor. Ask the census function for the totals.
 *
 * @bound limits work-ceiling -- the WALK is bounded, and what it cost is in
 * dropped_by_limits. WARNING: A ceiling that bit under a selector is the case this
 * function most needs a reader to notice: rows the walk never reached are absent
 * rather than unmatched, and "three matched" is not "three matched of what
 * you were shown". */
int wz_dissect_pcap_fields_where_limited(const unsigned char *bytes, size_t len,
                                         size_t max_messages_shown_per_flow,
                                         const char *selector,
                                         const char *declarations, int limits,
                                         char **out);

/* ABI revision 6 -- compile a declaration text and say what is wrong with
 * it, WITHOUT a capture.
 *
 * Always returns WZ_DISSECT_OK for readable text and writes a verdict:
 * {"ok":true,"installed":N,"lines":[...]}, or
 * {"ok":false,"line":N,"text":"...","message":"..."} where `line` counts
 * every line of the text from 0 -- blank ones included, so the number
 * indexes what you sent.
 *
 * The argument wz_dissect_selector_diagnose makes, arriving for the second
 * text a person types. A consumer told only "one of these is bad" makes the
 * operator bisect their own configuration.
 *
 * WHICH KIND EACH LINE WAS READ AS, at verdict revision 2. `lines` has one
 * object per non-blank line, in the order of the text:
 *
 *     {"line":0,"kind":"format_rule","pattern":"demo/temp","rule_index":0}
 *     {"line":1,"kind":"field_name","pattern":"demo/temp"}
 *     {"line":2,"kind":"format_definition"}
 *
 * `line` is the index the failure branch uses. `kind` is one of
 *
 *     `format_rule`        <keyexpr>=<format>
 *     `field_name`         <keyexpr>:<path>=<name>
 *     `format_definition`  #<format>=<layout>
 *     `schema_file`        #@<file>="<text>"   (verdict revision 3)
 *     `segment_rule`       <keyexpr>=<segment profile>   (verdict revision 4)
 *     `key_binding`        #%<id>=<keyexpr>               (verdict revision 5)
 *     `transfer_protocol`  #<name>={"name":..,"transfer":{..}}  (revision 7)
 *     `key_table`          #<name>={"name":..,"keys":{..}}      (revision 7)
 *     `transfer_channel`   <keyexpr>=<transfer protocol>@<channel> (revision 7)
 *
 * A TRANSFER DESCRIBED, at verdict revision 7. A `transfer_protocol` says how
 * an application moves a message larger than it puts in one sample: the keys
 * it uses (its CHANNELS), the messages each carries (an offer, an answer, a
 * piece, an end, an abort and the answers to those), told apart by the values
 * of their fields, and what each number means (its ROLE). A `transfer_channel`
 * line binds a key to one channel of it, and carries `pattern` and
 * `rule_index`, counted among the transfer rules; it does not compete with the
 * key's format rule. A `key_table` names the key of each message by its number,
 * which a protocol whose messages state a `target` reads it by: it must be
 * declared wherever such a protocol is bound. The description, in the words of
 * a JSON object on one line:
 *
 *     {"name":"handover-a","transfer":{
 *       "layouts":{
 *         "control":{"protobuf":[{"name":"kind","number":1},
 *                                {"name":"id","number":2}, ...]},
 *         "chunk":{"record":[{"name":"id","bytes":4},{"name":"at","bytes":2},
 *                            {"name":"bits","bytes":1,"split":[
 *                               {"name":"end","lsb":7,"width":1}]}]}},
 *       "channels":{
 *         "open":{"layout":"control","classes":{
 *           "offer":{"when":{"kind":8},"roles":{"id":"id","target":"about",
 *                                               "total":"bytes"}},
 *           "answer":{"when":{"kind":9},"roles":{"id":"id","result":"word"}}}},
 *         "pieces":{"layout":"chunk","classes":{
 *           "piece":{"roles":{"id":"id","index":"at","last":"bits.end"}}}}},
 *       "pieces":{"size":"first"},
 *       "results":{"accepted":20,"busy":30},
 *       "target":{"keys":"keys-a"},
 *       "total_max":1048576}}
 *
 * A description that cannot be read, two classes of one channel that one
 * message could both be among the reasons, is refused at its line; `message`
 * names the place in it (a JSON pointer) and why.
 *
 * THE TYPES OF A ROS DEFINITION FILE, at verdict revision 6. A `schema_file`
 * line whose file is a ROS definition (`.msg`, `.srv`) also carries
 * `types`: every type the file defines, explicit and derived, in the order
 * rosidl adds them (for a `.srv`: the service's own type, `_Request`,
 * `_Response`, `_Event`), each `{"name":"<package>/srv/<Type>_Request",
 * "type_hash":"RIHS01_..."}` with the hash a `decoded` block reports for it
 * (see THE TYPE HASH above), `null` where the type reaches one no declared
 * file defines. A `.proto` file's line carries no `types`. A definition file
 * that cannot be read is refused at its own line, the `message` naming the
 * file and line within it.
 *
 * A `key_binding` fixes the key id `<id>` (decimal) to `<keyexpr>` for a sender
 * that never declares its ids on the wire; it carries the key as its `pattern`
 * (see `keyexpr_source` at field-document revision 61). It is a definition
 * line whose name is `%` and digits only, so `#%7x=...` still defines a format
 * named `%7x`. The id `0` (which the wire never looks up), an id bound twice
 * and a key that is not a key expression are each refused with a `message`.
 *
 * A `segment_rule` is written as a format rule is; it is one when the name
 * after `=` is a SEGMENT PROFILE the text defines (`#name={"name":..,
 * "segments":{..}}`, read as a `format_definition` line). It carries `pattern`
 * and `rule_index` too, and its `rule_index` counts the SEGMENT rules, the list
 * it is tried in, because a segment rule does not compete with the format rules
 * for a key: it says how a message published on the key may be split into
 * pieces, and the key's format rule still says what the joined message is. A
 * segment profile that cannot be read is refused like any definition, and
 * `message` names the place in its description (a JSON pointer) and why.
 *
 * `pattern` is the key expression AS READ, with the dialect's quoting removed,
 * and is present for the two kinds that have a key. `rule_index` is present for
 * a `format_rule` only: its position among the format rules, from 0, in the
 * order they are tried (first match wins). It is the `index` of the
 * `matched_rule` a field row reports when that rule decided it, so you join a
 * row to its line by equality and never by counting; a `field_name` or a
 * `format_definition` between two rules does not move it.
 *
 * `installed` counted every line as one declaration whatever its kind, so
 * `a\=b=protobuf` (a rule about the key `a=b`) and `a:b=protobuf` (the name
 * `protobuf` for path `b` under `a`) came back alike. Read `kind`. To write a
 * rule about a key that contains a `:` or an `=`, quote each with a backslash:
 * `a\:b=protobuf` is the rule about `a:b`.
 *
 * @values declarations_diagnose kind
 * @carries declarations_diagnose kind discriminant
 *
 * A KEY THAT IS NOT A KEY EXPRESSION, at the same revision. The failure also
 * carries `pattern` (the key as read), `chunk`, `offset` (a BYTE offset into
 * `pattern`) and `reason`, and `message` is the sentence. They are the keys
 * wz_dissect_keyexpr_diagnose writes for the same text, because it is the same
 * judgement: the one the C drop-in's z_view_keyexpr_from_str asks. A pattern
 * the drop-in refuses is refused here. Six used to install and no longer do:
 * an empty chunk (demo//pose), a question mark, a double star that is not a
 * whole chunk, a star in the middle of a chunk, a double-star chunk followed by
 * another double-star chunk, and a chunk that is only dollar-star. A failure
 * for any other reason carries none of the four.
 *
 * A key with a `:` or an `=` that is NOT quoted is refused as well, because the
 * line does not say whether that separator is the key's own or the dialect's:
 * `a:b:c=x` could be a name for `c` under `a:b`, a rule about `a:b:c`, or a name
 * for `b:c` under `a`. `message` names the separator and its byte. This is a
 * behaviour change for a text that left a reserved character bare in a key.
 *
 * @values declarations_diagnose reason
 * @carries declarations_diagnose reason passenger */
int wz_dissect_declarations_diagnose(const char *declarations, char **out);

/* (ABI 28) -- ONE KEY EXPRESSION, JUDGED, without building a declaration line.
 *
 * Always returns WZ_DISSECT_OK for readable text and writes a verdict:
 * {"ok":true}, or
 * {"ok":false,"chunk":N,"offset":N,"reason":"...","message":"..."} naming the
 * first place the text stops being a key expression. `chunk` counts the
 * `/`-delimited chunks from 0, and `offset` is a BYTE offset into the text: the
 * offending byte for a character, the chunk's first byte for a fault in the
 * chunk's shape, and the text's length for a trailing `/`, where there is no
 * byte to point at. Where a text has several faults the EARLIEST by position is
 * reported. `message` is the sentence a person reads.
 *
 * `reason` is one of upstream's own eight refusals, a closed set:
 *
 *     `empty_chunk`                    an empty chunk: two slashes in a row, a
 *                                      leading slash, a trailing slash, or ""
 *     `star_in_chunk`                  a star that is not a whole chunk (one
 *                                      star, or two) and does not follow a $
 *     `single_star_after_double_star`  a double-star chunk followed by a
 *                                      single-star chunk; write the single
 *                                      star first
 *     `double_star_after_double_star`  two double-star chunks in a row; write
 *                                      one
 *     `lone_dollar_star`               a chunk that is only dollar-star; write
 *                                      a single star
 *     `dollar_after_dollar`            a $ right after a completed dollar-star
 *     `sharp_or_question_mark`         a # or a ?
 *     `unbound_dollar`                 a $ that does not start a dollar-star
 *
 * THE GRAMMAR IS UPSTREAM'S, and it is canonical form: a text that merely
 * CANONIZES is not a key expression. A trailing double-star chunk, a single
 * star before a double star, a leading double star, a double star after a
 * literal chunk, and a dollar-star inside a chunk (a$*b) are key expressions;
 * demo//pose, a slash at either end, a?b, a double star glued to a letter, a
 * star glued to a letter (a*b), two double stars in a row, and a chunk that is
 * only dollar-star are not. The wildcards are legal, since this judges key
 * EXPRESSIONS and not literal keys.
 *
 * ONE VALIDATOR. The verdict is the function behind the C drop-in's
 * z_view_keyexpr_from_str and behind the declaration reader, so the three
 * cannot disagree. wz_dissect_declarations_diagnose used to accept six patterns
 * the constructor refuses, and an editor built on it told a user their pattern
 * was fine; feed this the pattern itself and you do not have to build
 * `pattern=format` to ask, which also reads a `:` in the pattern as a
 * field-name separator.
 *
 * A refusal is a successful DIAGNOSIS, so the memory rule is the one every
 * document function keeps: OK means a string you own, an error means none. Text
 * that is not valid UTF-8 is WZ_DISSECT_ERR_INVALID_ARG.
 *
 * @values keyexpr_diagnose reason
 * @carries keyexpr_diagnose reason passenger */
int wz_dissect_keyexpr_diagnose(const char *keyexpr, char **out);

/* (ABI 34) -- THE RELATION OF TWO KEY EXPRESSIONS, without a capture: does the
 * first include the second, do the two intersect.
 *
 * A consumer that picks which declared mapping covers a key, or that checks
 * before sending that a key is one a subscriber would receive, has to ask how two
 * key expressions relate. The one thing this library gave it was
 * wz_dissect_keyexpr_diagnose, which judges ONE text, and answering the relation
 * yourself means a second matcher that disagrees with the router exactly where
 * `**` and `$*` are unusual. This asks the engines the C drop-in's
 * z_keyexpr_includes and z_keyexpr_intersects ask, so the three cannot differ.
 *
 * Always returns WZ_DISSECT_OK for readable text and writes a verdict:
 *
 *     {"document":{"name":"keyexpr_relate","revision":1},"ok":true,
 *      "includes":true,"intersects":true}
 *     {"document":{...},"ok":false,"which":"a","chunk":1,"offset":5,
 *      "reason":"empty_chunk","message":"..."}
 *
 * `includes` is true when `a` includes `b`: every key `b` matches, `a` matches
 * too, so `demo/$*` includes `demo/a` and `demo/a` does NOT include `demo/$*`.
 * `intersects` is true when some key matches both, and it is symmetric. What `a`
 * includes it also intersects, so `includes` is never true beside a false
 * `intersects`.
 *
 * A refusal names the text that is not a key expression, `which` being `a` or
 * `b` (`a` is judged first), with the `chunk`, `offset`, `reason` and `message`
 * wz_dissect_keyexpr_diagnose gives for it. Both texts go through the one
 * validator before either relation is asked, so the relation is only ever
 * computed over canonical keys, which is what the matcher assumes.
 *
 * A refusal is a successful DIAGNOSIS, so the memory rule is the one every
 * document function keeps: OK means a string you own, an error means none. A text
 * that is not valid UTF-8 or a null pointer is WZ_DISSECT_ERR_INVALID_ARG.
 *
 * @values keyexpr_relate reason
 * @values keyexpr_relate which
 * @carries keyexpr_relate reason passenger
 * @carries keyexpr_relate which passenger */
int wz_dissect_keyexpr_relate(const char *a, const char *b, char **out);

/* What a lifecycle answer was read as (wz_dissect_lifecycle_answer.kind).
 *
 * A kind this header does not list means the library is NEWER than your
 * header: the node wrote a document this build reads and yours does not name.
 * Bytes this library cannot read are WZ_DISSECT_LIFECYCLE_UNREADABLE, never
 * another number, so show an unlisted kind as "an answer this build does not
 * name", not as unreadable.
 *
 * WZ_DISSECT_LIFECYCLE_UNREADABLE: no document a node writes (empty, another
 * document, cut short).
 *
 * @unknown LIFECYCLE newer-build */
#define WZ_DISSECT_LIFECYCLE_UNREADABLE 0
/* A verb's verdict on a peer, in band or on the control channel. */
#define WZ_DISSECT_LIFECYCLE_VERDICT 1
/* The control channel's answer to `whoami`. */
#define WZ_DISSECT_LIFECYCLE_WHOAMI 2
/* The control channel's answer to a line that is no command. */
#define WZ_DISSECT_LIFECYCLE_ERROR 3

/* A node's answer about its sessions, read back. It is wz_capi_c.h's
 * wz_capi_c_lifecycle_read_t, member for member and place for place, because one
 * reader fills both. Set `struct_size` to its sizeof before the call: the
 * library writes no byte past it and leaves in it the bytes it wrote. A member is
 * only ever added at the end. 96 bytes on a 64-bit target, 80 on a 32-bit one.
 * The library's own tests, one of them an offsetof block compiled from this
 * header, hold the layout.
 *
 * Every `const char *` is a STATIC WORD (the memory rule's ABI 54 paragraph),
 * or NULL where the kind does not carry it: `verdict` the verdict word
 * (opening, closing, resetting, already_closed, not_found, duplicate, status,
 * refused), `reason` a refusal's sentence, byte for byte the vocabulary's
 * `verdicts.reasons`, `error` the control channel's error word. A `has_` flag
 * says whether the number of its name was in the answer: `links` on closing and
 * resetting, `generation` on duplicate, `open` and `closing` (the node's links
 * to the peer) and `intent` on status. `zid` is the node's zid on whoami,
 * NUL-terminated, in the spelling a key and a config's `id` take (lower-case
 * hex, no leading zero, no `+`), and empty otherwise. */
typedef struct wz_dissect_lifecycle_answer {
  size_t struct_size; /* sizeof this struct, set by the program */
  const char *verdict;
  const char *reason;
  const char *error;
  uint64_t generation;
  uint32_t links;
  uint32_t open;
  uint32_t closing;
  uint8_t kind; /* WZ_DISSECT_LIFECYCLE_* */
  bool has_links;
  bool has_generation;
  bool has_held; /* open and closing */
  bool has_intent;
  bool intent;
  char zid[33];
  uint8_t reserved[5]; /* zero */
} wz_dissect_lifecycle_answer;

/* (ABI 54, the struct sized since ABI 76) -- A NODE'S ANSWER ABOUT ITS
 * SESSIONS, read by a process that links no session library.
 *
 * WHAT IT IS FOR. A consumer asks a node's lifecycle verbs from one process
 * and watches the answers in another: the line a node's control pipe answers
 * with arrives where the pipe's far end is held, and that process is an
 * observer. The library a participant links reads the same answer
 * (wz_capi_c_lifecycle_read); this is that reading, by the same function into
 * the same members, for the half that only reads.
 *
 *     wz_dissect_lifecycle_answer a = { .struct_size = sizeof a };
 *     wz_dissect_lifecycle_read(line, line_len, &a);
 *     if (a.kind == WZ_DISSECT_LIFECYCLE_VERDICT) ... a.verdict, a.reason
 *
 * WHAT IT TAKES. The bytes of a verb's reply in band, or one line the node's
 * control channel answered with, its line end cut. Only the node's own
 * spelling is read: its members in the order the node writes them (`verdict`
 * first), with no white space, so the same members in another order read as
 * WZ_DISSECT_LIFECYCLE_UNREADABLE.
 *
 * ANSWERS. WZ_DISSECT_OK with `*out` filled from scratch, every member the
 * kind does not carry NULL, 0 or false; an answer that is no document a node
 * writes is WZ_DISSECT_LIFECYCLE_UNREADABLE, which is a reading and still
 * WZ_DISSECT_OK. WZ_DISSECT_ERR_INVALID_ARG for a null `out`, a `struct_size`
 * shorter than the struct of ABI 76, or a null `bytes` with a non-zero `len`,
 * and nothing is written. No session, no allocation, nothing retained. */
int wz_dissect_lifecycle_read(const uint8_t *bytes, size_t len,
                              wz_dissect_lifecycle_answer *out);

/* One file of the schema wz_dissect_declarations_from_proto reads. 24 bytes on
 * a 64-bit target, 8-aligned, and like wz_dissect_record it is raw memory a
 * consumer fills by OFFSET, so a change to it is a new struct and a new function,
 * never a new meaning for this one. The library's own tests, one of
 * them an offsetof block compiled from this header, hold the layout. */
typedef struct wz_dissect_proto_file {
    /* NUL-terminated UTF-8: the name the other files import this one by, and
     * the name a diagnostic carries. Unique within the list. */
    const char *name;
    /* The file's bytes, UTF-8, NOT NUL-terminated. May be NULL only when
     * text_len is zero. */
    const unsigned char *text;
    /* How many bytes `text` holds. */
    size_t text_len;
} wz_dissect_proto_file;

/* (ABI 25) -- A .proto SCHEMA TURNED INTO DECLARATIONS: the field names a
 * protobuf payload's wire format does not carry, as the declaration text the
 * functions above already take.
 *
 * WHY IT IS HERE AND NOT IN YOUR PROGRAM. The wire format carries field
 * numbers and no names, so a payload read under a protobuf rule shows 3.2 where
 * the author wrote temperature. The names are DECLARED, a line each --
 *
 *     #@a.proto="syntax ..."         each file read, as one JSON string
 *     demo/temp=protobuf@pkg.Root    the rule, naming the root message
 *     demo/temp:3=sensor             field 3 is called sensor
 *     demo/temp:3.2=celsius          field 2 INSIDE field 3 is called celsius
 *
 * At document revision 2 the text carries the schema: one #@ line per file the
 * root file reaches, in the order you listed them, and a rule that names the
 * root message, so a function that takes the text READS each payload by its types
 * (the field document's `typed`, `type` and `typed_value`). The name lines
 * name what the schema names already, and keep naming the fields of a rule you
 * rewrite to a bare `protobuf`. Two texts this function wrote for two keys of one
 * schema concatenate into one valid text, which carries the files twice; for many
 * keys of one schema, wz_dissect_declarations_from_proto_many below reads the
 * files once and carries them once.
 *
 * A person who owns the .proto file should not type those lines, and a program
 * that lets them choose the file must not read .proto itself: that is a second
 * reader of a language inside the process that links this one, and two readers
 * of one language disagree exactly where it is unusual -- a map, a oneof, an
 * import. This is the one reader. What comes back is the dialect the functions above
 * install and wz_dissect_declarations_diagnose validates, and this function runs its
 * own output through that installer before returning it, so the two cannot
 * disagree about what a valid declaration is.
 *
 * THE FILES CROSS AS BYTES YOU ALREADY READ. Nothing here opens a path, and no
 * callback runs: `files` is a list of wz_dissect_proto_file, each a name and a
 * buffer, and `root_file` is the index of the one the user chose. An `import`
 * is resolved BY NAME against that list, by exact string equality, so give each
 * file the name the others import it by (the path protoc would have been given
 * after -I). An import that is not in the list is a diagnostic. Only the root
 * file and what it imports, transitively, are read: a file in the list that
 * nothing imports is never opened and a problem in it is never reported. The
 * well-known types (google/protobuf/timestamp.proto and the rest) are NOT part
 * of this library; a schema that imports one needs it in the list like any
 * other file.
 *
 * `key_pattern` is a key expression AS ITS AUTHOR MEANS IT, not declaration
 * text. The characters that dialect reserves (backslash, colon, equals sign and
 * the hash sign) are quoted for you, so a topic named demo/temp:c needs nothing
 * special. It must not hold a line break. `root_message` is the message the
 * payloads carry, by FULL name including the package: pkg.Outer, or Outer when
 * the file declares no package. It is looked up among the messages of the files
 * that were read.
 *
 * WHAT COMES OUT, in the verdict's `declarations`: the rule line, then one line
 * per field of the root message in declaration order, each ending in a newline.
 * A field's path is its NUMBER, and a field whose type is a message is followed
 * by the lines of that message's fields, their paths the parent's path, a dot
 * and the field number -- the spelling the payload reader gives a nested field,
 * because a declaration is matched to a decoded path by equality of text. A
 * name is the field name as written. A repeated field is one path: the reader
 * reports every occurrence under it. A oneof's members are ordinary fields. An
 * enum-typed or scalar field names itself and nothing under it.
 *
 * A MAP is declared as the repeated entry message it is on the wire, whose key
 * is field 1 and whose value is field 2 (google/protobuf/descriptor.proto, the
 * comment on MessageOptions.map_entry). map<string, Meta> by_tag = 4 emits
 *
 *     demo/temp:4=by_tag
 *     demo/temp:4.1=key
 *     demo/temp:4.2=value
 *
 * and, because the value is a message, the lines of Meta's fields under 4.2.
 * `key` and `value` are the names protoc gives the entry message's fields.
 *
 * Declarations match IN THE ORDER WRITTEN and the first match wins, so text you
 * append after this function's output cannot override it; put what must win ahead.
 *
 * WHAT IS READ: proto2 and proto3 (a file with no syntax statement is proto2,
 * as protoc reads it); package; import and import public; message, nested up
 * to the bound below; enum (its names, to resolve types); oneof; map; the
 * labels; reserved ranges and names; extensions ranges (read and ignored);
 * group fields and extend blocks (see the next paragraph for when they matter);
 * comments and string literals with their escapes. Option
 * statements, [bracketed] options and service blocks are skipped with their own
 * grammar, so a mistake in one is reported at the token that is wrong and does
 * not swallow the statements after it.
 *
 * WHAT IS REFUSED, each with a reason, a file, a line and a column.
 *
 *   - import weak and editions, in any file that is read.
 *   - a group field or an extend block, but ONLY WHERE THE ROOT MESSAGE REACHES
 *     IT. The declarations come from the root message and every message
 *     reachable from it through field types (a map's value type included). A
 *     group is written with the deprecated group wire types, which the payload
 *     reader stops at, and it names a field of the message that holds it; an
 *     extension's fields are declared outside the message they extend, so their
 *     names could not be attached to it. So a group is refused when the message
 *     that holds it is one of those, and an extend block when the message it
 *     extends is, and the refusal names the group or extend keyword's file,
 *     line and column. Anywhere else the block is read for its syntax and
 *     changes nothing: a schema may import a public options file whose extend
 *     blocks add options to google.protobuf.FieldOptions, because no payload is
 *     a FieldOptions. The extended message is looked up as protoc looks it up,
 *     and one that cannot be found is an error here too.
 *   - a recursive message: one whose tree contains itself. Its fields would
 *     need a declaration at every depth, so the cycle is named
 *     (pkg.A -> pkg.B -> pkg.A) and refused, not expanded to a depth nobody chose.
 *   - what protoc itself refuses and this reader needs to be sure of: syntax
 *     errors, a type that is not defined, one defined in a file the referencing
 *     file does not import (an import public is followed), a field number of
 *     zero, above 536870911 or inside 19000 to 19999, a number used twice, a
 *     reserved number or name, a name defined twice, a map key that is not an
 *     integral type or string, a label or an extension range where the syntax
 *     forbids one.
 *
 * The first problem found is the only one reported, in the order protoc meets
 * them: a syntax error before a semantic one, an imported file before the file
 * that imports it. A group or extend block the root message reaches comes
 * after all of those, because which messages the root reaches is known only
 * once every file is read and the root is found, and before the refusals the
 * expansion itself makes (a recursive message, a path too deep, too many
 * lines); of several, the one in the message the expansion visits first is
 * named. THIS IS NOT A VALIDATOR: an enum protoc would refuse for its numbering
 * is accepted here, and so are JSON name collisions and option values, and the
 * fields of an extend block are read for their syntax alone (their numbers,
 * names and types are not judged). A file accepted here can still fail protoc.
 * A file refused here fails protoc too, EXCEPT for the refusals that are about
 * what can be declared and not about the schema being wrong: a group or extend
 * block the root reaches, import weak, a recursive message and the bounds
 * below are all accepted by protoc, and so are editions by a protoc new enough
 * to read them.
 *
 * BOUNDS, all of them refusals and none of them silent truncations: messages
 * written inside one another 31 deep (protoc 3.21's limit: it compiles 31 and
 * refuses 32; older protoc accepts more, and the function refuses past 31 whichever
 * one you have), imports 64 files deep, a field path 64 messages deep, and a
 * result of 16384 lines. The last is not decoration: a
 * schema with no cycle can still expand exponentially, because a message that
 * holds two of a message that holds two of another, twenty times over, is a
 * million paths from a twenty-line file. Work is otherwise linear in the text.
 *
 * THE VERDICT. Returns WZ_DISSECT_OK for any well-formed arguments and writes
 *
 *     {"document":{"name":"declarations_from_proto","revision":2},
 *      "ok":true,"declarations":"#@a.proto=\"...\"\ndemo/temp=protobuf@pkg.M\n
 *      demo/temp:1=value\n","installed":3}
 *
 * or
 *
 *     {"document":{...},"ok":false,"file":"a.proto","line":3,"column":9,
 *      "reason":"...","message":"a.proto: line 3: ..."}
 *
 * `installed` is the count wz_dissect_declarations_diagnose reports for the
 * same text. `line` and `column` count from 1 -- they locate a place in a FILE
 * the way every .proto tool does, where wz_dissect_declarations_diagnose counts
 * from 0 because it indexes text you typed into a box. A column counts BYTES
 * from the start of the line, so a tab is one column and a multi-byte
 * character several. `file`, `line` and `column` are present together for a
 * place in a file; `file` alone means the problem is the file as a whole (the
 * root message is not defined in it or in what it imports); none of the three
 * means it is about an argument (a key pattern the declaration dialect cannot
 * install, or one holding a line break). They are ABSENT where they do not
 * apply and never null: a top-level null is what this library reserves for a
 * plane it cannot feed. `message` is the one-line form,
 * `{file}: line {line}: {reason}`, with the parts that are absent left out. A
 * refused schema is a successful DIAGNOSIS, for the reason
 * wz_dissect_declarations_diagnose gives: OK means a string, an error means
 * none.
 *
 * Returns WZ_DISSECT_ERR_INVALID_ARG, and no string, for a null pointer, a
 * file_count of zero, a root_file outside the list, a name or buffer pointer
 * that is null where it may not be (a buffer may be null only when its length
 * is zero, which is an empty file), two files with one name, or a key pattern,
 * root name or file name that is not UTF-8. Those are the caller's bug and not
 * text a person typed; a file whose BYTES are not UTF-8 is a diagnostic, with
 * the place it stops being UTF-8, and only if the file is read. */
int wz_dissect_declarations_from_proto(const char *key_pattern,
                                       const char *root_message,
                                       const wz_dissect_proto_file *files,
                                       size_t file_count, size_t root_file,
                                       char **out);

/* One pair wz_dissect_declarations_from_proto_many declares: a key pattern and
 * the message its payloads carry. Two pointers, and like wz_dissect_proto_file it
 * is raw memory a consumer fills by OFFSET, so a change to it is a new struct and
 * a new function. Both are read during the call and neither is retained. */
typedef struct wz_dissect_proto_binding {
    /* NUL-terminated UTF-8: a key expression as its author means it, not
     * declaration text. The characters that dialect reserves are quoted for
     * you. */
    const char *key_pattern;
    /* NUL-terminated UTF-8: the message's full name, package included. */
    const char *root_message;
} wz_dissect_proto_binding;

/* (ABI 73) -- ONE DECLARATION TEXT FOR MANY KEYS OF ONE .proto SCHEMA.
 *
 * The function above answers for one key, and its answer carries every file the
 * root file reaches. A message database that binds hundreds of keys to the
 * messages of one schema would have the schema compiled once a key and its text
 * handed back once a key. This one takes the schema once and the pairs as a list:
 * the files are compiled ONCE, however many pairs there are, and the text holds
 * each file once.
 *
 * THE TEXT is the dialect wz_dissect_declarations_from_proto writes, and goes
 * unchanged wherever that text goes:
 *
 *     #@a.proto="syntax ..."         each file read, once, as one JSON string
 *     demo/a=protobuf@pkg.A          the first pair's rule
 *     demo/a:1=value                 and its names
 *     demo/b=protobuf@pkg.B          the second pair's rule
 *     demo/b:1=label                 and its names
 *
 * It is what the texts of the pairs concatenate to, without the file lines that
 * repeat, so a payload reads under it as it reads under its own pair's text.
 * `files`, `file_count` and `root_file` are read as that function reads them, a
 * root message is looked up among the messages of the files that were read, and
 * everything it says of what is read, what is refused and how a field is named
 * holds here. The bound of 16384 lines is each PAIR's, the file lines counted, so
 * a pair is refused for its size exactly when it would be refused alone.
 *
 * THE ORDER OF THE LIST IS THE ORDER OF THE RULES, and the first rule that covers
 * a key reads it. Two different patterns that overlap (one key and a wildcard that
 * covers it) are both declared: list the narrower one first. The SAME pattern twice is not two
 * rules: the first pair that can be declared declares it, and a later pair with
 * that pattern is refused, whatever message it names, because its rule could never
 * be used.
 *
 * A PAIR IS REFUSED ALONE. It gets a row in `refused`, nothing of it is in the
 * text, and the other pairs are declared as if it had not been listed. Refused so
 * are a root message that is not defined, is not a message, contains itself or
 * reaches a group or an extend block; a key pattern that is empty, is no key
 * expression, holds a line break or is declared by an earlier pair; and a pair
 * over the bounds. What no pair can be declared without refuses the whole call: a
 * file that does not compile, an import that is not in the list, a file name a
 * declaration line cannot carry.
 *
 * THE VERDICT. Returns WZ_DISSECT_OK for any well-formed arguments and writes
 *
 *     {"document":{"name":"declarations_from_proto_many","revision":1},
 *      "ok":true,"declarations":"#@a.proto=\"...\"\ndemo/a=protobuf@pkg.A\n
 *      demo/a:1=value\n","installed":3,
 *      "refused":[{"pair":1,"file":"a.proto","line":9,"column":3,
 *                  "reason":"...","message":"a.proto: line 9: ..."}]}
 *
 * or, when the schema is refused,
 *
 *     {"document":{...},"ok":false,"file":"a.proto","line":3,"column":9,
 *      "reason":"...","message":"a.proto: line 3: ..."}
 *
 * SO `ok` IS NOT "every pair was declared": it says the schema was read, and
 * `refused` says which pairs were not declared, in the order of the list. `pair`
 * is the index in `bindings`, from 0. The other keys of a row are the ones a
 * refusal of wz_dissect_declarations_from_proto has, with the same words, present
 * where they apply and absent where they do not, never null: a key pattern's
 * refusal has no `file`, and a root message that is not defined has a `file` and
 * no `line`. `installed` is the count wz_dissect_declarations_diagnose reports
 * for the text. When no pair was declared, an empty list among them, the text is
 * empty and `installed` is 0: a file no rule reads declares nothing.
 *
 * Returns WZ_DISSECT_ERR_INVALID_ARG, and no string, for what
 * wz_dissect_declarations_from_proto returns it for; a pair whose `key_pattern` or
 * `root_message` is null or not UTF-8 is the caller's bug too, and is not a row.
 * `bindings` may be null only when `binding_count` is zero. */
int wz_dissect_declarations_from_proto_many(
    const wz_dissect_proto_binding *bindings, size_t binding_count,
    const wz_dissect_proto_file *files, size_t file_count, size_t root_file,
    char **out);

/* (ABI 34) -- WHICH FORMAT RULE OF A DECLARATION TEXT COVERS A KEY, by the
 * decoder's own judgement.
 *
 * A consumer that has the key a sample was published on and a declaration text
 * needs to know which mapping applies to it: the first-covering-rule judgement
 * the decoder makes for every sample, with the same overlap behaviour. Matching
 * the text's patterns yourself is a second opinion about `**`, and which rule
 * wins is the whole of the question. This asks the function the capture asks.
 *
 * Always returns WZ_DISSECT_OK for readable text and writes a verdict:
 *
 *     {"document":{"name":"declarations_match","revision":1},"ok":true,
 *      "covered":true,
 *      "matched":{"index":1,"pattern":"demo/$*","format":"protobuf",
 *                 "schema":null}}
 *     {"document":{...},"ok":true,"covered":false}
 *     {"document":{...},"ok":false,"which":"declarations","line":2,
 *      "text":"...","message":"..."}
 *     {"document":{...},"ok":false,"which":"keyexpr","chunk":1,"offset":5,
 *      "reason":"empty_chunk","message":"..."}
 *
 * `index` counts the FORMAT RULES, from 0, in the order they are tried: it is the
 * `rule_index` a wz_dissect_declarations_diagnose line carries and the `index` of
 * the `matched_rule` a field row reports. `pattern` is the rule's key expression
 * as read, `format` the name of the decoder, the described format or the
 * end-to-end profile it points at, and `schema` the body schema an end-to-end
 * rule names, or null. `covered` is false when no rule covers the key, which is
 * NOT a refusal, and `matched` is then ABSENT: no top-level key of a document is
 * ever null.
 *
 * The key must be a LITERAL key expression: the decoder is asked about the key a
 * sample was published on, and a key carrying a `*` is refused rather than matched
 * as a pattern, which would answer a different question. `which` is
 * `keyexpr` for it, with `chunk` and `offset` pointing at the first `*` and NO
 * `reason`; a key that is not a key expression at all carries the `reason` words
 * wz_dissect_keyexpr_diagnose gives. A declaration text that does not install is
 * refused with `which` `declarations` and the keys
 * wz_dissect_declarations_diagnose gives for the same text (`line`, `text`,
 * `message` and, for a refused key, `pattern`, `chunk`, `offset`, `reason`).
 *
 * A refusal is a successful DIAGNOSIS, so the memory rule is the one every
 * document function keeps: OK means a string you own, an error means none. A text
 * that is not valid UTF-8 or a null pointer is WZ_DISSECT_ERR_INVALID_ARG.
 *
 * @values declarations_match reason
 * @values declarations_match which
 * @carries declarations_match reason passenger
 * @carries declarations_match which discriminant */
int wz_dissect_declarations_match(const char *declarations, const char *keyexpr,
                                  char **out);

/* (ABI 34) -- A ROOT MESSAGE OF A .proto SCHEMA, DESCRIBED field by field: what a
 * person filling it in has to be shown.
 *
 * A consumer that lets a person type the fields of a message draws one input per
 * field, and until this the only way to know the fields was to read the .proto
 * itself: a second reader of a language inside the program that links this
 * library. wz_dissect_declarations_from_proto gives the paths and the names and
 * wz_dissect_proto_encode turns values into bytes; this gives the shape the
 * values are of, from the one reader both already use.
 *
 * Takes what wz_dissect_declarations_from_proto takes, less the key pattern:
 * `root_message` (the full name, package included), `files` and `file_count`
 * (every file the root file might import, each a name and its bytes; nothing here
 * opens a path and no callback runs) and `root_file` (the index of the file the
 * user chose).
 *
 * Always returns WZ_DISSECT_OK for well formed arguments and writes a document:
 *
 *     {"document":{"name":"proto_message","revision":5},"ok":true,
 *      "root":"pkg.Reading","messages":[{"full_name":"pkg.Reading",
 *       "file":"a.proto","syntax":"proto3","oneofs":[],
 *       "comment":" One reading.\n","trailing_comment":null,
 *       "options":[{"name":"(ext).id","kind":"integer","value":7,
 *                   "origin":{"class":"extension","name":"pkg.ext",
 *                             "package":"pkg","file":"ext.proto"}}],
 *       "max_encoded_size":6,"max_encoded_size_reason":null,
 *       "fields":[{"name":"sensor_id","json_name":"sensorId","number":1,
 *        "type":"uint32","label":"singular","oneof":null,"packed":null,
 *        "enum":null,"message_type":null,"map":null,
 *        "comment":null,"trailing_comment":" the sensor\n",
 *        "options":[{"name":"deprecated","kind":"identifier","value":"true",
 *                    "origin":{"class":"standard","name":null,
 *                              "package":null,"file":null}}],
 *        "value_range":{"low":0,"high":4294967295,"source":"type"},
 *        "value_range_refusal":null}]}]}
 *
 * `messages` is the root message first, then every message it reaches, each ONCE;
 * a field of type `message` names its message by full name in `message_type`,
 * which is the `full_name` of one of the entries. A recursive message is
 * described, where the declaration function refuses it: nothing is expanded into
 * paths. Every key of a field row is present, and one that does not apply is
 * null.
 *
 *     `type`   a scalar keyword (`double`, `float`, `int32`, `int64`, `uint32`,
 *              `uint64`, `sint32`, `sint64`, `fixed32`, `fixed64`, `sfixed32`,
 *              `sfixed64`, `bool`, `string`, `bytes`) or one of `enum`,
 *              `message` and `map`
 *     `label`  `singular`, `optional`, `required` or `repeated`. A map is
 *              `repeated`, as it is on the wire
 *     `oneof`  the oneof's name, or null for a field in none
 *     `packed` a boolean for a repeated field of a packable type (whether it is
 *              written as one run, by the syntax's default or the `packed`
 *              option), null for every other field
 *     `enum`   {"name":"pkg.Mode","values":[{"name":"A","number":0}, ...]} for a
 *              field of type `enum`; an enum value's number is a bare number up
 *              to 2^53 - 1 either way and the digits in a string beyond
 *     `map`    {"key":"<scalar>","value":{"type":"...","enum":...,
 *              "message_type":...}} for a field of type `map`; a map value's
 *              `type` is a scalar keyword, `enum` or `message`
 *
 * The vocabularies are closed, and `syntax` (`proto2` or `proto3`, on a message)
 * with them.
 *
 * COMMENTS AND OPTIONS (revision 2). A message row and a field row both carry
 * `comment`, `trailing_comment` and `options`, so a form can show the words the
 * schema's author wrote and read the options the author set without reading the
 * .proto a second time.
 *
 *     `comment`, `trailing_comment`  the comments protoc itself attaches to the
 *              declaration (its leading and its trailing comment), as protoc
 *              stores them, or null for none. The text is what follows the
 *              comment marker, line breaks included: a line comment keeps the
 *              space after its two slashes and ends with a newline, and a doc
 *              block begins with its second star and a newline, each later line
 *              losing its indent and one star. The rule that decides which
 *              comment belongs to which declaration is protoc's own: a comment
 *              on the line of the declaration before trails that one, a comment
 *              on the lines in front of a declaration with no blank line between
 *              leads it, a blank line detaches a comment from both, a block
 *              comment with a token after it on its line belongs to nobody, and
 *              a comment in front of a closing brace trails the declaration
 *              above it. A message's trailing comment is the one after its `{`.
 *     `options` an array, empty for none, of every option written on the field
 *              (its [...] list) or the message (its `option` statements), in
 *              the order written and none dropped:
 *              {"name":N,"kind":K,"value":V}. `name` is the name as the file
 *              spelled it: a plain word, a dotted path, or an extension in
 *              parentheses with the path after it. `kind` is how the value was
 *              written: `identifier` (a bare word such as true or an enum
 *              value's name; `value` is the word), `integer` (`value` is a
 *              number by the rule the enum numbers follow), `float` (`value` is
 *              the literal as written, sign included, as a string), `string`
 *              (`value` is the decoded text) or `aggregate` (`value` is the text
 *              between the braces of a {...} value, as written). An option is
 *              not judged: a value nobody could read is still listed.
 *
 * NANOPB SIZE (revision 3). A message row also carries `max_encoded_size` and
 * `max_encoded_size_reason`: the most bytes the message takes encoded, in nanopb's
 * own arithmetic over the nanopb options written in the schema (the number the
 * generated `Message_size` macro holds), a number by the rule the enum numbers
 * follow; or null, and then the reason there is none, one of `unbounded_field`
 * (a string or bytes with no max_size, or a repeated field, a map included, with
 * no max_count), `recursive_message` (nanopb breaks a cycle by turning one message
 * into callbacks, and which one depends on the order it met them),
 * `message_not_generated` (the message or one it holds is skipped by
 * skip_message), `unmodelled_option` (an option that changes the size and is not
 * modelled, such as type_override, or a modelled one with a value that cannot be
 * read), `too_large` and `too_deep`. Exactly one of the two keys is null. Only the
 * options written in the .proto are read; nanopb's separate .options file is not.
 *
 * WHERE AN OPTION IS DEFINED (revision 4). Every option row also carries
 * `origin`, so a consumer can tell the general columns from a schema's own
 * without reading the .proto: always {"class":C,"name":N,"package":P,"file":F}.
 *
 *     `class`   `standard` for a name written without parentheses (the language
 *               reserves those for the options descriptor.proto defines, so
 *               this is read from the spelling and needs no descriptor.proto
 *               among the files); `extension` for a parenthesised name that a
 *               file read declares in an `extend` block; `unresolved` for a
 *               parenthesised name no file read declares
 *     `name`    for an extension, the extension field's full name, package
 *               included (`nanopb`, or `vendor.tags.label`); null otherwise
 *     `package` for an extension, the package of the file that declares it, the
 *               empty string when that file declares none (nanopb.proto
 *               declares none); null otherwise
 *     `file`    for an extension, that file's name as handed over; null
 *               otherwise
 *
 * An unresolved origin is never guessed from the spelling: it says no file the
 * schema reads declares the option (only the root file and what it imports are
 * read; a file that is in the list but not imported is not). A relative
 * extension name is searched from the message that carries the option
 * outwards, the way protoc searches a relative name, and a leading dot names the
 * full name.
 *
 * VALUE RANGE (revision 5). Every field row also carries `value_range` and
 * `value_range_refusal`, so a form can refuse a value as it is typed, before the
 * encoder or a nanopb receiver does.
 *
 *     `value_range`  {"low":L,"high":H,"source":S}: the integers the field's
 *              values may be, both bounds included, each a number by the rule
 *              the enum numbers follow (a uint64's high bound is a string).
 *              `source` is `type` for the protobuf type's own range, or
 *              `nanopb_int_size` where the nanopb int_size in force narrowed
 *              it to the C integer nanopb stores the value in: a uint32 under
 *              (nanopb).int_size = IS_8 is a uint8_t, 0 to 255, and nanopb's
 *              decoder refuses a larger value. The option is merged as nanopb's
 *              generator merges it, the field's over the message's over the
 *              file's, and a map entry's key and value have the file's alone.
 *              It narrows int32, int64, uint32, uint64, sint32 and sint64 and
 *              never widens them (an int32 under IS_64 is still the int32
 *              range, source `type`); the fixed widths are not changed by it.
 *              A repeated field's range is that of each element. null when the
 *              field has no range
 *     `value_range_refusal`  null when `value_range` is given, else why there
 *              is none: `not_an_integer` (a double, float, bool, string, bytes
 *              or message field), `enum` (the values are the enum's, under
 *              `enum`), `map` (its key and value hold the integers) or
 *              `unmodelled_option` (a varint integer whose int_size cannot be
 *              read, which nanopb's own generator would not accept either, or
 *              a field of any type with a nanopb type_override, which nanopb
 *              encodes as a type the .proto does not declare)
 *
 * Exactly one of the two keys is null. Only the options written in the .proto
 * are read; nanopb's separate .options file is not. The encoder,
 * wz_dissect_proto_encode and the body of the e2e wrap function alike, refuses a
 * value outside the same range, naming the option when it is the option that
 * refuses, and refuses every value of a field whose int_size cannot be read.
 *
 * A schema that is refused is a successful DIAGNOSIS, with the keys
 * wz_dissect_declarations_from_proto gives (`file`, `line` and `column` together
 * for a place in a file, `file` alone for a whole file, none for an argument,
 * then `reason` and `message`), and for the same reasons: a syntax error, a type
 * that is not defined, a root message that is not defined, and a `group` or an
 * `extend` the root reaches. OK means a string you own, an error means none.
 * WZ_DISSECT_ERR_INVALID_ARG is the caller's bug: a null pointer, a count of
 * zero, a root index outside the list, two files with one name, a name that is
 * not UTF-8.
 *
 * @values proto_message class
 * @values proto_message key
 * @values proto_message kind
 * @values proto_message label
 * @values proto_message max_encoded_size_reason
 * @values proto_message source
 * @values proto_message syntax
 * @values proto_message type
 * @values proto_message value_range_refusal
 * @carries proto_message class passenger
 * @carries proto_message key passenger
 * @carries proto_message kind passenger
 * @carries proto_message label passenger
 * @carries proto_message max_encoded_size_reason passenger
 * @carries proto_message source passenger
 * @carries proto_message syntax passenger
 * @carries proto_message type passenger
 * @carries proto_message value_range_refusal passenger */
int wz_dissect_proto_describe(const char *root_message,
                              const wz_dissect_proto_file *files,
                              size_t file_count, size_t root_file, char **out);

/* (ABI 36) -- EVERY MESSAGE A SET OF .proto FILES DECLARES, with no root: the
 * list a person picks a message from before wz_dissect_proto_describe describes
 * it.
 *
 * wz_dissect_proto_describe needs the full name of a root message, and a program
 * that lets a person choose a message has to show the names first. Reading the
 * .proto text for them is a second reader of the language inside the program
 * that links this library; this lists them from the one reader the other .proto
 * functions use.
 *
 * Takes what wz_dissect_proto_describe takes, less the root: `files` and
 * `file_count` (every file of the schema, each a name and its bytes; nothing here
 * opens a path, no callback runs, and an import is matched by name against the
 * list). EVERY file is read, so a file nothing imports is listed too.
 *
 * Always returns WZ_DISSECT_OK for well formed arguments and writes a document:
 *
 *     {"document":{"name":"proto_message_list","revision":1},"ok":true,
 *      "messages":[{"full_name":"pkg.Outer","file":"a.proto","file_index":0,
 *                   "parent":null,"nested":false},
 *                  {"full_name":"pkg.Outer.Inner","file":"a.proto",
 *                   "file_index":0,"parent":"pkg.Outer","nested":true}]}
 *
 * `messages` lists every message of every file given, nested ones included, in
 * the order the files were listed and, inside a file, in declaration order (a
 * message, the messages written inside it, then the next one). A row has five
 * members, all always present:
 *
 *     `full_name`  the message's full name, package included; this is the
 *                  `root_message` wz_dissect_proto_describe takes
 *     `file`, `file_index`  the file it is written in: the name as handed over
 *                  and its index in the list handed over (the `root_file`
 *                  wz_dissect_proto_describe takes)
 *     `parent`     the full name of the message it is written inside, or null
 *                  for a message at the top level of its file
 *     `nested`     `parent` as a boolean, true exactly when it is not null
 *
 * A row carries no fields and no options: they are read from
 * wz_dissect_proto_describe once a message is picked, where they are written
 * once. A map's entry type and a group's body are not listed; a message nothing
 * reaches is; a group or an extend is not a refusal here, since it is only one
 * when a root reaches it.
 *
 * A schema that is refused (a syntax error, an import that is not among the
 * files, a type that is not defined, a number used twice) is a successful
 * DIAGNOSIS with the keys wz_dissect_proto_describe gives a refusal (`file`,
 * `line` and `column` together for a place in a file, `file` alone for a whole
 * file, then `reason` and `message`; a key that does not apply is ABSENT and
 * never null). OK means a string you own, an error means none.
 * WZ_DISSECT_ERR_INVALID_ARG is the caller's bug: a null pointer, a count of
 * zero, two files with one name, a name that is not UTF-8. */
int wz_dissect_proto_messages(const wz_dissect_proto_file *files,
                              size_t file_count, char **out);

/* (ABI 29) -- FIELD VALUES, AS JSON, TURNED INTO PROTOBUF WIRE BYTES by the
 * types a .proto schema gives them: the sending half of
 * wz_dissect_declarations_from_proto.
 *
 * WHY IT IS HERE AND NOT IN YOUR PROGRAM. A program that lets a person fill in
 * the fields of a message and then sends it needs the bytes. If it builds them
 * itself it holds a second WRITER of the wire format beside the one reader the
 * function above feeds, and two writers disagree exactly where the format is
 * unusual: a sint32 is zigzagged and an int32 is not, a negative int32 is ten
 * bytes, a proto3 field at its default is absent, a packed field is one
 * length-delimited run, a map's entries have a fixed order. This is the one
 * writer.
 *
 * THE SCHEMA is the list of files the function above takes -- the same
 * wz_dissect_proto_file structure, the same reader, the same rules: an import is
 * matched BY NAME against the list, only the root file and what it imports are
 * read, nothing opens a path, no callback runs, and the well-known types are
 * not part of this library. `root_message` is the message to build, by FULL
 * name including the package (pkg.Outer, or Outer when there is none). What is
 * refused there for being wrong -- syntax errors, a type that is not defined,
 * a number used twice -- is refused here with the same diagnostic. What that
 * function refuses for not being DECLARABLE is not refused here: a recursive
 * message is fine, because the values are finite, and a group or an extend
 * block in the schema matters only if the values name it (see WHAT IS REFUSED).
 *
 * THE VALUES are one JSON object, `values_json`, in protobuf's JSON mapping --
 * the form a person, or another tool, is most likely to already hold.
 *
 *   - A field is written under its name as the .proto file spells it
 *     (sensor_id) or under its JSON name, which is that name in lowerCamelCase
 *     (sensorId) unless the field sets [json_name = "..."]. Naming one field
 *     twice, in either form, is refused, and so is a key that is no field.
 *   - A message is an object, a repeated field an array, and a map<K, V> an
 *     object whose keys are the map keys written as strings ("7", "true").
 *   - int32, uint32, sint32, fixed32, sfixed32 and the 64-bit kinds are a JSON
 *     number or a decimal string; the string is how a 64-bit value survives a
 *     reader that holds numbers as doubles, and the digits are read exactly, so
 *     18446744073709551615 and 9007199254740993 keep every bit. A number must be
 *     an integer (1.0 and 1e3 are, 1.5 is not) that fits the type, narrowed by a
 *     (nanopb).int_size written in the schema to the range the
 *     wz_dissect_proto_describe document gives as the field's `value_range`
 *     (a uint32 under IS_8 takes 0 to 255), and only plain
 *     JSON number grammar is read for it: 0x10, +1 and 01 are refused as
 *     numbers. A string is digits with an optional sign ("-5", "007") and
 *     nothing else; "1.0" and "1e3" are refused, as protobuf's own parser
 *     refuses them, and so is a minus sign in a string for an unsigned type,
 *     even on a zero ("-0").
 *   - float and double are a number, a decimal string, or one of the strings
 *     "NaN", "Infinity" and "-Infinity". A finite value that does not fit a
 *     float is refused, not turned into infinity.
 *   - bool is true or false. string is a string. bytes is a base64 string, in the
 *     standard or the URL-safe alphabet (not both in one string), padded or
 *     not, whose last character carries no bits beyond the data.
 *   - An enum is the NAME of one of its values or an integer (a JSON number, or
 *     a string of digits, which a name cannot be). A proto2 enum is closed, so an
 *     integer that is none of its values is refused; a proto3 enum takes any
 *     int32.
 *   - null means "not set" for a field, and is refused as an array element or a
 *     map value, where there is nothing to leave out.
 *
 * The text is read by the library's one JSON reader, which reads JSON5, so it
 * admits what JSON5 admits (comments, trailing commas, unquoted keys); a number
 * is then held to the strict grammar above. Nesting deeper than 64 levels is
 * refused before the tree is built: the reader recurses once per level, and a
 * text a person chose must not be able to exhaust the stack of the program that
 * linked this library. The well-known types (Timestamp, Duration, Any, the
 * wrappers, Struct) have a special JSON form in that mapping, a string or a
 * bare value, which this library does not read; such a message is written from
 * its fields, as an object, and handed the special form the refusal says so.
 *
 * THE BYTES.
 *
 *   - Fields are written in ascending field NUMBER, whatever the order in the
 *     file or in the JSON, each once.
 *   - A proto3 singular field that is not in a oneof, not `optional` and not a
 *     message is written only when its value is not the default: 0, false, the
 *     empty string or bytes, the enum value numbered zero, or a float or double
 *     whose bits are all zero (so -0.0 IS written). protoc 3.21.12 writes it
 *     too; protoc 3.12.4 compares the value with zero and omits it, and this
 *     function does not follow it, so the sign survives. A field
 *     with presence is written whenever the JSON gives it: a message field, a
 *     member of a oneof, an `optional` or `required` field, and every singular
 *     field of proto2. Two members of one oneof are refused, and so is a
 *     missing `required` field.
 *   - A repeated numeric, bool or enum field is one length-delimited run of its
 *     elements ("packed") in proto3 unless it sets [packed = false], and one tag
 *     per element in proto2 unless it sets [packed = true]. A repeated string,
 *     bytes or message field is one tag per element. An empty array writes
 *     nothing.
 *   - A map is a repeated field of entry messages whose key is field 1 and whose
 *     value is field 2, both always written, the entries in ascending key order
 *     (numeric for integer keys, false before true, byte order for strings), so
 *     the same values always give the same bytes. An integer key is a string of
 *     digits with an optional sign, and a key given twice, whatever its
 *     spelling ("1", "+1" and "01" are one key), is refused.
 *   - int32 and an enum are the varint of the sign-extended value (a negative one
 *     is ten bytes); sint32 and sint64 are zigzag; fixed32, sfixed32 and float
 *     are four bytes little-endian, fixed64, sfixed64 and double eight.
 *
 * WHAT IS REFUSED, with the place and the type that was expected: a value that
 * does not fit its field's type or its nanopb int_size; any value of a varint
 * integer field whose int_size cannot be read; a key that is no field (the
 * reason lists the fields there are); a field named twice; two members of a
 * oneof; a missing required field; a null where nothing can be left out; an
 * enum name that is none of its values. And, where the JSON NAMES them and not where the schema
 * holds them, a group field (it is delimited by the deprecated start-group and
 * end-group markers, which the payload reader cannot read back) and an
 * extension written as "[pkg.ext]" (an extension is no field of the message it
 * extends). A [json_name] that is not a string, a [packed] that is not true or
 * false, and [packed = true] on a string, bytes or message field are errors in
 * the SCHEMA, blamed at the option's value: json_name is judged for every field
 * of a message the values reach, since it decides which keys that message
 * answers to, and packed only for a field the values name.
 *
 * WHERE IT DIFFERS FROM libprotobuf's OWN JSON PARSER, measured against
 * JsonToBinaryString of libprotobuf 3.21.12: where both accept a text they
 * agree on the message, and where they differ this function says no and that parser
 * makes something up. A bool given as a string ("true", and also "True" and
 * "yes"), a scalar for a repeated field (it wraps one), a null array element
 * (it drops it) and a null map value (it writes the default) are refused here;
 * so are a field or a map key given twice (it writes both), a float string
 * that is not JSON number grammar (".5", "1.", "+1.5", "0x10": it reads them as
 * strtod does) and an integer for a closed proto2 enum that none of its values
 * has. The other way round, this function admits JSON5 (comments, single quotes,
 * unquoted keys), which that parser refuses.
 *
 * THE FIRST PROBLEM is the only one reported, in this order: an argument (the
 * root file index, a duplicate file name), the schema (in the order the function
 * above gives), the root message, whether the values are JSON, then the values
 * from the top down in the order they are written.
 *
 * BOUNDS, all of them refusals: the message may encode to at most 4194304
 * bytes (a message or a sub-message that grows past it is refused where it
 * does, and the work to find out is linear in the text of the schema and of the
 * values), and the values may nest 64 levels, an object and the array of a
 * repeated field or the object of a map's entries each counting one.
 *
 * THE VERDICT. Returns WZ_DISSECT_OK for any well-formed arguments and writes
 *
 *     {"document":{"name":"proto_encode","revision":1},"ok":true,
 *      "payload":"089601","payload_bytes":3}
 *
 * `payload` is the message's wire bytes as lowercase hex and `payload_bytes`
 * how many bytes that is; an empty message is "payload":"" and 0. A refusal is
 *
 *     {"document":{...},"ok":false,"values_path":"/readings/2/celsius",
 *      "field":"pkg.Reading.celsius","expected":"float: a JSON number, ...",
 *      "reason":"...","message":"values /readings/2/celsius: ..."}
 *
 * and the keys that place it depend on what was refused. The SCHEMA: `file`,
 * `line` and `column` together for a place in a file, `file` alone for the file
 * as a whole (the root message is not defined in it), none of the three for an
 * argument -- the keys, and the counting from 1 and in bytes, are the ones the
 * function above documents. The values are not JSON: `values_offset`, the byte
 * reading stopped at. The values are JSON and do not fit: `values_path`, an RFC
 * 6901 JSON pointer to the place ("" is the whole text; a "/" or "~" in a key is
 * escaped), with `field`, the full name of the schema field the value was for,
 * and `expected`, what would have been accepted there, when the value was for a
 * particular field. Every one of them is ABSENT where it does not apply and
 * never null: a top-level null is what this library reserves for a plane it
 * cannot feed. `message` is the one-line form, `{file}: line {line}: {reason}`
 * for the schema, `values at byte {offset}: the text is not JSON: ...` for text
 * that is not JSON and `values {values_path}: {reason}` for a value. A refusal
 * is a successful DIAGNOSIS, for the reason wz_dissect_declarations_diagnose
 * gives: OK means a string, an error means none.
 *
 * This function builds the BODY of a message and nothing around it: a protection
 * header and its CRC are wz_dissect_e2e_wrap's, which takes the body as the
 * bytes this function returns or, in place of bytes, as the same schema and values
 * in its own description (the `@body` member, below), and builds them with
 * this function's writer.
 *
 * Returns WZ_DISSECT_ERR_INVALID_ARG, and no string, for a null pointer, a
 * file_count of zero, a root_file outside the list, a name or buffer pointer
 * that is null where it may not be (a buffer may be null only when its length
 * is zero), two files with one name, or a root name, values text or file name
 * that is not UTF-8. Those are the caller's bug and not text a person typed.
 * The memory rule does not move: the verdict is a char* released by
 * wz_dissect_string_free. */
int wz_dissect_proto_encode(const char *root_message,
                            const wz_dissect_proto_file *files,
                            size_t file_count, size_t root_file,
                            const char *values_json, char **out);

/* (ABI 75) -- A PROTOBUF MESSAGE BUILT IN STEPS: the schema read once, the values
 * judged once, the bytes written where you want them.
 *
 * wz_dissect_proto_encode reads the schema and the values and answers in hex, on
 * every call. These five do the same work with the same writer and the same
 * refusals, for a program that sends many messages of one schema or large ones:
 *
 *     wz_dissect_proto_schema *schema = NULL;
 *     wz_dissect_proto_plan *plan = NULL;
 *     char *refusal = NULL;
 *     size_t length = 0;
 *     int rc = wz_dissect_proto_schema_open(files, file_count, 0, &schema,
 *                                           &refusal);
 *     if (rc == WZ_DISSECT_OK && schema != NULL) {
 *         wz_dissect_bytes image = { pixels, pixels_len };
 *         rc = wz_dissect_proto_plan_make(schema, "cam.Frame",
 *                                         "{\"id\":7,\"image\":{\"@lent\":0}}",
 *                                         &image, 1, &plan, &length, &refusal);
 *     }
 *     if (rc == WZ_DISSECT_OK && plan != NULL) {
 *         unsigned char *out = malloc(length);
 *         wz_dissect_proto_plan_write(plan, out, length, &length);
 *         ...                                  // send out[0..length]
 *         free(out);
 *     }
 *     if (refusal != NULL) { ... }             // the document, for a person
 *     wz_dissect_string_free(refusal);         // null is a no-op, as in
 *     wz_dissect_proto_plan_close(plan);       // each of these three
 *     wz_dissect_proto_schema_close(schema);
 *
 * RETURN CODES. Two and no others: WZ_DISSECT_OK, and WZ_DISSECT_ERR_INVALID_ARG
 * for the caller's own bug (each function says which). On
 * WZ_DISSECT_ERR_INVALID_ARG nothing is written through any pointer.
 *
 * A REFUSAL IS WZ_DISSECT_OK, as it is for wz_dissect_proto_encode: text a person
 * typed was read and an answer was found. _open and _make then write NULL for the
 * handle and, in `*refusal`, the document wz_dissect_proto_encode gives with
 * "ok":false, the same keys and the same words, which you release with
 * wz_dissect_string_free. When they succeed the handle is set and `*refusal` is
 * NULL. So after WZ_DISSECT_OK exactly one of the two is not NULL. The document's
 * envelope is that function's too, "proto_encode" at its revision, so a reader of
 * the one reads the other. Nothing is refused after _make: a plan that exists can
 * be written.
 *
 * WHO OWNS WHAT. The two handles are this library's, each released exactly once
 * by its _close. The output buffer is yours. The lent
 * bytes stay yours: they are not copied by _make, and are read where they lie.
 * Everything else you pass in (the files, the names, the values text, the array of
 * lent bytes itself) is only read during the call and may be freed after it.
 *
 * THREADS. Neither handle changes once it is made, so any number of threads may
 * use one schema, or one plan, at the same time. A _close must come after every
 * other use of its handle. A plan does not need its schema: the schema may be
 * closed first. */

/* A .proto schema that has been read. */
typedef struct wz_dissect_proto_schema wz_dissect_proto_schema;

/* One message whose values have been judged and whose length is known. */
typedef struct wz_dissect_proto_plan wz_dissect_proto_plan;

/* Some bytes and how many: what you lend to a plan. 16 bytes on a
 * 64-bit target, 8-aligned. `bytes` may be NULL only when `len` is zero. */
typedef struct wz_dissect_bytes {
    const unsigned char *bytes;
    size_t len;
} wz_dissect_bytes;

/* Read a schema: `files`, `file_count` and `root_file` are those of
 * wz_dissect_proto_encode. A schema that function would refuse is refused here,
 * by the same document.
 *
 * WZ_DISSECT_ERR_INVALID_ARG for a null pointer, a file_count of zero, a root_file
 * outside the list, a file whose name or text is null where it may not be, two
 * files with one name, or a name that is not UTF-8. */
int wz_dissect_proto_schema_open(const wz_dissect_proto_file *files,
                                 size_t file_count, size_t root_file,
                                 wz_dissect_proto_schema **schema,
                                 char **refusal);

/* Release a schema. Null is a no-op. */
void wz_dissect_proto_schema_close(wz_dissect_proto_schema *schema);

/* Judge the values of one message. `root_message` and `values_json` are those of
 * wz_dissect_proto_encode, and so are the order problems are found in (the root
 * message, the text, then the values from the top down).
 *
 * THE BOUNDS ARE TWO. What the values text gives, everything that is not lent, may
 * come to at most 4194304 bytes, the bound of wz_dissect_proto_encode; the message
 * with its lent bytes to at most 71303168 (68 MiB). The refusal says which was
 * passed and its number.
 *
 * On success `*plan` is the plan and `*length` the exact number of bytes it
 * writes. On a refusal `*plan` is NULL and `*length` is 0.
 *
 * LENT BYTES. Where a value of a `bytes` field belongs, an element of a repeated
 * one and a map's value among them, the values may hold {"@lent":N} in place of
 * base64: the bytes are then `lent[N]`, N from 0. Both forms may stand in one
 * message. These are refused, with `values_path` at the place:
 *
 *   - {"@lent":N} for a field that is not `bytes`, with another key beside it, or
 *     with an N that is not an integer from 0 to lent_count - 1;
 *   - an N given a second time, at the second place;
 *   - an entry of `lent` that no value names, with `values_path` "" (the whole
 *     text), after every value has been judged.
 *
 * An entry of length zero is an empty value and counts as named.
 *
 * WHERE THE PLACE STANDS DECIDES, AND NOT THE KEY'S NAME: {"@lent":N} is read as
 * lent bytes only where a value of a `bytes` field belongs. A map whose KEY is
 * "@lent" is a map with that key, and its key is no `bytes` value.
 *
 * YOU MUST KEEP EVERY LENT BUFFER ALIVE UNTIL THE PLAN IS CLOSED: _write reads it
 * through the pointer given here. If you change its bytes before then, the length
 * stays what it was and a write takes what the buffer holds at that moment.
 * Changing them while another thread writes the plan is undefined.
 *
 * `lent` may be null only when `lent_count` is zero.
 * WZ_DISSECT_ERR_INVALID_ARG for any other null pointer, for an entry of `lent`
 * whose `bytes` is null and whose `len` is not zero, or for a root name or values
 * text that is not UTF-8. */
int wz_dissect_proto_plan_make(const wz_dissect_proto_schema *schema,
                               const char *root_message,
                               const char *values_json,
                               const wz_dissect_bytes *lent, size_t lent_count,
                               wz_dissect_proto_plan **plan, size_t *length,
                               char **refusal);

/* Release a plan. Null is a no-op. */
void wz_dissect_proto_plan_close(wz_dissect_proto_plan *plan);

/* Write the message into `out`, a buffer of `cap` bytes that is yours. It is a
 * copy, of the plan's bytes and of the lent ones where they stand, and nothing
 * else.
 *
 * SIZING is wz_dissect_live_message_bytes's: `*needed` always receives the whole
 * length. When `cap` is at least that, `out` holds the message; when it is less,
 * NOTHING is written, and the return is still WZ_DISSECT_OK. A plan may be written
 * any number of times. `out` must not overlap a lent buffer.
 *
 * WZ_DISSECT_ERR_INVALID_ARG for a null `plan` or `needed`, or a null `out` with a
 * `cap` that is not zero.
 *
 * @bound cap buffer-capacity -- the size of YOUR array: below the length nothing
 * is written, and `needed` says how much there is. */
int wz_dissect_proto_plan_write(const wz_dissect_proto_plan *plan,
                                unsigned char *out, size_t cap,
                                size_t *needed);

/* (ABI 26) -- A PROTECTED FRAME BUILT AND OPENED UNDER A PROFILE YOU DESCRIBE:
 * the mechanism of an end-to-end protection header, with none of anyone's
 * constants in it.
 *
 * WHY IT IS HERE AND NOT IN YOUR PROGRAM. A payload can travel behind a
 * protection header: a length, an identifier, a CRC, a message cell and a
 * counter, in an order and at widths that differ from one deployment to the
 * next, with a CRC taken over some of those fields and the body in an order the
 * profile fixes and that is generally NOT the wire order. A program that
 * produces such frames and also analyses them, each with its own copy of the
 * arithmetic, holds two readers of one format, and two readers disagree exactly
 * where a format is unusual: which fields the CRC covers, in which order and
 * byte order, and whether a mask is applied before the bits are cut out of a
 * field or after. These two functions are the one writer and the one reader.
 *
 * WZ OWNS THE MECHANISM, YOU OWN THE CONSTANTS. Nothing about any one protocol
 * is built in. A PROFILE is a JSON text you pass on every call: the header's
 * fields in wire order, the masks and bit ranges, the CRC's six parameters and
 * the order it is fed, and how the length is counted. The functions keep no state
 * between calls, so the profile is chosen per call and two profiles can be in
 * use at once. The only constants this library carries are published CRC
 * definitions, in its tests.
 *
 * THE PROFILE (the masks here are an example's, not any protocol's).
 *
 *     {"name":"demo",
 *      "fields":[
 *        {"name":"crc","bytes":4},
 *        {"name":"length","bytes":2},
 *        {"name":"counter","bytes":2},
 *        {"name":"ident","bytes":4,"xor":"0x0F0F0F0F",
 *         "split":[{"name":"domain","lsb":24,"width":8},
 *                  {"name":"version","lsb":16,"width":8},
 *                  {"name":"msg","lsb":0,"width":16}]}],
 *      "crc":{"field":"crc","width":32,"poly":"0xF4ACFB13","init":"0xFFFFFFFF",
 *             "refin":true,"refout":true,"xorout":"0xFFFFFFFF",
 *             "cover":["length","ident","@payload","counter"]},
 *      "length":{"field":"length","counts":"frame"},
 *      "counter":{"field":"counter","max_gap":10,"timeout_ms":1000}}
 *
 *   - A field is a big-endian unsigned integer of 1 to 8 bytes, laid out in the
 *     order written with no gaps. `xor` (optional) is XORed into it on the
 *     wire. `split` (optional) names bit ranges of its LOGICAL value, `lsb`
 *     counting from the least significant bit. Building ORs the parts at their
 *     `lsb`, then XORs, then writes; opening reads, XORs, then splits. A part
 *     value that does not fit its `width` is refused, never truncated.
 *   - `crc.cover` is the FEEDING ORDER: field names, and "@payload" for the
 *     body. Each covered field is fed as it stands ON THE WIRE (after `xor`),
 *     at its own width, big-endian. The CRC field is never covered and there is
 *     no zero-fill step. `width` is 8, 16, 32 or 64; the CRC field may be wider
 *     than the CRC (zero-extended) but not narrower. The six parameters are the
 *     catalogue's (Cook, "Catalogue of parametrised CRC algorithms"), and none
 *     of them has a default.
 *   - `length.counts` is "frame" (header plus body) or "frame_minus" with
 *     `"fields":[...]` (header plus body less the widths of the listed fields).
 *     Which of the two a sender used is not on the wire.
 *   - `counter` names the field a receiver judges, the largest forward step it
 *     accepts and the silence it tolerates. The functions below do not judge; see
 *     WHAT THIS DOES NOT DO.
 *   - The CRC, length and counter fields carry no `xor` and no `split`, and are
 *     three different fields.
 *
 * Integers in a profile or a values text are JSON numbers (plain decimal) or
 * strings (decimal, or 0x and hex digits), so a 64-bit value survives a reader
 * that holds numbers as doubles. The text is read by the library's one JSON
 * reader, which reads JSON5, and so admits what JSON5 admits (comments,
 * trailing commas, single-quoted strings, unquoted keys); every key and value is
 * then checked strictly. An unknown key, a key written twice, a width that does
 * not fit, overlapping parts, a cover that names no field, an unsupported CRC
 * width and every other malformed shape is refused. So is nesting deeper than 8
 * levels (a profile needs five): the reader recurses once per level, and a text
 * a person chose must not be able to exhaust the stack of the program that
 * linked this library.
 *
 * wz_dissect_e2e_wrap -- the frame for one set of values.
 *
 * `values_json` supplies every field the mechanism does not compute, the
 * counter included: an object keyed by field name, each a number or, for a
 * split field, an object of numbers keyed by part name. The CRC and the length
 * are computed, and supplying either is refused. `payload` is the body, already
 * serialized by you; it may be NULL only when `payload_len` is 0.
 *
 *     {"counter":258,"ident":{"domain":3,"version":7,"msg":4660}}
 *
 * THE BODY, AS BYTES OR AS A DESCRIPTION (e2e_wrap revision 2). In place of
 * `payload`, the values text may carry the body as what it is made from: a
 * `@body` member holding a `.proto` schema, a message and its field values.
 * The library's protobuf writer (wz_dissect_proto_encode's) builds the bytes
 * and this function puts the header in front of them, computing the CRC and the
 * length over them, so a caller that sends protobuf in a protected frame holds
 * ONE writer for both halves and not one of its own beside this library's.
 *
 *     {"counter":258,"ident":{"domain":3,"version":7,"msg":4660},
 *      "@body":{"files":[{"name":"pose.proto","text":"syntax = \"proto3\"; ..."}],
 *               "root_file":0,
 *               "message":"pkg.Pose",
 *               "values":{"x":1.5,"y":-2}}}
 *
 * `files` is the schema as wz_dissect_proto_encode takes it (a name and a text
 * per file; at least one), `root_file` is the index of the file `message` is
 * looked up from (absent: the first), `message` is the full name, package
 * included, of the message to build -- the string a declaration rule carries
 * after `@` as the body schema (`demo/pose=demo-a@pkg.Pose`) -- and `values`
 * is the field values in protobuf's JSON mapping, read exactly as
 * wz_dissect_proto_encode reads them. There is NO new symbol for this: `@body`
 * is a key of the text the function already takes, no header field can be called
 * that (a name is letters, digits, `_`, `-` and `.`), and a values text
 * without it reads as it always did. Pass `payload` NULL with `payload_len` 0
 * alongside it; giving bytes too is a refusal, because there is no rule for
 * which would win. An empty message is a body of no bytes and a frame of the
 * header alone. The document gains `body_message`, the message the body was
 * built from, and only then.
 *
 * The values text may nest 8 levels EXCEPT inside `@body`, whose `values` may
 * nest the writer's 64 (they sit two levels down in the text). The first
 * problem found is the one reported, in this order: the profile, the shape of
 * the values text, the description, the protobuf writer, then the header
 * values against the profile -- the header cannot be finished before the
 * body's bytes are known.
 *
 * A refusal about the body carries `"stage":"body"` (absent on every other).
 * A description that is not what it should be, or is given with bytes, is
 * refused at its place in YOUR text: `values_path` is `/@body/files/0/name`,
 * `/@body` and the like, or `values_offset` for text that is not JSON. The
 * protobuf writer's refusal keeps the writer's own keys -- `file`, `line` and
 * `column` for the schema, `field` and `expected` for a value that does not
 * fit -- and its `values_path` is moved to where the values sit in your text
 * (`/@body/values/readings/2/celsius`). Every refusal is a successful
 * DIAGNOSIS, and no frame is ever built around a body the writer refused.
 *
 * The verdict, with every step so a caller can check the arithmetic:
 *
 *     {"document":{"name":"e2e_wrap","revision":2},"ok":true,"profile":"demo",
 *      "frame":"76a31259001001020c081d3bdeadbeef",
 *      "payload_offset":12,"payload_bytes":4,
 *      "fields":[{"name":"crc","offset":0,"bytes":4,"raw":1990398553,"value":1990398553},
 *                {"name":"length","offset":4,"bytes":2,"raw":16,"value":16},
 *                {"name":"counter","offset":6,"bytes":2,"raw":258,"value":258},
 *                {"name":"ident","offset":8,"bytes":4,"raw":201858363,"value":50795060,
 *                 "parts":[{"name":"domain","value":3},{"name":"version","value":7},
 *                          {"name":"msg","value":4660}]}],
 *      "crc_computed":1990398553,
 *      "crc_fed":[{"item":"length","bytes":2,"hex":"0010"},
 *                 {"item":"ident","bytes":4,"hex":"0c081d3b"},
 *                 {"item":"@payload","bytes":4},
 *                 {"item":"counter","bytes":2,"hex":"0102"}],
 *      "length_field":16}
 *
 * `frame` is the header and the body as lowercase hex. A field's `raw` is the
 * integer on the wire and its `value` the logical value its parts are cut from
 * (`raw` with the `xor` undone). `crc_fed` is what went into the CRC, in order,
 * with the bytes of every header field; the body is counted, not repeated.
 *
 * wz_dissect_e2e_open -- what a received frame says.
 *
 *     {"document":{"name":"e2e_open","revision":3},"ok":true,"profile":"demo",
 *      "payload_offset":12,"payload_bytes":4,
 *      "fields":[ ...as above... ],
 *      "crc_ok":true,"crc_computed":1990398553,"crc_fed":[ ...as above... ],
 *      "length_field":16,"length_expected":16,"length_matches_frame":true}
 *
 * The body is whatever follows the header; its extent is never taken from the
 * length field. THE LENGTH IS INFORMATION, SEPARATE FROM THE CRC VERDICT:
 * `length_field` is what the field holds, `length_expected` what the profile's
 * rule gives for this frame, and `length_matches_frame` whether they agree. The
 * CRC is taken over the length field as it stands on the wire, never over a
 * length recomputed from the frame, so a sender that counts the length by
 * another rule than your profile's still produces frames whose CRC verifies and
 * shows only as `length_matches_frame` false, while damage shows as `crc_ok`
 * false, with the length facts clean unless the length field itself was hit.
 * The pair tells "the sender counts differently" from "bytes were damaged".
 * `crc_ok` compares the CRC field, whole, with the recomputed value.
 *
 * WHAT THIS DOES NOT DO. It does not judge a SEQUENCE of frames (the counter's
 * step, a repetition, the silence between valid frames): that needs state per
 * stream, and which streams a deployment has is yours to decide. The counter is
 * in `fields`, with `crc_ok` beside it, which is what a judge reads. It does
 * not serialize the body, and it does not know which profile a given topic
 * uses: you pass the profile. To have the BODY read by its .proto schema in the
 * same call, use wz_dissect_e2e_open_body, below.
 *
 * THE FAILURE MODES are the ones every document function here keeps. A text this
 * library was handed and refused is a successful DIAGNOSIS: both functions return
 * WZ_DISSECT_OK and write
 *
 *     {"document":{...},"ok":false,"profile_path":"/crc/field",
 *      "reason":"...","message":"profile /crc/field: ..."}
 *
 * The text that was refused is named by the key that locates the place:
 * `profile_path` (an RFC 6901 JSON pointer; "" is the document itself) or
 * `profile_offset` (a byte offset, when the text is not JSON at all) for the
 * profile, and `values_path` or `values_offset` for the values. A refusal that
 * is about no text -- a body too long for the length field, a frame shorter than
 * the header -- carries neither. The key is ABSENT where it does not apply and
 * never null: a top-level null is what this library reserves for a plane it
 * cannot feed. `message` is the one-line form.
 *
 * Returns WZ_DISSECT_ERR_INVALID_ARG, and no string, for a caller bug: a null
 * `profile_json`, `values_json` or `out`, a null `payload` or `frame` with a
 * non-zero length, or text that is not UTF-8. The memory rule does not move: the
 * verdict is a `char*` released by wz_dissect_string_free. */
int wz_dissect_e2e_wrap(const char *profile_json, const char *values_json,
                        const unsigned char *payload, size_t payload_len,
                        char **out);
int wz_dissect_e2e_open(const char *profile_json, const unsigned char *frame,
                        size_t frame_len, char **out);

/* (ABI 31) -- A PROTECTED FRAME OPENED WITH ITS BODY READ BY ITS SCHEMA: the
 * wz_dissect_e2e_open document, and the body's fields as the types of a .proto
 * schema read them, in one call.
 *
 * WHY IT IS HERE AND NOT IN YOUR PROGRAM. A body behind a protection header is
 * often protobuf, and the wire format carries a field's number and one of four
 * wire types and nothing else. Read without the schema, a sint32 of -3 is a
 * varint of 5, a double is eight bytes of hex, a packed run of integers is a
 * blob, and a string and a nested message are told apart by guessing. A
 * program that holds the schema and reads the bytes itself holds a second
 * READER of the wire format beside this library's one writer
 * (wz_dissect_proto_encode), and the two disagree exactly where the format is
 * unusual. This is the one typed reader: the schema is read by the reader the
 * writer uses, from the same file list, under the same rules.
 *
 * It is its own symbol and not a key of wz_dissect_e2e_open's input: that function
 * takes a profile and a frame, the profile is one description per PROTOCOL,
 * and the schema is one per MESSAGE.
 *
 * THE BODY DESCRIPTION. `body_json` names the schema the body is an instance
 * of, with the keys the wrap function's `@body` member uses for it, and only those:
 *
 *     {"files":[{"name":"pose.proto","text":"syntax = \"proto3\"; ..."}],
 *      "root_file":0,"message":"demo.Pose"}
 *
 * `files` is the schema (a name and a text per file, at least one; an import
 * is resolved by name against the list), `root_file` the index of the file
 * `message` is looked up from (absent: the first), and `message` the full
 * name, package included -- the string a declaration rule carries after `@` as
 * its body schema (demo/pose=demo-a@demo.Pose). The text nests at most 8
 * levels, like a profile.
 *
 * THE VERDICT is an e2e_open document (revision 3 since the header could be
 * compared with expected values, which adds nothing to this function's reading): every key
 * wz_dissect_e2e_open writes, `body_message` after `profile`, and `body` last.
 *
 *     {"document":{"name":"e2e_open","revision":3},"ok":true,"profile":"demo",
 *      "body_message":"demo.Pose","payload_offset":12,"payload_bytes":6,
 *      "fields":[ ... ],"crc_ok":true, ... ,"length_matches_frame":true,
 *      "body":{"decoded":true,"fields":[
 *        {"number":1,"name":"x","type":"sint32","offset":12,"bytes":2,"value":-3},
 *        {"number":2,"name":"label","type":"string","offset":14,"bytes":4,
 *         "value":"hi"}]}}
 *
 * THE LISTING. One entry per field AS IT OCCURS ON THE WIRE, in wire order:
 * `number`, `name` and `type` as the schema writes them (a scalar keyword, a
 * message's or an enum's full name, or map<K, V>), `offset` and `bytes` placing
 * the field in the FRAME (its tag and value), and the value.
 *
 *   - A message has `fields`, its own listing, in place of `value`. A map field
 *     is listed as what it is on the wire: one entry per map entry, whose
 *     `fields` are `key` (number 1) and `value` (number 2), the names protoc
 *     gives them and the paths wz_dissect_declarations_from_proto declares.
 *   - A packed run is one entry PER ELEMENT, each with the place of its own
 *     bytes inside the run. Packed and unpacked are both read for every
 *     repeated numeric, bool and enum field, whatever the schema says, as every
 *     protobuf parser reads them.
 *   - A field written twice is two entries, and so are two members of one
 *     oneof. A parser keeps the last (and merges a message); this listing shows
 *     what the sender wrote and resolves nothing.
 *   - A field the schema does not know -- a number no field has, or a known
 *     number under a wire type its type is never written with, which protobuf
 *     parsers treat as unknown too -- has `wire_type` (`varint`, `i64`, `len`
 *     or `i32`) and NO `name` and NO `type`; its `value` is the raw value of
 *     the wire type, an unsigned integer, or the bytes for `len`.
 *   - A value is written as protobuf's JSON mapping writes it, which is the
 *     form wz_dissect_proto_encode reads, so a value can be handed back to the
 *     writer as it stands: an integer is a number, and a string of digits past
 *     2^53 - 1 (the integer rule above); float and double are a number, or
 *     "NaN", "Infinity" or "-Infinity", and -0.0 keeps its sign; bool is true or
 *     false; string is a string; bytes is standard base64 with padding; an enum
 *     value is its name, or its number when the enum has none for it.
 *
 * A BODY THAT IS NOT A MESSAGE OF THE SCHEMA is a fact about the frame, not a
 * refusal of the call:
 *
 *     "body":{"decoded":false,"offset":16,"field":"demo.Pose.label",
 *             "reason":"a `string` field holds bytes that are not UTF-8"}
 *
 * `offset` is the byte of the FRAME the reader stopped at, and `field` the full
 * name of the field it was reading, present only when the problem is inside a
 * field the schema knows. The reasons: the bytes end inside a tag, a value or a
 * length; a varint longer than ten bytes or past 64 bits; field number 0 or one
 * above 2^29 - 1; the wire types 3 and 4 (group markers, which the writer never
 * writes and this reader does not walk) and 6 and 7 (none); a packed run that
 * does not end on an element; a string that is not UTF-8; messages nested more
 * than 64 deep. Nothing decoded before the problem is returned with it.
 *
 * THE HEADER DOES NOT GATE THE BODY. The body is the frame less the header,
 * never what the length field claims, and it is read whatever the header says:
 * a frame whose CRC fails or whose length field disagrees with the frame has
 * its body read like any other, with `crc_ok` and `length_matches_frame`
 * beside it. The reader looking at a failed CRC is the one who most wants to
 * see what the bytes say.
 *
 * REFUSALS, the first problem found, in this order: the profile (as
 * wz_dissect_e2e_open refuses it); the body description, at its place in YOUR
 * text, `body_path` (a JSON pointer) or `body_offset` (a byte, when the text is
 * not JSON); the schema, with the writer's own diagnostic keys -- `file`, `line`
 * and `column` for a place in a file, `file` alone for the file as a whole (the
 * message is not defined), none for an argument (a root_file outside the list);
 * then a frame shorter than the header. A refusal about the description or the
 * schema carries `"stage":"body"`. Every key that does not apply is ABSENT and
 * never null.
 *
 * WHAT THIS DOES NOT DO. It judges no sequence of frames (see
 * wz_dissect_e2e_open), and it does not choose a schema for a topic: you pass
 * it, as you pass the profile. The schema is read on every call.
 *
 * Returns WZ_DISSECT_ERR_INVALID_ARG, and no string, for a null
 * `profile_json`, `body_json` or `out`, a null `frame` with a non-zero length,
 * or text that is not UTF-8. The memory rule does not move: the verdict is a
 * `char*` released by wz_dissect_string_free.
 *
 * `wire_type` is a PASSENGER: a field the schema does not know carries the same
 * keys whatever its wire type.
 *
 * @values e2e_open wire_type
 * @carries e2e_open wire_type passenger */
int wz_dissect_e2e_open_body(const char *profile_json, const char *body_json,
                             const unsigned char *frame, size_t frame_len,
                             char **out);

/* (ABI 37) -- A PROTECTED FRAME OPENED AND ITS HEADER COMPARED WITH THE VALUES
 * YOU EXPECT: the wz_dissect_e2e_open document, and an `expectation`.
 *
 * WHY IT IS HERE AND NOT IN YOUR PROGRAM. A frame whose CRC verifies, whose
 * length agrees and whose counter follows can still carry the wrong Data ID: a
 * sender that stamps 6721 where the declaration says 0x1A40 is well formed in
 * every way wz_dissect_e2e_open judges, so a program showing that verdict shows a
 * frame that looks fine. The Data ID is in the opened header already (`fields`,
 * with the parts a field splits into); what it could not do was be compared, and
 * a comparison written beside the document is a second reader of the profile
 * beside this library's one.
 *
 * It is its own symbol and not a key of wz_dissect_e2e_open's input: the profile
 * is one description per PROTOCOL and the expected value is one per DECLARATION
 * (per topic). Folded into the profile it would make the profile a second thing.
 *
 * THE EXPECTATION. `expected_json` is the text wz_dissect_e2e_wrap takes for its
 * values: an object whose keys are header field names, each a number or, for a
 * split field, an object of numbers keyed by part name.
 *
 *     {"ident":{"msg":6721}}
 *
 * It may state a SUBSET of the fields and of a split field's parts: a Data ID is
 * one part of a field, and a caller that knows only that part says only that
 * part. What is compared is the LOGICAL value, with the `xor` undone: the value
 * wz_dissect_e2e_wrap builds a frame from, and the `value` of `fields`. The CRC
 * and the length have nothing to expect (`crc_ok` and `length_matches_frame`
 * judge them), and naming either is refused. So are a name that is no field, a
 * number for a split field, an object for a plain one, a part the field does not
 * have, a value stated twice, and a value that does not fit its field or part:
 * that last one can never match, so it is a mistake in the text and not a
 * finding.
 *
 * THE VERDICT is an e2e_open document (revision 3): every key
 * wz_dissect_e2e_open writes, and `expectation` last.
 *
 *     {"document":{"name":"e2e_open","revision":3},"ok":true,"profile":"demo",
 *      "payload_offset":12,"payload_bytes":4,"fields":[ ... ],"crc_ok":true,
 *      ... ,"length_matches_frame":true,
 *      "expectation":{"ok":false,"checked":2,
 *                     "differences":[{"field":"ident","part":"msg",
 *                                     "expected":6721,"found":6720}]}}
 *
 * `ok` is that there is no difference. `checked` is how many values were
 * compared: a plain field is one, and each part named is one. A difference names
 * the `field`, the `part` when the field is split and the expectation named one
 * (the key is ABSENT otherwise, never null), the value `expected` and the value
 * the frame carries, `found`; both are integers under the rule above (a string
 * past 2^53 - 1). A difference is a fact about the frame like a failed CRC, and
 * the call still answers WZ_DISSECT_OK. An empty object is an expectation of
 * nothing: ok, with `checked` 0.
 *
 * A text this library was handed and refused is a successful DIAGNOSIS, as for
 * every document function here: `ok` false with `expected_path` (an RFC 6901 pointer)
 * or `expected_offset` (a byte offset, when the text is not JSON) naming the
 * place, and `profile_path` or `profile_offset` for the profile. The first
 * problem found is the one reported, in this order: the profile, the expected
 * text, a frame shorter than the header, then the expected values against the
 * profile.
 *
 * Returns WZ_DISSECT_ERR_INVALID_ARG, and no string, for a null `profile_json`,
 * `expected_json` or `out`, a null `frame` with a non-zero length, or text that is
 * not UTF-8. The memory rule does not move: the verdict is a `char*` released by
 * wz_dissect_string_free. */
int wz_dissect_e2e_open_expecting(const char *profile_json,
                                  const char *expected_json,
                                  const unsigned char *frame, size_t frame_len,
                                  char **out);

/* (ABI 30) -- A TRANSPORT MESSAGE BUILT FROM THE FIELDS YOU SET, in the framing
 * the link wants, with a report of where each field sits in the bytes.
 *
 * WHY IT IS HERE. wz_dissect_transport_message reads a transport message and
 * nothing built one. A program that has to SEND a message it chose every field
 * of (a conformance tool aimed at its own nodes, checking how a peer handles
 * input that is well formed and unusual) either keeps a second, unpinned
 * understanding of the layout or takes bytes captured elsewhere. This function
 * writes the message through the generated codecs the session and the
 * dissector use, so the layout is read from one place, and it says where each
 * field of what it wrote is, so a caller that wants to change one field never
 * copies an offset or a width by hand. It is the writing half of
 * wz_dissect_transport_message: every unit it builds reads back through that
 * function, to the fields it was given.
 *
 * WHAT IT IS NOT. It builds a message from explicit fields and puts it in a
 * buffer. It has no destination, opens no socket, scans nothing and sends
 * nothing; where the unit goes is the caller's. It has no hidden mode either:
 * a message out of handshake order is a different message you asked for, and
 * a field set to a value no sender would choose is written the way the format
 * writes it, or refused by name if it does not fit.
 *
 * THE DESCRIPTION is a JSON text (read by the library's one JSON reader, as the
 * protected-frame functions above do, so what JSON5 admits is admitted and every key
 * and value is then checked strictly: an unknown key, a key written twice and a
 * value of the wrong type are refused). `message` names the message, and the
 * rest are its fields, none of which has a default you do not know about:
 *
 *     message     keys (required unless marked optional)
 *     init_syn    version, whatami, zid; optional resolution + batch_size
 *                 (together), extensions
 *     init_ack    the same, and cookie
 *     open_syn    lease_ms, initial_sn, cookie; optional lease_unit,
 *                 sn_resolution, extensions
 *     open_ack    lease_ms, initial_sn; optional lease_unit, sn_resolution,
 *                 extensions
 *     frame       reliable, sn; optional priority, sn_resolution, payload
 *     fragment    reliable, more, sn; optional priority, first, drop,
 *                 sn_resolution, payload
 *     keep_alive  (none)
 *     close       reason, session
 *
 * Join and Oam are not built by this function; asking for them is a refusal that
 * says so. `version` and `reason` are one byte. `whatami` is router, peer or
 * client, or the two bits (0 to 3; 3 is the value upstream calls reserved, and
 * is writable). `zid` is 1 to 16 bytes as hex, in WIRE order (the document the
 * dissector writes prints a zid in zenoh's own, reversed, spelling; this key is
 * the bytes). `resolution` is {"frame_sn":W,"request_id":W} with W one of
 * "8bit", "16bit", "32bit", "64bit", and `batch_size` is two bytes; they travel
 * together behind the S flag, and a message with neither has S clear. `cookie`,
 * `payload` and an extension's `zbuf` are hex. `lease_ms` is a lease in
 * milliseconds and `session` is whether a close ends the session (S set) or one
 * link. `reliable`, `more`, `first` and `drop` are booleans (`first` and `drop`
 * default to false; they are a Fragment's two markers, extension ids 2 and 3).
 * `priority` is 0 to 7 and, WHEN GIVEN, is written as the QoS extension even if
 * it is the default priority a session would leave out; leave the key out for
 * no extension. Integers are plain decimal numbers, or strings (decimal, or 0x
 * and hex digits) so a 64-bit value survives a reader that holds numbers as
 * doubles.
 *
 * EXTENSIONS of an INIT or an OPEN are a list, in wire order, of
 * {"id":N,"mandatory":false,"unit":true} | {"id":N,"z64":V} | {"id":N,"zbuf":HEX}:
 * the id is 0 to 15, exactly one body is named, and the encoding bits of the
 * entry's header and the chain bit follow from the body and the entry's place.
 * The function writes an extension of any id with any body, because what a peer does
 * with an extension it did not negotiate is a thing to try; it does not know
 * which are valid for which message. At most 8 extensions (the bound the
 * reader follows, so that the layout of the bytes can be read back).
 *
 * WHAT YOU SET AND WHAT THE FUNCTION DERIVES. You set every field the wire lets a
 * sender choose. The function derives only what the wire derives from them: the
 * header flags that say a part is present or which variant this is (S from
 * resolution/batch_size, A from init_ack/open_ack, Z from the extension chain
 * or the QoS and marker extensions, R and M from `reliable` and `more`, T from
 * the lease unit, the Close S from `session`), every length (the cookie's, an
 * extension's, the stream prefix), the width of every VLE, and the extension
 * headers. T is the one derived flag you may override: left alone, a lease that
 * is a whole number of seconds travels as seconds (T set, the form every sender
 * in this tree writes), and `lease_unit` "ms" or "s" writes the unit you name
 * ("s" for a lease that is not a whole number of seconds is refused).
 *
 * SEQUENCE NUMBERS AND THE NEGOTIATED RESOLUTION. You always supply sequence
 * numbers (`sn`, `initial_sn`): the function keeps no ring and derives none. You MAY
 * name the ring they live on, as `sn_resolution` (the same four words), and then
 * a sequence number outside it is refused with the largest value the ring
 * holds, and the report names that value and the widest the VLE can become. The
 * rings are zenoh's own (zenoh-pico's `_z_sn_max`):
 * 8bit holds 0 to 127 (a one-byte VLE at most), 16bit 0 to 16383 (two bytes),
 * 32bit 0 to 268435455 (four) and 64bit 0 to 9223372036854775807 (nine).
 * Upstream spells the same four masks
 * (`io/zenoh-transport/src/common/seq_num.rs` @
 * `const RES_U64: TransportSn = (u64::MAX >> 1) as TransportSn;`) and casts the
 * last to its 32-bit sequence number type, so on that ring a peer that is
 * upstream zenoh holds 0 to 4294967295. Without the key any 64-bit value is
 * written: the format has no ring of its own, a handshake sizes it.
 * WHICH FIELDS CHANGE WIDTH WITH THE RESOLUTION: only these, and only as the
 * VLE of their value does. `sn` of a Frame and of a Fragment and `initial_sn`
 * of an OPEN are VLEs whose width follows their VALUE, and the resolution bounds
 * the value, so it bounds the width. No transport message has a fixed-width
 * field whose width depends on a resolution; an INIT's own `resolution` is two
 * fields of that message (the bits of `sn_res`) and bounds nothing in it, and
 * the request id the other resolution sizes lives in network messages, which
 * this function carries as opaque `payload` bytes. Upstream reads a sequence
 * number as a 32-bit integer and truncates what is wider
 * (`commons/zenoh-codec/src/core/zint.rs` @ `uint_impl!(u32);`), so a value
 * past 2^32 - 1 is written as given and read back differently by that peer.
 *
 * DOES ANY TRANSPORT MESSAGE CARRY AN INTEGRITY FIELD OF ITS OWN? No. Read at
 * the pinned upstream (zenoh 1.10.1), no transport message carries a checksum,
 * CRC, MAC or signature over its own bytes, and none carries a field that a
 * sender computes from the rest of the message to let a receiver detect
 * damage. The places a reader might look, and what they are:
 *   - Frame, Fragment, KeepAlive, Close: header, sequence number, extensions
 *     and payload only:
 *     `commons/zenoh-protocol/src/transport/frame.rs` @ `pub struct Frame {`,
 *     `commons/zenoh-protocol/src/transport/fragment.rs` @ `pub struct Fragment {`,
 *     `commons/zenoh-protocol/src/transport/close.rs` @ `pub struct Close {` and
 *     `commons/zenoh-protocol/src/transport/keepalive.rs` @ `pub struct KeepAlive;`.
 *     Their reserved bits are reserved (reported as such below), not a check.
 *   - The cookie (InitAck, echoed in OpenSyn) is opaque bytes the ACCEPTOR makes
 *     and later checks: it encrypts its own state with a private cipher
 *     (`io/zenoh-transport/src/unicast/establishment/accept.rs` @
 *     `codec.write(&mut writer, &cookie).map_err(|_| {`) and compares a nonce on
 *     the echo (the same file @ `if input.cookie_nonce != cookie.nonce {`).
 *     Nothing on the wire defines it and a caller cannot compute a valid one; to
 *     send an accepted cookie, echo the one a real InitAck carried.
 *   - The Auth extension (id 3) is a challenge and response
 *     (`commons/zenoh-protocol/src/transport/init.rs` @
 *     `pub type Auth = zextzbuf!(0x3, false);`, and
 *     `commons/zenoh-protocol/src/transport/open.rs` @
 *     `pub type Auth = zextzbuf!(0x3, false);`). Its usrpwd method carries an HMAC
 *     of the password keyed by a nonce from the peer
 *     (`io/zenoh-transport/src/unicast/establishment/ext/auth/usrpwd.rs` @
 *     `let hmac = hmac::sign(&key, password)`, checked at the same file @
 *     `if hmac != open_syn.hmac {`) and its pubkey method an RSA-encrypted nonce
 *     (`io/zenoh-transport/src/unicast/establishment/ext/auth/pubkey.rs` @
 *     `pub(crate) nonce_encrypted_with_alice_pubkey: Vec<u8>,`): a proof of
 *     identity, not a protection of the message that carries it. The Shm
 *     (id 2, `commons/zenoh-protocol/src/transport/init.rs` @
 *     `pub type Shm = zextzbuf!(0x2, false);`) and MultiLink (id 4) extensions
 *     carry challenges of the same kind.
 *   - The Compression extension (id 6) negotiates an lz4 block with no
 *     checksum (`io/zenoh-transport/src/common/batch.rs` @
 *     `lz4_flex::block::compress_into(payload, b)`, and the same file @
 *     `lz4_flex::block::decompress_into(payload, into.as_mut())`), and the Patch
 *     extension (id 7) is a level.
 * A link may carry a checksum of its own (TCP and UDP do, and a normal socket
 * send cannot forge it); that is the link's, outside every unit this function
 * builds. A consumer that was going to build an integrity case for the
 * transport messages can drop it.
 *
 * FRAMING is the second argument, one of
 *
 *   - WZ_DISSECT_FRAMING_DATAGRAM: the message alone. One datagram is one unit
 *     (UDP, multicast).
 *   - WZ_DISSECT_FRAMING_TCP_STREAM: a 16-bit little-endian length, then the
 *     message (`commons/zenoh-protocol/src/transport/mod.rs` @
 *     `16 bits (2 bytes) may be prepended to the serialized message`): TCP,
 *     TLS, WebSocket, a QUIC stream. A body over 65535 bytes is refused.
 *   - WZ_DISSECT_FRAMING_LOWLATENCY_STREAM: a 32-bit little-endian length, then
 *     the message, on a streamed link whose session negotiated LowLatency
 *     (`io/zenoh-transport/src/unicast/lowlatency/link.rs` @
 *     `len = (buffer.len() - 4) as u32;`).
 *
 * The document carries BOTH the unit (what you write to the socket) and the
 * body (the same message without the prefix), whatever the framing.
 *
 * Passing a framing you did not get from these names is WZ_DISSECT_ERR_INVALID_ARG
 * and never a quiet fall back to datagram: a caller that believes it asked for
 * a stream prefix must not be given none.
 *
 * @unknown FRAMING caller-supplied */
#define WZ_DISSECT_FRAMING_DATAGRAM 0
#define WZ_DISSECT_FRAMING_TCP_STREAM 1
#define WZ_DISSECT_FRAMING_LOWLATENCY_STREAM 2

/* wz_dissect_transport_build -- the document.
 *
 *     {"document":{"name":"transport_build","revision":2},"ok":true,
 *      "prefix_bytes":2,"unit":"0600a5053103dead","body":"a5053103dead",
 *      "layout":[{"name":"unit_length","kind":"length","offset":0,"width":2,
 *                 "relative_to":"unit","encoding":"fixed","value":6,"min":0,
 *                 "max":65535,"bit_mask":null,"carrier":null,"stored":null,
 *                 "measures":"body","ring_max":null,"ring_max_width":null,
 *                 "within":null,"covered_by":null},
 *                ...]}
 *
 * for {"message":"frame","reliable":true,"sn":5,"priority":3,"payload":"dead"}
 * as WZ_DISSECT_FRAMING_TCP_STREAM. `unit` and `body` are lowercase hex.
 *
 * THE LAYOUT is the structural report: one row for every field of the message
 * in wire order, derived from the bytes by the same walker that reads them, so
 * an offset or a width is whatever a reader finds there. EVERY ROW HAS EVERY
 * KEY, `null` where a key does not apply to that row, so a consumer reads
 * `bit_mask` of a length or of a flag without asking which it has:
 *
 *   name         the field's name as the dissector gives it, with an extension's
 *                fields qualified by their place (`extensions[1].value`). Unique
 *                in a document.
 *   kind         what the field is; see below.
 *   offset       the byte offset of the field, counted from `relative_to`. For
 *                a bit-field or flag, the offset of the byte that holds it.
 *   width        the field's width in bytes now; for a bit-field, that of its
 *                byte.
 *   relative_to  what `offset` counts from; see below.
 *   encoding     how the integer is laid out; see below.
 *   value        the integer the field holds: a number, or a string past 2^53
 *                (see the integer paragraph above). `null` for a byte string
 *                (zid, cookie, payload, an extension's body).
 *   min, max     the values that keep the field as it is. For a `vle` they are
 *                the smallest and the largest value that encode in exactly
 *                `width` bytes (1 byte: 0 to 127; 2: 128 to 16383; and so on up
 *                to 9 bytes: 2^56 to 2^64 - 1), so a caller replacing the value
 *                with one in this range changes no other byte. For a `fixed`
 *                integer, 0 to the largest value `width` bytes hold. For a
 *                bit-field, the range of `stored`.
 *   bit_mask     for a bit-field or flag, the bits of the byte it owns; `null`
 *                for a field that owns whole bytes.
 *   carrier      for a bit-field or flag, the `name` of the row for the byte
 *                that holds it.
 *   stored       for a bit-field or flag, what its bits hold shifted down: the
 *                number to write back. It differs from `value` where the field
 *                stores a quantity differently from how it is read: `zid_len`
 *                stores the length minus one.
 *   measures     for a length, the `name` of the row whose bytes it counts, or
 *                `body` for the stream prefix.
 *   ring_max     for a sequence number, when you named the ring: its largest
 *                value; otherwise `null`.
 *   ring_max_width  for a sequence number, when you named the ring: the width
 *                in bytes of the VLE at `ring_max`, the widest the field can
 *                become in that session.
 *   within       (revision 2) for a row INSIDE another row's bytes, that row's
 *                `name`: a protected frame's rows, which only
 *                wz_dissect_transport_layout_e2e writes, are within the
 *                `payload` that carries them. `null` on a row of the transport
 *                message, and those are the rows that tile the body.
 *   covered_by   (revision 2) for a row a checksum is computed over, the
 *                checksum row's `name`: replacing its value makes that checksum
 *                wrong unless it is computed again. `null` otherwise, and on
 *                every row of the transport message, which has no checksum.
 *
 * `kind` is one of `length`, `sequence_number`, `reserved`, `flag` and `other`
 * in this document; the layout document adds `checksum` (a value computed over
 * other bytes of the message that a receiver computes again: a protected
 * frame's CRC), which only a protected frame's rows carry.
 * A `length` is a count of the bytes that follow (`cookie_len`, an extension's
 * `value_len`, the stream prefix `unit_length`) or one less than one
 * (`zid_len`). A `reserved` row is every bit of a byte that no field of that
 * message owns, which the format writes zero; it is derived as what the other
 * rows leave, so it cannot be typed wrong. A `flag` is a single bit that says a
 * part is present or a variant is taken. `other` is every other field. The
 * words are a closed set the library holds to a walk: a field that does not fit
 * one of the first four is `other`, a word is not added without moving the
 * document revision, and a field name the library has not classified is
 * refused, not defaulted.
 *
 * `encoding` is one of `fixed` (a fixed number of bytes, a byte string at the
 * width it has in this message, or a bit range inside one) and `vle` (a
 * variable-length integer); the layout document adds `big_endian` (a fixed
 * number of bytes holding an integer most significant byte first: a protected
 * frame's header field). `relative_to` is one of `unit` (counted from the
 * first byte of the unit as written to the link: only the stream length prefix
 * is placed this way) and `body` (counted from the message's header byte,
 * behind any prefix). In a unit, a `body` row is at `prefix_bytes + offset`.
 *
 * TO REPLACE A FIELD USING ONLY THE REPORT. For a `fixed` row, write the value
 * little-endian into `width` bytes at the offset; for a `big_endian` row, most
 * significant byte first. For a `vle` row, write a VLE
 * of the value into `width` bytes at the offset: seven bits at a time, least
 * significant first, the high bit of every byte but the last set, and in the
 * ninth byte of a 9-byte VLE all eight bits raw. For a row with a `bit_mask`,
 * write `stored` shifted up into the mask, in the byte at the offset, keeping
 * the other bits. A value in `min`..`max` keeps the field's width. The rows that
 * decide how the REST of the message is read -- a flag that says a part is
 * present (A, S, Z), a length, the message id, an extension's encoding bits --
 * change the reading of what follows when you replace them; that is what they
 * are for, and the report says which they are by their `kind` and name.
 *
 * WHAT THE LAYOUT COVERS. The transport message. A network message carried by a
 * Frame is one row, `payload`, because the carried bytes are the caller's and
 * their layout is a different message's (wz_dissect_transport_message reads it;
 * wz_dissect_transport_layout_e2e reports the protected frame a carried
 * message's payload holds, inside this row, under a profile you name);
 * a Fragment's `payload` is one row likewise. An extension is a header row with
 * its bit-fields and a body: `value` for a z64, `value_len` and `value` for a
 * zbuf, nothing for a unit.
 *
 * @values transport_build kind
 * @values transport_build encoding
 * @values transport_build relative_to
 * @carries transport_build encoding passenger
 * @carries transport_build kind passenger
 * @carries transport_build relative_to passenger
 *
 * A REFUSED DESCRIPTION is a successful DIAGNOSIS: the function returns
 * WZ_DISSECT_OK and writes
 *
 *     {"document":{...},"ok":false,"description_path":"/sn",
 *      "reason":"300 is outside the 8bit ring: a sequence number there is at most 127",
 *      "message":"description /sn: ..."}
 *
 * The place is `description_path` (an RFC 6901 JSON pointer; "" is the document
 * itself) or `description_offset` (a byte offset, when the text is not JSON at
 * all). A refusal that is about no text -- a body that does not fit the stream
 * prefix, or a message built whose report could not be given -- carries neither:
 * the key is ABSENT where it does not apply and never null, a top-level null being
 * what this library reserves for a plane it cannot feed. `message` is the
 * one-line form. A value that does not fit its field is refused at its key and
 * never truncated.
 *
 * Returns WZ_DISSECT_ERR_INVALID_ARG, and no string, for a caller bug: a null
 * `description_json` or `out`, text that is not UTF-8, or a `framing` no
 * constant names. The memory rule does not move: the document is a `char*`
 * released by wz_dissect_string_free, nothing is retained between calls, and no
 * callback runs. */
int wz_dissect_transport_build(const char *description_json, int framing,
                               char **out);

/* (ABI 32) -- THE REPORT OF A TRANSPORT MESSAGE THAT ALREADY EXISTS: the rows
 * wz_dissect_transport_build gives the bytes it built, for a unit you hold.
 *
 * WHY IT IS HERE. wz_dissect_transport_message says, for a captured message,
 * each field's name, span and value. It does not say what a field IS (a length,
 * a sequence number, reserved bits, a flag), which bits of a byte it owns, or
 * what a length counts, and that is exactly what a program that MUTATES a
 * captured frame has to know before it changes one. The report existed, and
 * only for bytes wz_dissect_transport_build had just made. A program without a
 * function for existing bytes rebuilt the frame from dissected values, which puts a
 * second decoder and a second encoder of the format in its tree, or kept its own
 * table of what each field means. This function answers for the bytes as they
 * stand, by the function and the renderer the build function answers by: ONE row
 * shape, ONE set of closed vocabularies, ONE integer rule, so what you read for
 * a built unit you read for a captured one, and a unit you build and feed back
 * here reports the same rows byte for byte.
 *
 * ARGUMENTS.
 *
 *   bytes, len      ONE unit as the framing writes it: the framing's length
 *                   prefix, if it has one, then a transport message. `bytes`
 *                   may be NULL when `len` is 0 (the answer is then a refusal).
 *                   Splitting a stream into units is yours, or the field
 *                   document's.
 *   framing         one of the WZ_DISSECT_FRAMING_* constants, as for
 *                   wz_dissect_transport_build, and refused the same way
 *                   (WZ_DISSECT_ERR_INVALID_ARG, never a quiet fall back to
 *                   datagram).
 *   sn_resolution   the ring the session's sequence numbers live on, as one of
 *                   "8bit", "16bit", "32bit" or "64bit" -- the words a
 *                   handshake's `sn_res_frame_sn` reads as, so a resolution read
 *                   off a captured INIT passes through unchanged -- or NULL when
 *                   you do not know it. Named, a sequence number's row carries
 *                   `ring_max` and `ring_max_width` as the build document does;
 *                   NULL, it carries null, and nothing else in the document
 *                   moves. Any other string is WZ_DISSECT_ERR_INVALID_ARG: the
 *                   words are the library's, so one it does not know is a bug
 *                   and not a ring.
 *
 * THE DOCUMENT (revision 2). The same rows as the transport_build document's
 * `layout`, key for key, in the same order, rendered by the same function:
 *
 *     {"document":{"name":"transport_layout","revision":2},"ok":true,
 *      "prefix_bytes":2,"body_bytes":4,
 *      "layout":[{"name":"unit_length","kind":"length","offset":0,"width":2,
 *                 "relative_to":"unit","encoding":"fixed","value":4,"min":0,
 *                 "max":65535,"bit_mask":null,"carrier":null,"stored":null,
 *                 "measures":"body","ring_max":null,"ring_max_width":null,
 *                 "within":null,"covered_by":null},
 *                ...]}
 *
 * for the unit 04 00 25 05 de ad as WZ_DISSECT_FRAMING_TCP_STREAM (a Frame, R
 * set, sequence number 5, payload dead). `prefix_bytes` is the width of the
 * framing's prefix and `body_bytes` the bytes behind it, so a row relative to
 * `body` is at `prefix_bytes + offset` in the unit you passed. The row keys, and
 * the three vocabularies `kind`, `encoding` and `relative_to`, are described at
 * wz_dissect_transport_build above: the same words with the same meaning, and the
 * same revision rule -- a word added to one of them moves the document revision
 * of BOTH documents in the round it is added. The library holds this document's
 * words to the build document's and the two only a protected frame's rows
 * carry, `checksum` and `big_endian` (revision 2), which the build function, building
 * transport messages, never writes. An integer cell past 2^53 is a string, as
 * there.
 *
 * TO MUTATE A FIELD USING ONLY THE REPORT is the build document's recipe, to the
 * letter: write `value` into `width` bytes at the offset, little-endian for a
 * `fixed` row and as a VLE for a `vle` row, and into `bit_mask` of the byte at
 * the offset for a bit-field. A value in `min`..`max` keeps the field's width. A
 * length, a flag that says a part is present and the message id change what the
 * REST of the message means when you replace them; the report says which they are
 * by `kind` and name. Feed the mutated unit back to this function: a unit that still
 * reads reports its new rows, and one that no longer reads is a refusal that says
 * why, which is the answer a mutation tool wants.
 *
 * A REFUSAL IS A VALUE. For bytes the report cannot be given for, the function
 * returns WZ_DISSECT_OK and writes
 *
 *     {"document":{"name":"transport_layout","revision":2},"ok":false,
 *      "reason":"the tcp_stream framing's length prefix announces 4 bytes and 3 follow it: the unit is cut short or holds more than one message",
 *      "message":"..."}
 *
 * for 04 00 25 05 de as WZ_DISSECT_FRAMING_TCP_STREAM, with `message` the
 * one-line form (today the same text as `reason`). It is never a truncated
 * report, never a report with some rows guessed, and never a null at the top
 * level. The keys are `document`, `ok`, `reason` and `message` and nothing else,
 * because the refusal is about the bytes as a whole and the walker does not name
 * where a read gave out. `reason` is for a person: do not parse it. The bytes are
 * refused when
 *
 *   - they do not read as a transport message (they end inside a field, a
 *     length runs past the end, an extension chain is too long);
 *   - their Z flag says an extension chain follows and no byte does (a message
 *     cut at the end of its fixed part);
 *   - they read as a message the report does not cover: Join, Oam, or a message
 *     id the transport space does not name. The report covers Init, Open, Close,
 *     KeepAlive, Frame and Fragment, which is every message transport_build
 *     builds. On a LowLatency link the messages after the handshake are NETWORK
 *     messages, which are not transport messages: wz_dissect_transport_message_in
 *     reads those;
 *   - a stream framing's prefix does not announce exactly the bytes behind it.
 *     The report says `unit_length` measures `body`, and a prefix that does not
 *     would make that a lie, so a capture cut short, or one that holds the start
 *     of the next unit, is refused with both numbers. Pass the message alone as
 *     WZ_DISSECT_FRAMING_DATAGRAM to have its rows regardless;
 *   - bytes follow a message that has no tail (everything but Frame and
 *     Fragment). A Frame or a Fragment keeps its tail as ONE row, `payload`, so
 *     bytes after it are payload, and a datagram cut inside the payload is a
 *     shorter message and is reported as one;
 *   - a VLE is not the shortest encoding of its value (a sequence number 5
 *     written in two bytes). The format reads it and the row's `min` and `max`
 *     would be wrong about its width, so it is refused by field and not reported
 *     with wrong bounds.
 *
 * A network message carried by a Frame is the `payload` row, as for the build
 * function: the carried bytes are yours, and wz_dissect_transport_message reads them.
 * A sequence number above the ring you named is REPORTED: `value` above
 * `ring_max` is a fact about the session and not about the bytes, and you compare
 * the two.
 *
 * `kind`, `encoding` and `relative_to` are PASSENGERS here as they are there:
 * every row carries every key whichever word it has.
 *
 * @values transport_layout kind
 * @values transport_layout encoding
 * @values transport_layout relative_to
 * @carries transport_layout encoding passenger
 * @carries transport_layout kind passenger
 * @carries transport_layout relative_to passenger
 *
 * Returns WZ_DISSECT_ERR_INVALID_ARG, and no string, for a caller bug: a null
 * `out`, a null `bytes` with a non-zero `len`, a `framing` no constant names, or
 * an `sn_resolution` that is not NULL and not one of the four words. The memory
 * rule does not move: the document is a `char*` released by
 * wz_dissect_string_free, the bytes are read for the call and not kept, nothing
 * is retained between calls, and no callback runs. */
int wz_dissect_transport_layout(const unsigned char *bytes, size_t len,
                                int framing, const char *sn_resolution,
                                char **out);

/* (ABI 56) -- THE SAME REPORT, AND THE PROTECTED FRAMES A FRAME'S MESSAGES
 * CARRY: wz_dissect_transport_layout's document for the unit, with the rows of
 * the end-to-end header each carried message's payload holds under a profile.
 *
 * WHY IT IS HERE. A program that mutates a captured frame picks the bytes to
 * change by a row of the report, and the report stopped at the transport
 * message: a Frame's network messages were one row, `payload`. A protected
 * frame's header -- its CRC, its length, its counter -- lies inside that row,
 * at a place that moves with the key, the extensions and the encoding of each
 * message, so a fixed bit position cannot name it, and computing the place is
 * a second reader of the network message and of the profile. This function
 * reports those fields as rows of the same report, read by the walker and the
 * profile reader every other function uses.
 *
 * ARGUMENTS. `bytes`, `len`, `framing` and `sn_resolution` are
 * wz_dissect_transport_layout's, refused the same way. `profile_json` is a
 * profile, the text wz_dissect_e2e_wrap and wz_dissect_e2e_open take; NULL, or
 * text that is not UTF-8, is WZ_DISSECT_ERR_INVALID_ARG (call
 * wz_dissect_transport_layout for no profile). A profile that does not read is
 * a REFUSAL document naming its place, `profile_path` (an RFC 6901 pointer) or
 * `profile_offset` (a byte, when the text is not JSON), in the words the
 * protected-frame functions refuse it in; the unit is not read then.
 *
 * THE DOCUMENT is transport_layout's, revision 2: every row
 * wz_dissect_transport_layout writes for the same unit, in the same order, and
 * after them, for each message the Frame carries at index i (the index of its
 * entry in the field document's `carried`) whose payload is inline bytes at
 * least as long as the profile's header:
 *
 *   carried[i].e2e           the protected frame: the payload's bytes,
 *                            `within` the `payload` row.
 *   carried[i].e2e.<field>   one row per header field of the profile, in the
 *                            profile's order, `within` the frame, `big_endian`,
 *                            `value` the integer AS WRITTEN (a field's `xor` is
 *                            not undone, so `value` is what a replacement
 *                            writes back), `min` 0 and `max` the largest
 *                            integer of its width. The CRC field is a
 *                            `checksum`, the length field a `length` that
 *                            `measures` the frame (by the profile's rule, which
 *                            may leave fields out of the count), the counter a
 *                            `sequence_number`, every other field `other`. A
 *                            split field is one row: its parts are bits of the
 *                            integer, which the profile names.
 *   carried[i].e2e.@payload  the bytes after the header, `within` the frame,
 *                            named by the word the profile's `cover` list names
 *                            them by.
 *
 * A row the profile's CRC is computed over carries the CRC row's name in
 * `covered_by`. The rows say where the fields ARE if the payload is a frame
 * under this profile; they do not say it is one: which keys a profile covers
 * is the declarations', and a unit does not always hold its keys. A Fragment's
 * payload is a piece of a batch and has no frame rows, and neither has a
 * payload in shared memory or one shorter than the header.
 *
 * TO MAKE A CHECKSUM WRONG: write any value other than `value`, most
 * significant byte first, into the checksum row's `width` bytes at its offset
 * (in the unit, `prefix_bytes + offset`). The frame's other fields and the
 * transport message do not move. TO CHANGE A COVERED FIELD AND KEEP THE
 * CHECKSUM RIGHT (a counter that skips): read the frame at the
 * `carried[i].e2e` row with wz_dissect_e2e_open, build it again with the field
 * changed with wz_dissect_e2e_wrap, and write the new frame over that row; a
 * frame of the same body and profile has the same length.
 *
 * Returns WZ_DISSECT_ERR_INVALID_ARG, and no string, for what
 * wz_dissect_transport_layout refuses and for the `profile_json` above. The
 * memory rule does not move: the document is a `char*` released by
 * wz_dissect_string_free, the bytes and the profile are read for the call and
 * not kept, nothing is retained between calls, and no callback runs. */
int wz_dissect_transport_layout_e2e(const unsigned char *bytes, size_t len,
                                    int framing, const char *sn_resolution,
                                    const char *profile_json, char **out);

/* ABI revision 9 -- what this build can READ, without a capture.
 *
 * Writes {"link_types":"0 NULL, 1 ETHERNET, ...",
 *         "ext_bodies":{"zbuf":"Auth/pubkey, ...","z64":"Declare/node_id, ..."},
 *         "payload_field_types":"u8, i8, u16le, ...",
 *         "payload_formats":["cbor","json","protobuf","text"]}
 *
 * Revision 5 -- `payload_formats` is the list of payload formats this build
 * decodes without a declared layout, by name, in the order the build lists
 * them. A reader that shows its operator which sub-decoders exist reads this
 * instead of keeping a list of its own, which ages the moment a build gains a
 * format. A name in it is one a payload rule or a declaration may use. It is
 * NOT a closed set a consumer may switch on: it says what THIS build has, and
 * a later build may list more. An addition; nothing retires.
 *
 * Revision 6 -- `functions` lists every pcap function this ABI exports, in
 * declaration order, each as {"name":...,"subsumed_by":...}:
 * `subsumed_by` names the function that answers the same question with more
 * arguments, and is null for a function that is the current shape. A program
 * choosing which function to call reads it here or beside the declaration. The
 * list's earlier key carries the same rows at this revision and is retiring: the
 * next revision drops it, so read `functions`.
 *
 * The third key is why the document moved to revision 2. A consumer
 * writing a format DEFINITION (see the declarations function above) needs the
 * type spellings before it has a capture to try them on, and a list copied
 * into its own notes ages the moment this table grows. Read the revision off
 * the envelope rather than assuming the key is there.
 *
 * The document is at REVISION 3, and the fourth key is `value_families`:
 *
 *     "value_families":[{"name":"fields","revision":106,"key":"state",
 *                        "values":["decoded","encoding_mismatch",...]}, ...]
 *
 * every key in every document whose VALUE this build draws from a closed set,
 * with that set. `name` and `revision` say which document and which revision of
 * it the words belong to. It is the same argument as the key above, one axis
 * over: a consumer that switches on `payload_decode.state` has that vocabulary
 * copied into its own switch, and a revision widened it under a key that did not
 * move. Compare what you were written against with what this reports and you
 * can SAY there is a word you do not know, instead of meeting it as a
 * fallthrough. See "EVERY DOCUMENT SAYS ITS OWN REVISION" at the top.
 *
 * Two questions the command-line analyzer's help has answered for a while and
 * this surface could not. Both matter for the same reason: an unread capture reports
 * `messages decoded: 0`, and so does a capture with no zenoh traffic in it, so
 * a consumer that cannot ask which link types this build decodes cannot tell
 * its operator to re-capture. Likewise an extension body this build does not
 * open goes out as `value` -- raw bytes -- which reads exactly like "there was
 * no structure here".
 *
 * The strings are DERIVED from the link-type match and the two body dispatches
 * themselves, and are the same strings the terminal prints. A consumer wanting
 * them as lists splits on ", " and cannot be shown a different answer than
 * `--help` gives. */
int wz_dissect_readable_surfaces(char **out);

/* -- ABI revision 11 -- THE LIVE FUNCTION -------------------------------------
 *
 * Every function above takes a whole capture and hands back a document. That is
 * right for a FILE, which ends, and wrong for a LINK, which does not: a
 * consumer watching a running system could either re-hand the same growing
 * buffer in and pay a full re-dissection per call, or cut the stream into
 * windows and lose every message that straddles a cut.
 *
 * This is the other shape. Open a handle, feed it packets as they arrive,
 * and take the messages that became decodable into a buffer you own:
 *
 *     wz_dissect_live *h;
 *     if (wz_dissect_live_open(WZ_DISSECT_LIMITS_LIVE_TAP, &h)) { ... }
 *     for (;;) {
 *         wz_dissect_live_push(h, link_type, ts_ns, pkt, pkt_len);
 *         wz_dissect_record buf[256];
 *         size_t n;
 *         while (!wz_dissect_live_drain(h, buf, 256, &n) && n) {
 *             ...                        // render buf[0..n]
 *             if (n < 256) break;        // a short count means drained
 *         }
 *     }
 *     wz_dissect_live_close(h);
 *
 * READ THE MEMORY RULE AT THE TOP OF THIS FILE FIRST. This family is the
 * one exception to it, the exception is stated there, and nothing else in
 * this header creates anything you have to give back except a char*.
 */

/* A live dissection. Opaque: its size and contents are this library's, and
 * a consumer holds only the pointer. */
typedef struct wz_dissect_live wz_dissect_live;

/* The `ts_ns` you pass when you have no clock reading, and the value a
 * record carries back when nothing timed it.
 *
 * NOT zero, and that is the whole reason it is spelled out: zero is a legal
 * instant, and a sentinel colliding with it would report a tap whose clock
 * starts at zero as a tap with no clock.
 *
 * @unknown NO not-an-enumeration */
#define WZ_DISSECT_NO_TIMESTAMP UINT64_MAX

/* wz_dissect_record.kind -- the message kinds. Derived from the decoder's
 * own variants, so a kind this build gained
 * appears here and in that match on the same commit.
 *
 * 0 and 255 sit at the ends deliberately. UNDECODABLE is not a message kind
 * at all -- it is this reader failing -- and UNKNOWN is a MID this build
 * does not recognise, which is a fact about the wire. Both are answers, and
 * neither is the absence of one. The numbers in between are contiguous so a
 * kind added later gets the next one and a consumer's switch falls through
 * to its own default rather than onto a neighbour's case.
 *
 * AND WHAT THAT DEFAULT MEANS, which this block used to stop short of.
 * A kind number this header does not list is the THIRD not-knowing named at
 * the top of this file: the library is NEWER than your header. It is NOT
 * UNKNOWN. UNKNOWN is a fact about the WIRE that wz measured and is reporting;
 * a default is a fact about your own build being older than the library it
 * linked. Folding the second into the first would report strange traffic where
 * there was none.
 *
 * @unknown KIND newer-build
 * @unknown-sentinel KIND UNKNOWN */
#define WZ_DISSECT_KIND_UNDECODABLE 0
#define WZ_DISSECT_KIND_INIT 1
#define WZ_DISSECT_KIND_OPEN 2
#define WZ_DISSECT_KIND_CLOSE 3
#define WZ_DISSECT_KIND_KEEPALIVE 4
#define WZ_DISSECT_KIND_FRAME 5
#define WZ_DISSECT_KIND_FRAGMENT 6
#define WZ_DISSECT_KIND_JOIN 7
#define WZ_DISSECT_KIND_OAM 8
/* Bare network envelope on a negotiated lowlatency link; no Frame or SN. */
#define WZ_DISSECT_KIND_NETWORK 9
/* The SCOUTING namespace's two messages, on records whose origin
 * is WZ_DISSECT_ORIGIN_SCOUTING. They share this one kind space rather than
 * starting their own at 1, because a consumer switches on `kind` alone and a
 * Scout numbered 1 would land on its Init case: the wire bytes are 0x01 in
 * both namespaces, and which one is meant is exactly what the numbers must
 * not leave to the switch. UNKNOWN (255) on a scouting record is a MID this
 * build does not know in that namespace; UNDECODABLE (0) is the same failure
 * it is everywhere. The next transport kind takes 12. */
#define WZ_DISSECT_KIND_SCOUT 10
#define WZ_DISSECT_KIND_HELLO 11
#define WZ_DISSECT_KIND_UNKNOWN 255

/* wz_dissect_record.origin -- which of a flow's message lists this came
 * out of. A flow can carry several at once (a UDP conversation may hold
 * cleartext datagrams AND messages recovered from inside QUIC), and they
 * are different lists rather than one interleaved one.
 *
 * An origin this header does not list means the library is NEWER than
 * your header; wz assigns this field from a match over its own list types and
 * has no "I could not tell" to report, so unlike KIND there is no sentinel
 * value here and none is missing. Group such a record under whatever your UI
 * calls "another list of this flow" -- not under an error.
 *
 * @unknown ORIGIN newer-build */
#define WZ_DISSECT_ORIGIN_STREAM 1
#define WZ_DISSECT_ORIGIN_DATAGRAM 2
#define WZ_DISSECT_ORIGIN_QUIC_STREAM 3
#define WZ_DISSECT_ORIGIN_QUIC_DATAGRAM 4
#define WZ_DISSECT_ORIGIN_SERIAL 5
/* A datagram flow's SCOUTING list: Scout and Hello, the messages
 * sent BEFORE any session. wz_dissect_live_drain hands them out after every
 * other list, under the same watermark rule, on the datagram flow's flow_id
 * and a list_id of their own. `anchor` is the packet index
 * (WZ_DISSECT_ANCHOR_PACKET), the unit is the whole datagram so batch_index
 * and unit_offset are 0, `flags` is 0 because every flag is a verdict about a
 * session, and `kind` is WZ_DISSECT_KIND_SCOUT / _HELLO / _UNKNOWN /
 * _UNDECODABLE. wz_dissect_live_message_bytes answers
 * WZ_DISSECT_ERR_NO_BYTE_SOURCE for them, as it does for any datagram: the
 * bytes are the packet you pushed. A build whose header predates this value
 * groups these records under "another list of this flow", as the policy above
 * says -- which is what they are. */
#define WZ_DISSECT_ORIGIN_SCOUTING 6

/* wz_dissect_record.anchor_space -- how to read `anchor`. They are small
 * numbers either way and cannot be told apart by looking, which is why the
 * record says. A PACKET index must not be added to anything.
 *
 * An anchor space this header does not list means the library is NEWER
 * than your header. This is the family where guessing costs the most: the
 * whole point of the field is that the two spaces cannot be told apart by
 * looking, so a consumer that treated an unknown space as either of the two it
 * knows would do arithmetic on a coordinate whose units it does not have. Do
 * not compare or subtract such an anchor; show it and say the space is one
 * this build does not know.
 *
 * @unknown ANCHOR newer-build */
#define WZ_DISSECT_ANCHOR_PACKET 0
#define WZ_DISSECT_ANCHOR_STREAM_BYTES 1

/* wz_dissect_record.flags -- zero for an ordinary message.
 *
 * This family answers not-knowing DIFFERENTLY from the enumerated
 * ones, which is why it gets its own policy rather than a reserved member. A
 * flags word is a SET, not one value: a bit this header does not name is a
 * remark the library is making that your build has no use for, and IGNORING IT
 * is correct. Mask with the bits you know (`flags & WZ_DISSECT_FLAG_*`) rather
 * than switching on the word. Adding a "reserved" member here would have been
 * the wrong fix -- it would name a value, and there is no value to name.
 *
 * @unknown FLAG ignore-bits */
/* The frame's wire length exceeded the batch_size its session's InitAck
 * agreed to: a protocol violation by the sender. The message still
 * decoded, and is reported rather than dropped -- dropping is what makes a
 * non-conforming peer invisible. */
#define WZ_DISSECT_FLAG_EXCEEDS_NEGOTIATED_BATCH 0x1u
/* This message cannot occur on the link that carried it (an INIT or OPEN on
 * a multicast-capable link), so it was decoded and reported but NOT folded
 * into the session context. */
#define WZ_DISSECT_FLAG_INADMISSIBLE_ON_LINK 0x2u
/* The first message after the reader recovered its framing. Whatever stood
 * between the loss and this message was skipped. */
#define WZ_DISSECT_FLAG_AFTER_RESYNC 0x4u

/* ONE decoded transport message.
 *
 * 56 bytes, 8-aligned, with every field explicitly sized. Both sides assert
 * that -- the library in its own tests, and a sizeof/offsetof block compiled
 * from this header -- because
 * this is the one output of this library that is raw memory rather than
 * text: a field inserted or widened gives a consumer plausible garbage (an
 * anchor that is half a timestamp) with no error anywhere.
 *
 * The `_v1` is the compatibility statement. A field read by OFFSET cannot
 * tolerate an unknown one, so a layout change is a new struct and a new
 * function, never a new meaning for this one. */
typedef struct wz_dissect_record {
    /* When this message was CAPTURED, in nanoseconds: the instant of the packet
     * that carried its first byte (the byte its field row's `first_byte`
     * names), or WZ_DISSECT_NO_TIMESTAMP if no clock was ever set. Three
     * things, and the first two look alike:
     *
     *   - it is the capture's own time for the message, to the nanosecond you
     *     pushed it at (a classic pcap's microsecond fraction, widened). It is
     *     NOT the clock as of the moment this reader decoded the message: a
     *     message decoded from bytes that waited behind a hole in a TCP stream
     *     carries the instant of ITS packet, and not the instant the capture
     *     ended. Until field-document revision 31 this field held that
     *     decoding-time clock truncated to the millisecond it fell in, so it
     *     ended in six zeros; it keeps every digit now, and a consumer that
     *     divided it by a million sees what it always saw;
     *   - a push carrying WZ_DISSECT_NO_TIMESTAMP leaves the clock WHERE IT
     *     STOOD, so a record can carry the instant of an earlier packet.
     *     That is a different fact from having no clock, and only the
     *     second reports the sentinel;
     *   - sort on it for time order, and read wz_dissect_live_drain for what
     *     equal values mean. */
    uint64_t ts_ns;
    /* The CONVERSATION: a number this handle assigns each flow it sees, from
     * zero, in order of first appearance. Stable for the life of the handle,
     * meaningless outside it.
     *
     * Everything one UDP conversation carries shares this -- the cleartext
     * messages and whatever was recovered from inside QUIC alike -- because
     * that is what grouping by "connection" means. */
    uint64_t flow_id;
    /* The COORDINATE SPACE: a number per message LIST, on the same counter,
     * so a flow_id and a list_id are never the same number.
     *
     * TWO RECORDS' ANCHORS ARE COMPARABLE EXACTLY WHEN THIS MATCHES, and that
     * is the whole of what the field is for. A flow can carry several lists at
     * once, and the QUIC-stream ones are byte offsets that each start at zero
     * -- so grouping by (flow_id, origin) would put two streams' byte 0 in one
     * space and read two distinct messages as one. `origin` cannot express the
     * difference, because a stream's identity is a number the wire chose.
     *
     * It also moves when a list is REPLACED: a flow evicted and reopened under
     * the same 5-tuple restarts its offsets, so it gets a new id rather than
     * inheriting coordinates that no longer mean anything. */
    uint64_t list_id;
    /* Where the message sits. Read it according to `anchor_space`: a packet
     * INDEX (which is your own push ordinal, counting from zero) or a byte
     * offset within one direction of this list's stream. Comparable only
     * against a record carrying the same `list_id`. */
    uint64_t anchor;
    /* The length the framing unit DECLARED, in bytes. */
    uint64_t unit_len;
    /* Which message of its framing unit this is, from zero. A batch puts
     * several messages at one anchor and this is what keeps them apart. */
    uint32_t batch_index;
    /* Byte offset of this message within its framing unit. */
    uint32_t unit_offset;
    /* 0 = direction A, the half that travels from the flow's lower endpoint to
     * its higher one; 1 = B, the other half. Not a role: the initiator's half
     * is A or B according to which end sorts lower. See "WHICH HALF IS `a`". */
    uint8_t direction;
    /* WZ_DISSECT_ANCHOR_*. */
    uint8_t anchor_space;
    /* WZ_DISSECT_ORIGIN_*. */
    uint8_t origin;
    /* WZ_DISSECT_KIND_*. */
    uint8_t kind;
    /* WZ_DISSECT_FLAG_* bits, or zero. */
    uint32_t flags;
} wz_dissect_record;

/* Open a live dissection. `limits` is WZ_DISSECT_LIMITS_LIVE_TAP for a link,
 * or WZ_DISSECT_LIMITS_NONE for a bounded replay you want nothing discarded
 * from. An unknown value is WZ_DISSECT_ERR_INVALID_ARG and never a quiet
 * fall back to unbounded: on a function whose input does not end, a caller that
 * believes it asked for a ceiling must not be given none.
 *
 * On WZ_DISSECT_OK, `*out` is a handle to be released exactly once with
 * wz_dissect_live_close.
 *
 * @bound limits work-ceiling -- it bounds what the handle RETAINS between
 * packets, and wz_dissect_live_lost is what it discarded. */
int wz_dissect_live_open(int limits, wz_dissect_live **out);

/* (ABI 43) -- OPEN A LIVE HANDLE WITH THE TWO CEILINGS ON DECODED MESSAGES SET
 * BY YOU: how many ONE flow keeps, and how many the handle keeps IN ALL.
 *
 * WHY THE NUMBERS ARE ARGUMENTS WHEN THE PRESET IS NOT. A preset is a closed
 * enumeration so that no limits struct crosses this boundary and freezes today's
 * axes into the ABI. These two are the exception because only the caller can
 * choose them: how many rows a viewer's list holds is the viewer's, and a ceiling
 * that is not the list's limit either trims rows the list still shows or holds
 * rows the list has already dropped. With `frames_total` equal to the list's row
 * limit the handle holds what the list holds, and the trim the list makes and the
 * trim the handle makes take the same rows.
 *
 * WHAT EACH BOUNDS, EXACTLY.
 *
 *   frames_per_flow  The most decoded messages ONE flow keeps: a stream flow's
 *                    messages; a datagram flow's cleartext, scouting and recovered
 *                    RFC 9221 messages TOGETHER; and each recovered QUIC stream on
 *                    its own. The memory it gives is a bound times the NUMBER OF
 *                    FLOWS (at most 1,024 held in each of the two flow tables
 *                    under this preset), so 16 flows at 10,000 hold 160,000.
 *   frames_total     The most decoded messages the handle keeps IN ALL, over every
 *                    stream flow's messages and every datagram flow's cleartext,
 *                    scouting and RFC 9221 messages. The OLDEST in the capture go
 *                    first, whichever flow holds them: "oldest" is the order a
 *                    capture is read in (the packet a message resolves to, and
 *                    within one packet the order of the flows). It is the bound
 *                    the person who set a row limit meant.
 *
 * NOT COUNTED by frames_total: a recovered QUIC STREAM, whose messages are offset
 * in stream bytes (a coordinate that means something else in each stream, so
 * "oldest" has no answer across streams) and which stays bounded by
 * frames_per_flow alone; and the serial line, which neither ceiling bounds.
 *
 * The two apply together and a message goes when EITHER says so. A message taken
 * by either is counted in `dropped_by_limits.frames` (or `scouting`), and the
 * document says which ceilings were in force under `dropped_by_limits.caps`
 * (`frames_per_flow` and `frames_total`).
 *
 * `0` for either leaves the live-tap preset's own figure: 10,000 per flow and
 * 100,000 in all. Every other axis is the live-tap preset's. A value too large
 * for this platform's size_t is WZ_DISSECT_ERR_INVALID_ARG, never a quiet clamp,
 * and a null `out` is the same error.
 *
 * WHAT IT COSTS. Once the ceiling is reached each message that arrives passes
 * over the flow tables to find the oldest: proportional to the number of flows
 * held, which the preset bounds.
 *
 * On WZ_DISSECT_OK, `*out` is a handle to be released exactly once with
 * wz_dissect_live_close. */
int wz_dissect_live_open_bounded(uint64_t frames_per_flow, uint64_t frames_total,
                                 wz_dissect_live **out);

/* (ABI 61) -- OPEN A LIVE HANDLE UNDER OPTIONS: a limit preset, the ceilings
 * you choose over it, and the link types to read as raw zenoh serial bytes.
 *
 * WHY A STRUCT WHEN THE PRESET IS AN INT. The preset is a closed enumeration
 * so that this library's limits do not cross the boundary. The axes only you
 * can choose had to cross anyway -- how many rows your list holds, which link
 * type your capture tool wrote a serial line on -- and a function per combination
 * of them is what this replaces: wz_dissect_live_open is this function with only
 * `limits` set, and wz_dissect_live_open_bounded is it with the live-tap
 * preset and the two frame ceilings. The struct is SIZED: a later revision
 * appends a field for a later axis you choose, and a caller compiled before
 * it is read as having left it zero. The preset still carries every axis no
 * field names.
 *
 *     static const unsigned int serial[] = { 147 };   // LINKTYPE_USER0
 *     wz_dissect_live_options o;
 *     wz_dissect_live *h;
 *     memset(&o, 0, sizeof o);
 *     o.size = sizeof o;
 *     o.limits = WZ_DISSECT_LIMITS_NONE;
 *     o.serial_link_types = serial;
 *     o.serial_link_type_count = 1;
 *     if (wz_dissect_live_open_with(&o, &h)) { ... }
 *     wz_dissect_live_follow_lent(h, file, file_len);  // the whole file
 *     wz_dissect_live_end(h);                          // it has ended
 *
 * A CAPTURE FILE is read through the handle, with wz_dissect_live_follow or
 * wz_dissect_live_follow_lent over the whole file, wz_dissect_live_followed to
 * tell a cut file from a whole one, and wz_dissect_live_end once it is read.
 * That is the walk wz_dissect_pcap_replay makes -- the replay function IS a
 * follow and an end -- so every document a replayed handle answers, this one
 * answers for the same bytes, with the options applied. There is no replay
 * twin per option.
 *
 * `size` IS THE SIZE YOU COMPILED AGAINST. Write `sizeof` the struct and zero
 * every field you do not set (the memset above). A size below the first
 * published struct (its first six fields, 40 bytes on a 64-bit target) is
 * WZ_DISSECT_ERR_INVALID_ARG. A size above this library's struct is read only
 * when every byte past it is zero: a nonzero byte there is a field your newer
 * header set and this library cannot honour, and that is
 * WZ_DISSECT_ERR_INVALID_ARG rather than a handle that ignores what you asked.
 * Nothing the options point at is read after the call: the link types are
 * copied.
 *
 *   limits                  a WZ_DISSECT_LIMITS_* preset, which the fields below
 *                           adjust. An unknown value is
 *                           WZ_DISSECT_ERR_INVALID_ARG.
 *   frames_per_flow,
 *   frames_total            as wz_dissect_live_open_bounded's arguments, over
 *                           whichever preset `limits` names. `0` keeps that
 *                           preset's figure: none under
 *                           WZ_DISSECT_LIMITS_NONE, 10,000 and 100,000 under
 *                           WZ_DISSECT_LIMITS_LIVE_TAP. A value too large for
 *                           size_t is WZ_DISSECT_ERR_INVALID_ARG.
 *   serial_link_types,
 *   serial_link_type_count  the pcap link types whose packets are raw zenoh
 *                           serial bytes: a COBS envelope, a CRC32 and the
 *                           handshake flags around each transport message, the
 *                           framing zenoh-pico's serial link writes. NULL and 0
 *                           declare none. A nonzero count with a NULL pointer is
 *                           WZ_DISSECT_ERR_INVALID_ARG.
 *
 * WHICH LINK TYPES MAY BE DECLARED: any number. The ones a serial capture
 * commonly carries are LINKTYPE_USER0 to LINKTYPE_USER15 (147 to 162), which a
 * capture tool leaves to its user's meaning, and LINKTYPE_RTAC_SERIAL (250).
 * This build decodes none of them otherwise, so declaring one takes nothing
 * away. A declared link type WINS over decapsulation: declaring one this build
 * reads (1, Ethernet) reads its packets as serial bytes and none of them as
 * Ethernet. The packet must hold the line's bytes and nothing else: no
 * pseudo-header is read, because the layout of LINKTYPE_RTAC_SERIAL's cannot
 * be verified here, and a header's bytes reach the COBS reader, where the
 * frame they land in fails its CRC. A link type NOT declared is what it always
 * was: its packets are skipped and counted, per interface, under the health
 * document's `skips.link_type_interfaces`.
 *
 * WHAT A SERIAL LINE IS IN EACH DOCUMENT. A handle holds at most one line,
 * point to point and without addresses. Its flow object is
 * `{"low":{"addr":"","port":0,"family":null},"high":{...},"link":"serial"}`.
 * A pcapng holds one interface per wire, and the interfaces are the line's two
 * halves: the one whose frames are `a` is the initiator's when a serial
 * handshake frame named it, and otherwise the first interface the capture
 * holds. A classic pcap, or a pcapng with one interface, holds both wires in
 * one byte stream, and nothing separates them: every message reads `a`.
 *
 *   records            origin WZ_DISSECT_ORIGIN_SERIAL, on the line's own
 *                      flow_id and list_id; anchor_space
 *                      WZ_DISSECT_ANCHOR_PACKET, the anchor being the packet
 *                      that completed the message's frame; `direction` as
 *                      above. wz_dissect_live_message_bytes hands back the
 *                      message out of its frame's payload, which the handle
 *                      keeps while it keeps the message.
 *   session table      a row like any flow's, after the datagram flows: link
 *                      `serial`, `bytes` the line's bytes as captured,
 *                      `stream_anomalies` null for `no_sequence`, and
 *                      `direction_basis` saying how its halves were told apart
 *                      (`handshake`, `interface_order`, or `unknown` when one
 *                      interface carried both wires; see the session table).
 *   census             the line's messages are folded into every plane like a
 *                      flow's, under its flow object, their anchors in
 *                      `offset_space` `packet`.
 *   field documents    no row: the field, row-facts and selection documents
 *                      render the stream and datagram flow tables, and the
 *                      line stands in neither. Its messages are the records
 *                      and the census.
 *   retention          `held.serial_frames` counts what the line holds.
 *                      Neither frame ceiling bounds it, so on a handle that
 *                      reads a line for a long time the line's list grows
 *                      with it.
 *
 * (ABI 62) THE BYTE CEILING AND THE WINDOW, appended to the struct; a caller
 * compiled against revision 61 reads both as zero and keeps the preset's.
 *
 *   stream_bytes_per_direction
 *                    the reassembled bytes ONE direction of ONE TCP flow keeps.
 *                    `0` keeps the preset's: 4 MiB under
 *                    WZ_DISSECT_LIMITS_LIVE_TAP, none under
 *                    WZ_DISSECT_LIMITS_NONE. Memory is at most the ceiling times
 *                    two directions times the TCP flows held (1,024 under the
 *                    live-tap preset), and with a frame ceiling set a direction's
 *                    stream follows the messages it holds: the bytes before its
 *                    oldest held message are released, so this ceiling bites only
 *                    where the held messages themselves span more. It is echoed
 *                    as `dropped_by_limits.caps.stream_bytes_per_direction` in
 *                    every document that carries that group. A value too large for
 *                    size_t is WZ_DISSECT_ERR_INVALID_ARG.
 *   reassembly_window_ms
 *                    how long a fragment chain may stay open, in milliseconds of
 *                    the capture's own clock (the instants you push, or the
 *                    file's). `0` keeps the preset's: 30,000 under
 *                    WZ_DISSECT_LIMITS_LIVE_TAP, none under
 *                    WZ_DISSECT_LIMITS_NONE.
 *
 * WHAT THE PER-DIRECTION CEILING TAKES. The STREAM's copy, never a message: the
 * handle goes on holding the bytes of a held message whose stream has gone, so
 * the message reads as it did and wz_dissect_live_message_bytes still answers for
 * it. Every byte it takes is counted in `dropped_by_limits.stream_bytes`. What
 * bounds the bodies themselves is `stream_bytes_total` below, and nothing else
 * does: with that ceiling at none a handle keeps every body its rows have,
 * whatever this one says. (Before field-document revision 104 this ceiling
 * retired the bytes of the rows it passed, and the handle held a decoded copy of
 * each that no ceiling bounded and no figure counted.)
 *
 * A FRAGMENT CHAIN HAS A CEILING OF ITS OWN, `chain_bytes` (ABI 64): the bytes
 * one chain may join into a message. `0` keeps the preset's, 65,536 under
 * either preset; the most it may be set to is 1,073,741,824 (2^30), and a larger
 * figure is WZ_DISSECT_ERR_INVALID_ARG. A message whose fragments come to more
 * is not reassembled. Its fragment rows say `outcome` `aborted` with `reason`
 * `capacity_overflow`, the census counts it in
 * `fragment_chains.aborted_capacity_overflow`, and the message has no record of
 * its own. The byte ceiling above plays no part in it. It is echoed as
 * `dropped_by_limits.caps.chain_bytes`, always a number.
 *
 * THE CEILING OVER EVERY BODY, `stream_bytes_total` (ABI 67): the bytes this
 * handle holds that messages are read from, in ALL. That is every TCP flow's
 * reassembled stream, the plaintext of the flows and streams it opened, the
 * datagrams it was pushed, and the bytes it goes on holding for a message
 * whose stream has gone. One figure for all of them and the one you size memory
 * by; `held.body_bytes` of the retention document is what stands against it now.
 * A body is held ONCE: a message joined out of fragments is read from the
 * fragments' bytes, and is a copy of its own only once the row of one of its
 * fragments is gone.
 *
 * PAST IT THE OLDEST BODIES GO FIRST. "Oldest" is by the packet that
 * brought it, whichever flow or list has it, and within one packet a fixed order.
 * The message keeps its record, its rows and everything already said of it: its
 * names, keys, sizes and headers read on, its verdicts stand, and what a census
 * counted stays counted. Its body is what is gone, a payload of 16 bytes or more
 * in it, and every function that would read one says that it is:
 *
 *   wz_dissect_live_message_bytes and wz_dissect_live_reassembled_bytes
 *                    WZ_DISSECT_ERR_BYTES_RETIRED, for this message alone.
 *   field and row-facts documents
 *                    the row has `declined` and `declined_by` `retired`.
 *   selection documents
 *                    `undecided` with `undecided_by` `retired`, under a selector
 *                    that asks what the row carried (`value`, `e2e`, a path into
 *                    a payload or through the transport message around a record)
 *                    and is asked for the first time after the body went. A
 *                    `yes` or a `no` wz_dissect_live_selection_since said before
 *                    stands. `key`, `kind`, `bytes`, `len(...)` and the paths into
 *                    a record's own headers are decided as before.
 *   field values     `state` `retired`, with no `values`.
 *   census           what it folded before stands; a payload first read
 *                    afterwards is counted under `retired` in the payload plane.
 *
 * WHAT STAYS OF A MESSAGE COUNTS TOO: its headers and keys, and a declaration
 * whole, which has no body to let go of. That may come to half the ceiling. Past
 * it the oldest messages that hold any go whole, with their records and rows, and
 * are counted in `dropped_by_limits.frames` as those a message ceiling takes are.
 * A key id such a message declared goes on naming its key for what follows, and the
 * keys kept so may come to a quarter of the ceiling, within that half. Past it the
 * ones no held message was read under go first and then the oldest declared, and a
 * reference that may have been to one of those names no key: its cause is
 * `declaration_let_go`, and never another key's name. A quarter of the live tap
 * preset's ceiling holds every id both sides of a session can declare (65535 each) at
 * keys of 96 bytes. (Before retention-document revision 11 these keys were held under
 * no ceiling.)
 * (Before retention-document revision 10 those bytes were held under no ceiling
 * and were in no figure.)
 *
 * WHAT ARRIVES IS READABLE FIRST. The newest bodies go last, so when what arrived
 * between two of your calls comes to less than HALF the ceiling, every one of
 * those bodies is there for the second call, however much the handle had held
 * before; the other half may be what older messages left. When more than that
 * arrives between two calls, the oldest of it may have gone before you could ask:
 * those rows are issued, numbered and written like any other, with the answers
 * above, and `dropped_by_limits.bodies` moves by as many. A message larger than
 * the whole ceiling is one of those: it is decoded and has its record and rows,
 * and its body is gone as it completes. Only where what stays of the messages that
 * arrived is itself past half does a message go before it is issued, and
 * `dropped_by_limits.frames` moves by it. Set the ceiling above twice what arrives
 * between two of your calls, or call more often. (Before retention-document
 * revision 10 the promise was for the whole ceiling: a caller that sized it by
 * that keeps what it had by doubling the figure.)
 *
 * Each body it takes is counted in `dropped_by_limits.bodies` and its bytes in
 * `body_bytes`, and the ceiling is echoed as
 * `dropped_by_limits.caps.stream_bytes_total`, `null` where none is in force.
 * `0` keeps the preset's: none under WZ_DISSECT_LIMITS_NONE, and under
 * WZ_DISSECT_LIMITS_LIVE_TAP 83,886,080 (80 MiB: ten flows of both directions'
 * ceiling, as frames_total is ten flows of frames_per_flow). A value too large
 * for size_t is WZ_DISSECT_ERR_INVALID_ARG. What it costs: a pass over the flows
 * per packet that adds bytes, and per body or run of bytes given up once the
 * ceiling is reached, proportional to the flows held and not to the messages.
 * The bytes a held TLS record still covers are not taken before the record goes.
 *
 * WHAT THE CHAIN CEILING COSTS. A chain's buffer grows with the fragments it
 * stages, so a ceiling of 16 MiB costs nothing until a message that large
 * arrives, and then what that message's bytes are while it is being joined. A
 * direction holds at most four open chains at once, so the most the chains of
 * one direction can hold is four times the ceiling; a peer that opens chains it
 * never finishes holds that until the window above expires them. Set it to the
 * largest message your application sends.
 *
 * WHAT THE WINDOW DOES TO A SLOW CHAIN. A chain's deadline is armed by its
 * FIRST fragment and is not moved by the ones after it, so a chain whose
 * fragments take longer than the window to arrive expires though fragments are
 * still arriving, and its message has no record. The field document counts it
 * under `reassembly.expired_chains` and names it in the flow's `ended_chains`
 * with `ending` `expired`. A packet pushed with WZ_DISSECT_NO_TIMESTAMP moves no
 * clock, so nothing expires on its account. The same window bounds how long a
 * half-assembled IP datagram waits for its other pieces. The serial line's
 * chains are not timed.
 *
 * Frames that arrive before a serial handshake has settled which interface is
 * which are held undecoded, and decoded once it has (the live-tap preset stops
 * waiting after 256 frames and keeps the first-interface convention), so a
 * message never changes direction after a record has carried it.
 *
 * On WZ_DISSECT_OK, `*out` is a handle to be released exactly once with
 * wz_dissect_live_close. WZ_DISSECT_ERR_INVALID_ARG for a NULL `options` or
 * `out`, and for each refusal above. */
typedef struct wz_dissect_live_options {
    /* sizeof the struct as you compiled it. */
    size_t size;
    /* A WZ_DISSECT_LIMITS_* preset. */
    int limits;
    /* How many link types serial_link_types points at. */
    unsigned int serial_link_type_count;
    /* The pcap link types read as raw zenoh serial bytes, or NULL. */
    const unsigned int *serial_link_types;
    /* The most decoded messages one flow keeps; 0 keeps the preset's. */
    uint64_t frames_per_flow;
    /* The most decoded messages the handle keeps in all; 0 keeps the
     * preset's. */
    uint64_t frames_total;
    /* (ABI 62) The reassembled bytes one direction of one TCP flow keeps; 0
     * keeps the preset's. */
    uint64_t stream_bytes_per_direction;
    /* (ABI 62) How long a fragment chain may stay open, in milliseconds of
     * the capture's clock from its first fragment; 0 keeps the preset's. */
    uint64_t reassembly_window_ms;
    /* (ABI 64) The bytes one fragment chain may join into a message; 0 keeps
     * the preset's, 65,536. */
    uint64_t chain_bytes;
    /* (ABI 67) The reassembled bytes every TCP flow keeps together, both
     * directions of each; 0 keeps the preset's, none under
     * WZ_DISSECT_LIMITS_NONE. */
    uint64_t stream_bytes_total;
} wz_dissect_live_options;

int wz_dissect_live_open_with(const wz_dissect_live_options *options,
                              wz_dissect_live **out);

/* Feed one captured packet. `link_type` is its pcap link type -- the same
 * numbering wz_dissect_readable_surfaces reports.
 *
 * `ts_ns` is when the packet was captured, in nanoseconds since the epoch of
 * your clock, or WZ_DISSECT_NO_TIMESTAMP. Every digit is kept: it comes back on
 * the records the packet's messages produce, unrounded (see the record's own
 * field). Pass the instant the packet was captured at and not the instant you
 * call this, since a message waiting behind a hole is timed by the packet that
 * carried its first byte, long after you pushed it.
 *
 * A packet on a link this build does not decode is COUNTED as skipped and
 * returns WZ_DISSECT_OK. A tap sees whatever the interface gives it, and a
 * call that failed per packet would make an ordinary mixed capture look
 * like a broken consumer -- which teaches a consumer to ignore the return
 * value, and that is worse than not having one. */
int wz_dissect_live_push(wz_dissect_live *h, unsigned int link_type,
                         uint64_t ts_ns, const unsigned char *bytes,
                         size_t len);

/* -- (ABI 57) -- KEYS FOR A HANDLE THAT IS ALREADY OPEN -------------------
 *
 * Hand the handle an NSS key log, so the TLS and QUIC flows it names are
 * decrypted. `keylog` is the BYTES of the log, the text an SSLKEYLOGFILE
 * holds, `len` long: read the file the user picked and hand its contents over. On
 * WZ_DISSECT_OK `*connections` is how many TLS connections the bytes named;
 * zero is an answer and not an error, and says the bytes held no line this
 * reader can act on. Keys add to the ones the handle holds already -- an
 * earlier call, and the Decryption Secrets Blocks of a capture it reads -- so a
 * log from each peer may be handed in, one after the other.
 *
 * A capture FILE read through wz_dissect_pcap_replay or
 * wz_dissect_pcap_replay_lent is a handle like any other: hand it the key log
 * here, and its records, its field documents, its row facts and its session
 * table read the TLS flows the keys open. That is the function for a file's rows;
 * the keyed document functions are wz_dissect_pcap_summary_keyed and
 * wz_dissect_pcap_session_table_keyed.
 *
 * WHAT IT DOES TO WHAT THE HANDLE ALREADY READ. The handle keeps each TLS
 * flow's records (up to 4096 a direction, the most recent), and it keeps the
 * stream bytes they are views of. So a flow it has opened nothing of -- no key
 * was held for it, or the keys held were another connection's -- IS read again
 * when keys for it arrive: it is opened from the oldest record it still keeps,
 * and its messages become NEW records. The next wz_dissect_live_drain hands
 * them out after every record already issued, while each one's `anchor` is
 * the stream offset of the TLS record it came out of and its instant that
 * record's packet's -- earlier than records drained before it. The documents
 * of the handle read them as rows the same way. A flow already opened goes on from where it stopped, and every record
 * pushed afterwards is opened as it arrives, in the call that pushed it.
 *
 * What it does not do, said plainly. Records the 4096 bound dropped before the
 * keys arrived are gone, and a flow whose oldest kept record is not its first
 * may not frame. A flow one direction of which was opened before a key for
 * its other direction arrived keeps that other direction unread.
 *
 * A QUIC FLOW is opened packet by packet as the handle takes it in, and its
 * Initial packets need no key, so its handshake is read with none. Until a
 * packet carrying application data (0-RTT or 1-RTT) opens, the handle keeps
 * every packet of the flow, up to 4096 a direction: past that bound it keeps
 * the oldest and not the newest, because a flow read again without its first
 * flight finds no key at all. When keys arrive the flow is read again from
 * its first kept packet, in arrival order, through a fresh opener, and its
 * messages become NEW records and rows exactly as a TLS flow's do. Once
 * application data has opened, the flow goes on from where it stopped and
 * keeps nothing (wz_dissect_live_memory counts what is kept, as
 * `quic_packets`). Limits, said plainly: packets past the bound are not read
 * again; a flow whose handshake opened under one key log and whose
 * application secrets arrive in a later one IS read again, but one whose
 * application data opened in one direction keeps its other direction unread,
 * as a TLS flow does; a handle states no connection id length, so a QUIC flow
 * whose capture begins after its handshake opens nothing.
 *
 * THE KEYS GO NOWHERE. The bytes are parsed in this call and dropped; the
 * handle keeps only the secrets they name, writes none of them into a document
 * or a record, and returns none through any function. wz_dissect_live_memory does
 * not count them. The words a row's `encrypted` cell says are listed at
 * wz_dissect_pcap_session_table.
 *
 * What the pass made of each flow, after this call, is the flow's `decryption`
 * cell in wz_dissect_live_session_table (session_table revision 13): a flow
 * that read `no_keys` before the call reads `opened` with `key_source`
 * `key_log` once the text named its connection, `no_matching_key` where the
 * text named only others, and the other words of WHAT THE PASS MADE OF A FLOW
 * at wz_dissect_pcap_session_table where the keys matched and did not open it.
 *
 * A null `h` or `connections`, or a null `keylog` with a `len` other than 0, is
 * WZ_DISSECT_ERR_INVALID_ARG and changes nothing. */
int wz_dissect_live_add_keylog(wz_dissect_live *h, const unsigned char *keylog,
                               size_t len, size_t *connections);

/* -- ABI revision 15 -- A CONTAINER THAT IS STILL BEING WRITTEN -----------
 *
 * Feed a GROWING capture container into an existing handle.
 *
 * wz_dissect_pcap_replay below takes a container and OPENS a handle; this
 * takes a container and CONTINUES one. Between them they had a hole exactly
 * the shape of a capture backend that is still writing -- a privileged helper
 * appending to a pcapng and a reader mapping the same file up to a cursor the
 * helper publishes after each complete block. That reader has bytes, they are
 * a container, and nothing here would take them without also making a new
 * handle.
 *
 * The handle remembers how far into the container it has parsed. Hand it the
 * whole prefix you have -- a growing mmap gives you exactly that, at no copy
 * -- and it consumes only the blocks that became complete since the last
 * call. Coordinates, session context, the decryption-secret budget and the
 * lost count all CONTINUE, exactly as they do across the
 * wz_dissect_pcap_replay -> wz_dissect_live_push seam.
 *
 *     wz_dissect_live *h;
 *     wz_dissect_live_open(WZ_DISSECT_LIMITS_LIVE_TAP, &h);
 *     for (;;) {
 *         size_t upto = published_cursor();     // your writer's own figure
 *         if (wz_dissect_live_follow(h, mapped, upto)) { ... }
 *         wz_dissect_record buf[256]; size_t n;
 *         while (!wz_dissect_live_drain(h, buf, 256, &n) && n) { ... }
 *     }
 *
 * WHY THE WHOLE PREFIX RATHER THAN THE NEW BYTES. A suffix of a pcapng is not
 * a container: no Section Header, no Interface Description. Handing over
 * [known, cursor) would mean splicing a header onto it, and a consumer that
 * writes pcapng headers is a second WRITER as surely as one that parses them
 * is a second reader.
 *
 * WHY NOT CALL wz_dissect_pcap_replay ON THE PREFIX EACH WINDOW. It fails on
 * CORRECTNESS, not on speed. Each such call builds a NEW handle, so
 * wz_dissect_live_lost restarts at zero -- and that counter is the only thing
 * separating "the link went quiet" from "this reader could not keep up", so a
 * consumer resetting it every window reports a floor as a total, permanently.
 * Packet coordinates restart with it, which is the very thing the replay ->
 * push seam is documented to avoid. The quadratic cost is real and it is the
 * SECOND problem.
 *
 * A PREFIX ENDING MID-BLOCK IS LEGAL. It consumes nothing extra, and the next
 * call with more bytes decodes that block. A function that worked only on
 * block-aligned prefixes would hand the alignment rule back to you, which is
 * format knowledge outside this library again.
 *
 * IT DOES NOT FINISH THE DISSECTION. A container still being written has no
 * last packet, so the gap patience a file's end makes final is left unspent.
 * That is the one behaviour separating this from wz_dissect_pcap_replay over
 * the same bytes.
 *
 * EITHER FORMAT, chosen by the container's magic once, exactly as the replay
 * function chooses it.
 *
 * CLASSIC PCAP FILES JOINED END TO END -- a capture tool's rotated files
 * concatenated -- are ONE container, to this function and to every function that takes
 * one. Where a record header would be read, a classic file header opens the
 * next file: one of the four magics, version 2.4 in that magic's byte order,
 * and a zero `thiszone` and `sigfigs`. Read as a record header those bytes are
 * an empty record stamped with one of eight (seconds, fraction) pairs (in
 * 2011, 2055 and 2083), the only record ever taken for a file header. Each file's byte order,
 * timestamp unit, snaplen and link type are its own and govern its packets.
 * Packet numbers run on across the join, and every offset counts from the
 * first byte of the joined bytes. A prefix that ends inside the next file's
 * header is a cut record: nothing past the previous file is consumed and a
 * longer prefix reads on. A pcapng after a classic pcap, or a classic pcap
 * after a pcapng, is WZ_DISSECT_ERR_BAD_CAPTURE: no capture tool writes one,
 * and containers of either format in sequence are wz_dissect_live_follow_next's
 * to read. The field document's `capture_interfaces` lists one entry per file
 * and the packet each begins at.
 *
 * `len` is how much of the container is READABLE AND COMMITTED right now, and
 * it is an input length rather than a bound of any kind: this library reads no
 * byte past it, imposes no ceiling by it, and discards nothing for it. What
 * the handle RETAINS is still the preset wz_dissect_live_open was given, and
 * wz_dissect_live_lost is still what that discarded.
 *
 * WZ_DISSECT_ERR_BAD_CAPTURE for a container that does not read.
 * WZ_DISSECT_ERR_CONTAINER_SHRANK when `len` is below what this handle has
 * already consumed. */
int wz_dissect_live_follow(wz_dissect_live *h, const unsigned char *bytes,
                           size_t len);

/* (ABI 39) -- HOW MANY BYTES OF THE CONTAINER wz_dissect_live_follow HAS
 * CONSUMED, written to `*out`.
 *
 * WHAT THE RETURN CODE CANNOT SAY. wz_dissect_live_follow takes a prefix that
 * ends mid-block as legal and reads every block that completed, which is the
 * right answer for a container still being written and the same answer for one
 * that was cut: both are WZ_DISSECT_OK. The difference is a number. Hand over
 * `len` bytes and read this back: if it is below `len`, the handle holds a tail
 * it did not read. For a container still growing that is a block half present,
 * and the next call with more bytes picks it up. For a file that will not grow it
 * is a TRUNCATION, and the number is the offset where it begins. A cut capture is
 * read by the loop you already have, every intact block drained, plus this figure
 * to report where it was cut, and wz_dissect_live_end after the last call if the
 * file has ended. Nothing here is a second reader of the format.
 *
 *     wz_dissect_live *h;
 *     wz_dissect_live_open(WZ_DISSECT_LIMITS_NONE, &h);
 *     wz_dissect_live_follow(h, file, file_len);
 *     size_t read;
 *     wz_dissect_live_followed(h, &read);
 *     if (read < file_len) { ... file_len - read bytes were not read ... }
 *
 * The figure is the handle's own, counted from offset zero across every call, so
 * it is also where a caller resumes after a refusal. It never exceeds the largest
 * `len` passed.
 *
 * WZ_DISSECT_ERR_INVALID_ARG for a null handle or a null `out`. */
int wz_dissect_live_followed(const wz_dissect_live *h, size_t *out);

/* (ABI 63) -- ONE CAPTURE WRITTEN AS SEVERAL CONTAINERS: tell a handle that the
 * container it follows has ended, and hand it the next one.
 *
 * A capture helper that rotates its output writes one capture as a sequence of
 * files, each a whole container with its own Section Header and Interface
 * Descriptions, and switches files at a block boundary, so no packet spans two.
 * Opening a new handle per file would begin the dissection again. This function
 * keeps it:
 *
 *     wz_dissect_live *h;
 *     uint64_t first;
 *     wz_dissect_live_open(WZ_DISSECT_LIMITS_LIVE_TAP, &h);
 *     wz_dissect_live_follow(h, piece0, piece0_len);         // as it grows
 *     ...
 *     wz_dissect_live_follow_next(h, piece1, piece1_len, &first);
 *     wz_dissect_live_follow(h, piece1, piece1_len_now);     // piece1 grows
 *
 * WHAT GOES ON. The whole dissection: every flow and its session (the
 * negotiated values, the keys declared, a fragment chain still open and a TCP
 * stream waiting for its next segment, which the next container carries on),
 * wz_dissect_live_lost, the counts under `dropped_by_limits`, the census's
 * memory of its planes, the decryption keys, and the Decryption Secrets budget,
 * which is the capture's and not one file's. The capture tool's own drop counts
 * add across containers: each container's sections are counted apart.
 *
 * WHAT BEGINS AGAIN. The walk of the container: wz_dissect_live_followed counts
 * the bytes of the container being followed, and wz_dissect_live_follow takes
 * the whole prefix of THAT container from now on.
 *
 * PACKET NUMBERS RUN ON. The next container's first packet takes the number
 * after the last one the handle gave (a pushed packet included), and
 * `*first_packet` is that number. A record's packet anchor, a field row's
 * `first_byte.packet` and every other packet number this handle writes count
 * across containers, so no number is given twice; to find a packet in your own
 * file, subtract the `*first_packet` of the container it came in. That is the
 * number wz_dissect_pcap_frame_bytes takes for that file. A number restarted
 * per container would have needed the container on every record, and the
 * record's layout is fixed.
 *
 * WHAT THE FIELD DOCUMENTS READ AGAIN. The field documents of a moved handle
 * (wz_dissect_live_fields_where, _fields_since, _fields_since_window,
 * _row_facts_since) take the container the handle follows NOW, the one this function
 * was last handed, and read its packets again by the numbers they took, so a row
 * of that container carries `first_byte.frame_offset` and `l2` and a datagram
 * row is walked, under `"capture_reread":true`, as on the first container. A
 * row whose packet was in an EARLIER container is still written, from what the
 * handle holds, with `frame_offset` and `l2` null, and a datagram row whose
 * packet was there is left out: those bytes are not handed in again. Pass the
 * previous container no longer.
 *
 * LENDING EVERY CONTAINER OF THE CAPTURE (ABI 66). A moved handle may be LENT
 * the container it follows, as the first one is: wz_dissect_live_follow_next_lent
 * moves it on and lends it the next container in one call, and
 * wz_dissect_live_follow_lent then goes on reading that container as it grows.
 * The containers lent before stay lent. A kept message's bytes are read where
 * they were logged, and that place is a byte offset counted across the
 * capture's containers -- a container's first byte stands after the bytes the
 * containers before it were read to -- so the one word every kept record had
 * already says which container a message is in, and no record grew. Every
 * answer is the one the copying functions give over the same bytes.
 *
 * WHEN A CONTAINER MAY BE RELEASED. Number the containers as the handle does:
 * the first it read is 0, and each move this function or
 * wz_dissect_live_follow_next_lent makes adds one.
 *
 *   - A container the handle COPIED (wz_dissect_live_open,
 *     wz_dissect_live_open_with, wz_dissect_pcap_replay, wz_dissect_live_follow,
 *     this function) is held by nothing after the call that read it, and may be
 *     released as soon as that call returns.
 *   - A container the handle was LENT (wz_dissect_pcap_replay_lent,
 *     wz_dissect_live_follow_lent, wz_dissect_live_follow_next_lent) is read
 *     for as long as a message the handle keeps lies in it. Ask
 *     wz_dissect_live_oldest_container: every lent container numbered below
 *     the `oldest` it answers is never read again and may be released. The
 *     container followed now is the caller's to keep while it is followed.
 *
 * `oldest` moves as the handle lets go of what it kept: a frame ceiling taking
 * a flow's oldest messages, a byte ceiling trimming a stream, a flow evicted. A
 * handle opened with no ceiling keeps every message, and every lent container
 * stays needed until the handle is closed -- or until you tell it, with
 * wz_dissect_live_release_containers (ABI 68), that the capture tool deleted
 * the oldest ones.
 *
 * A SEQUENCE OF CLOSED FILES is read the same way, as one capture: follow the
 * first, follow_next each one after it, then wz_dissect_live_end once the last
 * has been read. Do not open the first with wz_dissect_pcap_replay when more
 * follow: that function ends the handle at the end of its file, which spends the
 * patience a reassembly gap was waiting on before the next file could fill it.
 *
 * The bytes the previous container held past its last whole block are not
 * read; call wz_dissect_live_followed before this function to learn whether there
 * were any. A handle that has read nothing yet is not moved, and this function is
 * then wz_dissect_live_follow.
 *
 * WZ_DISSECT_ERR_INVALID_ARG for a NULL argument. WZ_DISSECT_ERR_BAD_CAPTURE
 * when the next container does not read; the handle has moved on to it all
 * the same and `*first_packet` is written, so later calls of
 * wz_dissect_live_follow hand it the container as it grows. */
int wz_dissect_live_follow_next(wz_dissect_live *h, const unsigned char *bytes,
                                size_t len, uint64_t *first_packet);

/* (ABI 66) -- wz_dissect_live_follow_next over a next container you LEND the
 * handle, as wz_dissect_live_follow_lent lends one. The handle moves on as that
 * function moves it and is lent `bytes` as the container it follows; later calls of
 * wz_dissect_live_follow_lent with more of it go on reading it. What you
 * promise is what the lending functions ask (see "A CAPTURE THE CALLER LENDS THE
 * HANDLE"), and the paragraph "WHEN A CONTAINER MAY BE RELEASED" above says
 * when it ends. Return codes as for wz_dissect_live_follow_next. */
int wz_dissect_live_follow_next_lent(wz_dissect_live *h,
                                     const unsigned char *bytes, size_t len,
                                     uint64_t *first_packet);

/* (ABI 66) -- WHICH CONTAINERS THE HANDLE STILL READS.
 *
 *     uint64_t oldest, current;
 *     wz_dissect_live_oldest_container(h, &oldest, &current);
 *     for (; released < oldest; released++)
 *         munmap(piece[released], piece_len[released]);
 *
 * `*current` is the number of the container the handle follows now: 0 for
 * the first it read, one more for each move wz_dissect_live_follow_next or
 * wz_dissect_live_follow_next_lent made (a handle that had read nothing is not
 * moved, and its number stays). `*oldest` is the number of the oldest
 * container a message the handle keeps is still read from, and `*current`
 * when it reads none from an earlier one: a handle that copied its containers
 * answers `oldest` equal to `current` always.
 *
 * Every lent container numbered below `*oldest` is never read again, by any
 * call on the handle: a message is kept where the container being followed
 * holds it, so no later message can be kept in an earlier container. Release it.
 *
 * WHAT IT COSTS. A pass over the places the handle keeps: the runs of each TCP
 * stream, the segments held behind a gap and the rows of each datagram and
 * scouting list. Ask it once per container you hand in, not per packet.
 *
 * WZ_DISSECT_ERR_INVALID_ARG for a null argument. */
int wz_dissect_live_oldest_container(const wz_dissect_live *h, uint64_t *oldest,
                                     uint64_t *current);

/* (ABI 68) -- THE CAPTURE TOOL DELETED THE OLDEST CONTAINERS: let the handle go
 * of what it kept from them.
 *
 * A capture helper that rotates its output keeps a ring of files and deletes
 * the oldest when it opens a new one. A handle that follows the capture keeps
 * what the ceilings let it keep, and some of that came in the deleted files.
 * This function says they are gone:
 *
 *     uint64_t first, oldest, current, released;
 *     wz_dissect_live_follow_next(h, piece, piece_len, &first);
 *     wz_dissect_live_oldest_container(h, &oldest, &current);
 *     if (current >= k)                       // the tool keeps k files
 *         wz_dissect_live_release_containers(h, current - k + 1, &released);
 *
 * Number the containers as wz_dissect_live_oldest_container does. Every
 * container numbered below `below` is gone, and the handle lets go, from the
 * front of every list it keeps, of everything whose first packet came in one
 * of them: the transport messages of each stream and datagram flow (a TCP
 * message whose first byte came in one goes, and its stream's bytes from
 * those containers with it), the messages of each decrypted QUIC stream whose
 * first byte came in one (with the stream's plaintext before the oldest
 * message it keeps), the serial line's messages whose frame began in
 * one (a frame that ends in a later container goes too) and the frames it
 * holds undecoded from them, the scouting datagrams, the segments a TCP
 * stream held behind a gap and the skipped packets. `*released` is how many
 * messages and scouting datagrams this call let go of; a serial frame not yet
 * decoded is neither.
 *
 * A QUIC stream's byte came in the packet whose STREAM frame carried it, as a
 * TCP stream's byte came in its segment: a message whose first byte waited
 * behind a lost packet until a later container filled the hole goes with the
 * container that carried that byte, not with the later one.
 *
 * WHAT STAYS. Everything no list holds: the sessions and what they negotiated,
 * the keys declared, a fragment chain still open, the session table, the
 * census of what it already folded, the packet numbers and the decryption
 * keys.
 *
 * A FRONT TRIM AND NOT A LOSS. To every other function this is what a frame
 * ceiling's trim is: wz_dissect_live_drain hands out no record of a message
 * that went, wz_dissect_live_fields_since keeps its history as it does AFTER
 * A FRONT TRIM (see that function), and the whole-document functions render what is
 * held. It is not a loss by this reader: wz_dissect_live_lost and
 * `dropped_by_limits` do not move -- what a ceiling took before the call is
 * still counted there. The retention document (wz_dissect_live_retention)
 * counts what went under `released_with_containers`: the messages and
 * scouting datagrams, and from retention revision 8 the held segments, the
 * kept records and the stream and plaintext bytes that went with them.
 *
 * AFTERWARDS no call on the handle reads a container numbered below `below`,
 * a lent one included, and wz_dissect_live_oldest_container answers an
 * `oldest` of at least `below`. A lent container below it is yours again when
 * the call returns.
 *
 * WZ_DISSECT_ERR_INVALID_ARG for a NULL argument, and for a `below` past
 * `current`: the container followed now cannot be released (to keep only it,
 * pass `current`). Nothing changes and `*released` is not written. A `below`
 * at or under what was released before is WZ_DISSECT_OK with `*released` 0. A
 * handle fed only by wz_dissect_live_push has read no container and follows
 * container 0: a `below` of 0 releases nothing and 1 is refused. */
int wz_dissect_live_release_containers(wz_dissect_live *h, uint64_t below,
                                       uint64_t *released);

/* Take the messages decoded since the last drain into `out`, which holds
 * `cap` records; `*written` receives how many were filled.
 *
 * If more are ready than `cap` holds, the rest stay, in order -- drain in a
 * loop until you get a short count. A `cap` of zero writes nothing and is
 * legal: it is how you ask the handle to bring its own accounting up to
 * date without taking anything.
 *
 * ORDER: records are grouped by the flow-list they came from, each list in
 * the order it decoded them. They are NOT globally sorted by time. Sort on
 * `ts_ns` if you need that -- a live reader cannot do it for you without
 * holding messages back until nothing older can arrive, and on a link that
 * moment never comes.
 *
 * WHAT EQUAL `ts_ns` MEANS, AND THE TIEBREAK. `ts_ns` is the capture instant of
 * the packet that carried the message's first byte and keeps the nanosecond, so
 * two messages share one only when they share a packet or when a source stamped
 * two packets alike (a coarse clock). Use a STABLE sort, and the order of equal
 * values is this:
 *
 *   - within one list_id, the order the list decoded them in. For two
 *     messages of one packet that is the byte order of the packet, and for a
 *     datagram list `(anchor, batch_index)` is that order and is comparable
 *     (a datagram's anchor is its packet index);
 *   - between lists, the order they were drained in, which is deterministic for
 *     a given handle and call pattern but is NOT capture order: a capture
 *     drained in steps of one packet and the same capture drained once may place
 *     equal-`ts_ns` messages of different lists differently, and no order is
 *     claimed between them.
 *
 * A message that completes after one that began later (a unit spanning packets)
 * is listed after it but carries the earlier `ts_ns`, so a list's `ts_ns` is not
 * monotone along it, and the sort is what puts it right. The order that is
 * CAPTURE order for every row, ties included, is the field document's: a
 * stream flow's rows come out by the packet of each row's first byte and then
 * their place in it, and a row and a record join on `(list_id, direction,
 * anchor, batch_index)`.
 *
 * @bound cap buffer-capacity -- it is the size of YOUR array. This library
 * imposes nothing by it and discards nothing for it: what does not fit
 * stays, and `*written` says what did. */
int wz_dissect_live_drain(wz_dissect_live *h, wz_dissect_record *out,
                          size_t cap, size_t *written);

/* Messages this handle decoded and then DISCARDED before you drained them,
 * cumulative: a ceiling trimming a flow's list, or a flow evicted to stay
 * inside the flow cap.
 *
 * Read it when you RENDER, not once per drain, which is why it is its own
 * function rather than another out-parameter. Non-zero is the one thing that
 * separates "the link went quiet" from "this reader could not keep up", and
 * a bounded read that could not say so would be reporting a floor as a
 * total. `0` for a null handle. */
uint64_t wz_dissect_live_lost(const wz_dissect_live *h);

/* (ABI 71) -- THE SETTLED INSTANT: before it, the handle hands out no further
 * record.
 *
 *     uint64_t settled;
 *     do {
 *         wz_dissect_live_drain(h, buf, 256, &n);
 *         keep(buf, n);
 *     } while (n == 256);
 *     wz_dissect_live_settled_ns(h, &settled);
 *     // every record you hold with ts_ns < settled can take its place in
 *     // time order now: no record drained later sorts before it.
 *
 * `*settled_ns` is an instant on the clock of a record's `ts_ns`: the
 * instant of the packet that carried the first byte of the earliest message
 * still being assembled -- a message split across packets, a segment held
 * ahead of a hole, a record or a WebSocket message still arriving -- or, when
 * no message is in progress, the latest instant you pushed. Where the framing
 * unit a message travels in began in an earlier packet than the message (its
 * length prefix arrived before it), it is that earlier packet's instant: the
 * bound is never late, and early by at most the packets between the two.
 * WZ_DISSECT_NO_TIMESTAMP until a packet carried an instant.
 *
 * Read it after a drain that returned fewer records than its buffer holds:
 * every record with an earlier `ts_ns` has been handed out by then. It holds
 * for packets pushed in the order of their instants, each with one. Outside
 * that it can be passed: a packet pushed with WZ_DISSECT_NO_TIMESTAMP is
 * stamped by its flow's clock, an earlier packet pushed late by its own
 * instant, and a record opened by a key handed in later
 * (wz_dissect_live_add_keylog) by the packet that carried it.
 *
 * WHAT IT COSTS. A pass over the flows the handle holds and, in each, over
 * the packets of the bytes not yet read into a message. Once per drain.
 *
 * WZ_DISSECT_ERR_INVALID_ARG for a null argument, and `*settled_ns` is not
 * written. */
int wz_dissect_live_settled_ns(const wz_dissect_live *h, uint64_t *settled_ns);

/* -- ABI revision 14 -- THE BYTES UNDER THE DESCRIPTION -------------------
 *
 * Every other output of this library DESCRIBES what was decoded: a document
 * naming the fields, or a record saying that a message arrived, when, on which
 * flow. A consumer rendering the message ITSELF -- a hex view with the field
 * the reader picked lit up inside it -- needs the bytes under that
 * description, and until this function existed no symbol here handed any back.
 * Measured before it was written: of the entry points this file declares, ZERO
 * took an `unsigned char *` out parameter or returned one.
 *
 * HALF OF THAT GAP WAS NEVER OURS, and this function says which half by name. A
 * record whose `anchor_space` is WZ_DISSECT_ANCHOR_PACKET names a packet YOU
 * pushed, and `unit_offset` says where inside it the message stands -- so
 * those bytes are already in your hands, and asking for them here is
 * WZ_DISSECT_ERR_NO_BYTE_SOURCE rather than a copy of what you are holding.
 * The half that was ours is WZ_DISSECT_ANCHOR_STREAM_BYTES: that coordinate is
 * an offset into a stream THIS READER reassembled out of many packets, and a
 * consumer has no such stream to index.
 *
 * WHY IT TAKES THE RECORD AND NOT A SPAN. The obvious function is
 * `(list_id, direction, start, end)`, and it cannot be written: finding a
 * message inside its framing unit needs the width of the length prefix, and no
 * coordinate this ABI publishes carries it -- `anchor` names the PREFIX, not
 * the body behind it. A span function would therefore hand every consumer the job
 * of re-deriving this library's framing rule out of numbers that cannot
 * express it, which is the second decoder this whole ABI exists to avoid.
 * Passing the record back costs you nothing -- it is the value you just
 * drained -- and it makes an unanswerable question unaskable: there is no way
 * to name a range that is not a message.
 *
 * WHAT COMES BACK is the slice the field walker itself was handed: from the
 * message's first byte to the end of the framing unit it arrived in. Byte 0 is
 * the message's byte 0, so a span out of the `fields` document -- which is
 * message-relative -- indexes this buffer directly, with no arithmetic in
 * between. A unit carrying a BATCH runs on past this message; what bounds it is
 * the next record sharing this one's `list_id`, `direction` and `anchor`, whose
 * `unit_offset` is where this message stops. That trailing region is
 * deliberately not trimmed away -- the difference between what the walk covered
 * and what the wire carried is the one thing a hex view is for.
 *
 * SIZING, and it never truncates. `needed` always receives the message's full
 * length. When `cap` is at least that, `out` holds the bytes; when it is less,
 * NOTHING is written -- size and call again. You know your own `cap`, so
 * `cap >= *needed` IS the answer to "did it write", and there is nothing
 * ambiguous to tell apart. `out` may be null when `cap` is zero, which is how
 * you ask for the length alone.
 *
 *     size_t n;
 *     if (wz_dissect_live_message_bytes(h, &rec, NULL, 0, &n) == WZ_DISSECT_OK) {
 *         unsigned char *buf = malloc(n);
 *         wz_dissect_live_message_bytes(h, &rec, buf, n, &n);
 *         ...                          // render buf[0..n]
 *         free(buf);                   // YOURS. Nothing here to give back.
 *     }
 *
 * READ THE MEMORY RULE AT THE TOP OF THIS FILE. This function adds nothing to it:
 * the bytes go into a buffer you own, so there is no new thing to release and
 * no callback. The ABI revision 14 paragraph there says so in the rule's own words.
 *
 * The record must be one THIS handle drained. A record from another handle
 * names coordinates in another handle's spaces and is answered
 * WZ_DISSECT_ERR_BYTES_RETIRED -- a miss, never another message's bytes.
 *
 * A MESSAGE READ OUT OF AN LZ4 BATCH. On a session that negotiated
 * compression the batch is lz4 on the wire and its messages exist only once
 * this reader has opened it. For such a message this function answers the
 * MESSAGE's own bytes, exactly -- not the rest of a unit, which was never on
 * the wire in that form -- and they are still what the field walker was handed.
 * Its field row's `first_byte` is `null`, because no packet byte holds it.
 *
 * @bound cap buffer-capacity -- the size of YOUR array. This library imposes
 * nothing by it and discards nothing for it: below the length it writes
 * nothing at all, and `needed` says how much there is. */
int wz_dissect_live_message_bytes(const wz_dissect_live *h,
                                  const wz_dissect_record *record,
                                  unsigned char *out, size_t cap,
                                  size_t *needed);

/* -- (ABI 19) -- THE JOINED BUFFER OF A COMPLETED FRAGMENT CHAIN --
 *
 * A field row whose above_transport.carried_state is `reassembled` carries
 * above_transport.fields and above_transport.carried, and their start/end
 * index the buffer the chain was JOINED in -- which never crossed the wire in
 * one piece, and which no other function hands out. This one does, so those spans
 * can be drawn on the bytes they describe.
 *
 * WHICH ROW: the record, the same wz_dissect_record wz_dissect_live_drain
 * wrote and a live field row carries (list_id, direction, anchor,
 * batch_index), resolved exactly as wz_dissect_live_message_bytes resolves it.
 * Not `chain_id`: that is an identity the FIELD DOCUMENT assigns as it renders,
 * and this library keeps no table from it back to a message; and it names a
 * whole chain, when the buffer belongs to the one row that completed it. Find
 * that row by its `chain.outcome` of `reassembled` and pass its record.
 *
 * NOT wz_dissect_live_message_bytes WITH A FLAG. Both take the same record and
 * answer DIFFERENT bytes of it: that function the bytes the row's own `fields` were
 * walked from -- for a completing Fragment, the fragment as it crossed the
 * wire, or NO_BYTE_SOURCE on a datagram link, where that is the packet you
 * pushed -- and this one the buffer under `above_transport`. Two functions keep one
 * record from meaning two ranges depending on an argument.
 *
 * OWNERSHIP, and it is the rule of the function above, unchanged. The buffer is
 * COPIED into memory you own and sized; `needed` always receives its full
 * length, and below it NOTHING is written -- size and call again. A borrowed
 * view into the handle was weighed and refused: the handle trims and evicts as
 * it is fed, so such a pointer would be valid only "until the next push", a
 * lifetime nothing on your side can check, and this ABI has never handed out a
 * pointer into its own memory that you do not free yourself.
 *
 *     size_t n;
 *     if (wz_dissect_live_reassembled_bytes(h, &rec, NULL, 0, &n) == WZ_DISSECT_OK) {
 *         unsigned char *buf = malloc(n);
 *         wz_dissect_live_reassembled_bytes(h, &rec, buf, n, &n);
 *         ...           // draw above_transport.fields spans over buf[0..n]
 *         free(buf);
 *     }
 *
 * ANSWERS. WZ_DISSECT_OK with the length; WZ_DISSECT_ERR_NOT_REASSEMBLED for a
 * record whose message did not complete a chain (every scouting record, every
 * row whose carried_state is not `reassembled`) -- per RECORD, so the next one
 * may answer, and asking again for this one never will;
 * WZ_DISSECT_ERR_BYTES_RETIRED for a record this handle no longer holds, or whose
 * fragments' bytes it let go of to stay inside `stream_bytes_total`.
 * `needed` is zero on both failures.
 *
 * WARNING: THESE ARE NOT CAPTURE BYTES. Offsets into this buffer are offsets into the
 * reader's own join, never into a packet; do not add them to a row's
 * `first_byte` or `message_at`.
 *
 * @bound cap buffer-capacity -- the size of YOUR array. This library imposes
 * nothing by it and discards nothing for it: below the length it writes
 * nothing at all, and `needed` says how much there is. */
int wz_dissect_live_reassembled_bytes(const wz_dissect_live *h,
                                      const wz_dissect_record *record,
                                      unsigned char *out, size_t cap,
                                      size_t *needed);

/* -- (ABI 21) -- THE CAPTURED FRAME OF A PACKET ------------------
 *
 * A field row's `first_byte` names `packet` -- the captured packet holding the
 * row's first byte -- and `frame_offset`, where that byte sits in the CAPTURED
 * FRAME with its link header. This function hands out that frame, so the offset
 * can be drawn on the bytes it indexes. No other function did:
 * wz_dissect_live_message_bytes answers the message's own bytes and
 * wz_dissect_live_reassembled_bytes the buffer a fragment chain was joined in,
 * and neither is the frame the capture stored.
 *
 * WHICH CONTAINER: `bytes` and `len` are the capture container itself -- the
 * same prefix you feed wz_dissect_live_follow, or a longer one. Not a handle:
 * this library keeps no captured frame. A handle holds the decapsulated
 * payloads its messages were read from and trims them under its ceilings, so a
 * function keyed by one would have to start retaining every packet, or answer
 * BYTES_RETIRED for the old ones, which for a large capture is most of them.
 * You hold the container; this reads what you already have.
 *
 * THE SAME READER THAT NUMBERS THE PACKETS. The walk is the one
 * wz_dissect_live_follow runs, so `packet` is the same number by construction
 * and no record header is parsed a second time. Decoding the container
 * yourself to reach a packet would be the second decoder of the capture
 * framing that this header forbids by name.
 *
 * GROWTH. A packet number is a position in a file and a file only grows: a
 * number that one prefix resolves resolves to the same bytes in every longer
 * one. A prefix that does NOT hold the record whole answers NO_SUCH_PACKET --
 * the honest answer, and not a corruption.
 *
 * COST, said plainly. The walk stops at the packet, so a call reads the header
 * of every record before it and copies none of them: linear in the packet's
 * number. That is the price of asking a container, rather than an index built
 * by somebody who read it first, for a packet by number. Keep the frames you
 * have already been handed if you ask for many packets of one large container.
 *
 * OWNERSHIP, and it is the rule of wz_dissect_live_message_bytes, unchanged.
 * The frame is COPIED into memory you own and sized; `needed` always receives
 * its full length, and below it NOTHING is written -- size and call again.
 *
 *     size_t n;
 *     if (wz_dissect_pcap_frame_bytes(file, file_len, pkt, NULL, 0, &n)
 *             == WZ_DISSECT_OK) {
 *         unsigned char *buf = malloc(n);
 *         wz_dissect_pcap_frame_bytes(file, file_len, pkt, buf, n, &n);
 *         ...           // highlight buf[frame_offset], link header included
 *         free(buf);
 *     }
 *
 * ANSWERS. WZ_DISSECT_OK with the length; WZ_DISSECT_ERR_NO_SUCH_PACKET when
 * `bytes` holds no packet with that number; WZ_DISSECT_ERR_BAD_CAPTURE when
 * the container does not read before the walk reaches the packet;
 * WZ_DISSECT_ERR_INVALID_ARG for a null pointer. `needed` is zero on every
 * failure. `out` must not overlap `bytes`.
 *
 * Classic pcap files joined end to end are one container, their packets
 * numbered on across the join (see "CLASSIC PCAP FILES JOINED END TO END" at
 * wz_dissect_live_follow).
 *
 * @bound cap buffer-capacity -- the size of YOUR array. This library imposes
 * nothing by it and discards nothing for it: below the length it writes
 * nothing at all, and `needed` says how much there is. */
int wz_dissect_pcap_frame_bytes(const unsigned char *bytes, size_t len,
                                uint64_t packet, unsigned char *out,
                                size_t cap, size_t *needed);

/* (ABI 46) -- one packet of a capture container, as
 * wz_dissect_pcap_packets_of_link_type hands it out. 48 bytes, 8-aligned. */
typedef struct wz_dissect_raw_packet {
    uint64_t packet;       /* its number in the container */
    uint64_t ts_ns;        /* epoch ns; WZ_DISSECT_NO_TIMESTAMP when none */
    uint64_t offset;       /* its bytes are bytes[offset .. offset + len] */
    uint32_t len;          /* bytes the capture stored */
    uint32_t orig_len;     /* bytes it had on the wire */
    uint32_t interface_id; /* as the container numbers it; 0 in a pcap */
    uint32_t flags;        /* epb_flags; bits 0-1: 0 unknown, 1 in, 2 out */
    uint8_t has_flags;     /* 1 when the block carried epb_flags at all */
    uint8_t reserved[7];   /* always zero */
} wz_dissect_raw_packet;

/* (ABI 46) -- EVERY PACKET OF ONE LINK TYPE IN A CAPTURE CONTAINER, as records
 * into a buffer you sized.
 *
 * WHAT IT IS FOR. A writer that puts records of a link type it defined (a
 * private LINKTYPE_USER0..15 interface, 147..162) into a pcapng beside captured
 * traffic reads them back here: in container order, each with the number every
 * other function uses for it, its instant, its interface and the block's epb_flags
 * word, whose low two bits are the direction the writer recorded. A dissection
 * skips such packets and names the interface under health.skips
 * .link_type_interfaces; this hands them out as stored. Reading the blocks
 * yourself would be a second reader of the container, free to number the
 * packets differently from every function here.
 *
 * NOT A COPY. The bytes of a record are bytes[offset .. offset + len] of the
 * container you passed, so they live as long as it does.
 *
 *     size_t n = 0;
 *     int partial = 0;
 *     wz_dissect_pcap_packets_of_link_type(file, file_len, 147, NULL, 0, &n,
 *                                          &partial);                 // size
 *     wz_dissect_raw_packet *rows = malloc(n * sizeof *rows);
 *     wz_dissect_pcap_packets_of_link_type(file, file_len, 147, rows, n, &n,
 *                                          &partial);                 // read
 *     // rows[i].flags & 3: 1 inbound, 2 outbound, 0 not known
 *
 * THE BUFFER. *needed always receives the number of packets; when cap is at
 * least that, out holds them, and when it is less NOTHING is written to out.
 * out may be NULL with cap 0, to ask for the count alone. One pass over the
 * container per call, copying nothing.
 *
 * A CONTAINER STILL BEING WRITTEN. *partial is 1 when the walk ended inside a
 * block a longer prefix may complete, 0 when it ended on a boundary; the
 * packets before the cut are written either way.
 *
 * flags is the word as the block carried it, 0 with has_flags 0 when the block
 * carried none (a classic pcap record never does), so a writer's explicit 0
 * ("direction not known") is told from silence.
 *
 * Classic pcap files joined end to end are one container (see "CLASSIC PCAP
 * FILES JOINED END TO END" at wz_dissect_live_follow): each packet is matched
 * against its own file's link type, and its offset counts from the first byte
 * of the joined bytes.
 *
 * WZ_DISSECT_ERR_BAD_CAPTURE when the container does not read;
 * WZ_DISSECT_ERR_INVALID_ARG for a NULL bytes, needed or partial, or out NULL
 * with cap non-zero. *needed and *partial are 0 on every failure (when they
 * are not NULL).
 *
 * @bound cap buffer-capacity -- the size of YOUR array. This library imposes
 * no ceiling of its own on the list: a short `cap` writes nothing and *needed
 * says how many to make room for. */
int wz_dissect_pcap_packets_of_link_type(const unsigned char *bytes, size_t len,
                                         uint32_t link_type,
                                         wz_dissect_raw_packet *out, size_t cap,
                                         size_t *needed, int *partial);

/* (ABI 47) -- one Custom Option of one packet, as
 * wz_dissect_pcap_custom_options_of_link_type hands it out. 40 bytes, 8-aligned
 * (ABI 48; at ABI 47 the record had no big_endian and was 32 bytes), no compiler
 * padding. */
typedef struct wz_dissect_custom_option {
    uint64_t packet;       /* the packet's number: the same number
                            * wz_dissect_raw_packet.packet carries for it */
    uint64_t offset;       /* the data is bytes[offset .. offset + len] */
    uint32_t len;          /* bytes of Custom Data; the organization number and
                            * the padding to four are not counted */
    uint32_t organization; /* Private Enterprise Number, read in the byte order
                            * of the section the packet is in */
    uint32_t index;        /* the option's place in its block's list, 0 first;
                            * options that are not Custom Options take a place */
    uint16_t code;         /* 2988, 2989, 19372 or 19373 */
    uint8_t copyable;      /* 1 for 2988 and 2989, 0 for 19372 and 19373 */
    uint8_t text;          /* 1 for 2988 and 19372 (UTF-8 string), 0 for 2989
                            * and 19373 (binary octets) */
    uint8_t big_endian;    /* (ABI 48) 1 when the section the packet is in is
                            * big-endian, 0 when little-endian: the order its
                            * byte-order magic states and `organization` was
                            * read in. The format gives the Custom Data no order
                            * of its own, so a number the organization wrote in
                            * it is in this order unless the organization's own
                            * definition says otherwise. Two sections of one
                            * container may differ, so it is per record. */
    uint8_t reserved[7];   /* zero */
} wz_dissect_custom_option;

/* (ABI 47) -- THE CUSTOM OPTIONS OF THE PACKETS OF ONE LINK TYPE IN A CAPTURE
 * CONTAINER, as records into a buffer you sized.
 *
 * WHAT IT IS FOR. A writer that records what it knows about a packet in a Custom
 * Option of the packet's block (the time the packet had before it was replayed,
 * say) reads it back here. The container is resolved by this library, so a
 * second reader of the block layout in your code would be a second opinion about
 * where an option ends. The options come from the same walk
 * wz_dissect_pcap_packets_of_link_type makes, so a record's `packet` is the
 * packet of that number in the other list: join on it.
 *
 * WHAT IT RETURNS. The four option codes the pcapng format reserves for custom
 * use -- 2988 (UTF-8 string, can be copied), 2989 (binary, can be copied), 19372
 * (UTF-8 string, should not be copied) and 19373 (binary, should not be copied)
 * -- of the packets whose interface declared `link_type`, in container order
 * and, within a packet, in the order its block listed them; a repeat is a
 * record each. "Copied" is the format's word for what an application does when
 * it writes a new file from a capture it read: `copyable` says whether it may
 * carry the option over. What the data MEANS is its organization's; it is
 * carried and not looked at. No other option is returned: the ones the format
 * defines have typed fields where they belong (epb_flags is
 * wz_dissect_raw_packet.flags).
 *
 * ON THE WIRE. The format lays a Custom Option out as the code, a length that
 * INCLUDES the four bytes of the next field, the organization's Private
 * Enterprise Number in the byte order of the section, and the data padded to
 * four. A 12-byte datum is a length of 16. `len` here is the 12.
 *
 * NOT A COPY. The data is bytes[offset .. offset + len] of the container you
 * passed, so it lives as long as it does.
 *
 *     size_t n = 0, bad = 0;
 *     int partial = 0;
 *     wz_dissect_pcap_custom_options_of_link_type(file, file_len, 147, NULL, 0,
 *                                                 &n, &bad, &partial);   // size
 *     wz_dissect_custom_option *opts = malloc(n * sizeof *opts);
 *     wz_dissect_pcap_custom_options_of_link_type(file, file_len, 147, opts, n,
 *                                                 &n, &bad, &partial);   // read
 *     // opts[i].packet joins wz_dissect_raw_packet.packet
 *
 * THE BUFFER. *needed always receives the number of records; when cap is at
 * least that, out holds them, and when it is less NOTHING is written to out. out
 * may be NULL with cap 0, to ask for the count alone. One pass over the
 * container per call, copying nothing.
 *
 * WHAT COULD NOT BE READ. *malformed receives how many options the walk could
 * not read: a Custom Option too short to hold its organization number, and a
 * list cut off inside an option, whose code is not known. They are counted and
 * not dropped in silence, because a list that is short for a reason is not the
 * list that was written. A well-formed capture answers 0.
 *
 * A CONTAINER STILL BEING WRITTEN. *partial is 1 when the walk ended inside a
 * block a longer prefix may complete, 0 when it ended on a boundary; the options
 * before the cut are written either way.
 *
 * WZ_DISSECT_ERR_BAD_CAPTURE when the container does not read;
 * WZ_DISSECT_ERR_INVALID_ARG for a NULL bytes, needed, malformed or partial, or
 * out NULL with cap non-zero. *needed, *malformed and *partial are 0 on every
 * failure (when they are not NULL).
 *
 * @bound cap buffer-capacity -- the size of YOUR array. This library imposes
 * no ceiling of its own on the list: a short `cap` writes nothing and *needed
 * says how many to make room for. */
int wz_dissect_pcap_custom_options_of_link_type(
    const unsigned char *bytes, size_t len, uint32_t link_type,
    wz_dissect_custom_option *out, size_t cap, size_t *needed,
    size_t *malformed, int *partial);

/* (ABI 49) -- one local-use option of one packet, as
 * wz_dissect_pcap_local_options_of_link_type hands it out. 32 bytes, 8-aligned,
 * no compiler padding. */
typedef struct wz_dissect_local_option {
    uint64_t packet;       /* the packet's number: the same number
                            * wz_dissect_raw_packet.packet carries for it */
    uint64_t offset;       /* the value is bytes[offset .. offset + len] */
    uint32_t len;          /* bytes of the value; the padding to four is not
                            * counted */
    uint32_t index;        /* the option's place in its block's list, 0 first;
                            * options this function does not return take a place */
    uint16_t code;         /* the option code, 0x8000 and above */
    uint8_t big_endian;    /* 1 when the section the packet is in is big-endian,
                            * 0 when little-endian: the order its byte-order
                            * magic states. The format gives the value no order
                            * of its own, so a number the application wrote in
                            * it is in this order unless the application's own
                            * definition says otherwise. Two sections of one
                            * container may differ, so it is per record. */
    uint8_t reserved[5];   /* zero */
} wz_dissect_local_option;

/* (ABI 49) -- THE LOCAL-USE OPTIONS OF THE PACKETS OF ONE LINK TYPE IN A CAPTURE
 * CONTAINER, as records into a buffer you sized.
 *
 * WHAT IT IS FOR. A Custom Option needs a Private Enterprise Number. A writer
 * that has none records what it knows about a packet in an option whose code the
 * pcapng format reserves for local use, the code's top bit set, and reads it back
 * here. The container is resolved by this library, so a second reader of the
 * block layout in your code would be a second opinion about where an option
 * ends. The options come from the same walk wz_dissect_pcap_packets_of_link_type
 * makes, so a record's `packet` is the packet of that number in the other list:
 * join on it.
 *
 * WHAT IT RETURNS. Every option of a packet whose interface declared `link_type`
 * with a code of 0x8000 or above, in container order and, within a packet, in the
 * order its block listed them; a repeat is a record each. What the value MEANS is
 * its writer's; it is carried and not looked at. The format says a local-use code
 * is not guaranteed to be unique among files written by other applications and is
 * not portable, so the code alone names nothing: the value, or a marker you put
 * inside it, is how you know an option is yours. No option with the top bit clear
 * is returned: the four Custom Option codes are
 * wz_dissect_pcap_custom_options_of_link_type's, and the others have typed fields
 * where the format defines them (epb_flags is wz_dissect_raw_packet.flags).
 *
 * NO ORGANIZATION, NO COPY RULE. A local-use option has no organization number,
 * and the record has no `copyable`: the format states a rule for carrying a
 * Custom Option over to a new file and none for a local-use code, so a field here
 * would invent one.
 *
 * ON THE WIRE. The format lays an option out as the code, a length that does not
 * count the padding, and the value padded to four. A 16-byte value is a length of
 * 16. `len` here is the 16.
 *
 * NOT A COPY. The value is bytes[offset .. offset + len] of the container you
 * passed, so it lives as long as it does.
 *
 *     size_t n = 0, bad = 0;
 *     int partial = 0;
 *     wz_dissect_pcap_local_options_of_link_type(file, file_len, 147, NULL, 0,
 *                                                &n, &bad, &partial);   // size
 *     wz_dissect_local_option *opts = malloc(n * sizeof *opts);
 *     wz_dissect_pcap_local_options_of_link_type(file, file_len, 147, opts, n,
 *                                                &n, &bad, &partial);   // read
 *     // opts[i].packet joins wz_dissect_raw_packet.packet
 *
 * THE BUFFER. *needed always receives the number of records; when cap is at
 * least that, out holds them, and when it is less NOTHING is written to out. out
 * may be NULL with cap 0, to ask for the count alone. One pass over the
 * container per call, copying nothing.
 *
 * WHAT COULD NOT BE READ. *malformed receives how many option lists ended inside
 * an option, whose code is not known. They are counted and not dropped in
 * silence, because a list that is short for a reason is not the list that was
 * written. A local-use option has no structure of its own to be too short for,
 * so a list cut off is the only way one is unreadable. A well-formed capture
 * answers 0.
 *
 * A CONTAINER STILL BEING WRITTEN. *partial is 1 when the walk ended inside a
 * block a longer prefix may complete, 0 when it ended on a boundary; the options
 * before the cut are written either way.
 *
 * WZ_DISSECT_ERR_BAD_CAPTURE when the container does not read;
 * WZ_DISSECT_ERR_INVALID_ARG for a NULL bytes, needed, malformed or partial, or
 * out NULL with cap non-zero. *needed, *malformed and *partial are 0 on every
 * failure (when they are not NULL).
 *
 * @bound cap buffer-capacity -- the size of YOUR array. This library imposes
 * no ceiling of its own on the list: a short `cap` writes nothing and *needed
 * says how many to make room for. */
int wz_dissect_pcap_local_options_of_link_type(
    const unsigned char *bytes, size_t len, uint32_t link_type,
    wz_dissect_local_option *out, size_t cap, size_t *needed,
    size_t *malformed, int *partial);

/* -- ABI revision 16 -- THE ANALYSIS PLANES OVER A LIVE HANDLE ------------
 *
 * The census functions above take a capture CONTAINER, and until this revision not
 * one of them took a wz_dissect_live *. So the five planes -- exchanges,
 * interests, keyexprs, nodes, payloads -- were reachable only by handing a
 * whole file in, and a consumer watching a RUNNING link could learn that a
 * message arrived and could not learn which key carried it, who declared it,
 * or whether a query was answered.
 *
 * wz_dissect_live_follow crossed this seam in the other direction: bytes into
 * an open handle. This is the aggregate coming back out, and the pair is what
 * removes the two workarounds a consumer is otherwise left with. Both are
 * refusals this header already makes elsewhere. Re-feeding a growing prefix to
 * a container function means a NEW dissection each window, so wz_dissect_live_lost
 * returns to zero and the census's own cumulative counts -- records,
 * declarations, total_payload_bytes, the gap group, dropped_by_limits -- can no
 * longer be told from a restart. Aggregating the drained records by hand means
 * a second counter of facts this library already counts, which does not fail:
 * it diverges.
 *
 * ONE function here answers what FOUR answer over a container. That family varies
 * two axes -- selector and limit preset -- and names all four combinations.
 * Over a handle the LIMIT axis is not an argument: it was chosen at
 * wz_dissect_live_open and is a property of the handle, so taking it again
 * here would be the same fact in two places, and the two would part the first
 * time a caller passed the other one. What is left is the selector, and an
 * EMPTY selector is the identity, so:
 *
 *   open(NONE)     + census("")    is wz_dissect_pcap_census
 *   open(LIVE_TAP) + census("")    is wz_dissect_pcap_census_bounded
 *   open(NONE)     + census(expr)  is wz_dissect_pcap_census_where
 *   open(LIVE_TAP) + census(expr)  is wz_dissect_pcap_census_where_limited
 *
 * It is a READ, and `h` is const to say so. Drawing a window must not change
 * what the tap decodes; the one act that would is wz_dissect_live_end below.
 *
 * WHAT IT COUNTS ONCE A CEILING HAS TRIMMED (census revision 25). Every
 * message the planes have folded since they began, the trimmed ones included,
 * as this handle's field documents and end-to-end judge read them. A record
 * whose declaration a ceiling took keeps its key, here and in every document of
 * what is held: what a message a ceiling takes declared of the key ids is kept
 * when the message goes, whether a call had read it or not. The document is the one a container function writes over a capture
 * that kept every one of those messages; until a list is trimmed it is the
 * container function's for the same packets. Its "observed" object says what it
 * covers:
 *
 *     "observed":{"messages":M,"trimmed":T,"unobserved":U,
 *                 "interval":{"offset_space":"packet","first":P,"last":Q}}
 *
 * M is the transport messages folded since the planes began, T how many of
 * those the lists no longer hold (0 for every container function, and for a
 * handle until it is trimmed), U the messages the lists produced since the
 * planes began that a ceiling took before any call folded them, and the
 * interval where the first and the last
 * of them stand, in the shape of a keyexpr row's anchor_intervals entry
 * (null when none was folded). Its space is the capture PACKET on every link,
 * a stream's included, because the census folds each message at the packet
 * that carried it; the planes' own anchors keep their own spaces. A reader
 * that wants a census of what is held only reads T > 0 as "this is history".
 *
 * U ABOVE 0 IS A HOLE. The census counts what it folded, and a message that
 * arrived and was trimmed between two calls was never folded: the planes say
 * nothing of it, and M + U is what arrived. It is 0 for every container function,
 * and for a caller that calls at least once per turnover of the fullest list
 * (wz_dissect_live_retention's held.fullest_window.messages against the
 * frames_per_flow ceiling says how close that is). A caller that reads U > 0
 * either calls more often or opens the handle with a larger ceiling; U counts
 * from the planes' last beginning, so it is 0 again after they begin.
 *
 * WHAT A CALL COSTS. The planes are kept between calls for every selector the
 * handle keeps a memory for: one unless wz_dissect_live_set_selector_memories
 * says more, and at most 64. A census drawn again under a selector folds the
 * messages that arrived since that selector was last asked, whether or not a
 * list was trimmed at its front since: a beat costs what arrived in it, and a
 * caller that asks in turn under no more selectors than the handle keeps
 * memories for pays that for each of them from its second call on. The planes
 * begin again, over what is held (T back to 0), only where a fold cannot go on
 * at all: a flow that left a flow table, a message decoded after a packet
 * that followed it, a handshake that changes who owns a message already folded
 * (see below), a selector whose memory was given up to make room for another
 * (with the default of one memory, every change of selector), a call the
 * progress callback stopped, and exchanges still open that alone outgrow four
 * times the messages held.
 * The node plane begins again with the others and they with it, so every plane
 * of one document covers the messages its "observed" names. What the planes
 * keep per row is given up for the rows no list holds as it doubles, so it
 * stays near what the lists hold.
 *
 * A HANDSHAKE IS FOLDED ACROSS, NOT AGAIN. An INIT or a JOIN that names a node
 * costs what it costs as a message, so a capture whose sessions open one after
 * another pays for each opening what arrived with it. The census the container
 * functions write for the same bytes settles three things by the handshake, and the
 * handle settles each without folding again:
 *
 *   - the bytes a direction carried before its handshake are credited to the
 *     node it names: the handle keeps each flow's bytes per direction and
 *     credits them when it writes the document;
 *   - a node is numbered by the place of its list among the lists, so a node a
 *     late INIT names on an earlier list comes before nodes later lists named:
 *     the handle keeps the nodes of each list apart and numbers them in list
 *     order when it writes the document, which renumbers nodes already
 *     numbered and folds nothing;
 *   - the planes key what they fold (whose request ids, whose declared keys) by
 *     the session grouping: a handshake that gives a session to a flow whose
 *     messages folded so far carry no network message (its INITs, its OPENs,
 *     keep-alives) changes nothing folded, and the planes go on.
 *
 * WHAT STILL FOLDS AGAIN, AND WHY. The planes begin again where a handshake
 * changes the owner of a message already folded: one that arrives after its
 * flow's traffic (a capture that began mid-session and sees the handshake
 * again), a flow whose front a ceiling trimmed before its session was
 * known, and, for a selector with a `zid`, `zids` or `session` term, every
 * handshake that names a node, since the term is read against the nodes the
 * capture names.
 *
 * What no longer folds again. A flow that appears in front of others, as every
 * TCP connection does in front of the UDP flows, and a session named on it
 * number the ones behind them again; the planes keep what they folded of those
 * under the new numbers. Each scouting list is read once as it grows, and what
 * it named is applied to the census at every call; a node only a scouting message
 * named stays named when a ceiling takes that message, as one a handshake named
 * does. Each exchange still open is judged once, when the walk
 * that took it ends, and keeps its verdict until a response to it arrives, so a
 * capture whose queries never close pays for each of them once; a call still
 * passes over the exchanges open to count them, without judging them again.
 *
 * None of this changes a document: each is the cost of the answer the
 * container functions give for the same bytes.
 *
 * The document is the one the census functions emit, so a consumer keeps one
 * reader and one schema across both halves. A selector that does not compile
 * returns WZ_DISSECT_ERR_SELECTOR and no string; for the position, call
 * wz_dissect_selector_diagnose. */
int wz_dissect_live_census(const wz_dissect_live *h, const char *selector,
                           char **out);

/* wz_dissect_live_session_table (ABI 33) -- THE SESSION TABLE OVER A LIVE
 * HANDLE.
 *
 * The document wz_dissect_pcap_session_table writes, over the handle's own
 * dissection, so a consumer watching a link that is still being read keeps one
 * reader and one schema across both halves. Its cells, its reasons and its
 * `excluded` list are described at that function and are the same here, and for the
 * same packets at the same instants the two functions write the same bytes.
 *
 * One function and no `limits` argument, for the reason wz_dissect_live_census
 * gives: the ceiling was chosen at wz_dissect_live_open and is a property of the
 * handle, and taking it again would be the same fact in two places. There is no
 * selector either, for the reason the container function gives. The document
 * carries dropped_by_limits.
 *
 * WHAT THE CLOCK IS. `first_seen_ts_ns` and `last_seen_ts_ns` are the `ts_ns` the
 * caller passed to wz_dissect_live_push for the session's packets (a handle fed
 * a container by wz_dissect_pcap_replay or wz_dissect_live_follow has the
 * container's own, as the container function states). Nothing here reads this host's
 * clock. A packet pushed with WZ_DISSECT_NO_TIMESTAMP contributes no instant,
 * and a session none of whose packets had one is `no_clock`.
 *
 * WHAT A RETENTION CEILING DOES NOT TAKE. On a handle opened with
 * WZ_DISSECT_LIMITS_LIVE_TAP the oldest messages of a flow are discarded to stay
 * inside the ceiling, and the Init is the oldest message there is. A row is not
 * built from what is held: the zids, the instants and the totals are taken as
 * the packets arrive, so a session that has run for a week still names its two
 * ends and still counts every message the retained list no longer holds. What a
 * ceiling DOES take is a FLOW: one it evicts from the table has no row, and
 * dropped_by_limits says how many. If that flow reappears under the same
 * 5-tuple it is a new flow with its own counters from that moment.
 *
 * It is a READ, and `h` is const to say so: drawing the table does not change
 * what the tap decodes. A handle cannot be a bad container, so the document is
 * always the `"ok":true` branch. A null `h` or `out` is WZ_DISSECT_ERR_INVALID_ARG
 * and no string. The document is a `char*` released by wz_dissect_string_free. */
int wz_dissect_live_session_table(const wz_dissect_live *h, char **out);

/* (ABI 69) -- THE SESSION TABLE ROWS THAT MOVED AFTER A CURSOR.
 *
 * wz_dissect_live_session_table writes every row at every call; a consumer
 * that redraws a table of many sessions once a second reads them all to find
 * the few that changed. This function writes only those:
 *
 *     {"document":{"name":"session_table","revision":19},"ok":true,
 *      "window":{"after_seq":C,"through_seq":T,"whole":false},
 *      "sessions":[{"row_id":R,"change_seq":S,"initiator":...},...],
 *      "gone":[{"row_id":R,"change_seq":S},...],
 *      "excluded":[...],"dropped_by_limits":{...},
 *      "evicted_stream_anomalies":{...}}
 *
 * Each row is written whole, as wz_dissect_live_session_table writes it,
 * behind two numbers. `row_id` names the row across calls: given the first
 * time the row is written, never given to another. A session's row is named
 * by its two zids; a row of one flow whose session is not known is named by
 * the flow, and a flow a ceiling dropped and the capture opened again is
 * another row. `change_seq` is the number of the last change to the row's
 * text, from one counter that only moves forward.
 *
 * THE CURSOR. Pass 0 first, then the `window.through_seq` the last document
 * gave you. The rows written are the ones whose `change_seq` is past the
 * cursor, in the table's order; a row you hold and are not told of reads as
 * it did. A row that LEFT the table after the cursor -- a ceiling dropped its
 * flows, the containers that held them were released, or its one flow now
 * stands in a session's row -- is listed under `gone` with the change
 * sequence it left at: drop it.
 *
 * WHOLE. `window.whole` is true when the document is the whole table and
 * you replace what you hold with it: a cursor of 0 (whose rows are
 * wz_dissect_live_session_table's, in its order), a cursor this handle never
 * handed back, and a cursor so old that a row which left after it is no
 * longer remembered. Then `gone` is empty. `excluded`,
 * `dropped_by_limits` and `evicted_stream_anomalies` are the full function's,
 * always.
 *
 * WHAT IT COSTS. The table is built and each row written as for the full
 * function; each row's text is digested and compared with the digest held for
 * it, and only the rows that moved go into the document. The handle keeps one digest per row
 * and one entry per row that left until a cursor passes it.
 *
 * `h` is not const: the call moves the handle's memory of what it has
 * written. One memory per handle, so two consumers stepping one handle each
 * need their own cursor and must read `whole`. WZ_DISSECT_ERR_INVALID_ARG
 * for a null `h` or `out`, and no string. The document is a `char*`
 * released by wz_dissect_string_free. */
int wz_dissect_live_session_table_since(wz_dissect_live *h, uint64_t after_seq,
                                        char **out);

/* (ABI 72) -- THE TRANSFERS OF A LIVE HANDLE THAT MOVED AFTER A CURSOR.
 *
 * wz_dissect_pcap_transfers' document over the handle's dissection, with the
 * cursor of wz_dissect_live_session_table_since: `window`, each row whole
 * behind its `row_id` and `change_seq`, and `gone`. Pass 0 first, then the
 * `window.through_seq` the last document gave you; where `window.whole` is
 * true, replace what you hold.
 *
 *     {"document":{"name":"transfers","revision":6},"ok":true,
 *      "window":{"after_seq":C,"through_seq":T,"whole":false},
 *      "transfers":[{"row_id":R,"change_seq":S,"flow":{...},"list_id":L,
 *                    ...},...],
 *      "gone":[{"row_id":R,"change_seq":S},...],
 *      "let_go":0,"dropped_by_limits":{...}}
 *
 * Each row has the `list_id` of its flow's list and each AT the `seq` of its
 * row, the numbers this handle's other documents give them; a `seq` is
 * `null` once the handle has let go of that row, but for the `seq` of `begun`,
 * which since revision 5 stands: `begun` is what tells a transfer from another
 * of its number, here and in the field documents' rows. Join a field document's
 * row on `transfer_row`; `row_id` is for this table's own changes. Where a
 * later packet changes the order the messages are read in, the numbers can
 * move, and both sides are told: the row here again, the field document's under
 * `revised`. A step reads only what
 * arrived since the last: the handle judges the messages once for a
 * declaration text, for this document and its field documents alike. Another
 * text is another table, written whole.
 *
 * WZ_DISSECT_ERR_DECLARATION for a text that does not install,
 * WZ_DISSECT_ERR_CANCELLED when the progress callback stopped the walk,
 * WZ_DISSECT_ERR_INVALID_ARG for a null argument, and no string with any of
 * them. The document is a `char*` released by wz_dissect_string_free. */
int wz_dissect_live_transfers_since(wz_dissect_live *h, const char *declarations,
                                    uint64_t after_seq, char **out);

/* ABI revision 16 -- THE FEED ENDED: spend the patience a capture's last packet
 * spends.
 *
 * A file ends, so every function taking (bytes, len) gives up on a reassembly gap
 * that never filled, and the bytes BEHIND that gap decode as a discontinuity.
 * A tap does not end, so a handle never reaches that moment on its own.
 *
 * MEASURED on a capture whose last act is an unfilled gap: the census of the
 * same bytes reports 32 walked records before this call and 94 after it.
 * Without this, a consumer replaying a finite capture through the live functions
 * reads a SHORT document and cannot reach the answer the container functions give
 * for those very bytes -- which is the property this pair is judged by.
 *
 * It does NOT close the handle and feeding may continue: wz_dissect_pcap_replay
 * has ended its feed since ABI revision 15 and still hands back a followable handle.
 * "Ended" means the patience is spent, not that the handle is done. What that
 * costs is a gap a late retransmission would have filled being already a
 * discontinuity -- the same trade a file's end makes, made when you say so.
 *
 * Returns nothing and null is a no-op: nothing here can fail, and an error
 * channel with no error in it is one a caller learns to ignore. Releasing the
 * handle is still wz_dissect_live_close's job. */
void wz_dissect_live_end(wz_dissect_live *h);

/* (ABI 18) -- THE FIELD DOCUMENT OVER A LIVE HANDLE, each row
 * carrying the record coordinates of that handle.
 *
 * ABI revision 16 gave the census a live function so its planes and the drained records
 * describe ONE dissection. The field document had none: rows came from
 * wz_dissect_pcap_fields_where_limited, a second dissection of the same file,
 * and a consumer joined them to records by direction and anchor order -- which
 * holds on a capture with one flow and on nothing else. With several flows, or
 * datagram rows, a row's detail had no published key to reach its record by.
 *
 * This renders the same document over the HANDLE's dissection (field-document
 * revision 15), and every row gains
 *
 *     "list_id":L,"anchor":A,"batch_index":B
 *
 * with the meanings wz_dissect_record gives them. A record and its row join on
 * equal (list_id, direction, anchor, batch_index): stream rows, datagram rows,
 * and the scouting rows whose records carry WZ_DISSECT_ORIGIN_SCOUTING. On a
 * stream row `anchor` is NOT `message_at`: the record's anchor names the
 * framing unit's length prefix, `message_at` the message's first byte.
 *
 * `max_messages_shown_per_flow`, `selector` and `declarations` are exactly
 * wz_dissect_pcap_fields_where_limited's, refused the same way. The limit
 * preset is not an argument: it is the handle's, chosen at open.
 *
 * `bytes`/`len` are the capture container the handle was read from -- by
 * wz_dissect_pcap_replay, or the prefix given to wz_dissect_live_follow.
 * Datagram rows are walked from a second read of their packets, because this
 * reader keeps no copy of a pushed packet, and that read needs the container.
 * A handle fed by wz_dissect_live_push has none: pass NULL, 0 and the document
 * renders no datagram rows and says so with "capture_reread":false.
 *
 * `bytes` may END ANYWHERE. Since field-document revision 21 a prefix cut
 * inside a record is read up to its last whole record, by the walk
 * wz_dissect_pcap_frame_bytes answers a packet by number with, so every packet
 * the handle has decoded is there and a row carries the same `frame_offset` and
 * `l2` it carries once the record is whole: the document over such a prefix is
 * the document over the boundary before it. "capture_reread":false therefore
 * means the bytes are not a capture container -- shorter than its file header,
 * or malformed -- and no longer means a record was cut off.
 *
 * `h` is not const. A list not drained yet has no id, so the ids are settled
 * first by the reconciliation a drain performs, handing out no record: the next
 * wz_dissect_live_drain returns exactly what it would have, under the same ids.
 * Nothing decoded changes; wz_dissect_live_end is still the only act that
 * would.
 *
 * Since field-document revision 19 each row also carries `"seq":N`, the number
 * wz_dissect_live_fields_since takes as its cursor; see there.
 *
 * @bound max_messages_shown_per_flow trims-output -- the DOCUMENT is
 * shortened after the walk; `shown`/`omitted` report it. */
int wz_dissect_live_fields_where(wz_dissect_live *h,
                                 const unsigned char *bytes, size_t len,
                                 size_t max_messages_shown_per_flow,
                                 const char *selector,
                                 const char *declarations, char **out);

/* (ABI 22) -- THE ROWS OF THAT DOCUMENT AFTER A CURSOR, and only those.
 *
 * wz_dissect_live_fields_where renders every row the handle holds, every time,
 * at about 2.3 KB a row. A list that refreshed once per feed step therefore
 * received and parsed each row again at every step. This function writes the rows
 * whose `seq` is greater than `after_seq`; the cost of an answer follows what is
 * new.
 *
 * THE CURSOR. Since field-document revision 19 every row a live function writes
 * carries `"seq":N`: the handle's count of rows it has issued, in the order it
 * first issued them. It is unique and increasing, and a ceiling trimming a list
 * or a flow being replaced does not change it -- which the position of a row in
 * the document does not promise, because rows come out grouped by flow and a
 * row's place moves when another flow grows. It is NOT part of the join: a row
 * and a drained record still meet on (list_id, direction, anchor, batch_index).
 * Numbers are not dense; a message a ceiling took before the handle looked was
 * never issued and takes none. 0 asks for every row. Rows the handle sees for
 * the first time in ONE call are numbered in the order it holds its lists, not
 * in capture order; a caller that feeds and asks in steps gets them in the order
 * they arrived, which is the order a live consumer runs in.
 *
 * The document is the one above with the rows before the cursor left out, and
 * gains a top-level
 *
 *     "window":{"after_seq":A,"through_seq":T}
 *
 * `after_seq` is the cursor you gave. `through_seq` is the highest number the
 * handle had issued when the document was made, and is the cursor to give next.
 * It is not the highest row written: a datagram row whose second read was
 * declined has a number and no row, now or later, and is listed under
 * `disagreements`; the cursor passes it. A cursor above `through_seq` is not an
 * error and gets no rows.
 *
 * WHAT IT DOES NOT TAKE. No `selector` and no `max_messages_shown_per_flow`. A
 * selector's verdict is a walk over the whole capture and would put back the
 * cost this function removes -- wz_dissect_live_selection is the function for narrowing.
 * A cap counts rows from the front of a list, which a cursor turns into a
 * different question. `bytes`/`len` and `declarations` are that function's, refused
 * the same way.
 *
 * WHAT ELSE DIFFERS. Every flow object is written, with `messages` empty when
 * the flow has nothing new, so the flow's `context` is refreshed on every call.
 * The tallies rows feed -- `disagreements`, `payload_mapping_counts` and
 * `payload_refusals` -- count the rows written in THIS document, and
 * `payload_mapping_counts_exact` is false whenever the cursor passed a row over,
 * which is what that flag means.
 *
 * A ROW THAT WAS WRITTEN DOES NOT CHANGE, EXCEPT THESE CELLS. Rows here are the
 * whole-document function's rows, written by the same function, so a row is byte for
 * byte the row that function writes at the same handle state. Between STATES, a row
 * still held can read differently in exactly these cells, and in no others; a
 * path is the row's keys joined by a slash, "[]" is any element of an array, and
 * a cell named as a whole subtree means every cell beneath it:
 *
 *     /carried[]/keyexpr                       a declaration is stamped with the
 *     /carried[]/keyexpr_cause                 packet it went past at, and one
 *     /above_transport/carried[]/keyexpr       that is DECODED later than a packet
 *     /above_transport/carried[]/keyexpr_cause that followed it -- a TCP segment
 *     /payload_decode (its whole subtree)      that arrived ahead of its
 *                                              predecessor is held until the gap
 *                                              fills -- resolves a reference that
 *                                              was written unresolved. Do not
 *                                              keep these across calls as final.
 *     /carried[]/keyexpr_id                    since revision 24: the id moves with
 *     /above_transport/carried[]/keyexpr_id    the `keyexpr` it was written beside.
 *     /carried[]/keyexpr_suffix                since revision 58: the suffix moves
 *     /above_transport/carried[]/keyexpr_suffix  with the id.
 *     /carried[]/keyexpr_source                since revision 61: where the key
 *     /above_transport/carried[]/keyexpr_source  came from moves with the key.
 *     /carried[]/segment (its whole subtree)   since revision 59: a piece is
 *     /above_transport/carried[]/segment       covered once its key resolves,
 *                                              and the joined message is read by
 *                                              the rule of the resolved key.
 *     /carried[]/transfer_message (its whole   since revision 100: likewise.
 *     /above_transport/carried[]/transfer_message  subtree)
 *
 * `/chain/chain_id` IS NOT IN THIS LIST since field-document revision 38: it is
 * counted from the first message the list EVER held (the list keeps the chain
 * fold of the messages a ceiling discards), so a front trim renumbers nothing and
 * an identity you were given names the same chain in every later document, from
 * either function, whether or not the chain's first fragment is still held. A
 * continuation of a chain whose first fragment the list never held (the capture
 * began mid-chain) has no identity (`null`) and a fresh one for its closing row,
 * as before.
 *
 * AFTER A FRONT TRIM THIS FUNCTION IS THE HANDLE'S HISTORY, AND THE WHOLE-DOCUMENT
 * FUNCTION IS WHAT THE HANDLE HOLDS. A ceiling that takes the front of a list does not
 * make this function begin again: the state a row is written from (the keyexpr table,
 * the exchange pairing, the chain identities) is kept across the trim, so a call
 * costs the messages that arrived. wz_dissect_live_fields_where renders the lists
 * as they stand, so after a trim the two read differently in these cells, and only
 * for a row whose inputs the trim took:
 *
 *     /carried[]/keyexpr, keyexpr_cause, keyexpr_id, keyexpr_suffix  (and under
 *     /above_transport/carried[]) and /payload_decode   a reference to a
 *                                              declaration whose message was
 *                                              trimmed: here it still resolves
 *     /carried[]/closes (its whole subtree)    a final whose request was trimmed:
 *                                              here it still names the request's
 *                                              kind (`request_seq` is `null` once
 *                                              the request's ROW is gone)
 *     /carried[]/answers (its whole subtree)   a response whose request was
 *                                              trimmed: the same
 *     /above_transport/carried[]/closes and    the same, for a final or a
 *     /above_transport/carried[]/answers       response that arrived in fragments
 *     /carried[]/segment and                   a message split over samples some
 *     /carried[]/transfer_message (and under   of which were trimmed: here it is
 *     /above_transport/carried[]), each its    of the transfer they began and
 *     whole subtree                            `begun` says where; there the
 *                                              first held begins it, `begun.at`
 *                                              is `null` unless a transfer begins
 *                                              with such a message, and
 *                                              `transfer_row` is `null` on every
 *                                              row once a list was trimmed
 *
 * and /carried[]/e2e, whose counters this function keeps across a trim like the rest
 * (see WHAT A CALL COSTS): a slot's verdict depends on the frames of its slot
 * before it, this function judges the frames that arrived against the counters its
 * last walk left, and the whole-document function counts the frames it holds, so
 * after a trim a rule that binds a key to an end-to-end profile can make the two
 * read differently there too.
 * The exchange pairing is dropped and begun again over what is held when its
 * tables outgrow the lists (past four entries per held message), once per that
 * many new messages; a final written in that call, and a row compared after it,
 * read as the whole-document function reads them. Nothing else in a row differs.
 *
 * Since field-document revision 22 the list also names
 * /above_transport/carried[]/payload_decode, its whole subtree, which starts
 * from the same resolved key as the entry's /keyexpr beside it and so moves in
 * the same states.
 *
 * Since field-document revision 34 it names /carried[]/e2e and
 * /above_transport/carried[]/e2e, each its whole subtree, the key included: the
 * block exists only for a key a rule covers (so it arrives with the key's
 * resolution), and a counter's verdict depends on the frames of its slot before
 * it in the document (so a front trim, or a zid learned late, moves it).
 *
 * A row whose body the byte ceiling (`stream_bytes_total`) has since let go of
 * reads, if it is asked for again, as `declined` in place of its walk: /name,
 * /fields, /carried, /above_transport, /first_byte, /l2, /declined,
 * /declined_by (since field-document revision 104), since
 * field-document revision 64 /transport_header and /unnamed_extensions, and since
 * revision 81 /packet_comments (`null`: the packet is no longer in hand) swap. The
 * row you hold stays true -- the bytes were the message's when it was written --
 * so do not treat that `declined` as a correction. `seq`, the four coordinates,
 * `direction`, `offset_space`, `message_at`, `packet`, `sn` and the rest of
 * `chain` do not change. A chain result arrives as a NEW row, the one that
 * completed the chain, and never as a change to an earlier fragment's row.
 * wz_dissect_live_end releases held messages as new rows and changes no row
 * already written. The flow object around the rows is not covered.
 *
 * WHICH HELD ROWS MOVED IS SAID, UNDER `revised` (field-document revision 36).
 * The cells above can read differently at a later state, and a consumer holding
 * the row it was given had no way to know; it re-read the whole document when
 * the capture ended. The document now carries
 *
 *     "revised":[<row>, <row>, ...]
 *
 * after the flows: each row whose sequence number is AT OR BELOW the cursor,
 * which this handle wrote before and whose text has since changed, written again
 * WHOLE as it reads now, in sequence order. Replace the row you hold by its
 * `seq`; append `messages` as before. The key is on every since-document and
 * the list is empty unless a held row moved.
 *
 * What the handle remembers is a digest of every row it writes, for ONE
 * declaration text. A different `declarations` text empties it, so ask from 0
 * after changing it. The comparison is of whole rows, and it is made only when
 * it could find something: a capture that only grew (the same message lists and
 * new ones, every new message after the last one seen, the same
 * capture origin, and no session given to a flow that had carried a network
 * message) cannot have moved a row held, because a row is a function of
 * its own frame and of the capture's PREFIX up to it, and the list is empty
 * without a comparison. Any other state compares every row once, which costs a
 * walk of the whole capture. A FRONT TRIM IS NOT SUCH A STATE for this function (see
 * AFTER A FRONT TRIM above): a trim reports no revision, and the digests of rows
 * the handle has stopped holding are given up.
 *
 * NOT CLAIMED. A row this handle never wrote has no digest and is never listed
 * (a first call with a cursor above 0 holds nothing to compare against). A row
 * whose body the byte ceiling has since let go of reads `declined` when asked
 * again, and that is not a correction -- the row you hold stays true -- so it is
 * never listed.
 *
 * WHAT A CALL COSTS. After a capture has only GROWN, a call walks the messages
 * that arrived and writes the rows after the cursor: the cost follows what is
 * new and not the capture. The walk continues from where the last one stopped
 * when all of these hold, and is otherwise the whole capture's, exactly as it
 * was before:
 *   - the capture is the last one plus messages that sort after it: no list
 *     that left (one that appeared is no reason, wherever it stands among the
 *     others), no message decoded after a packet that followed it (a stream
 *     segment held behind a gap). A list trimmed at its FRONT is not a
 *     reason: the walk goes on from the first message it did not see;
 *   - the capture's origin is unchanged, and so is the session of every flow
 *     that has carried a network message. A session that opens on a flow whose
 *     messages so far are its handshake's is not a reason, so a peer that
 *     reconnects costs each time what arrived with it;
 *   - the cursor is not below the one the last document gave
 *     (`window.through_seq`);
 *   - every row has a sequence number;
 *   - no QUIC list holds a message;
 *   - the container you pass is the one the last call read: it is no shorter
 *     than what the last call consumed, and those bytes are unchanged.
 * A window that stops before the end of a list is NOT such a state: the walk is
 * left where the window ended, and the next window, asked from the cursor this
 * one gave, goes on from there, so the windows of a capture taken in order visit
 * each message once. A rule that binds a key to an end-to-end profile is not one
 * either: the handle's judge of those frames goes on in capture order as the
 * capture grows, and the rows read what it judged.
 * These are the states that make a call walk the whole capture; a ceiling that
 * trims the front is not among them. The node census the grouping comes from is
 * kept the same way, across trims too, and a message that names a node (an INIT
 * or a JOIN) costs it that message. Measured on
 * this library's own test population and not on a consumer's capture, with
 * 40,000 messages held: 0.6 ms for a call that continues, 15.7 ms for the walk
 * that starts over.
 *
 * TAKE IT AT THE STATE THE DRAIN WAS TAKEN AT. wz_dissect_live_end releases what
 * a reassembly gap was holding, so a document taken before it and records
 * drained after it disagree by exactly those messages -- the join fails because
 * they are two states, not because a row changed. Call this function and
 * wz_dissect_live_drain on the same side of it.
 *
 * `h` is not const, for the reason wz_dissect_live_fields_where gives: ids and
 * row numbers are settled first by the reconciliation a drain performs, handing
 * out no record. */
int wz_dissect_live_fields_since(wz_dissect_live *h,
                                 const unsigned char *bytes, size_t len,
                                 const char *declarations,
                                 uint64_t after_seq, char **out);

/* (ABI 41) -- wz_dissect_live_fields_since FOR AT MOST `max_rows` SEQUENCE
 * NUMBERS, so the document and the string that holds it while it is built are as
 * large as a window and not as large as the capture.
 *
 * WHAT IT IS FOR. The field document of a long capture is about 14 times the
 * capture in JSON (measured by a consumer on 100 MB), and a finished capture has
 * no later call to spread that over: the one document is all of it.
 *
 * THE WINDOW covers the numbers `after_seq + 1` through `after_seq + max_rows`.
 * The rows in it are written, the rows past it are neither written nor walked, and
 * `window.through_seq` is the last number covered: pass it as the next `after_seq`
 * and the next window starts where this one ended.
 *
 *     uint64_t cursor = 0;
 *     for (;;) {
 *         char *doc;
 *         wz_dissect_live_fields_since_window(h, file, len, "", cursor, 5000, &doc);
 *         ... read the rows; cursor = window.through_seq ...
 *         wz_dissect_string_free(doc);
 *         if (cursor >= highest_number_issued) break;
 *     }
 *
 * `max_rows` of 0 is no limit and is wz_dissect_live_fields_since exactly. The
 * windows of a finished capture, taken in order, write each row once, and `revised`
 * is empty throughout because a capture that does not grow moves no held row.
 *
 * IT BOUNDS NUMBERS AND NOT ROWS WRITTEN. A number can name a row this document does
 * not write (a datagram row whose second read was declined has a number and no
 * row), so a window holds at most `max_rows` rows and may hold fewer. The cursor
 * passes the numbers, so no row is missed and none is repeated.
 *
 * WHAT A WINDOW COSTS. A window that ends inside a list leaves that list to be
 * walked again from its first message at the next call, so a call costs the light
 * fold of the messages up to the window's end plus the writing of the window's rows.
 * The memory figure for a large capture is not claimed here: it is the consumer's
 * to measure on its own.
 *
 * @bound max_rows work-ceiling -- the walk stops at the end of a window of
 * sequence numbers instead of visiting every message, and so does the document.
 * Nothing is dropped by it, which is why `dropped_by_limits` does not count it:
 * the numbers past the window are the next window's, asked for by passing
 * `window.through_seq` as the next `after_seq`. A window that ends inside a list
 * walks that list again from its first message at the next call.
 *
 * WZ_DISSECT_ERR_INVALID_ARG and WZ_DISSECT_ERR_DECLARATION as for
 * wz_dissect_live_fields_since. `h` is not const, for that function's reason. */
int wz_dissect_live_fields_since_window(wz_dissect_live *h,
                                        const unsigned char *bytes, size_t len,
                                        const char *declarations,
                                        uint64_t after_seq, uint64_t max_rows,
                                        char **out);

/* (ABI 53) -- THE TYPED VALUES OF A FEW PAYLOAD FIELD PATHS, for the records of
 * the rows after a cursor that a selector picks: the `field_values` document.
 *
 * WHAT IT IS FOR. A consumer that plots one field over time read every row of
 * the field document and kept one number of it. Measured over ten thousand
 * pushes of one schema, a row was 5,094 bytes a push and the two values kept 75;
 * of a 168 ms call, 109 ms went to writing rows with no payload in them. This function
 * writes the values and nothing else.
 *
 *     char *doc = NULL; uint64_t cursor = 0;
 *     wz_dissect_live_field_values_since(h, decls, "key == demo/pose", "1\n2",
 *                                        cursor, &doc);
 *     ... read window.through_seq into cursor, then wz_dissect_string_free(doc)
 *
 * WHAT IT TAKES. `declarations` is the text every function that reads payloads
 * takes, schema files and rules included: a record is written when a rule
 * covers its key. `selector` picks the records; empty is every one. `paths` is
 * the payload field paths to keep, one per line, as a decoded field's `path`
 * writes them (`1`, `4.1`, `$.x`), at most 64. `after_seq` is the cursor, as
 * for wz_dissect_live_fields_since.
 *
 *     {"document":{"name":"field_values","revision":10},
 *      "window":{"after_seq":0,"through_seq":2,"rows_trimmed":0,
 *                "continued":false},"paths":["1"],
 *      "records":[{"seq":1,"record":0,"time_ns":1000000,"keyexpr":"demo/pose",
 *                  "keyexpr_source":"wire","segment":null,
 *                  "transfer_message":null,
 *                  "state":"decoded","typed":true,"schema":"pkg.Pose",
 *                  "type_hash":null,
 *                  "values":[{"path":"1","type":"sint32","typed_value":-3,
 *                             "enum_number":null}],
 *                  "chosen_by":"rule","encoding_schema":null}]}
 *
 * ONE ENTRY PER RECORD, and a row may batch several: `seq` is the row's number,
 * the one every document of the handle gives it, and `record` the record's place
 * in that row's batch, from 0. `time_ns` is the capture's instant for the row,
 * or null. `state` is the field document's payload word for the record:
 * `decoded` carries `typed`, `schema` and `values` (the asked paths it holds, in
 * wire order, a repeated field once per element; each with `path`, `type`,
 * `typed_value` and `enum_number` as the field document writes them), `refused`
 * carries `why`, `encoding_mismatch` the encoding the sample `declared`, and
 * `not_on_the_wire` and `keyexpr_unresolved` nothing more. A record no rule
 * covers is not written. Since values-document revision 7 `state` can also be
 * `retired`, which the field document says of a whole row instead: the record's
 * payload was let go of to stay inside `stream_bytes_total` before this walk
 * reached it. It carries nothing more, its `seq`, `time_ns` and `keyexpr` read as
 * ever, and asking again will not bring values. A payload that arrived since the
 * last call is not one, unless more than the ceiling arrived with it.
 *
 * WHAT A CEILING TOOK, at values-document revision 9. A handle that keeps so many
 * messages lets the oldest go as others arrive, and a cursor that has fallen
 * behind may not have reached them. `window.rows_trimmed` is how many of the
 * numbers in the window are rows the handle no longer holds: no record of them is
 * written, and asking again will not bring one. 0 says the window lost nothing;
 * `null` is a reader that cannot say what it holds, which no live handle is.
 *
 * HOW ITS FORMAT WAS CHOSEN, at values-document revision 5. A `decoded` and a
 * `refused` record close, after their other keys, on the field document's
 * `chosen_by` (`rule` when a rule covering the key named the format,
 * `encoding` when an encoding rule read the sample by its declared encoding)
 * and `encoding_schema` (the schema suffix of the sample's declared encoding,
 * `null` when it declared none or one that is not UTF-8), from the same
 * reading the field document's `payload_decode` block is written from. A
 * `decoded` record also carries `type_hash` after `schema`: the RIHS01 hash
 * of a `cdr` rule's ROS type, `null` for every other reading.
 *
 * @values field_values chosen_by
 * @carries field_values chosen_by passenger
 *
 * WHICH KEY, at values-document revision 2. `keyexpr_source` is the field
 * document's word (revision 61): `wire`, `fixed_id` for a key the declarations
 * fixed for an id the wire never declared (`#%<id>=<keyexpr>`; the selector is
 * judged against that key too), or `null` with a `null` key.
 *
 * A MESSAGE SENT IN PIECES, at values-document revision 2. When a segment rule
 * covers a record's key and its profile recognises the payload (see "AND WHAT A
 * PIECE IS" above), the record is a piece: the pieces are joined in capture
 * order, per sender, key and stream, as the field document joins them, and
 *
 *   * the piece that completed the message is written with the MESSAGE's
 *     reading: `decoded` and its `values` (or `refused`, ...), as a whole message
 *     on that key would be;
 *   * every other piece is written with `state` `segment_piece` and no value.
 *
 * Both carry `segment`, `null` on a record that is not a piece:
 *
 *     "segment":{"profile":"split-a","transfer":N,"whole_bytes":N,
 *                "place":"first","unjoined":null,"missing_ranges":[[from,to]],
 *                "front_trimmed":false,
 *                "ended_transfers":[{"transfer":N,"whole_bytes":N,
 *                                    "received_bytes":N,"evicted":false}]}
 *
 * with the field document's words: `place` where the piece sits (`first`,
 * `continuing`, `closing`, `whole`, `after_closing`), or `unjoined` why it
 * joins none (`crc_mismatch`, `total_disagrees`, ...); `missing_ranges` what
 * of the message is still missing below the furthest byte received;
 * `front_trimmed` (since values-document revision 9) whether the first byte is
 * missing on a flow a ceiling took rows or payloads of before the walk read them,
 * so that the front may have been in one of those and the message is not one the
 * wire lost; and `ended_transfers` the messages of its stream it ended before they were whole,
 * which are never read. A piece is written when a rule covers the message's
 * key, the condition a whole message is written on; a piece whose key is
 * unknown is written as an unknown key is (`keyexpr_unresolved` on the piece
 * that completed it, `segment_piece` on the others), with its `segment`. The
 * pieces are joined from the first one the walk took, so a cursor that passed a
 * message's first pieces still gets its value on the piece that completes it;
 * another text of fixed ids or segment declarations walks from the first
 * message, as another selector does.
 *
 * WHICH PAYLOADS ARE PIECES, at values-document revision 3. Pieces are joined
 * from a `Push`'s put and from a reply's put inside a `Response`, as the field
 * document joins them (field-document revision 66). The replies to one query
 * (the request id the `Response` echoes) are a stream of their own, apart from
 * the sender's live pieces and from the replies to any other query, so a
 * responder that numbers its reply transfers anew per query has each answer
 * joined whole. A request's put and an error's payload are joined into
 * nothing, and one a segment profile recognises is no longer written. Before
 * revision 3 a reply's pieces joined whichever stream shared their key and
 * transfer number.
 *
 * A MESSAGE MOVED BY A TRANSFER, at values-document revision 6. On a key bound
 * to a channel of a described transfer, a record that is a piece says so under
 * `transfer_message`, `null` on every other record:
 *
 *     "transfer_message":{"protocol":"handover-a","id":N,"fault":null,
 *                         "place":"closing","missing_ranges":[[from,to]],
 *                         "front_trimmed":false,"ended_transfers":[...],
 *                         "joined":{"target":257,"target_keyexpr":"demo/pose",
 *                                   "target_cause":null,"whole_bytes":N}}
 *
 * in the words of the field document's block of that name, and `front_trimmed` as
 * in `segment`, for a `fault` of `first_piece_missing` too. The piece that
 * completed its message is written with the MESSAGE's reading, by the rules of
 * `joined.target_keyexpr`, the key it was announced by; `keyexpr` stays the
 * key the piece came on, and it is that key the selector reads, so a plot of
 * `demo/pose` that wants its large messages too picks the pieces' key as
 * well. A completed message whose key is not known is `keyexpr_unresolved`
 * with its `target_cause`, one whose key no rule covers is not written, and
 * every other piece is `segment_piece`. The announcement is found wherever it
 * is in the capture: the selector need not pick it, and a cursor may have
 * passed it. The other messages of a transfer are read as payloads of their
 * key. Before revision 6 a piece of a transfer was not written.
 *
 * @values field_values fault
 * @values field_values target_cause
 * @carries field_values fault passenger
 * @carries field_values target_cause passenger
 *
 * THE ROW'S NUMBERS, at values-document revision 4. The selector reads the
 * numbers the handle's other documents print: a `flow` term compares the
 * list's `list_id`, and a `row` term the place the selection document writes
 * the row at (THE SELECTOR LANGUAGE has both). Before revision 4 a `flow` term
 * compared the list's position among the handle's lists, which is its
 * `list_id` only while the handle's numbering and the lists' order agree, and
 * a `row` term was UNDECIDED and wrote no record.
 *
 * @values field_values keyexpr_source
 * @values field_values place
 * @values field_values unjoined
 * @carries field_values keyexpr_source passenger
 * @carries field_values place passenger
 * @carries field_values unjoined passenger
 *
 * WHAT A CALL COSTS. The walk is kept between calls, so a caller that asks again
 * from the `through_seq` it was given pays for what arrived since. The handle
 * keeps the payloads the selector picked past the cursor until a cursor passes
 * them. A ceiling taking the oldest messages does not begin the walk again: what
 * it read of them it knows, so a key id declared in one still names its key, for
 * another selector too, and a message whose first pieces went is still joined.
 *
 * TWO CALLERS OF ONE HANDLE, each with its own cursor, each need a walk of their
 * own, because a walk holds the payloads past ONE cursor. A walk is kept for a
 * declaration text, a selector and the paths (or questions) asked, all three
 * compared as given, and the handle keeps ONE unless
 * wz_dissect_live_set_selector_memories says more: say there, before the first
 * call, how many callers ask in turn. With fewer, the one asked longest ago is
 * given up, and its next call walks every message held.
 *
 * `window.continued` (values-document revision 10) says which it was: true when
 * the call went on with a walk an earlier one left, false when it walked from the
 * oldest message held. It is false on a first call, after a walk was given up, for
 * a cursor below the one last asked at, and for a `row` term whose rows moved. A
 * walk that begins is given the key ids another walk of the handle knew; the first
 * pieces of a split message that a ceiling took it did not read, and says so
 * (`front_trimmed`). A caller whose text, selector or paths are new costs no walk
 * where a walk kept can answer it: the same selector and segment rules, and a
 * cursor not past its own. It is then given a copy, and `continued` is true.
 * Records are the same either way.
 *
 * WZ_DISSECT_ERR_INVALID_ARG for a null pointer, text that is not UTF-8, or a
 * path list that names no path, more than 64, or a line with a control character
 * or edge whitespace. WZ_DISSECT_ERR_SELECTOR and WZ_DISSECT_ERR_DECLARATION for a
 * refused selector or declaration text, and WZ_DISSECT_ERR_CANCELLED when the
 * progress callback stopped it. `h` is not const, for
 * wz_dissect_live_fields_since's reason.
 *
 * @values field_values state
 * @carries field_values state discriminant */
int wz_dissect_live_field_values_since(wz_dissect_live *h,
                                       const char *declarations,
                                       const char *selector, const char *paths,
                                       uint64_t after_seq, char **out);

/* (ABI 59) -- wz_dissect_live_field_values_since FOR THE RECORDS OF AT MOST
 * `max_rows` SEQUENCE NUMBERS, so the document and the string that holds it are
 * as large as a window and not as large as the capture.
 *
 * WHAT IT IS FOR. The first call over a capture that was already large (a file
 * replayed into a handle, or a tap a consumer joins late) writes every record
 * the selector picks in one document. This function writes them a window at a time.
 *
 * THE WINDOW is wz_dissect_live_fields_since_window's: the numbers
 * `after_seq + 1` through `after_seq + max_rows`, never past the highest number
 * the handle has issued. The records of the rows in it are read by the
 * declarations and written, and `window.through_seq` is the last number covered:
 * pass it as the next `after_seq` and the next window starts where this one
 * ended.
 *
 *     uint64_t cursor = 0;
 *     for (;;) {
 *         char *doc;
 *         wz_dissect_live_field_values_since_window(h, decls, sel, "1", cursor,
 *                                                   5000, &doc);
 *         ... read the records; cursor = window.through_seq ...
 *         wz_dissect_string_free(doc);
 *         if (cursor >= highest_number_issued) break;
 *     }
 *
 * `max_rows` of 0 is no limit and is wz_dissect_live_field_values_since
 * exactly. The windows of a finished capture, taken in order, write each record
 * once. The document is the same `field_values` document at the same revision.
 *
 * IT BOUNDS NUMBERS AND NOT RECORDS. A row may batch several records, and a row
 * the selector does not pick or no rule covers has a number and no record, so a
 * window may hold more records than `max_rows`, or none.
 *
 * WHAT IT DOES NOT BOUND. The selector's walk is the values function's fold in
 * capture order, and the numbers follow the handle's lists and not capture
 * order, so no prefix of that walk ends at a number: the walk takes every
 * message that arrived, as wz_dissect_live_field_values_since's does, and the
 * payloads it picked past the window stay in the handle until a cursor passes
 * them. That is what the next window reads, without walking again.
 *
 * @bound max_rows work-ceiling -- it bounds the records read by the declarations
 * and written, which is the work that grows with the document; the numbers past
 * the window are the next window's, asked for by passing `window.through_seq` as
 * the next `after_seq`, so nothing is dropped. The selector's walk is not
 * bounded by it (see above).
 *
 * Refused as wz_dissect_live_field_values_since is. `h` is not const, for
 * wz_dissect_live_fields_since's reason. */
int wz_dissect_live_field_values_since_window(wz_dissect_live *h,
                                              const char *declarations,
                                              const char *selector,
                                              const char *paths,
                                              uint64_t after_seq,
                                              uint64_t max_rows, char **out);

/* One question of wz_dissect_live_field_values_asked: a payload field path, and
 * the key it is asked about. Two pointers, laid down for good, and like
 * wz_dissect_proto_file it is raw memory a consumer fills by OFFSET. */
typedef struct wz_dissect_value_question {
    /* NUL-terminated UTF-8: the path, as a decoded field's `path` writes it. */
    const char *path;
    /* NUL-terminated UTF-8: the key expression whose messages it is asked of,
     * or NULL for every message the selector picks. */
    const char *keyexpr;
} wz_dissect_value_question;

/* (ABI 74) -- wz_dissect_live_field_values_since_window ASKED BY QUESTIONS THAT
 * NAME THEIR KEYS, and with at most `max_value_bytes` bytes of each value.
 *
 * WHAT IT IS FOR. A message can carry one byte string of two megabytes beside a
 * few numbers, and a cell that shows the start of it does not need the rest. And
 * a consumer that draws path `1` of one key and path `1` of another wants each
 * from its own key's messages, in one call.
 *
 *     static const wz_dissect_value_question ask[2] = {
 *         {"1", "demo/pose"}, {"4.1", "demo/image/front"}};
 *     wz_dissect_live_field_values_asked(h, decls, "", ask, 2, 256, cursor, 0,
 *                                        &doc);
 *
 * THE QUESTIONS. A value is written when its path was asked of the key its
 * message is read under: the record's `keyexpr`, and for a message a transfer
 * moved the key it was announced by. So a message that came in pieces is asked
 * about by its own key. A message no question is of is not decoded and has no
 * record. Two records are written whatever was asked, because their key is not
 * known to be another: one whose key id no declaration resolves
 * (`keyexpr_unresolved`), and a piece of a transfer that did not complete its
 * message. At most 64 questions; one asked twice is written once, and `paths`
 * lists each path once, in the order first asked.
 *
 * THE LIMIT. At most `max_value_bytes` bytes of a string or a byte string are
 * written into `typed_value`, and 0 is no limit. Under a limit every entry of
 * `values` ends with two more keys, at values-document revision 8:
 *
 *     {"path":"4.1","type":"bytes","typed_value":"AAEC...","enum_number":null,
 *      "whole_bytes":2000000,"cut":true}
 *
 * `whole_bytes` is the size of the whole value, a string's in UTF-8, and `null`
 * for a value that is neither a string nor a byte string; `cut` is whether what
 * is written is less than that. The bytes counted are the value's own, not the
 * base64 or the escapes that spell it. A cut string ends at a character, so it
 * can be up to three bytes shorter than the limit. With 0 the two keys are not
 * written and the document is the older function's.
 *
 * WHAT THE LIMIT SAVES, AND WHAT IT DOES NOT. The decoder is given the limit: it
 * keeps the first bytes of a value and steps over the rest by the length its
 * format wrote before it, so what follows the limit is neither copied, escaped,
 * spelled in base64 nor, in a string, checked for being UTF-8 -- a protobuf, CBOR
 * or CDR string that stops being UTF-8 past the limit is read and not refused.
 * Three values are read to their end and not copied, because nothing states
 * where or how long that is: a JSON string, a CDR `wstring`, and the text of a
 * protobuf field no schema names. A message that arrived in fragments is read
 * where the fragments lie by a `text`, `cdr` or `cbor` rule, by a described
 * record and by a `protobuf` rule whose schema is declared. Another rule goes over
 * every byte of it, and so does the check of a payload whose declared encoding, a
 * text, a JSON or a CBOR one, contradicts the rule: the message is put together
 * for them in one buffer the handle keeps (`payload_room` in the memory document,
 * wz_dissect_live_memory), so it is copied but nothing is allocated for each.
 *
 * WHAT THE HANDLE KEEPS IS THE LIMIT'S TOO. Of each payload the selector picks it
 * keeps the first bytes the limit of the call that met the message asked for. A
 * later call under a larger limit, or none, reads the rest from the message, and
 * where its body was let go of in between (`stream_bytes_total`) the record is
 * `retired`, as one let go of before it was met is.
 *
 * @bound max_value_bytes work-ceiling -- a value is read and copied no further
 * than it but for the three above, and one it cuts says so (`cut`) beside its
 * whole size (`whole_bytes`).
 *
 * @bound max_rows work-ceiling -- as for
 * wz_dissect_live_field_values_since_window.
 *
 * WZ_DISSECT_ERR_INVALID_ARG for a NULL pointer (`keyexpr` alone may be NULL),
 * text that is not UTF-8, no question or more than 64, a path that is empty or
 * holds a control character or edge whitespace, and a `keyexpr` that is not a key
 * expression. Otherwise refused as wz_dissect_live_field_values_since is. `h` is
 * not const, for wz_dissect_live_fields_since's reason. */
int wz_dissect_live_field_values_asked(
    wz_dissect_live *h, const char *declarations, const char *selector,
    const wz_dissect_value_question *questions, size_t question_count,
    uint64_t max_value_bytes, uint64_t after_seq, uint64_t max_rows, char **out);

/* (ABI 55) -- THE ROWS AFTER A CURSOR WITHOUT THEIR FIELD TREES, in CBOR: the
 * `row_facts` document, into a buffer YOU own.
 *
 * WHAT IT IS FOR. A consumer that lists a live capture's rows asked
 * wz_dissect_live_fields_since for the rows after its cursor at every step and
 * could not keep up at 20,000 small messages a second: a row was about 3.7 KB and
 * about 17 us to write, and as long again to parse. A list reads what each row
 * SAYS about its message -- `carried`, `payload_decode`, `above_transport`, `sn`,
 * `chain`, `first_byte`, `l2` and the coordinates -- and none of its tree, which it
 * asks for when one message is picked. Measured on a capture of 64-byte pushes,
 * the trees were 74% of a row's bytes and 70% of the call. This function writes the
 * rows without them.
 *
 *     size_t needed = 0;
 *     rc = wz_dissect_live_row_facts_since(h, NULL, 0, decls, cursor, 0,
 *                                          buf, buf_cap, &needed);
 *     if (rc == WZ_DISSECT_OK && needed > buf_cap) {
 *         grow(&buf, needed);
 *         rc = wz_dissect_live_row_facts_take(h, buf, needed, &needed);
 *     }
 *     ... read `needed` bytes of CBOR; window.through_seq is the next cursor
 *
 * WHAT IT WRITES. wz_dissect_live_fields_since_window's document for the same
 * arguments, from the same walk and the same writer, with every row's `fields`
 * tree and every completed chain's `above_transport.fields` trees left out and
 * nothing else changed. It opens {"document":{"name":"row_facts","revision":N}}:
 * its own name and revision, so a row with no `fields` is never read as one the
 * walker declined. The two keys only a tree carries, a node's `kind` and
 * `selector_path`, are not in it; every other key, value and family is the field
 * document's. The bytes are RFC 8949's mapping of that JSON, key for key: an
 * object is a map with text keys, a string a text string, `true`, `false` and
 * `null` the simple values, an integer an integer (the field document's integers
 * past 2^53 are strings there and stay strings here), any other number the
 * shortest of half, single and double that holds it, and every length definite.
 *
 * THE BUFFER, AND THE MEMORY RULE UNCHANGED. `needed` always receives the
 * document's length. When `cap` is at least that, `out` holds it and the call is
 * over. When it is less, NOTHING is written and the handle keeps the document
 * until wz_dissect_live_row_facts_take copies it out, or the next call of this
 * function replaces it. Calling this function again with a bigger buffer is NOT the same:
 * a call moves the handle's memory of what it has written, so a second one answers
 * a second question. Nothing crosses allocated.
 *
 * ITS OWN MEMORY. A row without its trees is another text, so the handle keeps a
 * memory for this function beside wz_dissect_live_fields_since's: stepping with this
 * function and asking wz_dissect_live_fields_since_window for one picked row leaves
 * each walk where it was. `after_seq`, `max_rows`, `window`, `revised` and
 * `dropped_by_limits` are the field document's, as for that function.
 *
 * @bound max_rows work-ceiling -- as for wz_dissect_live_fields_since_window: the
 * walk and the document stop at the end of a window of sequence numbers, and the
 * numbers past it are the next window's.
 *
 * @bound cap buffer-capacity -- the size of YOUR buffer. Below the document's
 * length it writes nothing, keeps the document and still returns its length in
 * `needed`, so it never truncates.
 *
 * WZ_DISSECT_ERR_INVALID_ARG for a null pointer where one is not allowed or text
 * that is not UTF-8, WZ_DISSECT_ERR_DECLARATION for a refused declaration text,
 * WZ_DISSECT_ERR_CANCELLED when the progress callback stopped it, and
 * WZ_DISSECT_ERR_DECODE if the conversion refused the writer's text, which is a
 * defect of this library. On every error `needed` is 0 and the handle holds no
 * document. `h` is not const, for wz_dissect_live_fields_since's reason.
 *
 * @values row_facts announced_version
 * @values row_facts answer
 * @values row_facts answered_as
 * @values row_facts basis
 * @values row_facts batch_header
 * @values row_facts body
 * @values row_facts carried_state
 * @values row_facts check
 * @values row_facts chosen_by
 * @values row_facts class
 * @values row_facts client
 * @values row_facts completed
 * @values row_facts control
 * @values row_facts counter_reason
 * @values row_facts declined_by
 * @values row_facts direction
 * @values row_facts displaced
 * @values row_facts ended_by
 * @values row_facts eps_basis
 * @values row_facts fault
 * @values row_facts family
 * @values row_facts ending
 * @values row_facts initial_sn_derivation
 * @values row_facts keyexpr_carriage
 * @values row_facts keyexpr_cause
 * @values row_facts keyexpr_mapping
 * @values row_facts keyexpr_source
 * @values row_facts link
 * @values row_facts message
 * @values row_facts offset_space
 * @values row_facts open_ack
 * @values row_facts open_syn
 * @values row_facts outcome
 * @values row_facts phase
 * @values row_facts place
 * @values row_facts priority
 * @values row_facts q_basis
 * @values row_facts qtype
 * @values row_facts rcode
 * @values row_facts reason
 * @values row_facts recognized_by
 * @values row_facts request_kind
 * @values row_facts role
 * @values row_facts retransmit
 * @values row_facts selected
 * @values row_facts size_verdict
 * @values row_facts span_of
 * @values row_facts state
 * @values row_facts strength
 * @values row_facts target_cause
 * @values row_facts under
 * @values row_facts unjoined
 * @values row_facts unjudged_reason
 * @values row_facts unopened_reason
 * @values row_facts unreachable
 * @values row_facts verdict
 * @values row_facts what
 * @values row_facts witness
 * @values row_facts wrong
 * @values row_facts zenoh
 * @carries row_facts announced_version passenger
 * @carries row_facts answer passenger
 * @carries row_facts answered_as passenger
 * @carries row_facts basis passenger
 * @carries row_facts batch_header passenger
 * @carries row_facts body passenger
 * @carries row_facts carried_state discriminant
 * @carries row_facts check passenger
 * @carries row_facts chosen_by passenger
 * @carries row_facts class passenger
 * @carries row_facts client passenger
 * @carries row_facts completed passenger
 * @carries row_facts control passenger
 * @carries row_facts counter_reason passenger
 * @carries row_facts declined_by passenger
 * @carries row_facts direction passenger
 * @carries row_facts displaced passenger
 * @carries row_facts ended_by passenger
 * @carries row_facts eps_basis passenger
 * @carries row_facts fault passenger
 * @carries row_facts family passenger
 * @carries row_facts ending passenger
 * @carries row_facts initial_sn_derivation passenger
 * @carries row_facts keyexpr_carriage passenger
 * @carries row_facts keyexpr_cause passenger
 * @carries row_facts keyexpr_mapping passenger
 * @carries row_facts keyexpr_source passenger
 * @carries row_facts link passenger
 * @carries row_facts message passenger
 * @carries row_facts offset_space discriminant
 * @carries row_facts open_ack passenger
 * @carries row_facts open_syn passenger
 * @carries row_facts outcome passenger
 * @carries row_facts phase passenger
 * @carries row_facts place passenger
 * @carries row_facts priority passenger
 * @carries row_facts q_basis passenger
 * @carries row_facts qtype passenger
 * @carries row_facts rcode passenger
 * @carries row_facts reason passenger
 * @carries row_facts recognized_by passenger
 * @carries row_facts request_kind passenger
 * @carries row_facts role passenger
 * @carries row_facts retransmit passenger
 * @carries row_facts selected passenger
 * @carries row_facts size_verdict passenger
 * @carries row_facts span_of passenger
 * @carries row_facts state discriminant
 * @carries row_facts strength passenger
 * @carries row_facts target_cause passenger
 * @carries row_facts under passenger
 * @carries row_facts unjoined passenger
 * @carries row_facts unjudged_reason passenger
 * @carries row_facts unopened_reason discriminant
 * @carries row_facts unreachable passenger
 * @carries row_facts verdict passenger
 * @carries row_facts what passenger
 * @carries row_facts witness passenger
 * @carries row_facts wrong passenger
 * @carries row_facts zenoh passenger */
int wz_dissect_live_row_facts_since(wz_dissect_live *h,
                                    const unsigned char *bytes, size_t len,
                                    const char *declarations, uint64_t after_seq,
                                    uint64_t max_rows, unsigned char *out,
                                    size_t cap, size_t *needed);

/* (ABI 55) -- THE ROW-FACTS DOCUMENT THE HANDLE KEPT, into a buffer you sized from
 * wz_dissect_live_row_facts_since's `needed`.
 *
 * `needed` receives the length of the document the handle holds, or 0 when it
 * holds none (a document is never empty: the last one was taken, fitted the first
 * buffer, or its call failed). When `cap` is at least that, `out` holds it and the
 * handle lets it go; when it is less, nothing is written and the handle keeps it.
 * The next wz_dissect_live_row_facts_since (or its flagged form) replaces it,
 * taken or not.
 *
 * @bound cap buffer-capacity -- the size of YOUR buffer, as for
 * wz_dissect_live_row_facts_since: below the length nothing is written.
 *
 * WZ_DISSECT_ERR_INVALID_ARG for a null `h` or `needed`, or a null `out` with a
 * non-zero `cap`. */
int wz_dissect_live_row_facts_take(wz_dissect_live *h, unsigned char *out,
                                   size_t cap, size_t *needed);

/* (ABI 69) -- the flags of wz_dissect_live_row_facts_since_flagged, below.
 * A bit this build does not know is WZ_DISSECT_ERR_INVALID_ARG with `needed`
 * 0, never a quiet document without it: a caller built against a later header
 * asked for something this library cannot do.
 *
 * @unknown ROW caller-supplied */
#define WZ_DISSECT_ROW_FACTS_CHANGED_HEADS 1u
/* (ABI 70) Keys written as numbers; see NUMBERED KEYS below. A library that
 * reports a revision below 70 refuses this bit with WZ_DISSECT_ERR_INVALID_ARG. */
#define WZ_DISSECT_ROW_FACTS_NUMBERED_KEYS 2u

/* (ABI 69) -- wz_dissect_live_row_facts_since WITH FLAGS, and with
 * WZ_DISSECT_ROW_FACTS_CHANGED_HEADS, WITHOUT THE FLOW HEADS YOU ALREADY HOLD.
 *
 * With `flags` 0 it is wz_dissect_live_row_facts_since, byte for byte: that
 * function is this one's body called with none. The buffer, the take, the memory,
 * the window and every error are that function's.
 *
 * WHAT IT IS FOR. A since-document writes every flow that has a row in its
 * window, and each flow object opens with its HEAD: every member but
 * `messages` and the counts of it (`messages_shown`, `messages_omitted`,
 * and on a datagram flow the disagreement counts). On a capture of many flows
 * that each gain a row or two per step, the heads are most of the document,
 * and almost none of them changed since the consumer was last handed them.
 *
 * THE SHORT FLOW. With WZ_DISSECT_ROW_FACTS_CHANGED_HEADS, a flow whose head
 * reads exactly as the head this function last handed you for the same
 * `list_id` is written as
 *
 *     {"list_id":N,"head_unchanged":true,"messages":[...],<the counts>}
 *
 * and you put the head you hold back around `messages` and the counts.
 * Every other flow is written whole, as with `flags` 0, and its head
 * replaces the one you hold. "Last handed you" means a document that reached
 * you: so every head is written again after a document you left in the
 * handle and never took (wz_dissect_live_row_facts_take), a call the progress
 * callback stopped, another declaration text, a cursor below the last
 * document's window.through_seq, and a container that does not extend the
 * last one.
 *
 * WHAT IT COSTS. A flow the handle has not changed since its head was last
 * written, under the same session and readings, is proven unchanged without
 * writing the head. A head that also reads what lies outside its flow (a
 * packet comment, or a fragment chain naming a key expression) is written
 * into a scratch and compared by digest, which costs the write and saves the
 * bytes. The handle keeps one digest and one stamp per flow it handed out.
 *
 * THE FLOW'S IDENTITY IS ITS `list_id`, the same number
 * wz_dissect_record.list_id carries: given the first time the handle sees
 * the flow, never given to another, and kept while other flows are dropped
 * around it. A flow a ceiling dropped and the capture opened again under the
 * same key is a NEW flow with a new `list_id`, so a head held under the old
 * one is never put around the new one's rows.
 *
 * THE ORDER OF FLOWS. `stream_flows` and `datagram_flows` list the flows in
 * the order the handle first saw them. A dropped flow leaves its list and the
 * others keep their order; a new flow is added at the end. A flow's place in
 * a document is therefore not its identity: key what you hold by `list_id`.
 *
 * (ABI 70) NUMBERED KEYS. With WZ_DISSECT_ROW_FACTS_NUMBERED_KEYS the same
 * document is written with most of its key text left out. On a capture of
 * small messages a row is mostly key text: measured on one long TCP session
 * of 24-byte pushes under a declared key expression, a row was 1,122 bytes
 * and 890 of them were the names of its members, the same few dozen spelled
 * again on every row and every carried record. The rule, which is the whole
 * of the form:
 *
 *   - the top-level map, and every map reached from it through maps alone
 *     (`document`, `window`, `dropped_by_limits`, ...), keep their text
 *     keys, so the document is named before the table is read;
 *   - every key of a map with an array anywhere above it (a flow, a row, a
 *     carried record, a row's `sn`, ...) is either text, which reads as
 *     itself, or an unsigned integer `i`, which reads as the text the
 *     top-level map `keys` gives `i` (a name the capture supplied stays
 *     text);
 *   - `keys` is the top-level map's LAST member (the map has one member
 *     more than without the bit): a map from each number this document uses,
 *     ascending, to its text;
 *   - every value, every array and every map's member order is the text-key
 *     document's, and the document's revision is that document's.
 *
 * So the consumer's algorithm is:
 *
 *     table = doc["keys"]                  // the last member: number -> text
 *     for every map with an array above it, at any depth:
 *         for every member (k, v):  name = k if k is text, else table[k]
 *
 * and a reader that writes each integer key back as its text and drops `keys`
 * has the document `flags` without this bit writes, byte for byte. A reader
 * that decodes the whole item reads the table after the rows; a reader that
 * streams skips to it first (every length is definite). Read the table from
 * each document: the numbers are this library's, the same from one document
 * to the next, but another build may number a key otherwise.
 *
 * The handle's memory holds one form: a call with the bit after one without
 * it (or the reverse) begins the memory again, as another declaration text
 * does, so that document writes every head. It combines with
 * WZ_DISSECT_ROW_FACTS_CHANGED_HEADS.
 *
 * The writer writes the numbers as it goes and the table once at the end, in
 * the one pass that writes the text-key document. Measured on the capture
 * above in an optimised build, per row over 20,000 rows asked 2,000 at a
 * time, over five passes on a shared machine with the two forms taking turns
 * to be asked first: the document 1,124 bytes without the bit and 358 with
 * it; the function's time 5.4 to 7.3 us without and 4.6 to 6.2 us with, lower in
 * every pass; a plain decode of the document into owned values in Rust 4.2
 * to 5.5 us without and 1.9 to 2.5 us with. A document of a few rows of
 * unlike messages carries its table each time and can be the longer.
 *
 * @bound max_rows work-ceiling -- as for wz_dissect_live_row_facts_since.
 *
 * @bound cap buffer-capacity -- the size of YOUR buffer, as for
 * wz_dissect_live_row_facts_since: below the length nothing is written.
 *
 * WZ_DISSECT_ERR_INVALID_ARG also for a bit of `flags` this build does not
 * know. `h` is not const, for wz_dissect_live_fields_since's reason. */
int wz_dissect_live_row_facts_since_flagged(
    wz_dissect_live *h, const unsigned char *bytes, size_t len,
    const char *declarations, uint64_t after_seq, uint64_t max_rows,
    uint32_t flags, unsigned char *out, size_t cap, size_t *needed);

/* (ABI 74) -- wz_dissect_live_row_facts_since_flagged WITH AT MOST
 * `max_value_bytes` BYTES OF EACH VALUE: with `max_value_bytes` 0 it is that
 * function, byte for byte.
 *
 * WHAT IT IS FOR. A row's `payload_decode` writes every field of its payload, so
 * a row whose message carries one byte string of two megabytes was an answer of
 * more than that, spelled twice, for a list that shows one line of it.
 *
 * Under a limit a string's or byte string's `value` and `typed_value` hold at
 * most that many of its bytes, and every entry of every `fields` list of a
 * `payload_decode` ends with `whole_bytes` and `cut` (row-facts revision 46), by
 * the rules of wz_dissect_live_field_values_asked: what is counted, where a
 * string is cut, what is not checked and what is still read to its end are the
 * same there and here. A `value` that states a count of bytes states the whole
 * value's. A field walked without its type has a null `typed_value`, and its two
 * keys are said of `value`.
 *
 * The digests `revised` is found by are of the rows as written, so the handle's
 * memory holds one limit: a call under another begins the memory again, as
 * another declaration text does, and that document writes every head.
 *
 * @bound max_value_bytes work-ceiling -- as for
 * wz_dissect_live_field_values_asked.
 *
 * @bound max_rows work-ceiling -- as for wz_dissect_live_row_facts_since.
 *
 * @bound cap buffer-capacity -- the size of YOUR buffer, as for
 * wz_dissect_live_row_facts_since: below the length nothing is written.
 *
 * Refused as wz_dissect_live_row_facts_since_flagged is. `h` is not const, for
 * wz_dissect_live_fields_since's reason. */
int wz_dissect_live_row_facts_limited(
    wz_dissect_live *h, const unsigned char *bytes, size_t len,
    const char *declarations, uint64_t after_seq, uint64_t max_rows,
    uint32_t flags, uint64_t max_value_bytes, unsigned char *out, size_t cap,
    size_t *needed);

/* (ABI 42, `user` last since ABI 76) -- THE CALLBACK A LONG CALL ASKS HOW IT IS
 * GOING, and that can stop it.
 *
 * WHAT IT IS FOR. A census or a field document over a capture of 100 MB takes tens
 * of seconds, and from the outside it is one call that returns at the end: nothing
 * to draw a progress bar from, and nothing to stop it with when the window closed.
 *
 *     static int on_progress(uint64_t done, uint64_t total, void *user) {
 *         update_bar(user, done, total);
 *         return !user_pressed_cancel(user);     // zero stops the call
 *     }
 *     wz_dissect_live_set_progress(h, on_progress, ui);
 *     rc = wz_dissect_live_census(h, "", &doc);
 *     if (rc == WZ_DISSECT_ERR_CANCELLED) { ... no document ... }
 *
 * WHAT IT COVERS. wz_dissect_live_census, wz_dissect_live_fields_where,
 * wz_dissect_live_fields_since and wz_dissect_live_fields_since_window: the calls
 * whose cost grows with the capture. The callback is asked every 256 steps (a
 * message folded, a row written) with how many are done and how many are expected,
 * and returns non-zero to go on and ZERO TO STOP. `total` is a floor: a walk learns
 * how much there is as it goes, and a cursor or a window passes some of what it
 * counts, so `done` may end below it. A final report is made when a call finishes.
 *
 * WHAT IT DOES NOT COVER. The selection documents, whose verdict walk has no step to
 * report; wz_dissect_live_drain, which hands out what your buffer holds and returns,
 * so you stop by not calling it again; and wz_dissect_live_follow.
 *
 * AFTER A STOP the call returns WZ_DISSECT_ERR_CANCELLED and no string, and the
 * handle is whole. What the stopped call had folded or written is not kept: the
 * memory it was advancing is dropped and the next call of the same function begins that
 * work again, which costs what a first call costs and is never a wrong answer.
 *
 * THREADS. The callback is called on the thread that made the call, between steps
 * of the work. `user` is never read or written by this library. A handle that
 * several threads call at once needs a callback that may be called from each.
 *
 * A NULL `callback` clears the hook. WZ_DISSECT_ERR_INVALID_ARG for a null `h`. */
typedef int (*wz_dissect_progress_fn)(uint64_t done, uint64_t total, void *user);
int wz_dissect_live_set_progress(wz_dissect_live *h,
                                 wz_dissect_progress_fn callback, void *user);

/* (ABI 20) -- THE VERDICT OF A SELECTOR OVER THE ROWS OF THAT
 * DOCUMENT, and nothing beside it.
 *
 * wz_dissect_live_fields_where says which rows a selector picked inside a
 * document that renders every row's whole tree, carried state and session
 * verdicts. A consumer narrowing a message list needs, per row, only the four
 * coordinates that join the row to a record and the word the selector said.
 * Measured by that consumer on a capture of 25,360 rows: 171 ms for the function,
 * 58 MB of document and 1.5 s to read it, on every chip toggle. This function
 * writes those five values per row and the ceilings that made the list short:
 *
 *     {"document":{"name":"selection","revision":R},
 *      "rows":[{"direction":"a","list_id":L,"anchor":A,"batch_index":B,
 *               "selected":"yes"}, ...],
 *      "dropped_by_limits":{...}}
 *
 * It is a document of its own, with its own revision, and not a "no tree" mode
 * of the one above: two shapes behind one name would make every reader of the
 * tree reason about a document that sometimes has none.
 *
 * THE VERDICT IS THE SAME ONE. Each row's word is decided by the same function
 * the field document's is, the coordinates are the same numbers with the same
 * meanings (a record and its row join on equal list_id, direction, anchor and
 * batch_index), and the rows are the field document's rows in its order: a
 * stream flow's rows by the capture time of their first byte, as that document
 * writes them (since selection revision 3; before it, the order the session
 * decoded them in), a flow's scouting rows after its transport rows, stream
 * flows before datagram flows. What
 * `kind == query` (and every other selector) says of a Request, a ResponseFinal,
 * a Push or a Response row, and which rows stay `unjudged`, is written under
 * wz_dissect_pcap_fields_where_limited and holds here word for word. Two
 * differences, and both are that document's limitation and not this one's:
 *
 *   - The field document renders a datagram row only when it can re-read the
 *     packet from the capture container and the second read agrees. This function
 *     needs no packet -- the verdict is decided by the record plane, not by a
 *     re-walk of the bytes -- so it has a row for every frame the dissection
 *     framed and takes no container. A handle fed by wz_dissect_live_push,
 *     which has none, gets datagram verdicts here that the field document
 *     cannot give it.
 *   - Neither renders a recovered QUIC stream or a serial line: those lists
 *     have no row in the field document, and this document is its rows.
 *
 * AN EMPTY SELECTOR IS THE IDENTITY, as it is for every other function here: it
 * asks nothing, so each row carries its coordinates and no "selected" key. The
 * one thing this function could have done differently -- read an empty selector as
 * "everything matches" and answered "yes" throughout -- would have made it the
 * only function where no selector and the selector that matches all differ.
 * Whitespace is the same selector as nothing. A row of a list you did not
 * number carries no coordinate keys, and never an invented one.
 *
 * `selector` is the language wz_dissect_pcap_census_where_limited takes, and it
 * is refused the same way -- WZ_DISSECT_ERR_SELECTOR, with
 * wz_dissect_selector_diagnose available to say where. There is no `declarations`
 * argument, so an `e2e` term over a sample is `undecided` here;
 * wz_dissect_live_selection_declaring is this function with one. There is no
 * `max_messages_shown_per_flow`, which trims trees this document does not
 * render. The limit preset is the handle's, chosen at open; a row the walk
 * never reached is ABSENT rather than unmatched, and dropped_by_limits says so.
 *
 * UNDER A `zid` PREFIX THAT IS AMBIGUOUS in what this handle holds (see THE
 * SELECTOR LANGUAGE) every row reads `unjudged` and the document carries
 * `ambiguous_zid_prefixes` beside `rows`, from selection revision 4: which
 * term, the prefix, and the zids it begins. The key is absent when the
 * selector was judged, and the judgement is of the capture as it stands: ask
 * again after the handle has read more.
 *
 * `h` is not const, for the reason wz_dissect_live_fields_where gives: a list
 * not drained yet has no id, so the ids are settled first by the reconciliation
 * a drain performs, handing out no record. The next wz_dissect_live_drain
 * returns exactly what it would have, under the same ids.
 *
 * @values selection direction
 * @values selection selected
 * @values selection undecided_by
 * @carries selection direction passenger
 * @carries selection selected passenger
 * @carries selection undecided_by passenger */
int wz_dissect_live_selection(wz_dissect_live *h, const char *selector,
                              char **out);

/* (ABI 38) -- THE SELECTOR'S VERDICT OVER THE ROWS AFTER A CURSOR, and the
 * earlier rows whose word has changed since this handle last said one.
 *
 * WHAT A NARROWED LIST THAT GROWS WAS PAYING FOR. wz_dissect_live_selection
 * writes a word for every row of the handle, so a consumer keeping a narrowed
 * list current as rows arrive received and parsed every row again at every step,
 * and the list it held was only as fresh as its last full read. This function writes
 * the rows numbered above `after_seq` and the rows whose word moved, so the
 * DOCUMENT follows what is new.
 *
 * WHAT A CALL COSTS. A verdict is a fact about the capture and not about a row,
 * so the words are decided by folds over every message; the handle keeps them
 * between calls for each selector it keeps a memory for, and feeds them only the
 * messages that arrived. A call that asks again under the same selector from the
 * `through_seq` it was given reads the rows that arrived and the request rows of
 * the exchanges still open (the only rows whose word moves while the folds go on:
 * a request's word is decided when its exchange closes), judges each exchange
 * still open, and writes the document. Measured on a debug build of this library,
 * a call every 100 pushes under `kind == put`: with no ceiling, 2.2 ms a call at
 * 10,000 rows held and 2.4 ms at 100,000, where reading every row took 0.31 s and
 * 3.1 s; under WZ_DISSECT_LIMITS_LIVE_TAP (about 10,000 rows held) over 200,000
 * pushes, 2.3 to 2.6 ms a call on average and 10 ms at most where reading every
 * row took 0.31 to 0.33 s on the same machine, the folds giving up the rows the
 * ceiling took 20 times and never beginning again after the first call.
 * The folds begin again from the first message, and every row is read, when:
 *   - the capture is not the last one plus messages that sort after it: a list
 *     that left (one that appeared is no reason, wherever it stands among the
 *     others), a message decoded after a packet that followed it (a stream
 *     segment held behind a gap);
 *   - the capture's origin moved, or a handshake changed the session of a
 *     message already folded: one that arrives after its flow's traffic. A
 *     session that opens on a flow whose messages so far are its handshake's
 *     changes nothing folded and is NOT a reason, so a peer that reconnects
 *     costs each time what arrived with it;
 *   - the selector has a `zid`, `zids` or `session` term and a message named
 *     another node or gave a flow its session, or it has a `zenoh` term and a
 *     flow's zenoh word moved;
 *   - the selector is another one, or it has a `flow` or a `row` term and what
 *     the term picks moved: a `flow` term names a list id the handle had not
 *     numbered, or a flow appeared in front of one it picks;
 *   - what the folds keep that is not a row's (the exchanges still open) is
 *     more than four entries per message the handle holds, and a thousand
 *     more. What they keep of the rows a ceiling took is given up before that,
 *     and so is what they keep of a row whose word was final and was said: at
 *     the end of every call, so a ceiling alone never begins them again, and a
 *     call that reads every row reads such a row's word from the handle's
 *     memory of what it said.
 * Every row is read, and the folds go on, when the cursor is below the
 * `through_seq` the last document gave or the last document wrote a row with no
 * `seq`. A ceiling that trims a list's front is NOT among these: the folds go on
 * across it, so a word given while a message was held is not taken back when the
 * ceiling takes that message (a final whose request was trimmed still closes it,
 * a node whose handshake was trimmed is still the node), and the words of the
 * rows you hold can then differ from what wz_dissect_live_selection, which
 * judges what is held, says of them. A row the ceiling took is in no document.
 *
 * THE CURSOR is wz_dissect_live_fields_since's: every row carries `seq`, the
 * handle's count of rows it has issued, unique and increasing and untouched by a
 * ceiling trimming a list. 0 asks for every row. The document's
 *
 *     "window":{"after_seq":A,"through_seq":T,"continued":C}
 *
 * says the cursor you gave, the one to give next (the highest number the handle
 * had issued) and, from revision 2, whether this call CONTINUED the selector's
 * memory (true) or BEGAN it (false); see WHAT THE HANDLE REMEMBERS.
 *
 *     {"document":{"name":"selection_since","revision":8},
 *      "window":{"after_seq":7,"through_seq":9,"continued":true},
 *      "rows":[{"seq":8,"direction":"b","list_id":3,"anchor":7,"batch_index":0,
 *               "selected":"undecided"}, ...],
 *      "revised":[{"seq":7,"direction":"a","list_id":3,"anchor":6,
 *                  "batch_index":0,"selected":"no","was":"yes"}],
 *      "dropped_by_limits":{...}}
 *
 * A row is the row wz_dissect_live_selection writes with its `seq` in front. A
 * row of a list the handle did not number carries no coordinate keys, and a row
 * with no `seq` is never passed over by a cursor: it is written every time,
 * because dropping one is not recoverable and writing one twice is.
 *
 * A VERDICT CAN CHANGE AFTER IT IS GIVEN, AND `revised` SAYS WHICH. An earlier
 * row's word can move, and a cursor alone would have left it where it was first
 * given. TESTED: a request and its final are judged as one exchange at its close,
 * so under `closed == no` the request reads `yes` while nothing has closed it and
 * `no` once the close is in the capture, and the request is a row the cursor has
 * already passed. NAMED by the selector language (see THE SELECTOR LANGUAGE): a
 * `zid` prefix that began one zid and now begins two makes the selector ambiguous
 * and every row reads `unjudged`. TESTED NOT to move a row, in the construction a
 * datagram link gives: a keyexpr declaration that arrives after the reference to
 * it is not applied to the reference, so that row's word stays. Whether a decode
 * that happens later than its packet (a stream segment held until a gap fills) can
 * move a row is not claimed.
 *
 * `revised` does not depend on the reason, which is why it is the answer: it holds
 * the rows numbered AT OR BELOW the cursor that this handle said a word about the
 * last time and now says another, each with the new word in `selected` and the old
 * one in `was`. Apply `revised` to the words you hold and append `rows`; you never
 * need to ask for the whole walk to be sure, and a word you hold is as true as the
 * last document you read. A row it does not name has the word you hold.
 * A BODY LET GO OF IS NOT A CHANGE OF WORD: a `yes` or a `no` said while the row
 * had its body stands under this selector's memory and is not under `revised`.
 * Where the memory begins again (`continued` false) the row is asked anew, and is
 * `undecided` with `undecided_by` `retired` if the answer was in the body.
 *
 * WHAT THE HANDLE REMEMBERS. The words it said last time, one per row it still
 * holds, for ONE selector, named by the text you pass; the handle keeps one such
 * memory unless wz_dissect_live_set_selector_memories says more. A text with no
 * memory starts one: nothing is revised and every row after your cursor is new, so
 * ask from 0 after changing the selector, because the rows before the cursor are
 * never written again. With one memory that also empties the previous selector's;
 * with several it does not. The text is compared as given, so a selector that means
 * the same thing in other words starts a memory too, which costs a full answer and
 * never a wrong one. A cursor BEHIND the last call's is allowed: the rows it lists
 * are written with their words and are not reported as revised.
 *
 * `window.continued` IS HOW YOU TELL WHICH. The memories are a set of at most `n`
 * (wz_dissect_live_set_selector_memories), the selector asked least recently is
 * given up when another needs the room, and a call under a selector whose memory
 * was given up begins it anew. `after_seq` is the cursor YOU gave, echoed, so it
 * cannot say that. `continued` is true when an earlier call under this selector
 * wrote the memory this call used, false when this call began it: the first call
 * under the selector, or the first after its memory was given up. A consumer that
 * keeps a cursor per selector acts on exactly one case, `continued` false with a
 * cursor above 0: no row at or below the cursor was compared and none is written
 * again, so a word you hold for such a row may be stale, and the way to be right is
 * to ask that selector again from 0. The key is always written. It says nothing
 * about the CENSUS memories, which are a separate set of the same size.
 *
 * AN EMPTY SELECTOR IS THE IDENTITY, as for every function here: rows carry their
 * coordinates and no "selected", nothing is revised, and nothing is remembered.
 * UNDER A `zid` PREFIX THAT IS AMBIGUOUS in what the handle holds, every row reads
 * `unjudged` and the document carries `ambiguous_zid_prefixes` as the selection
 * document does, so the rows that read something else a call before appear under
 * `revised`.
 *
 * `selector` is the language wz_dissect_live_selection takes and is refused the
 * same way: WZ_DISSECT_ERR_SELECTOR, with wz_dissect_selector_diagnose available
 * to say where. There is no `declarations` argument, so an `e2e` term over a
 * sample is `undecided` here; wz_dissect_live_selection_since_declaring is this
 * function with one.
 *
 * `h` is not const, for that function's reason and because the handle keeps the words
 * it said. Call it and wz_dissect_live_drain on the same side of
 * wz_dissect_live_end, as for wz_dissect_live_fields_since.
 *
 * @values selection_since direction
 * @values selection_since selected
 * @values selection_since undecided_by
 * @values selection_since was
 * @carries selection_since direction passenger
 * @carries selection_since selected passenger
 * @carries selection_since undecided_by passenger
 * @carries selection_since was passenger */
int wz_dissect_live_selection_since(wz_dissect_live *h, const char *selector,
                                    uint64_t after_seq, char **out);

/* (ABI 58) -- wz_dissect_live_selection WITH THE SAMPLES READ BY DECLARATIONS.
 *
 * A selector's `e2e` terms read the end-to-end judge's verdict on a sample's
 * frame, and the judge reads a frame by the profile rule its key falls to.
 * wz_dissect_live_selection takes no declarations, so it has no rule to ask and
 * every `e2e` term over a published sample (or a reply carrying a put) is
 * `undecided` there. This function reads each sample by `declarations`, the text the
 * field functions take, as the field document reads it: the profile rules decide the
 * `e2e` terms, a key no rule covers is `none`, and a key id a declaration fixes
 * resolves the references the wire did not answer. Everything else is
 * wz_dissect_live_selection's: the same `selection` document, revision and rows.
 *
 * AN EMPTY TEXT declares that no rule covers any key, so every sample reads
 * `e2e == none`, decided; that is not the question no declarations asks.
 *
 * WZ_DISSECT_ERR_INVALID_ARG for a null argument or text that is not UTF-8,
 * WZ_DISSECT_ERR_SELECTOR for a selector and WZ_DISSECT_ERR_DECLARATION for a
 * declaration text that is refused (wz_dissect_selector_diagnose and
 * wz_dissect_declarations_diagnose say why), each with no string. */
int wz_dissect_live_selection_declaring(wz_dissect_live *h,
                                        const char *declarations,
                                        const char *selector, char **out);

/* (ABI 58) -- wz_dissect_live_selection_since WITH THE SAMPLES READ BY
 * DECLARATIONS, as wz_dissect_live_selection_declaring reads them. The same
 * `selection_since` document, cursor and `revised`.
 *
 * THE MEMORY IS FOR A SELECTOR UNDER A DECLARATION TEXT. The words the handle
 * remembers are for ONE selector judged under ONE declaration text, both compared
 * as given: the same selector asked under another text, or through
 * wz_dissect_live_selection_since (no text), is another memory, so a judge under
 * one profile never revises a word another profile gave. The memories are the
 * set wz_dissect_live_set_selector_memories sizes, and `window.continued` says
 * whether this call found the memory of this selector and this text; with one
 * memory, a change of text empties it as a change of selector does, so ask from
 * 0 after changing either.
 *
 * Refused as wz_dissect_live_selection_declaring is. */
int wz_dissect_live_selection_since_declaring(wz_dissect_live *h,
                                              const char *declarations,
                                              const char *selector,
                                              uint64_t after_seq, char **out);

/* (ABI 45) -- the flags of wz_dissect_live_selected_packets, below: the picked
 * rows' packets alone, or with the context a reader needs to read them again.
 * Any other value is WZ_DISSECT_ERR_INVALID_ARG, never a quiet fall back to
 * either.
 *
 * @unknown SELECTED caller-supplied */
#define WZ_DISSECT_SELECTED_ROWS_ONLY 0
#define WZ_DISSECT_SELECTED_WITH_CONTEXT 1

/* (ABI 45) -- the summary beside the packet numbers: ten counts, 80 bytes,
 * 8-aligned, each at eight times its place. wz_dissect_live_selected_packets
 * says what each one counts. */
typedef struct wz_dissect_selected_packets {
    uint64_t rows_yes;         /* the picked rows */
    uint64_t rows_no;          /* rows the selector refused */
    uint64_t rows_undecided;   /* judged, and the capture could not decide */
    uint64_t rows_unjudged;    /* no record a selector speaks of */
    uint64_t rows_trimmed;     /* messages the ceilings took before the walk */
    uint64_t flows_evicted;    /* flows the flow ceiling evicted before it */
    uint64_t rows_unplaced;    /* picked rows whose packets are gone */
    uint64_t packets;          /* numbers in the list, context included */
    uint64_t context_packets;  /* of those, the ones only context named */
    uint64_t context_unplaced; /* context rows or ranges not placed */
} wz_dissect_selected_packets;

/* (ABI 45) -- THE CAPTURE PACKETS THAT CARRIED THE ROWS A SELECTOR PICKS, as
 * numbers into a buffer you sized, with a summary of what the list covers.
 *
 * WHAT IT IS FOR. wz_dissect_live_selection says which rows a selector picks.
 * A datagram row's anchor is a packet, but a stream row's is a byte offset, and
 * the one packet any document names for it is the packet of its first byte. A
 * message spanning segments, a WebSocket message in several frames and a unit
 * inside TLS records are carried by packets nothing else names. This function
 * writes them: every packet that carried a byte of a picked row's framing unit,
 * ascending, each once. The numbers are the handle's packet coordinates (for
 * wz_dissect_pcap_replay, the file's packet indices), the ones
 * wz_dissect_pcap_frame_bytes takes. The walk is the selection document's over
 * its rows, so its cost follows the rows and the packets named, not the packet
 * numbers.
 *
 * FLAGS. WZ_DISSECT_SELECTED_ROWS_ONLY names the picked rows' packets alone.
 * WZ_DISSECT_SELECTED_WITH_CONTEXT also names what a reader of a file made of
 * the list alone needs to read the picked rows again, for every flow with a
 * picked row: the packets of its Init and Open rows (the compression and
 * low-latency agreement and the sequence ring come from them), of every row
 * carrying a Declare (a numeric key expression resolves through one), of every
 * row of a fragment chain a picked row belongs to, and of the stream ahead of
 * each direction's first message (a WebSocket opening, a TLS handshake); on a
 * TLS flow, every packet of a direction up to the end of its last picked unit,
 * because a record is opened at a sequence number counted from the first. A
 * picked ResponseFinal's Request is picked with it, being one exchange. Any
 * other flags value is WZ_DISSECT_ERR_INVALID_ARG.
 *
 *     wz_dissect_selected_packets s;
 *     size_t n = 0;
 *     wz_dissect_live_selected_packets(h, "key == demo/a",
 *                                      WZ_DISSECT_SELECTED_WITH_CONTEXT,
 *                                      NULL, 0, &n, &s);       // size
 *     uint64_t *packets = malloc(n * sizeof *packets);
 *     wz_dissect_live_selected_packets(h, "key == demo/a",
 *                                      WZ_DISSECT_SELECTED_WITH_CONTEXT,
 *                                      packets, n, &n, &s);    // read
 *
 * THE BUFFER. *needed always receives the number of packets; when cap is at
 * least that, out holds them, and when it is less NOTHING is written to out.
 * out may be NULL with cap 0, to ask for the count alone. *summary is written
 * on every WZ_DISSECT_OK. Between two calls the handle may have read more, so
 * a second call can need more than the first said: compare *needed with cap.
 *
 * NOTHING LEAVES THE LIST QUIETLY. The summary's four row counts partition the
 * rows of the selection document by the word they got. rows_trimmed counts the
 * messages the handle's ceilings discarded before the walk and flows_evicted
 * the flows it evicted: rows this walk never saw. rows_unplaced counts picked
 * rows whose stream bytes were given back to a retention ceiling, whose packets
 * cannot be named. context_packets is how many packets context added, and
 * context_unplaced how many context rows or stream ranges it could not place.
 * A caller that judges new rows before its ceilings take any reads zero in
 * rows_trimmed, rows_unplaced and context_unplaced.
 *
 * An empty selector asks nothing: every row is unjudged and no packet is named.
 * A selector that does not parse is WZ_DISSECT_ERR_SELECTOR, and
 * wz_dissect_selector_diagnose says where. WZ_DISSECT_ERR_INVALID_ARG for a null
 * handle, selector, needed or summary, for out NULL with cap non-zero, and for
 * an unknown flags value. On every failure *needed is 0 and *summary is all
 * zeros (when they are not NULL).
 *
 * @bound cap buffer-capacity -- the size of YOUR array. This library imposes
 * no ceiling of its own on the list: a short `cap` writes nothing and *needed
 * says how many to make room for. */
int wz_dissect_live_selected_packets(wz_dissect_live *h, const char *selector,
                                     int flags, uint64_t *out, size_t cap,
                                     size_t *needed,
                                     wz_dissect_selected_packets *summary);

/* (ABI 40) -- HOW MANY SELECTORS THE HANDLE KEEPS A MEMORY FOR AT ONCE, for
 * wz_dissect_live_census and wz_dissect_live_selection_since, and how many
 * callers' walks for wz_dissect_live_field_values_since and its two siblings
 * (from values-document revision 10 on), which keep one by the declarations, the
 * selector and the paths together. The three sets are apart and each holds `n`.
 *
 * WHAT IT IS FOR. These functions continue where their last call stopped, and that
 * memory is for ONE selector, because a fold is a fact about the selector it
 * judged under. A caller that alternates between two selectors found the memory
 * empty on every call and paid for the whole walk each time. With `n` memories
 * each selector continues its own, and the selector asked least recently gives
 * its place up when more than `n` are in use.
 *
 *     size_t in_effect;
 *     wz_dissect_live_set_selector_memories(h, 3, &in_effect);
 *     wz_dissect_live_census(h, "key == demo/a", &a);   // begins a
 *     wz_dissect_live_census(h, "kind == query", &b);   // begins b, keeps a
 *     wz_dissect_live_census(h, "key == demo/a", &a);   // continues a
 *
 * THE DEFAULT IS ONE, which is what a handle did before this function existed. The
 * documents are the same at any `n` but for the `window.continued` of the two that
 * write it: a memory decides how much of the walk is done again, not what it says.
 *
 * WHAT `n` COSTS. A memory is the folded tables of one selector, not a copy of
 * the capture: tables that grow with the distinct key expressions,
 * declarations and exchanges still open that the capture holds under that
 * selector, and a verdict per row the payload and exchange planes judged,
 * which is given up for the rows no list holds as it doubles, so it stays near
 * what the lists hold. Memory therefore grows with `n` times one selector's
 * tables, and the per-row part is reported, summed over every selector, as the
 * memory document's `census` group (wz_dissect_live_memory). The node census
 * is one for every selector, since no selector narrows it. A walk of the values
 * functions holds the payloads its caller has not passed, up to the limit it asked
 * them under, and nothing for a message it has: the `values` of the memory
 * document is their sum. One that is no longer asked grows no more, and holds what
 * it held until `n` others were asked after it.
 *
 * `n` is held to 1..=64 and the number in effect is written to `*out`, so a
 * caller that asked for 0 or 1000 reads what it got. Lowering it gives up the
 * least recently used memories at once. It changes no document and no record.
 *
 * WZ_DISSECT_ERR_INVALID_ARG for a null handle or a null `out`. */
int wz_dissect_live_set_selector_memories(wz_dissect_live *h, size_t n,
                                          size_t *out);

/* -- (ABI 23) -- WHAT AN OPEN HANDLE STILL HOLDS --------------------------
 *
 * Every ceiling a consumer could read (dropped_by_limits.caps) says how much
 * this reader MAY keep, and every counter beside it says how much it has
 * already discarded. Nothing said what it holds NOW, so a viewer captioning
 * "the last N messages; older ones are gone" had to count the rows of a
 * document it had rendered for another purpose. This function writes that:
 *
 *     {"document":{"name":"retention","revision":R},
 *      "held":{"frames":F,"scouting":S,"serial_frames":L,"skipped":K,
 *              "stream_bytes":B,"body_bytes":A,"stream_flows":N,"datagram_flows":M,
 *              "fullest_window":{"messages":W,"stream_bytes":X},
 *              "oldest_ts_ns":T},
 *      "released_with_containers":{"containers":C,"messages":G,"scouting":H,
 *              "segments":Q,"segment_bytes":U,"records":V,"stream_bytes":Y,
 *              "plaintext_bytes":Z},
 *      "dropped_by_limits":{...}}
 *
 * T is nanoseconds since 1970, about 1.7e18 on a real clock: past 2^53, so from
 * revision 2 it is a STRING of digits there and a bare number only while it is
 * at most 9007199254740991; `null` still means no clock. See the integer rule
 * under the field document.
 *
 * THERE IS NO SINGLE WINDOW, and the document says so rather than summing
 * scopes that share no ceiling. frames_per_flow bounds each flow's decoded
 * messages; on a DATAGRAM flow one budget is shared by its cleartext list, its
 * scouting list and its recovered QUIC datagram list, and each QUIC stream is
 * bounded apart. stream_bytes_per_direction bounds each direction of each TCP
 * flow. max_flows_per_table bounds each of the two flow tables. So for the
 * axes where the scope matters the document gives the TOTAL a caption wants
 * and the FULLEST scope, which is the only figure comparable to a ceiling:
 * held.fullest_window.messages against dropped_by_limits.caps.frames_per_flow,
 * held.fullest_window.stream_bytes against caps.stream_bytes_per_direction,
 * held.stream_flows and held.datagram_flows against caps.max_flows_per_table.
 * Forty thousand messages under a per-flow cap of ten thousand is four busy
 * flows and healthy; the same forty thousand in one flow is a bug, and only the
 * fullest scope tells them apart. A null cap means no ceiling exists.
 *
 * WHAT THE COUNTS ARE.
 *   - held.frames is decoded transport messages RETAINED, whether or not a
 *     wz_dissect_live_drain has handed their records out: a drain reads the
 *     lists and removes nothing. It is not the number of records still to
 *     drain, and it is not a byte count. held.scouting is the same for
 *     scouting datagrams, which a drain also hands out one record each.
 *   - held.stream_bytes is the reassembled bytes RETAINED, over both directions
 *     of every TCP flow. It is not the count of bytes ever reassembled, which a
 *     trim does not lower. Under a message ceiling (frames_per_flow,
 *     frames_total) the stream is released behind the oldest held message, so it
 *     follows held.frames and reaches caps.stream_bytes_per_direction only in a
 *     flow whose held messages span that much; those releases are not counted in
 *     dropped_by_limits.stream_bytes.
 *   - held.body_bytes (retention revision 9) is every byte held that a message is
 *     read from, held.stream_bytes among them: the streams, the plaintext of what
 *     this handle opened, the datagrams it was pushed and what it keeps of the
 *     messages a stream has let go of; from revision 10 also what a message leaves
 *     when its body goes, and from revision 11 the keys that messages no longer
 *     held declared. The figure to read against
 *     caps.stream_bytes_total, and one that ceiling never lets past itself, but
 *     for the bytes a held TLS record still covers.
 *   - held.serial_frames is the part of held.frames that is a serial line. No
 *     ceiling bounds it, so it is left out of fullest_window: a caption that
 *     sees frames far above fullest_window.messages has a serial line to thank.
 *   - held.skipped is the skipped-packet list, against caps.skipped_packets.
 *   - released_with_containers (retention revision 7) is what the handle let
 *     go of when wz_dissect_live_release_containers told it the oldest
 *     containers of its capture are gone: `containers` is how many were
 *     released so far, `messages` and `scouting` the transport messages and
 *     scouting datagrams that went with them, cumulative. Not held, and not a
 *     loss by this reader, so in neither held nor dropped_by_limits. All zero
 *     on a handle never told so.
 *     From retention revision 8 the group also counts what went that is not a
 *     message, cumulative and zero on a handle never told so: `segments` and
 *     `segment_bytes`, the segments a TCP stream held behind a gap and the
 *     bytes they carried; `records`, the encrypted records a TCP flow kept
 *     for a decryptor; `stream_bytes`, the reassembled bytes the TCP
 *     streams let go of, those records' bytes among them; and
 *     `plaintext_bytes`, what a decrypted TLS flow or a recovered QUIC
 *     stream kept to read its messages from. Each is counted by the list that
 *     let it go, so the group is the whole of what the release took.
 *
 * oldest_ts_ns is the capture instant of the oldest retained message or
 * scouting datagram, in the unit and on the clock a drained record's ts_ns
 * uses, so the two compare directly: the same figure, with every nanosecond
 * the capture recorded (retention revision 3; it was a whole number of
 * milliseconds, widened, before), for the reason wz_dissect_record.ts_ns gives.
 * It is the MINIMUM
 * over everything held and not the head of each list, because a capture merged
 * from two taps can put a later message ahead of an earlier one and "how far
 * back can I read" asks for the earliest instant. It is null when nothing held
 * carries a clock -- a source with no clock, or nothing held yet -- which is a
 * different fact from 0.
 *
 * NOT IN IT: scout_askers. The set that ceiling bounds is private to the
 * scouting observer, so dropped_by_limits carries the askers dropped so far and
 * no figure for the askers held. No coordinates of the oldest record either:
 * the oldest instant can belong to a scouting datagram, which has no row to
 * name, and a coordinate that sometimes exists would be a second shape.
 *
 * WHAT A CALL COSTS. No message is read. Each list keeps its count and the
 * earliest instant it holds as messages enter it and a ceiling or an eviction
 * takes them out, and each TCP direction keeps the bytes it retains, so a call
 * reads one figure per list and per flow: its cost follows the number of flows
 * the handle holds and not the messages they hold. The figures are the ones a
 * walk of every message held would find, to the message and the nanosecond.
 *
 * A READ, and `h` is const to say so: no record is handed out and no id is
 * settled, so the next wz_dissect_live_drain returns exactly what it would
 * have. The limit preset is the handle's, chosen at open.
 * Null `h` or `out` is WZ_DISSECT_ERR_INVALID_ARG and no string. The string is
 * released by wz_dissect_string_free. */
int wz_dissect_live_retention(const wz_dissect_live *h, char **out);

/* WHAT A LIVE HANDLE HOLDS IN MEMORY, by structure (ABI 51).
 *
 * A program that opens captures budgets by this, and the library's own memory
 * gate compares it with what the allocator counted. wz_dissect_live_retention
 * says which messages a handle still holds; this says what holding them costs.
 *
 * Writes {"document":{"name":"memory","revision":R},"unit":"bytes",
 * "scope":"rows","total":T,"lists":{"rows":..,"unit_log":..,"whole_rows":..,
 * "sparse":..,"wire_ends":..,"joined":..,"chains":..,"small":..},"streams":{"kept":..,"runs":..,
 * "pending":..},"plaintext":P,"tls_records":R,"quic_packets":Q,"scouting":S,"packets":K,"selection":W,"census":{"payload_rows":
 * ..,"exchange_rows":..,"row_digests":..},"fields":{"payload_rows":..,
 * "exchange_rows":..,"row_digests":..},"values":V,"e2e":E,"payload_room":M,"drain":D} to
 * *out.
 *
 *   - Every value is a number of bytes ALLOCATED, which is what the process
 *     holds and not what is in use.
 *   - "scope":"rows": only the structures whose size follows the row count are
 *     counted (a list's entries and the bytes it keeps, the TCP run maps, what
 *     the census and the field walk keep for the next call). What is fixed, or
 *     follows the count of distinct things, is not, so the figure is the
 *     row-following part of the heap and not all of it. A buffer is counted
 *     exactly and a B-tree map by a model within 3% of the allocator. "total" is
 *     the sum of the rest.
 *   - lists.rows is 48 bytes per message when a list is kept as index entries,
 *     which every list the library reads again from its bytes is; a list that
 *     keeps its messages whole is counted by the slot each sits in.
 *   - fields.row_digests is the field walk's memory of the rows it has written,
 *     by which a later call tells a row it must write again from one that has
 *     not changed. It grows with the rows a consumer has paged through, which is
 *     why a consumer that pages a whole capture holds more than one that read the
 *     first window.
 *   - lists.unit_log is the bytes of the messages themselves, where a list and
 *     not a stream holds them, and lists.joined how a message that completed a
 *     fragment chain is read back: the places of its fragments while their rows
 *     are held, and a joined copy where one of those rows is gone. With
 *     streams.kept and plaintext they are every body the handle holds, each
 *     once, so "total" has them all; wz_dissect_live_options.stream_bytes_total
 *     bounds them together. What "total" has over that ceiling is the rows, what
 *     was said of them, and room the buffers hold ready.
 *   - lists.chains is the chain each fragment row belongs to and what became of
 *     it, which every list that has seen a fragment keeps, whether it holds its
 *     rows as entries or whole.
 *   - tls_records is the encrypted records an encrypted flow keeps for a
 *     decryptor. Those are bounded per flow, not per row: at most 4096 a
 *     direction. (ABI 57) A flow the decryption pass opened adds about 40
 *     bytes for each record holding plaintext its session has not framed yet,
 *     a message's worth, so this still stops growing with the capture. The
 *     keys a handle holds are outside the scope: a key log grows with the
 *     connections it names and a flow's opener with the flows, not with the
 *     rows.
 *   - (revision 2) quic_packets is the QUIC packets a handle keeps for a key
 *     that has not arrived (see wz_dissect_live_add_keylog): at most 4096 a
 *     direction of a flow, and none for a flow whose application data opened.
 *   - (revision 3) values is what wz_dissect_live_field_values_since and
 *     wz_dissect_live_field_values_since_window keep between calls, over every
 *     walk kept (wz_dissect_live_set_selector_memories): the payloads the selector picked past the cursor (their bytes, key and
 *     declared schema, and for a piece of a split message its verdict and the
 *     message it completed), kept until a cursor passes them. A consumer that keeps its cursor behind
 *     on a busy capture sees it grow, and a cursor moved past the payloads
 *     lets their bytes go. The joining state of split messages is not counted
 *     (a B-tree), so with pieces the figure is a lower bound.
 *   - (revision 3) e2e is what the handle's one judge of the end-to-end frames
 *     keeps for the declaration text it was last asked under: what it made of
 *     every frame a profile rule covers, by the record that carried it, which
 *     the field documents' `e2e` blocks and the selection documents' `e2e`
 *     terms read. It follows the covered frames of the rows the lists hold,
 *     and is zero under a text with no profile rule.
 *   - (revision 4) payload_room is the one buffer in which the handle puts a
 *     payload that came in pieces together for a format that has to go over every
 *     byte of it: JSON, protobuf with no schema declared, and the check of a
 *     payload whose declared encoding contradicts its rule. It is 0 until a call
 *     reads one so, then as long as the longest one read, and the calls after it
 *     use it again. wz_dissect_live_release_containers lets it go, and closing
 *     the handle does.
 *   - selection is what wz_dissect_live_selection_since keeps between calls: the
 *     word each selector said of each row, which is how a later call says which
 *     moved, a nibble a row, and the folds that decide the words (the verdict of
 *     each row they judged, in the census's column), for every selector the
 *     handle keeps one for.
 *   - A new structure is a new key and not a new symbol: read it by name and
 *     tolerate keys you do not know, as every document here asks.
 *
 * A READ, and `h` is const to say so: no record is handed out, no id is settled
 * and the census's and the field walk's memories are left as they were. Null `h`
 * or `out` is WZ_DISSECT_ERR_INVALID_ARG and no string. The string is released
 * by wz_dissect_string_free. */
int wz_dissect_live_memory(const wz_dissect_live *h, char **out);

/* -- (ABI 24) -- WHAT AN OPEN HANDLE HAS LOST OR DOUBTED ------------------
 *
 * The summary's `health` object (wz_dissect_pcap_summary) counts what the wire
 * did to the capture -- retransmissions, reordering, checksums that did not
 * verify, fragment chains that never finished -- and what this reader's own
 * ceilings and reach cost it. A summary needs the whole capture in one buffer,
 * which a running tap never has, so a consumer watching a link had every one of
 * those counters inside the handle and no function to read them. This function writes:
 *
 *     {"document":{"name":"health","revision":R},
 *      "health":{...},
 *      "flows_seen":{"stream":S,"datagram":D},
 *      "datagram_sequence":{"frames":F,"missing":M,"gaps":G,"duplicates":U,
 *                           "out_of_window":W,"without_resolution":N,
 *                           "reordered":O,"unfilled":L,"pending":P,
 *                           "untracked":T}}
 *
 * `health` is the summary's `health` object byte for byte, from the same
 * emitter, so the code that reads one reads the other and neither can report a
 * figure the other omits. Read the summary's description of it for the groups
 * and what each counter counts; nothing about them is restated here.
 *
 * `flows_seen` is how many flows each of the two flow tables has held, evicted
 * ones included. It is the denominator of the stream counters inside `health`:
 * streams.retransmits of 0 is a measurement when S is above 0, and when S is 0
 * there was no TCP flow to retransmit on, which nothing else in `health` says.
 * It counts TABLE ENTRIES, not distinct 5-tuples, so a flow that was evicted
 * and then seen again is counted again.
 *
 * IT IS NOT `held.stream_flows + dropped_by_limits.flows`. The retention
 * document's `held.stream_flows` is the flows in the stream table now, and
 * `dropped_by_limits.flows` counts evictions from BOTH tables as one number, so
 * the sum over-reads the stream table on any capture that evicted a datagram
 * flow -- on a capture with no TCP packet at all it is not zero.
 *
 * (health revision 2) `datagram_sequence` is the `sequence` group of `health`
 * over the datagram links alone: the same counters with the same meaning,
 * so one reader reads both. `health.sequence` is the sum over every link, which
 * puts TCP frames in the denominator of any loss rate taken from it, and the
 * sum cannot be split afterwards. This is the datagram share. It is
 * CUMULATIVE and never decreases: it counts the datagram flows the handle holds
 * and every datagram flow its flow cap has already retired, so a consumer that
 * wants the trailing window reads it twice and subtracts. The stream share is
 * `health.sequence` minus it. `missing` follows the integer rule (a bare number
 * up to 2^53 - 1, the same digits in a string above it). A READ of counters: the
 * cost follows the number of live datagram flows, not the number of rows they
 * hold.
 *
 * (health revision 3) `health.streams` carries `transport_checksum_partial`, and
 * `transport_checksum_invalid` no longer counts a segment whose checksum field
 * is exactly its own folded pseudo-header sum -- what a host's own transmit path
 * shows before its network card finishes the checksum. A live tap on the host's
 * own interface sees those in nearly every segment it sends, which is why this
 * function moved with the summary. The rule, what `partial` does and does not
 * claim, and the rule for `uncorroborated_layers` are the summary's (see
 * wz_dissect_pcap_summary, revision 6) and are the same here: one emitter
 * writes both.
 *
 * (health revision 5) `skips.link_type_interfaces` names each interface whose
 * link type is not read, with that link type and how many of its packets were
 * skipped; see wz_dissect_pcap_summary, revision 8, which writes it from the
 * same emitter.
 *
 * (health revision 8) both sequence groups carry `reordered`, `unfilled`,
 * `pending` and `untracked` after `without_resolution`: what became of the SNs
 * the gaps skipped, which sum to `missing` (see the `sn` paragraph of the field
 * document, revision 90). On a live handle `pending` is what a later frame may
 * still fill; a flow the flow cap retires moves its `pending` into `unfilled`,
 * so once the capture is over `unfilled + pending` is what no frame filled.
 * `unfilled`, `pending` and `untracked` follow the integer rule, as
 * `missing` does.
 *
 * A READ, and `h` is const to say so: the counters are read where they sit, no
 * record is handed out and no id is settled, so the next
 * wz_dissect_live_drain returns exactly what it would have. The limit preset is
 * the handle's, chosen at open. Null `h` or `out` is WZ_DISSECT_ERR_INVALID_ARG
 * and no string. The string is released by wz_dissect_string_free. */
int wz_dissect_live_health(const wz_dissect_live *h, char **out);

/* Release a live handle. Null is a no-op, so your cleanup path needs no
 * guard of its own -- the same rule wz_dissect_string_free follows, and the
 * commonest source of a double free at an FFI seam. */
void wz_dissect_live_close(wz_dissect_live *h);

/* -- ABI revision 13 -- THE FUNCTION BETWEEN THE TWO HALVES -------------------
 *
 * Read a whole capture FILE and hand back a LIVE HANDLE, so the records above
 * can be taken from a capture that has already been written down.
 *
 * Until this existed the header had two halves and nothing joining them. The
 * pcap functions take a whole file and return a JSON document; the live family
 * takes packets one at a time and fills wz_dissect_record. A FROZEN capture --
 * the one input a regression test can hold still, and what an operator hands
 * over when something went wrong -- could reach the document functions and could
 * not reach the record function at all. A consumer wanting both had to open the
 * container itself and drive wz_dissect_live_push per packet, which puts a
 * SECOND reader of the pcap format in the system; the two then disagree, and
 * the one that disagrees silently is the one outside this library.
 *
 * The paragraph on WZ_DISSECT_LIMITS_NONE at wz_dissect_live_open already
 * described the caller this is for -- "a bounded replay you want nothing
 * discarded from". That sentence had no function to name. This is it.
 *
 *     wz_dissect_live *h;
 *     if (wz_dissect_pcap_replay(bytes, len, WZ_DISSECT_LIMITS_NONE, &h)) {...}
 *     wz_dissect_record buf[256];
 *     size_t n;
 *     while (!wz_dissect_live_drain(h, buf, 256, &n) && n) { ... }
 *     wz_dissect_live_close(h);
 *
 * EITHER FORMAT, chosen by the file's magic, through the same reader every
 * document function here uses -- so a pcapng's per-interface link types, its
 * Decryption Secrets Blocks and its Interface Statistics all reach the
 * dissection exactly as they do for wz_dissect_pcap_summary. That is the whole
 * reason this is a function rather than advice to loop over the packets yourself.
 * Classic pcap files joined end to end are one capture, each file's packets
 * read under its own header (see "CLASSIC PCAP FILES JOINED END TO END" at
 * wz_dissect_live_follow).
 *
 * The handle is an ORDINARY live handle: release it with
 * wz_dissect_live_close, read what a ceiling took with wz_dissect_live_lost,
 * and keep pushing with wz_dissect_live_push if a live source continues where
 * the file stopped. The packet coordinates CONTINUE across that seam -- a push
 * after an N-packet replay anchors at N -- because a counter that restarted
 * would put a live packet at a file packet's index and a consumer would read
 * two distinct messages as one.
 *
 * On WZ_DISSECT_OK, `*out` is a handle to be released exactly once. A capture
 * that does not parse is WZ_DISSECT_ERR_BAD_CAPTURE and hands back no handle.
 *
 * @bound limits work-ceiling -- it bounds what the dissection RETAINS while
 * the file is read, and wz_dissect_live_lost is what it discarded. */
int wz_dissect_pcap_replay(const unsigned char *bytes, size_t len, int limits,
                           wz_dissect_live **out);

/* -- (ABI 50) -- A CAPTURE THE CALLER LENDS THE HANDLE --------------------
 *
 * wz_dissect_pcap_replay and wz_dissect_live_follow over a container the
 * caller LENDS the handle rather than hands it.
 *
 * A handle opened by wz_dissect_pcap_replay copies every TCP payload it
 * reassembles, because it cannot know the caller keeps the file: the bytes
 * then sit in the process twice, once in your buffer and once in the handle.
 * If you keep the container anyway -- to read a packet's bytes out of it, which
 * the field documents point you at -- say so through these functions, and the
 * handle remembers where each payload is in your container instead of copying
 * it. Every answer is the one the copying functions give over the same bytes; what
 * differs is what the handle holds.
 *
 *     wz_dissect_live *h;
 *     if (wz_dissect_pcap_replay_lent(file, len, WZ_DISSECT_LIMITS_NONE, &h))
 *         { ... }
 *     ...                     // `file` stays mapped and unchanged
 *     wz_dissect_live_close(h);
 *     munmap(file, len);      // only now
 *
 * WHAT YOU PROMISE. The `len` bytes at `bytes` stay readable and unchanged
 * until the handle is closed, until a later wz_dissect_live_follow_lent names
 * the container where it then is, until wz_dissect_live_oldest_container
 * answers an `oldest` above this container's number, or until
 * wz_dissect_live_release_containers was handed a number above it. The handle keeps the pointer and reads
 * through it during ANY later call on it, so it is a promise about the life of
 * the handle, not of this call -- which is why these are functions of their own and
 * not a flag on the copying ones.
 *
 * A GROWING CONTAINER. wz_dissect_live_follow_lent continues a handle as
 * wz_dissect_live_follow does. The container may have MOVED since the last call
 * (a buffer you grew by reallocating): every flow reads from the container the
 * latest call names, which must hold every byte an earlier one did at the
 * same offset. Make no call on the handle while the container is moving. A
 * handle may be lent a container after reading ones it was handed; what it
 * copied then, it keeps.
 *
 * Return codes as for wz_dissect_pcap_replay and wz_dissect_live_follow.
 *
 * @bound limits work-ceiling -- as for wz_dissect_pcap_replay. */
int wz_dissect_pcap_replay_lent(const unsigned char *bytes, size_t len,
                                int limits, wz_dissect_live **out);

/* `len` is how much of the lent container is readable and committed now, as
 * for wz_dissect_live_follow; see the paragraph above for what is promised. On
 * a handle wz_dissect_live_follow_next moved on to a later container, the
 * container lent is the one followed now, and the ones lent before stay lent
 * (see "LENDING EVERY CONTAINER OF THE CAPTURE" at that function). */
int wz_dissect_live_follow_lent(wz_dissect_live *h, const unsigned char *bytes,
                                size_t len);

/* The record's layout, AS THE BUILT LIBRARY SEES IT.
 *
 * Fills `out` with, in order: size, align, then the offset of every field of
 * wz_dissect_record in declaration order. Returns how many values that is. A
 * null `out`, or a `cap` below the count, writes nothing and returns the
 * count, so a caller sizes first and reads second.
 *
 * THIS IS NOT A FUNCTION FOR CONSUMERS. A program that includes this header
 * already has the layout from the compiler; asking the library for it would be
 * asking the same question twice and believing the second answer. It exists so
 * a GATE outside both languages can read the layout out of the artifact and
 * hold it against a pin that sits beside the ABI revision -- because the two
 * pins that used to hold it, a Rust test and a C block, are edited by the same
 * commit that changes the layout, and two pins that move together are one.
 *
 * @bound cap buffer-capacity -- the size of YOUR array. Below the count it
 * writes nothing and still RETURNS the count, so it never truncates. */
size_t wz_dissect_record_layout(size_t *out, size_t cap);

#ifdef __cplusplus
}
#endif

#endif /* WZ_DISSECT_H */
