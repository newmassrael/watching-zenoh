/*
 * SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
 * SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
 *
 * zext/transport.h -- a transport the program supplies in place of the
 * system's sockets.
 *
 * Part of zext.h, whose opening comment states the rules every declaration
 * here follows; a program includes zext.h after zenoh-pico.h.
 */

#ifndef INCLUDE_ZEXT_TRANSPORT_H
#define INCLUDE_ZEXT_TRANSPORT_H

#include "api.h"
#include "errors.h"

#ifdef __cplusplus
extern "C" {
#endif

/* ================================================ constants */

/* The kind of link the session asks the program's open for. A later library may
 * ask for a kind this header does not name: answer it ZEXT_LINK_FAILED. */
typedef uint8_t zext_link_kind_t;
#define ZEXT_LINK_STREAM_DIAL ((zext_link_kind_t)0)
#define ZEXT_LINK_STREAM_LISTEN ((zext_link_kind_t)1)
#define ZEXT_LINK_DATAGRAM ((zext_link_kind_t)2)
#define ZEXT_LINK_GROUP ((zext_link_kind_t)3)
#define ZEXT_LINK_DATAGRAM_LISTEN ((zext_link_kind_t)4)

/* What the program's open and send, and no function of the library, answer
 * (WHAT THE PROGRAM'S ANSWERS DO). A closed link is ZEXT_LINK_CLOSED there;
 * ZEXT_ERR_LINK_CLOSED (errors.h) is what the library's zext_transport_event,
 * zext_transport_failed, zext_transport_received and the other calls that name
 * a link answer, and as an answer of the program's it reads as
 * ZEXT_LINK_FAILED. */
typedef int8_t zext_link_result_t;
#define ZEXT_LINK_OK ((zext_link_result_t)0)
#define ZEXT_LINK_WOULD_BLOCK ((zext_link_result_t)1)
#define ZEXT_LINK_CLOSED ((zext_link_result_t)2)
#define ZEXT_LINK_FAILED ((zext_link_result_t)3)

/* What the program tells of a link (zext_transport_event). */
typedef uint8_t zext_link_event_t;
#define ZEXT_LINK_EVENT_CONNECTED ((zext_link_event_t)0)
#define ZEXT_LINK_EVENT_CLOSED ((zext_link_event_t)1)
#define ZEXT_LINK_EVENT_WRITABLE ((zext_link_event_t)2)

/* Why something failed: one table for a link that ended (zext_link_cause_t),
 * an endpoint that came to no link and a call that failed. 0 to 63 and 255 are
 * told of links and endpoints, 64 to 127 of calls. A later library may tell a
 * kind this header does not name: one below 64 is a cause of a link or an
 * endpoint, one of 64 to 127 a cause of a call, and a program treats either as
 * it treats ZEXT_LINK_CAUSE_OTHER. */
typedef uint8_t zext_cause_kind_t;
/* The name the kind of a link's cause had first. */
typedef zext_cause_kind_t zext_link_cause_kind_t;
#define ZEXT_LINK_CAUSE_UNSTATED ((zext_link_cause_kind_t)0) /* no cause told */
#define ZEXT_LINK_CAUSE_REFUSED ((zext_link_cause_kind_t)1)  /* the far end
                                                                refused it */
#define ZEXT_LINK_CAUSE_RESET ((zext_link_cause_kind_t)2)    /* reset or
                                                                aborted */
#define ZEXT_LINK_CAUSE_TIMEOUT ((zext_link_cause_kind_t)3)  /* timed out */
#define ZEXT_LINK_CAUSE_UNREACHABLE ((zext_link_cause_kind_t)4) /* no route to
                                                          the network or host */
#define ZEXT_LINK_CAUSE_CLOSED_BY_PEER ((zext_link_cause_kind_t)5) /* the peer
                                                          ended it in order */
#define ZEXT_LINK_CAUSE_RESYNC ((zext_link_cause_kind_t)6) /* the session ended
                    it to tell its peer its declarations again over the next
                    link: a change of them found no room it could wait for */
#define ZEXT_LINK_CAUSE_CLOSED_HERE ((zext_link_cause_kind_t)7) /* the session
                    closed it in order, or gave up waiting for that close to
                    end */
/* 8 to 20 and 64 to 74, since revision @abi-revision(call-cause). Told in
 * builds with call-cause: without it a link's end is told as _CLOSED_BY_PEER
 * or _OTHER, as before. */
#define ZEXT_LINK_CAUSE_OVERREAD ((zext_cause_kind_t)8) /* the program's
                    transport said it wrote more bytes than the place it was
                    lent holds, or sent more than it was offered: the session
                    ended the link */
#define ZEXT_LINK_CAUSE_MID_FRAME ((zext_cause_kind_t)9) /* the stream ended
                    inside a frame: some of its bytes were read and not all.
                    A stream that ends between two frames is
                    ZEXT_LINK_CAUSE_CLOSED_BY_PEER */
#define ZEXT_LINK_CAUSE_BROKEN_STATE ((zext_cause_kind_t)10) /* the library
                    found its own record of the link in disagreement and ended
                    the link: a defect of the library, no act of the peer's */
/* 11 to 17, 19 and 20: why an endpoint came to no link; _REFUSED, _TIMEOUT and
 * _UNREACHABLE are told of one too, _TIMEOUT where nothing answered the dial or
 * its handshake in time. */
#define ZEXT_LINK_CAUSE_NAME_NOT_FOUND ((zext_cause_kind_t)11) /* the host name
                    stands for no address, or the build has no resolver */
#define ZEXT_LINK_CAUSE_SECURE ((zext_cause_kind_t)12) /* the secure channel
                    was not agreed: a certificate, an expired one among them, a
                    name or a key one side did not take; or it failed on a link
                    that stood. native: the secure channel's own number. A
                    dtls/ peer answers nothing to a key it does not take, so a
                    dial to it ends as _TIMEOUT */
#define ZEXT_LINK_CAUSE_PEER_FULL ((zext_cause_kind_t)13) /* the peer closed
                    the handshake and said why: it holds as many sessions or
                    links as it may. A listener whose link-refusal policy is
                    fin, the default, says nothing: its refusal is told here as
                    the link's end, _CLOSED_BY_PEER or _RESET, and over udp/,
                    whose links have no end to read, as _TIMEOUT, once the time
                    of the handshake is spent. The one it says over udp/ and
                    dtls/ is of a second link of a node it holds already.
                    close-with-reason says each, at a cost to a client of
                    zenoh-pico: one that lost its link and dials again reads
                    the reason as a cause to stop, and dials no more when there
                    is room; where nothing says why it dials again until it is
                    taken. Said at the end of its handshake, as to a second
                    link of a node held already or where another took the last
                    place meanwhile, that client takes it for an open link,
                    finds the link ended and dials again at once */
#define ZEXT_LINK_CAUSE_PEER_REFUSED ((zext_cause_kind_t)14) /* the peer closed
                    the handshake for another reason, a version it does not
                    speak among them. native: the reason its Close named */
#define ZEXT_LINK_CAUSE_ANSWER_REFUSED ((zext_cause_kind_t)15) /* this end
                    refused what the peer answered the handshake with: sizes
                    past those offered, a newer patch, a message out of its
                    step, a WebSocket answer that is no upgrade */
#define ZEXT_LINK_CAUSE_ENDPOINT ((zext_cause_kind_t)16) /* the endpoint is
                    none this build dials, listens on or joins: its protocol,
                    its address or a key it states, an interface no host may
                    have among them. It is not tried again */
#define ZEXT_LINK_CAUSE_NO_SOCKET ((zext_cause_kind_t)17) /* the host gave no
                    socket, no port or no memory for it, or another socket
                    holds the port, or the link of a group did not open */
#define ZEXT_LINK_CAUSE_PROTOCOL ((zext_cause_kind_t)18) /* the session ended a
                    link that stood over what its peer sent: a message that
                    does not read, one longer than its room, one or a priority
                    the session did not agree to, or a missing number of the
                    reliable channel. native: 0 */
#define ZEXT_LINK_CAUSE_ANSWER_LOST ((zext_cause_kind_t)19) /* an endpoint: the
                    peer opened, and its last answer to the handshake did not
                    come: what came in its place is sent only once a session
                    stands. The same peer answers another dial anew */
#define ZEXT_LINK_CAUSE_OLD_SESSION ((zext_cause_kind_t)20) /* an endpoint: over
                    udp/ or dtls/, the peer still held a session of a node that
                    is gone and had this node's address, and passed over the
                    dial. The dial ended that session: the same peer answers
                    another one anew */
/* 64 to 74: causes of a call; no link ends for one of them. An endpoint comes to
 * no link for _NO_ENTROPY, and one added to a session that stood for
 * _ENTITY_LIMIT, the session holding as many links as it may, or _WRONG_STATE,
 * the session closed. */
#define ZEXT_CAUSE_NO_MEMORY ((zext_cause_kind_t)64) /* the system or the
                    memory provided had no room */
#define ZEXT_CAUSE_SEND_ROOM ((zext_cause_kind_t)65) /* a link or a group that
                    stands had no room to send within the wait */
#define ZEXT_CAUSE_PENDING_LIMIT ((zext_cause_kind_t)66) /* as many gets wait
                    for their end as the session holds. On a link that agreed on
                    request ids of 8 bits at most 255 gets wait for their Final:
                    there is room again once a Final comes or that link goes */
#define ZEXT_CAUSE_ENTITY_LIMIT ((zext_cause_kind_t)67) /* as many entities,
                    keys or listeners of the kind are declared as the session
                    holds */
#define ZEXT_CAUSE_WRONG_STATE ((zext_cause_kind_t)68) /* the session or the
                    object is in a state the call cannot take: closed, closing,
                    not started */
#define ZEXT_CAUSE_STALE_HANDLE ((zext_cause_kind_t)69) /* the handle names an
                    entity undeclared before; whatever took its place is
                    untouched */
#define ZEXT_CAUSE_NO_THREAD ((zext_cause_kind_t)70) /* the system gave no
                    thread for a task of the session's: a z_open that made its
                    session and not that thread opens nothing */
#define ZEXT_CAUSE_TOO_LONG ((zext_cause_kind_t)71) /* what the call states is
                    longer than this library carries: a key longer than the
                    session holds, or bytes past what one message does, 2^32 - 1
                    of them */
#define ZEXT_CAUSE_NO_ENTROPY ((zext_cause_kind_t)72) /* no random bytes were
                    given to open the session, or a link of an endpoint, with:
                    the source the program supplied refused
                    (zext_config_set_entropy), or the system's did */
#define ZEXT_CAUSE_CONFIG ((zext_cause_kind_t)73) /* what the program stated, in
                    its config, the config's document or the options of a call,
                    is none this build or this open takes; the log says which.
                    native: the line of the document where its reader found it,
                    1 the first; 0 where it names none */
#define ZEXT_CAUSE_FILE ((zext_cause_kind_t)74) /* a file the program named, a
                    config's document or a certificate or key of a secure link,
                    could not be read, or is an empty one; the log says of which
                    key. native: the system's own number for it; 0 where the
                    file was read */
#define ZEXT_LINK_CAUSE_OTHER ((zext_link_cause_kind_t)255) /* another
                                                      failure: see native */

/* The family of an address of a group's binding (zext_link_address_t). */
typedef uint8_t zext_link_address_family_t;
#define ZEXT_LINK_ADDRESS_NONE ((zext_link_address_family_t)0)
#define ZEXT_LINK_ADDRESS_IPV4 ((zext_link_address_family_t)4)
#define ZEXT_LINK_ADDRESS_IPV6 ((zext_link_address_family_t)6)

/* ================================================ the program's transport
 *
 * A transport the program supplies: a program with a network stack of its
 * own (its TCP/IP and UDP) gives the session that stack in place of the
 * system's sockets. The session calls the program's open, send and close; the
 * program calls zext_transport_received, _event and _accepted when its stack
 * has something to say.
 *
 * WHAT IT CARRIES. A config given a transport (zext_config_set_transport) opens
 * every link of its session over it and none over the system's sockets:
 *   tcp/ connect   a stream the session dials        ZEXT_LINK_STREAM_DIAL
 *   tcp/ listen    a stream listener                 ZEXT_LINK_STREAM_LISTEN
 *   udp/ connect   a unicast datagram link           ZEXT_LINK_DATAGRAM
 *   udp/ listen    with #iface=, a multicast group   ZEXT_LINK_GROUP
 *   udp/ listen    without, a datagram listener      ZEXT_LINK_DATAGRAM_LISTEN
 * The open of a connect is handed the endpoint's locator as the config writes
 * it, byte for byte: its scheme and its address, before any ?metadata or
 * #config, not written again in a canonical form, as zenoh-pico's open takes
 * its locator's text. The config's reader admitted the address before the
 * open is asked, so the text names an address of a scheme above.
 * On a listener of either kind the program names each stream, or each
 * source that sends datagrams to it, with zext_transport_accepted, and
 * hands in what arrives on the link that returns.
 * The library runs a session over it. z_open refuses a config whose transport
 * cannot carry what it names: another scheme (tls/, serial/, ...), or a kind
 * this build has no link of (a group in a build without the
 * multicast-transport capability, which a build that names nothing has; a
 * session joins a group over the program's transport as over the system's
 * sockets), with
 * ZEXT_ERR_CONFIG_LOCATOR_SCHEMA_UNKNOWN
 * (-92), as the same locator over the system's sockets is; a config with
 * neither connect nor listen (it would scout on the system's sockets) with
 * ZEXT_ERR_UNSUPPORTED (-10). A stream is framed by the session exactly as a
 * TCP socket is (the two-byte length before each batch), so the program
 * carries plain bytes. A datagram is one batch, taken whole or not at all: a
 * send answered with fewer bytes than it was given fails it. A group's
 * datagrams are handed in with the locator each came from
 * ("udp/<address>:<port>"), which tells the members apart; leaving the group
 * is the link's close.
 *
 * SEVERAL GROUPS. Each group of a session is a link of its own, opened with
 * ZEXT_LINK_GROUP and its own locator. A transport that does not hand
 * destinations must hand each group link only its own group's datagrams
 * (recommended: a distinct port per group); z_open refuses two groups on one
 * port, and one group on two interfaces, over it with
 * ZEXT_ERR_GROUP_DESTINATION_UNKNOWN (-31). One that does may share a port
 * among groups: its table states ZEXT_DATAGRAM_FACT_DESTINATION (and
 * ZEXT_DATAGRAM_FACT_INTERFACE for one group on two interfaces), and it hands
 * every group datagram with zext_transport_received_meta, naming the address
 * it was sent to. Such a datagram goes to every open group link of the
 * transport that keeps its destination, whichever group link it is handed
 * on, so a program that reads one socket per port need not know which group
 * a datagram is for. A link keeps "udp/<group>:<port>" of its group and of
 * each #join= group, the address in its canonical text (IPv4 dotted decimal;
 * IPv6 lower case with the longest run of zero groups compressed, in
 * brackets), the port in decimal with no leading zero, compared byte for
 * byte; a group named on port 0 keeps its address on whichever port the
 * program's stack gave it. A datagram that no open group link keeps (another
 * group, another text, a link not open yet or closing) is dropped and the call
 * answers Z_OK. A #iface= value in a locator on a program's transport is the
 * program's to interpret, auto among them: the session passes it on unread, and
 * compares it with the interface a datagram is handed with where both name one.
 * A socket
 * layer whose receive gives no destination can still hand one: a socket of
 * each group link bound to the group's own address receives that group's
 * datagrams alone, so the program hands that link's group as each datagram's
 * destination, truthfully, and may then share a port among groups.
 *
 * THE RECEIVE BOUND. A link queues at most APP_LINK_QUEUE_BYTES (a limit of
 * the build) of bytes the session has not read, in storage the link takes
 * when it is made, so nothing is allocated as bytes arrive. A call past the
 * bound, or past the storage the queued datagrams' locators also take, answers
 * ZEXT_ERR_LINK_FULL and takes nothing; once the session has read the queue
 * down to half, the transport calls the program's drained(context, link),
 * from a session thread, and the program hands the same bytes in again. A
 * program that gives no drained retries on its own. An empty queue takes any
 * call up to the bound. A call longer than the bound (or a datagram past
 * 65,535 bytes), or a locator longer than 254 bytes, is refused with
 * Z_EINVAL, as no queue of the link could take it: a stream's bytes are
 * handed in again in smaller calls.
 *
 * WHO OWNS WHAT. The program makes the transport (zext_transport_new_in) and
 * names it in every call it makes, so it can hand in bytes while z_open is
 * still running the handshake of a dial. A config given the transport holds
 * a reference, and so does a session opened from it, for as long as it has a
 * link; so does each place lent of it (WHAT A LOAN KEEPS, below); the
 * program's own reference goes with zext_transport_drop. The
 * program's drop(context), when it is not NULL, runs once, after the last
 * call of open, send and close, when the last reference goes.
 *
 * WHERE IT LIES. The transport and the count of its references lie in storage
 * the program gives zext_transport_new_in, as many bytes as
 * zext_transport_storage_size answers; the library takes no memory of its own
 * for it. Ask the size at run time, as a later library may take another
 * number. The storage may start at any address and hold anything: nothing in
 * it is read before it is written. The program keeps it where it is and uses
 * it for nothing else until the transport's drop(context) is called (a
 * transport given no drop: until the program knows its last reference went);
 * from that call on the storage is the program's again, to free or to give
 * another zext_transport_new_in. Storage a transport still lies in is not to
 * be given again: the library cannot tell.
 *
 * HANDLES. The session names every link. open is handed the handle of the
 * link it opens, and the handle is valid before open is called, so the
 * program may report it connected, or hand in its first bytes, from its own
 * thread before open returns. A stream the program accepts on a listener is
 * named by zext_transport_accepted, which returns its handle. A handle is
 * never 0 and never reused while the transport lives. When the session lets a
 * link go it closes it on the program (close): until that close returns, a
 * call that names the link answers ZEXT_ERR_LINK_CLOSED; once it has
 * returned, the transport holds the handle no more and the call answers
 * ZEXT_ERR_LINK_UNKNOWN. A program whose receive runs on a thread of its own
 * can meet either while its close runs, and reads both as the end of the link.
 * The session calls close once for every link it lets go, but for a link whose
 * end it had heard before that: a CLOSED event, zext_transport_failed, or an
 * open or a send answered CLOSED, FAILED or anything else that ends the link.
 * The program cannot tell which came first: the session may be letting the
 * link go while the program tells the end, or before it has heard what a send
 * answered, and it then calls close all the same. So after the program tells a
 * link's end, one close of that link may still come, or none, and the program
 * frees the link's socket, and whatever else it holds for the link, once, at
 * whichever of the two comes first: it forgets the link under a lock of its
 * own as it frees it, and a close of a link it does not know does nothing. A
 * handle is never reused, so such a close names no other link.
 *
 * BUFFERS. The bytes of send are valid only during the call: the program
 * copies what it keeps. The bytes of zext_transport_received are copied
 * before it returns: the buffer is the program's again at once; a stack that
 * receives into the session's own place pays no such copy (RECEIVING INTO THE
 * SESSION'S PLACE, below). Every string either side passes is NUL-terminated
 * and valid only during the call.
 *
 * WHAT THE PROGRAM'S ANSWERS DO.
 *   open  OK           the link is up now
 *         WOULD_BLOCK  under way: report CONNECTED, or CLOSED if it fails
 *                      (a session the library drives waits for the report
 *                      inside the open; one the application drives returns
 *                      and hears it at a step, see THE DRIVE OF A SESSION
 *                      in session.h)
 *         CLOSED, FAILED, anything else
 *                      the open failed; the session reports it as a link that
 *                      did not open (a dial is retried on its schedule)
 *   send  OK, *written = n (0 < n <= len)
 *                      n bytes taken; the session sends the rest from n
 *         OK with *written = 0, or WOULD_BLOCK
 *                      nothing taken; the session sends nothing more on the
 *                      link until the program reports WRITABLE, then resumes
 *                      with the same bytes
 *         CLOSED       the link is closed; the session closes it as it closes
 *                      a socket the peer closed, and a dialled session dials
 *                      again as its reconnect policy says (by default a
 *                      client at once and then every second, a peer not at
 *                      all, as zenoh-pico's client and peer)
 *         FAILED, anything else, or *written > len
 *                      the link has failed and is closed, as CLOSED
 * The program's events:
 *   CONNECTED          the link the session asked to open is up
 *   CLOSED             the link is gone (or its open failed); bytes already
 *                      handed in are still read, and every later call on it
 *                      is refused
 *   WRITABLE           a link whose send would block takes bytes again
 * A WRITABLE that arrives between a send's WOULD_BLOCK and the session hearing
 * it is not lost: that send is made again at once.
 *
 * THREADS. The session calls open, send, close and drained from its own
 * threads (the thread that steps the session, or one that writes to it), one
 * call at a time per link; for a link of a session the application drives, on
 * that session's drive thread alone (THE DRIVE OF A SESSION, in
 * zext/session.h). A transport that carries links of more than one thread's
 * work, those of several sessions or of one the library drives, has calls for
 * two different links made at once, on two threads: what the program keeps
 * for more than one link it guards itself. A call may call back into the transport (report
 * CLOSED from inside close, hand bytes to another link from inside send). It
 * may call any function of the session whose link it is on as well, and none
 * of them waits there for the call to return: the session's locks may be held
 * below it, so one that would send, declare, ask or close is refused with
 * ZEXT_ERR_TRANSPORT_TX_FAILED, a step with ZEXT_ERR_STEP_REENTERED (or, of a
 * session the library drives, one of timeout_ms 0 with nothing to do answers
 * Z_OK, having done nothing), and one that lets go of something (undeclares
 * or drops an entity, a listener, a query, a get) leaves it to the session's
 * next step, where a callback of it may still run before its drop. An
 * undeclare answers ZEXT_ERR_TRANSPORT_TX_FAILED for one left so, as it does
 * for one whose link would not take the message: either way the entity is
 * ended and its handle gone. The session itself is not dropped
 * from inside a call of its own transport. The program's calls may come from
 * any thread, including from inside open, send and close: each takes the
 * transport's table for the length of one copy, never waits on the session,
 * and wakes the session's tasks. open, send and close must not block for
 * long: a send that cannot take the bytes now answers WOULD_BLOCK.
 * @arm(single-threaded)
 * The library takes these calls, and the commit of a receive place, from any
 * thread of the program's too, while a call of the library stands on another:
 * they are the exception to its rule that its calls come from one thread at a
 * time.
 * @arm-end
 * In every build the last commit gives back, on the thread that calls it,
 * what the place kept: the transport, and the memory of a session dropped
 * before it (WHAT A LOAN KEEPS, below).
 */

/* The handle the session names a link of the program's transport by
 * (HANDLES, above): never 0, never reused while the transport lives. */
typedef uint64_t zext_link_t;

/* What the program's calls into the transport return beyond Z_OK,
 * ZEXT_ERR_NULL and Z_EINVAL (-75) is ZEXT_ERR_LINK_* (errors.h). */

/* What the program hands with every group datagram (SEVERAL GROUPS), stated
 * in its table's datagram_facts. */
typedef uint32_t zext_datagram_facts_t;
#define ZEXT_DATAGRAM_FACT_DESTINATION ((zext_datagram_facts_t)1) /* the address
                                         each was sent to */
#define ZEXT_DATAGRAM_FACT_INTERFACE ((zext_datagram_facts_t)2)   /* the
                                         interface each arrived on */

/* The calls the program supplies. open, send and close are required; drained
 * and drop may be NULL. struct_size is sizeof(zext_transport_t) as the
 * program's header declares it, and the table is read no further (THE SIZE
 * OF A TABLE, below). datagram_facts, optional, is what the program hands
 * with every group datagram, 0 (none) in a table built before it: with a fact
 * stated, a group datagram handed without it is refused with Z_EINVAL.
 * reserved is 0: it holds the bytes a 64-bit target would leave as padding
 * after datagram_facts, so every byte of the table is a member the library
 * reads, and a table that sets it is refused (ZEXT_ERR_UNSUPPORTED). */
typedef struct zext_transport_t {
  size_t struct_size; /* sizeof this struct, set by the program */
  void *context;
  zext_link_result_t (ZEXT_CALL *open)(void *context, zext_link_t link,
                                       zext_link_kind_t kind,
                                       const char *locator);
  zext_link_result_t (ZEXT_CALL *send)(void *context, zext_link_t link,
                                       const uint8_t *data, size_t len,
                                       size_t *written);
  void (ZEXT_CALL *close)(void *context, zext_link_t link);
  void (ZEXT_CALL *drained)(void *context, zext_link_t link);
  void (ZEXT_CALL *drop)(void *context);
  zext_datagram_facts_t datagram_facts; /* ZEXT_DATAGRAM_FACT_*, or 0 */
  uint32_t reserved;                    /* zero */
} zext_transport_t;

typedef struct zext_owned_transport_t {
  void *_handle;
} zext_owned_transport_t;
typedef struct zext_loaned_transport_t {
  void *_handle;
} zext_loaned_transport_t;
typedef struct zext_moved_transport_t {
  zext_owned_transport_t _this;
} zext_moved_transport_t;

/* What the program hands with one datagram: the locator it came from, the
 * address it was sent to ("udp/<group>:<port>", SEVERAL GROUPS) and the
 * interface it arrived on, named as the program reads #iface=; each
 * NUL-terminated, or NULL. Sized by the program as every zext struct is:
 * struct_size first, sizeof(zext_datagram_meta_t) when written; its base
 * ends after source, and destination and iface read as NULL past a shorter
 * struct_size. iface is not named interface, which a Windows SDK header
 * defines as a macro. */
typedef struct zext_datagram_meta_t {
  size_t struct_size;
  const char *source;      /* required on a group link */
  const char *destination; /* or NULL */
  const char *iface;       /* or NULL */
} zext_datagram_meta_t;

#if defined(ZEXT_FEATURE_APP_TRANSPORT) && ZEXT_FEATURE_APP_TRANSPORT == 1
/* The bytes of storage a transport takes, wherever the storage starts, written
 * to out (WHERE IT LIES). Z_OK; ZEXT_ERR_NULL for a NULL out. Since revision
 * @abi-revision(storage-told-its-length).
 * Requires: app-transport. Stable. */
ZEXT_API z_result_t ZEXT_CALL zext_transport_storage_size(size_t *out);
#endif

/* A transport over the calls in transport, which is copied, lying in the len
 * bytes at storage (WHERE IT LIES). this_ holds the null state on every error,
 * and storage is then untouched. Z_OK; ZEXT_ERR_NULL for a NULL this_, storage
 * or transport, or a NULL open, send or close; Z_EINVAL for a struct_size
 * short of the end of close, a datagram_facts bit no ZEXT_DATAGRAM_FACT_*
 * names, or a len under what zext_transport_storage_size answers;
 * ZEXT_ERR_UNSUPPORTED for a reserved that is not 0, or for a struct_size past
 * this library's table whose bytes past it are not all zero. Since revision
 * @abi-revision(storage-told-its-length).
 *
 * THE SIZE OF A TABLE. A table of the program's calls (this one and
 * zext_time_base_t) is read no further than its struct_size; a call past it
 * is read as NULL, so a program built before an optional call was added
 * still hands a whole table. Its base, the struct_size every program gives at
 * least, ends after its last required call; a call added later is optional.
 * A table longer than the library's is taken when every byte past the
 * library's table is zero: a call the program sets and the library does not
 * have is refused rather than left uncalled.
 * Requires: app-transport (every function of the program's transport).
 * Stable. */
#if defined(ZEXT_FEATURE_APP_TRANSPORT) && ZEXT_FEATURE_APP_TRANSPORT == 1
ZEXT_API z_result_t ZEXT_CALL
zext_transport_new_in(zext_owned_transport_t *this_, void *storage,
                      size_t len, const zext_transport_t *transport);

/* The session opened from config uses transport for every link its connect
 * and listen locators name; a second call replaces the first. The config
 * holds a reference of its own. Z_OK; ZEXT_ERR_NULL for a NULL config, a NULL
 * transport or the null state.
 * Requires: app-transport. Stable. */
ZEXT_API z_result_t ZEXT_CALL
zext_config_set_transport(z_loaned_config_t *config,
                          const zext_loaned_transport_t *transport);

/* Bytes that arrived on link, copied before this returns; source is the
 * locator a datagram came from, or NULL (a group's datagrams need one). Z_OK;
 * ZEXT_ERR_NULL for a NULL transport, NULL data with a length, or a group's
 * datagram with no source; Z_EINVAL for a source that is not UTF-8, or for
 * more than the link could ever hold at once (THE RECEIVE BOUND);
 * ZEXT_ERR_LINK_UNKNOWN, _NOT_OPEN, _CLOSED or _KIND; ZEXT_ERR_LINK_FULL
 * past the receive bound, nothing taken. */
ZEXT_API z_result_t ZEXT_CALL
zext_transport_received(const zext_loaned_transport_t *transport,
                        zext_link_t link, const uint8_t *data, size_t len,
                        const char *source);

/* zext_transport_received with what meta (read no further than its
 * struct_size) hands beside the bytes. On a group link a datagram with a
 * destination goes to every open group link of the transport that keeps it,
 * on the interface it arrived on where both name one, whichever group link
 * it is handed on, and one that none keeps is dropped and answered Z_OK
 * (SEVERAL GROUPS); on any other link destination and interface are not
 * read. Z_OK; ZEXT_ERR_NULL for a NULL transport or meta, NULL data with a
 * length, or a group's datagram with no source; Z_EINVAL for a struct_size
 * short of source, a string that is not UTF-8, a group's datagram without a
 * fact the table's datagram_facts states, or more than a link could ever hold
 * at once; ZEXT_ERR_UNSUPPORTED for a longer struct with a byte set past this
 * library's; ZEXT_ERR_LINK_UNKNOWN, _NOT_OPEN, _CLOSED or _KIND for the link
 * it is handed on; ZEXT_ERR_LINK_FULL when a link that keeps it is past its
 * receive bound, nothing taken by any. zext_transport_received on a group
 * link of a table that states a fact is refused with Z_EINVAL. */
ZEXT_API z_result_t ZEXT_CALL
zext_transport_received_meta(const zext_loaned_transport_t *transport,
                             zext_link_t link, const uint8_t *data, size_t len,
                             const zext_datagram_meta_t *meta);

/* What happened to link: ZEXT_LINK_EVENT_CONNECTED, _CLOSED or _WRITABLE.
 * Z_OK; ZEXT_ERR_NULL for a NULL transport; Z_EINVAL for another event;
 * ZEXT_ERR_LINK_UNKNOWN, or ZEXT_ERR_LINK_CLOSED for a link already
 * closed. */
ZEXT_API z_result_t ZEXT_CALL
zext_transport_event(const zext_loaned_transport_t *transport, zext_link_t link,
                     zext_link_event_t event);
#endif /* ZEXT_FEATURE_APP_TRANSPORT */

/* Why a link went: a kind, and the stack's own number for it (errno, a
 * Winsock code, the program's own), 0 for none. The library reads a socket's
 * failure into a kind through one table; the number is kept as the stack gave
 * it, an unsigned one bit for bit. Sized by the program as every zext struct is: struct_size first,
 * sizeof(zext_link_cause_t) when written. */
typedef struct zext_link_cause_t {
  size_t struct_size;
  zext_link_cause_kind_t kind; /* a ZEXT_LINK_CAUSE_* */
  uint8_t reserved[3];         /* zero */
  int32_t native;
} zext_link_cause_t;

/* link failed, for cause (read no further than its struct_size): the link is
 * closed as zext_transport_event(.., ZEXT_LINK_EVENT_CLOSED) closes it, the
 * bytes the session has not read still read first, and the session tells
 * cause of the link's end (zext_link_event_get_cause). A link closed with
 * ZEXT_LINK_EVENT_CLOSED alone ends as closed by its peer. Z_OK; ZEXT_ERR_NULL
 * for a NULL transport or cause; Z_EINVAL for a struct_size short of the
 * struct, a kind no ZEXT_LINK_CAUSE_* names, or one of 8 to 127 but
 * _NAME_NOT_FOUND, _SECURE and _NO_SOCKET: the others are the library's own
 * findings, or a call's; ZEXT_ERR_UNSUPPORTED for a reserved byte set and for a
 * longer struct with a byte set past this library's; ZEXT_ERR_LINK_UNKNOWN,
 * or ZEXT_ERR_LINK_CLOSED for a link already closed, its cause not taken. */
#if defined(ZEXT_FEATURE_APP_TRANSPORT) && ZEXT_FEATURE_APP_TRANSPORT == 1
ZEXT_API z_result_t ZEXT_CALL
zext_transport_failed(const zext_loaned_transport_t *transport,
                      zext_link_t link, const zext_link_cause_t *cause);

/* A stream the program accepted on listener, whose remote end it names remote
 * (a locator such as "tcp/<address>:<port>"); out_link receives the new
 * link's handle, and 0 on every error. Z_OK; ZEXT_ERR_NULL for a NULL transport,
 * remote or out_link; Z_EINVAL for a remote that is not UTF-8;
 * ZEXT_ERR_LINK_UNKNOWN, _NOT_OPEN (not listening yet), _CLOSED or _KIND
 * (not a listener). */
ZEXT_API z_result_t ZEXT_CALL
zext_transport_accepted(const zext_loaned_transport_t *transport,
                        zext_link_t listener, const char *remote,
                        zext_link_t *out_link);

ZEXT_API const zext_loaned_transport_t *ZEXT_CALL
zext_transport_loan(const zext_owned_transport_t *this_);
ZEXT_API zext_moved_transport_t *ZEXT_CALL
zext_transport_move(zext_owned_transport_t *this_);
ZEXT_API void ZEXT_CALL zext_transport_drop(zext_moved_transport_t *this_);
ZEXT_API void ZEXT_CALL
zext_internal_transport_null(zext_owned_transport_t *this_);
ZEXT_API bool ZEXT_CALL
zext_internal_transport_check(const zext_owned_transport_t *this_);
#endif /* ZEXT_FEATURE_APP_TRANSPORT */

/* ================================================ receiving into the session's place
 *
 * RECEIVING INTO THE SESSION'S PLACE. A program whose stack receives into a
 * buffer it is given ahead (an overlapped receive, a receive posted early)
 * may receive a stream's bytes where the session reads them, with no copy
 * between. zext_transport_receive_lend lends the place, and
 * zext_transport_receive_commit says how many bytes came and hands back the
 * next place, so a receive costs one call: lend is for the first receive,
 * and for the one after drained. A link no place of which is lent takes
 * zext_transport_received as before.
 *
 * THE PLACE. The stack may write len bytes at data, whichever thread it runs
 * on. len is at least a quarter of APP_LINK_QUEUE_BYTES, rounded down; it
 * differs from one place to the next, and data has no alignment. The library
 * reads none of what the stack wrote past the count committed. One place of a
 * link is lent at a time; a listener, a datagram link and a group lend none.
 *
 * WHEN NONE IS FREE. A link that holds as many bytes unread as it may lends
 * no place: lend answers ZEXT_ERR_LINK_FULL, or commit answers Z_OK with data
 * NULL. The program posts no receive then, and lends again when the transport
 * calls its drained for the link, which it does once, from a session thread,
 * when a place is free. That call is the only signal the program needs: that
 * none is free, and that drained is owed for it, are settled at once, so no
 * place goes free unseen between the two. It may come before the call that
 * found no place has returned. A program that gives no drained lends again on
 * its own.
 *
 * HOW A LOAN ENDS. By its commit, whatever that answers, and by nothing else:
 * not by the link's close, a CLOSED event, zext_transport_failed, or the
 * session's close or drop. None of these waits for the commit, and the stack
 * may write the whole place until then. A commit of len 0 gives the place
 * back, for a receive that was cancelled, that found the stream's end (which
 * zext_transport_event tells, as without a place), or whose completion will
 * not come because the program closed its socket. It answers Z_OK with data
 * NULL, and no drained follows it, whether the link is up, closing or gone
 * and whether its session still stands; on a link that is up the program
 * lends again when it wants to. A commit of bytes that came for a link that
 * has ended says so (ZEXT_ERR_LINK_CLOSED, ZEXT_ERR_LINK_UNKNOWN), and the
 * bytes are not taken. A program that tells a link's end itself commits the
 * link's place then, or when its receive ends: no close of that link need
 * come to do it in (HANDLES).
 *
 * WHAT A LOAN KEEPS. A place holds a reference of the transport, which each
 * commit passes on to the next place and the one that hands back none lets go
 * of. The program may let its own reference go with a receive still out: the
 * transport and the memory the place lies in stay until the last commit. A
 * loan that is never committed keeps both for good, and drop is never called.
 *
 * WHAT A COMMIT CALLS. Neither function calls the program's open, send, close
 * or drained, so both may be called where any call of the program's may come
 * from: a completion of its stack, and inside open, send, close and drained.
 * A commit that lets go of the transport's last reference calls the program's
 * drop. It does so as its last act, with place written, and reads nothing of
 * the session's or the transport's after it. A program holds no lock its drop
 * takes while it commits, as with any call that may let the last reference
 * go. Where the program provided the session's memory (zext_memory_provide)
 * and dropped the session with the loan out, the same commit calls that
 * memory's release, before drop.
 *
 * Requires: app-transport-lend. Since revision
 * @abi-revision(app-transport-lend). Experimental. */

/* A place of the session's that the program's stack receives into.
 * struct_size is set by the program and says what lend and commit may read
 * and write. link is the link the bytes are for, written as the one the place
 * was lent on; a program leaves it so, and may write it before a commit: in
 * this version a commit that names any other link is refused. It stays when a
 * commit hands back no place, for the lend that follows drained. A program
 * copies a place as it likes and commits one copy of it. */
typedef struct zext_receive_place_t {
  size_t struct_size; /* sizeof this struct, set by the program */
  uint8_t *data;      /* where the stack receives; NULL: no place is lent */
  size_t len;         /* the most bytes it may write there */
  void *_transport;   /* the library's */
  zext_link_t link;   /* the link the bytes are for */
  uint64_t _loan;     /* the library's */
} zext_receive_place_t;

/* Lend the place the next bytes of link are received into; place names no
 * loan that is out. Z_OK; ZEXT_ERR_NULL for a NULL transport or place;
 * Z_EINVAL for a struct_size short of the struct, or while a place of the link
 * is lent, which stays so; ZEXT_ERR_LINK_FULL when none is free (WHEN NONE IS
 * FREE); ZEXT_ERR_LINK_UNKNOWN, _NOT_OPEN or _CLOSED as
 * zext_transport_received answers them; ZEXT_ERR_LINK_KIND for a link that is
 * no stream. Nothing is written on an error. While the place is lent,
 * zext_transport_received on the link is refused with Z_EINVAL: its bytes
 * would pass those the stack is receiving.
 * Requires: app-transport-lend. Since revision
 * @abi-revision(app-transport-lend). Experimental. */
#if defined(ZEXT_FEATURE_APP_TRANSPORT_LEND) && ZEXT_FEATURE_APP_TRANSPORT_LEND == 1
ZEXT_API z_result_t ZEXT_CALL
zext_transport_receive_lend(const zext_loaned_transport_t *transport,
                            zext_link_t link, zext_receive_place_t *place);

/* The stack received len bytes from the start of place and writes there no
 * more: the loan ends, and place is the next place of the link, or names none
 * (data NULL). Z_OK: the bytes are taken, or len was 0; ZEXT_ERR_NULL for a
 * NULL place, or one that names none; Z_EINVAL for a struct_size short of the
 * struct or a loan that ended before, nothing changed; Z_EINVAL for a link the
 * place was not lent on, and for a len past the place's, which fails the link
 * as the stack wrote past it; ZEXT_ERR_LINK_CLOSED for a link closing or
 * closed, and ZEXT_ERR_LINK_UNKNOWN once its close returned. Each of the last
 * four takes nothing, ends the loan and hands back no place.
 * Requires: app-transport-lend. Since revision
 * @abi-revision(app-transport-lend). Experimental. */
ZEXT_API z_result_t ZEXT_CALL
zext_transport_receive_commit(zext_receive_place_t *place, size_t len);
#endif /* ZEXT_FEATURE_APP_TRANSPORT_LEND */

/* The local binding of a group link, read for the program's stack. The
 * program's open of a ZEXT_LINK_GROUP is handed the group's locator, whose
 * keys state where the link binds (bind=, the sending side's address) and on
 * which interface it joins (iface=, the receiving side's, by name or by an
 * address). zext_group_binding_from_locator reads them with the session's own reader of a
 * group endpoint, the one it joins a group on the system's sockets by, so the
 * program's stack binds the link as the sockets would. Nothing is stored and
 * nothing allocated. An address is 24 bytes and stays so. */
typedef struct zext_link_address_t {
  zext_link_address_family_t family; /* ZEXT_LINK_ADDRESS_* */
  uint8_t reserved;                  /* zero */
  uint16_t port;       /* host order; 0 where none is stated */
  uint32_t scope_id;   /* the IPv6 scope, 0 otherwise */
  uint8_t address[16]; /* network order; an IPv4 address in the first four */
} zext_link_address_t;

/* A group link's binding, written by zext_group_binding_from_locator: the
 * group's address, the sending side's, the receiving side's, and the
 * interface as the locator names it. */
typedef struct zext_group_binding_t {
  size_t struct_size;          /* sizeof, set by the program; set to the bytes written */
  zext_link_address_t group;   /* the group's address and port */
  zext_link_address_t send;    /* bind=: the sending side's address; NONE if absent */
  zext_link_address_t receive; /* iface= naming an address, port 0; NONE otherwise */
  const char *iface;           /* iface= as written, into locator; NULL if absent */
  size_t iface_len;            /* its bytes, no terminator; 0 if absent */
} zext_group_binding_t;

/* Read the binding of the group locator names into out, no further than its
 * struct_size; iface points into locator and is valid as long as it is.
 * Z_OK; ZEXT_ERR_NULL for a NULL locator or out; Z_EINVAL for a struct_size
 * under the struct, nothing written; Z_EINVAL for a locator that is not
 * UTF-8 or names no group a session joins; ZEXT_ERR_UNSUPPORTED for a key the
 * build does not read (bind= without the multicast-locator-keys capability)
 * where the build reads endpoints by zenoh's rule, and for a group of a kind
 * other than UDP. Where it reads them by zenoh-pico's rule such a key is passed
 * over and named in the log, and what the others say is written, with no send
 * address.
 * Nothing is written on a refusal.
 * Requires: app-transport. Stable. */
#if defined(ZEXT_FEATURE_APP_TRANSPORT) && ZEXT_FEATURE_APP_TRANSPORT == 1
ZEXT_API z_result_t ZEXT_CALL
zext_group_binding_from_locator(zext_group_binding_t *out, const char *locator);
#endif

/* ================================================ pointer types of the functions */

typedef z_result_t (ZEXT_CALL *zext_pfn_transport_storage_size_t)(size_t *out);
typedef z_result_t (ZEXT_CALL *zext_pfn_transport_new_in_t)(
    zext_owned_transport_t *this_, void *storage, size_t len,
    const zext_transport_t *transport);
typedef z_result_t (ZEXT_CALL *zext_pfn_config_set_transport_t)(
    z_loaned_config_t *config, const zext_loaned_transport_t *transport);
typedef z_result_t (ZEXT_CALL *zext_pfn_transport_received_t)(
    const zext_loaned_transport_t *transport, zext_link_t link,
    const uint8_t *data, size_t len, const char *source);
typedef z_result_t (ZEXT_CALL *zext_pfn_transport_event_t)(
    const zext_loaned_transport_t *transport, zext_link_t link,
    zext_link_event_t event);
typedef z_result_t (ZEXT_CALL *zext_pfn_transport_failed_t)(
    const zext_loaned_transport_t *transport, zext_link_t link,
    const zext_link_cause_t *cause);
typedef z_result_t (ZEXT_CALL *zext_pfn_transport_accepted_t)(
    const zext_loaned_transport_t *transport, zext_link_t listener,
    const char *remote, zext_link_t *out_link);
typedef const zext_loaned_transport_t *(ZEXT_CALL *zext_pfn_transport_loan_t)(
    const zext_owned_transport_t *this_);
typedef zext_moved_transport_t *(ZEXT_CALL *zext_pfn_transport_move_t)(
    zext_owned_transport_t *this_);
typedef void (ZEXT_CALL *zext_pfn_transport_drop_t)(
    zext_moved_transport_t *this_);
typedef void (ZEXT_CALL *zext_pfn_internal_transport_null_t)(
    zext_owned_transport_t *this_);
typedef bool (ZEXT_CALL *zext_pfn_internal_transport_check_t)(
    const zext_owned_transport_t *this_);
typedef z_result_t (ZEXT_CALL *zext_pfn_transport_receive_lend_t)(
    const zext_loaned_transport_t *transport, zext_link_t link,
    zext_receive_place_t *place);
typedef z_result_t (ZEXT_CALL *zext_pfn_transport_receive_commit_t)(
    zext_receive_place_t *place, size_t len);
typedef z_result_t (ZEXT_CALL *zext_pfn_group_binding_from_locator_t)(
    zext_group_binding_t *out, const char *locator);

#ifdef __cplusplus
}
#endif

#endif /* INCLUDE_ZEXT_TRANSPORT_H */
