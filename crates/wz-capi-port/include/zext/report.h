/*
 * SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
 * SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
 *
 * zext/report.h -- what became of a write or of a get, as the library tells
 * its caller: of the whole, and of each send of it link by link.
 *
 * Part of zext.h, whose opening comment states the rules every declaration
 * here follows; a program includes zext.h after zenoh-pico.h.
 */

#ifndef INCLUDE_ZEXT_REPORT_H
#define INCLUDE_ZEXT_REPORT_H

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

/* What became of a write. */
typedef uint8_t zext_send_outcome_t;
/* Handed to the links it may reach (and the session's own subscribers). */
#define ZEXT_SEND_SENT ((zext_send_outcome_t)0)
/* Its publisher's write filter held it back, nothing matching it; Z_OK. */
#define ZEXT_SEND_HELD_BACK ((zext_send_outcome_t)1)
/* Addressed to a node, or to a set of nodes one of which, no established link
 * reached when the write was made, which the library's log is told too
 * (zext/node.h); or a write made with no link up and no subscriber of the
 * session's own to take it, in a build with publication-fallback (before
 * revision @abi-revision(report-tells-no-route), only where it hands a
 * link_report too); nothing sent, Z_OK. A session that holds no transport
 * refuses such a write instead (send-without-link = refuse; zext/session.h,
 * "before the transport"). */
#define ZEXT_SEND_NO_ROUTE ((zext_send_outcome_t)2)
/* Dropped for congestion: no link that was there had room for it, nor any
 * group. The code is ZEXT_ERR_TRANSPORT_TX_FAILED in a client, in a session the
 * program drives (zext_session_step), and in a peer whose peer-drop-told policy
 * is on. In any other peer it is that code too where no link was there for the
 * write and a group had no room for it, as zenoh-pico's peer in a group answers.
 * Where a link was there for it, it is Z_OK, whether a group had no room beside
 * that link or none was joined, and the session's own subscribers are
 * handed the write: this report, in a build with publication-fallback, and
 * messages_lost_this_life (zext/links.h) on each link tell of the drop there.
 * A write that may not be dropped
 * (Z_CONGESTION_CONTROL_BLOCK) and whose wait for room is spent in a session
 * whose tx-expiry-keeps-session policy is off answers Z_OK in every mode, as
 * its link is closed for it: the code tells no drop, and this report does.
 * Since revision @abi-revision(report-of-a-put-that-comes-again) a put answered
 * ZEXT_ERR_BUSY behind an answer, which is to be made again
 * (zext_interface_after_answer), reads so too where a link had no room for it,
 * whatever others took it, and ZEXT_SEND_REFUSED where no link was asked. */
#define ZEXT_SEND_DROPPED ((zext_send_outcome_t)3)
/* Refused, as the code says; nothing sent. Where the code says the links took
 * none, link_report tells a lack of room (an entry reads ZEXT_SEND_DROPPED)
 * from a link lost, or a session closed, as the write waited (an entry reads
 * ZEXT_SEND_NO_ROUTE) and from no link (no entry). */
#define ZEXT_SEND_REFUSED ((zext_send_outcome_t)4)
/* Some of the links the write was made for took it, and some link did not. Of a
 * write that may not be dropped (Z_CONGESTION_CONTROL_BLOCK), where a link that
 * stands had not taken it as its wait ended, which that link counts in
 * messages_lost_this_life; and of any write that waited for a link, one that
 * may be dropped among them, where that link was lost, or the session closed,
 * before it took the write. The code is then ZEXT_ERR_TRANSPORT_TX_FAILED, from
 * the upstream twin and with no report given too. A session whose
 * send-without-link accepts answers a write that a link lost as sent
 * (ZEXT_SEND_SENT and Z_OK), whether another link took it or none did, and
 * link_report alone names that link; a link with no room is told of under
 * either value. The peers that took the write have it: one who sends the same write again to all sends it to them twice.
 * link_report names the node at the end of each link that did not take it (an
 * entry that reads ZEXT_SEND_DROPPED where the link had no room for it to the
 * end, and ZEXT_SEND_NO_ROUTE where the link was lost, or the session closed,
 * first); a put or delete with those nodes as
 * targets goes to them alone (the session's targeted-publication policy on; it
 * is off by default). Of a write to the nodes of a list that are reached
 * (ZEXT_TARGETS_REACHED), also where it may be dropped or where the session's
 * own subscribers alone took it: the code is the first failure's, or Z_OK where
 * links only had no room for one that may be dropped. link_report names each
 * link's. Since revision @abi-revision(publication-reached-targets). */
#define ZEXT_SEND_PARTIAL ((zext_send_outcome_t)5)

/* What became of one write, written before the function returns. A struct the
 * library writes, under the SIZED STRUCTS rule; its base is the whole struct
 * as declared here. reserved is written zero. */
typedef struct zext_send_report_t {
  size_t struct_size;          /* set by the program */
  zext_send_outcome_t outcome;
  uint8_t reserved[sizeof(size_t) - 1]; /* written zero */
} zext_send_report_t;

/* The slot of a report's entry for a link no slot names (a port past the
 * slots zext_link_set_t numbers, zext/links.h). */
