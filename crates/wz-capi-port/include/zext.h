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
 * struct as it was when it took its size, or as its own text says) with
 * Z_EINVAL, writing nothing; and it refuses a struct read from the program
 * that is longer than the library's and sets a byte past it with
 * ZEXT_ERR_UNSUPPORTED.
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
 * major (zext_version_info) a later library keeps each as it is and only adds,
 * a field at the end of a sized struct, a constant, a function. What says
 * Experimental may change or go in any revision.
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
#include "zext/config.h"
#include "zext/session.h"
#include "zext/links.h"
#include "zext/transport.h"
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
