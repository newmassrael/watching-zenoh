/*
 * SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
 * SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
 *
 * This header -- the C functions this library has and the upstream libraries
 * do not.
 *
 * The drop-in headers declare upstream's functions only, drop-in and extension being
 * separate namespaces: a program that includes a drop-in header and not this one is
 * portable to the upstream library. Every function of this library's own is `zext_*` and
 * declared by this header, so a program that needs one says so by including this file, and
 * the compiler tells it what is not portable.
 *
 * This file declares nothing itself: it includes one header per domain from zext/, in the
 * order below, each of which includes the others it needs. A program includes this file;
 * the rules stated here hold for every declaration of those headers.
 *
 * Include the drop-in header of the library first; the declarations use its types.
 *
 * A function of a capability a build may leave out is declared under the macro
 * the build's config.h states that capability with (ZEXT_FEATURE_*, or one of
 * zenoh-pico's Z_FEATURE_* switches), so the header declares what the library
 * it is installed with exports: a call of a function that library does not
 * have fails to compile rather than to link. Only the functions are guarded;
 * the types and constants they take stay declared in every build, so leaving a
 * capability out removes functions and changes no type.
 *
 * SIZED STRUCTS. Each struct a function writes into the program's memory, and
 * the counts and the tables of calls the functions read from it, starts with
 * size_t struct_size, which the program sets to the sizeof of the struct it
 * was compiled with. A field is only ever added at the end of its struct. A
 * function writes no byte past struct_size and sets struct_size to the bytes
 * it wrote; it reads no field past struct_size, reading such a field as 0 (a
 * call as NULL); it refuses a struct_size short of the struct's base (the
 * struct at this major of the ABI, or as its own text says) with
 * Z_EINVAL, writing nothing; and it refuses a struct read from the program
 * that is longer than the library's and sets a byte past it with
 * ZEXT_ERR_UNSUPPORTED.
 *
 * On a 32-bit target a struct that holds a 64-bit member may have a
 * reserved_size after struct_size: compilers there align such a member of a
 * struct to 8 bytes (Windows) or to 4 (Linux), and with these four bytes it
 * lies at one offset for both. zext_open_table_t, whose bytes are stored and
 * read on any target, has it for the same offsets on every one. A struct of
 * neither kind has none.
 *
 * RESERVED BYTES. A member named reserved, or reserved_ and a name, is zero.
 * A later library may give its bytes a meaning, whose zero is what they meant
 * before, so a function that reads a struct from the program refuses one that
 * sets a byte of it with ZEXT_ERR_UNSUPPORTED, as it refuses a byte past its
 * struct, whether or not its own text says so, and does none of what it was
 * asked.
 *
 * YES AND NO. A member or a value of an integer type that says yes or no is no
 * where it is 0 and yes where it is anything else, unless its own text names
 * the values it takes; the library writes 1 for yes. A bool holds 0 or 1: one
 * the program wrote another byte into may be refused with Z_EINVAL.
 *
 * NODE IDS. A node's id is 16 bytes in the layout of z_id_t, zero past its
 * last byte. Where a struct holds it as an array of bytes beside a length, the
 * length says how many of them name the node and the array may be copied to or
 * from a z_id_t whole.
 *
 * STORAGE OF THE PROGRAM'S. A time base, an entropy source and a transport of
 * the program's (zext_time_base_new_in, zext_entropy_new_in,
 * zext_transport_new_in) each lie in storage the program gives, and the
 * library takes no memory of its own for one. The object's
 * zext_*_storage_size answers how many bytes: one number for as long as the
 * process runs, which another library may answer otherwise, so ask it at run
 * time. The storage may start at any address and hold anything. Nothing it
 * holds is read, so an object that lies there still is written over and not
 * refused: give storage again only once it is free. The handle is the
 * object's address, so moving the handle moves nothing in the storage.
 *
 * Storage shorter than the object takes is refused with Z_EINVAL, here and by
 * every function that lays something in memory of the program's; nothing is
 * written there. ZEXT_ERR_SYSTEM_OUT_OF_MEMORY says that the library's own
 * memory has no room: the system's, or the memory the program provided for the
 * library to take its own from (zext_memory_provide). zext_call_get_cause tells
 * a refusal of the first kind as ZEXT_CAUSE_SHORT_STORAGE, with how many bytes
 * the storage lacks. Since revision @abi-revision(short-storage-answers).
 *
 * The storage is free, to release or to give again, once the program's own
 * handle went with zext_time_base_drop, zext_entropy_drop or
 * zext_transport_drop and nothing else holds the object, whether its table
 * has a drop or not. Nothing of the library's reads the storage, calls the
 * table's functions or passes its context after that. What may hold an
 * object, each until the call named here has returned:
 *   a config given it, a clone of one too
 *                      z_config_drop, or the call that took the config: an
 *                      open leaves the hold to the session it opened, and to
 *                      nothing where it was refused
 *   a session on it    z_session_drop, called outside every callback of the
 *                      session's. z_close is not enough, nor is any answer
 *                      of zext_close
 *   what else is named at the object, by the text of its WHO OWNS WHAT.
 *
 * An object lent to a call, as a session is to z_put, stands until that call
 * has returned: the program does not drop it before, not in a callback the
 * call runs either.
 * @arm(multi-threaded)
 * A callback that a thread of the library's runs may drop it. A session
 * dropped in one holds what it was given until that thread has left the
 * session. The table's drop tells it, on that thread, and nothing does where
 * the drop is NULL.
 * @arm-end
 * @arm(single-threaded)
 * A session dropped while another session of the program is open may stand,
 * with what it holds, until its peers read its links to their ends: at the
 * latest until the last session of the program is dropped. What it holds last
 * then goes inside a call of another session.
 * @arm-end
 *
 * The table's drop(context), a member of the table and not the handle's
 * zext_*_drop, tells the same moment. Where it is not NULL it is called once,
 * by the thread whose call let go last and inside that call, which may be any
 * call named above or at the object. The storage and the context are the
 * program's from that call on, so it may release both itself, or give the
 * storage to another zext_*_new_in. It calls no other function of the library,
 * and the program holds no lock it takes around a call that may let go last.
 * A zext_*_new_in that was refused does not call it.
 *
 * A stream supervisor, a replay publisher, a replay subscriber, an instance
 * keyer and a message payload keep what grows with their shape in storage of
 * the program's too, and the rest in the library's memory. The storage may
 * start at any address and hold anything; as many bytes as the object's
 * zext_*_storage_size answers hold it, and fewer are refused with Z_EINVAL. It
 * is free once the object's zext_*_drop has returned, and at once where the
 * call that was to make the object was refused.
 *
 * A REPLAY SUBSCRIBER IS THE EXCEPTION to both. Its storage is free only once
 * the drop of the subscriber's closure has run, which may be after
 * zext_replay_subscriber_drop has returned, and after a refused
 * zext_replay_subscriber_new_in too (zext/replay.h). The places of its queries
 * lie in that storage, and a query's callback under way may read its place
 * until then. Release or give the storage again in the closure's drop, or after
 * it ran, and never because one of these calls returned.
 *
 * THREADS THAT END. Two things are not supported: ending a thread from outside
 * while it is in a call of this library (pthread_cancel, TerminateThread), and
 * ending, in a callback or in a closure's drop, the thread it runs on
 * (pthread_exit, ExitThread). After either, the last drop of a closure may never
 * be called.
 *
 * An options struct's *_default writes the library's defaults no further than
 * struct_size, leaving struct_size and the program's bytes past the library's
 * struct as they were, and writes nothing for a struct_size short of the
 * base: zero the struct and set struct_size before asking for the defaults,
 * e.g. zext_e2e_sender_options_t o = {.struct_size = sizeof o}; so a field
 * this library does not have reads as unset. A function that takes options
 * reads them under the rule above.
 *
 * STABLE AND EXPERIMENTAL. A function is Stable unless its text says
 * Experimental, and so are the types and the constants it takes: under one ABI
 * major (zext_library_get_version_info) a later library keeps each as it is and
 * only adds, a field at the end of a sized struct, a constant, a function. What
 * says Experimental may change or go in any revision.
 *
 * NEW CONSTANTS. A later library may hand a program a constant its header does
 * not name (a phase, an outcome, a kind). Where the text of the constant does
 * not say how to read one, it is none of those the header names, and no
 * success.
 */

#ifndef ZEXT_H
#define ZEXT_H

#include "zext/api.h"
#include "zext/errors.h"
#include "zext/version.h"
#include "zext/handles.h"
#include "zext/open_table.h"
#include "zext/config.h"
#include "zext/session.h"
#include "zext/links.h"
#include "zext/behaviours.h"
#include "zext/transport.h"
#include "zext/report.h"
#include "zext/routing.h"
#include "zext/publication.h"
#include "zext/memory.h"
#include "zext/node.h"
#include "zext/e2e.h"
#include "zext/transfer.h"
#include "zext/transfer_endpoint.h"
#include "zext/replay.h"
#include "zext/catalog.h"
#include "zext/payload.h"

#endif /* ZEXT_H */