#define ZEXT_LINK_SLOT_NONE ((uint8_t)0xFF)

/* Why a send came to its outcome: the reason member of zext_link_outcome_t,
 * below. */
typedef uint8_t zext_send_reason_t;
#define ZEXT_SEND_REASON_NONE ((zext_send_reason_t)0)
#define ZEXT_SEND_REASON_ABORTED ((zext_send_reason_t)1)
#define ZEXT_SEND_REASON_NO_PEER ((zext_send_reason_t)2)

/* What became of one send of a get on one link or group, an entry of a
 * zext_link_report_t. slot: the link's slot, as zext_link_set_t numbers it,
 * or ZEXT_LINK_SLOT_NONE. outcome: _SENT, the link took it; _NO_ROUTE, the
 * link was gone; _DROPPED, the link had no room; _REFUSED, the link or its
 * egress gate refused it. node: the zenoh id of the node at the link's far
 * end, all zero for a group or a peer that named none. reserved is written
 * zero. Since revision @abi-revision(get-link-report).
 *
 * result: the code of a send that came to outcome, as its function answers it
 * for an operation refused for it: Z_OK for _SENT;
 * ZEXT_ERR_TRANSPORT_TX_FAILED for a send no link took, _NO_ROUTE and
 * _DROPPED, though a peer's write whose every link had no room may answer Z_OK
 * (ZEXT_SEND_DROPPED, above); for _REFUSED, ZEXT_ERR_UNSUPPORTED where the link cannot carry
 * the send out as stated and ZEXT_ERR_GENERIC otherwise (a message too large,
 * the egress gate's, a cause not kept). A peer's get is taken though its link
 * ended under it, _NO_ROUTE: it answers Z_OK, and its closure is told by one
 * error reply, "Link lost" (zext/routing.h, A CUT ANSWER). A client's
 * answers its entry's result. A session with no link up asks none and reports
 * no entry, and its get answers Z_OK. Its write answers Z_OK where the session
 * holds its transport all the same, as a peer whose last link ended does, and
 * ZEXT_ERR_TRANSPORT_TX_FAILED where it holds none, as a client does then (Z_OK
 * under send-without-link = accept; zext/session.h, "before the transport"). A
 * closed session reports none either and answers ZEXT_ERR_SESSION_CLOSED:
 * upstream's close leaves its transport standing and still sends, while this
 * library's close ends the session's links.
 *
 * reason: why the send came to outcome, where the library judged more than
 * outcome says: ZEXT_SEND_REASON_ABORTED, the link was up when the operation
 * was decided for it and ended within the call that sent it, or before, so
 * whether the send reached the peer is not known (outcome _NO_ROUTE);
 * ZEXT_SEND_REASON_NO_PEER, the group held no member when its
 * send was decided; ZEXT_SEND_REASON_NONE otherwise.
 *
 * 24 bytes, and stays so, as an element of the program's array: a later member
 * takes reserved bytes. */
typedef struct zext_link_outcome_t {
  z_id_t node;
  uint8_t slot;
  zext_send_outcome_t outcome;
  z_result_t result;
  zext_send_reason_t reason;
  uint8_t reserved[4];
} zext_link_outcome_t;

/* How a link report notes the send of a group (the group_entries member of
 * zext_link_report_t): once, by the group's slot and an all-zero node (0);
 * or once for each member the group's table holds as the send is decided,
 * each entry with the group's slot, the member's zenoh id and the group's
 * outcome and result, a group that holds no member noted once as under 0
 * (1). Since revision @abi-revision(link-report-group-members). */
typedef uint8_t zext_group_entries_t;
#define ZEXT_GROUP_ENTRIES_ONCE ((zext_group_entries_t)0)
#define ZEXT_GROUP_ENTRIES_PER_MEMBER ((zext_group_entries_t)1)

/* What became of each send of one get, link by link, in an array the program
 * owns (link-report): one entry for each link or group a send of it was
 * decided for, in the order the session decided them, a group once unless
 * group_entries says otherwise. entries
 * and capacity are the program's, entries NULL only with a capacity of zero.
 * count and past_capacity are written before the function returns, on every
 * path it read the report on: count, the entries written from the first;
 * past_capacity, the sends that found no room left. Nothing is allocated. A
 * struct the library reads and writes, under the SIZED STRUCTS rule. Z_EINVAL
 * for a NULL entries with a capacity, and for a group_entries that is no
 * ZEXT_GROUP_ENTRIES_* value; ZEXT_ERR_UNSUPPORTED for a reserved byte not
 * zero. Since revision @abi-revision(get-link-report). */
typedef struct zext_link_report_t {
  size_t struct_size; /* sizeof this struct, set by the program */
  zext_link_outcome_t *entries;
  size_t capacity;
  size_t count;
  size_t past_capacity;
  zext_group_entries_t group_entries; /* a ZEXT_GROUP_ENTRIES_* value */
  uint8_t reserved[sizeof(size_t) - 1]; /* zero */
} zext_link_report_t;

#ifdef __cplusplus
}
#endif

#endif /* INCLUDE_ZEXT_REPORT_H */
