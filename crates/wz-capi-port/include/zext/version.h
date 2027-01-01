/*
 * SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
 * SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
 *
 * zext/version.h -- which library a program runs on: its ABI major, its
 * revision, the layout of the structs a program allocates and the
 * capabilities it was built with; and the build's conformance digest. The
 * interface between the library's core and a library of the additional
 * features is in zext_spi.h, which a program does not include.
 *
 * Part of zext.h, whose opening comment states the rules every declaration
 * here follows; a program includes zext.h after zenoh-pico.h.
 */

#ifndef INCLUDE_ZEXT_VERSION_H
#define INCLUDE_ZEXT_VERSION_H

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

#include "api.h"
#include "errors.h"
#include "revision.h"

#ifdef __cplusplus
extern "C" {
#endif

/* ================================================ constants
 *
 * THE VERSION. A program sees two numbers of this
 * library and no other.
 *
 * ZEXT_ABI_MAJOR names the library's file where its package gives no
 * product version: <name>-<major>.dll on Windows, the SONAME
 * lib<name>.so.<major> elsewhere; a Windows package that gives one names the DLL by it instead
 * (<name>-<major>.dll, before 1.0 <name>-0_<minor>.dll), and this major
 * stays the check of compatibility. A library of a new major is a new file,
 * which can be installed beside the old one. What moves it is a function or a
 * constant that goes, a constant of another value, a parameter or a return of
 * another type, and a struct whose members move or whose size changes, but for
 * a member added at the end of a struct with a struct_size: a struct with none
 * keeps its size. A default of the library, what it does where the program
 * states nothing, is not moved within a major either. Before 1.0 the name of a
 * Windows package's file moves with every minor of the product whether or not
 * this major does, so a program finds a new file there with the same major,
 * which runs it as the old one did. Within one major the functions a build of
 * a capability exports never shrink: a function, once exported, stays
 * exported by every later revision's build of that capability.
 *
 * ZEXT_ABI_REVISION is one integer that moves with every addition to the
 * zext surface and every change of it, and never moves back; it does not
 * restart when the major moves. A function, a member or a constant says the
 * revision it arrived in ("since revision N"),
 * so a program that needs it tests one number: #if ZEXT_ABI_REVISION >= N at
 * compile time, info.revision >= N at run time.
 *
 * Both are what the program was compiled against. What it runs on is
 * answered by zext_library_get_version_info, below, whose description gives
 * the check a program makes at start-up.
 *
 * zext/revision.h, which this header includes, defines both. */

/* THE LAYOUT. A switch of zenoh-pico's that changes the size of a struct a
 * program allocates makes the library one configuration of the header among
 * several, and a program runs only on a library of the configuration it was
 * compiled against. zext_version_info_t's layout holds one bit per such switch
 * the library was built with, and one for a 64-bit pointer. Since revision
 * @abi-revision(zext-final-form). */
typedef uint32_t zext_layout_t;
#define ZEXT_LAYOUT_MULTI_THREAD ((zext_layout_t)1u << 0)
#define ZEXT_LAYOUT_UNSTABLE_API ((zext_layout_t)1u << 1)
#define ZEXT_LAYOUT_LOCAL_SUBSCRIBER ((zext_layout_t)1u << 2)
#define ZEXT_LAYOUT_LOCAL_QUERYABLE ((zext_layout_t)1u << 3)
#define ZEXT_LAYOUT_ADMIN_SPACE ((zext_layout_t)1u << 4)
#define ZEXT_LAYOUT_POINTER_64 ((zext_layout_t)1u << 5)

/* The layout of the header this program is compiled against: the bits
 * above, read from the zenoh-pico config.h it includes and from the width of
 * its pointers. ZEXT_LAYOUT is what a library of the same configuration
 * answers. The ZEXT_LAYOUT_HEADER_* parts exist only to build it. Since revision
 * @abi-revision(zext-final-form). */
#if defined(Z_FEATURE_MULTI_THREAD) && Z_FEATURE_MULTI_THREAD == 1
#define ZEXT_LAYOUT_HEADER_MULTI_THREAD ZEXT_LAYOUT_MULTI_THREAD
#else
#define ZEXT_LAYOUT_HEADER_MULTI_THREAD ((zext_layout_t)0)
#endif
#if defined(Z_FEATURE_UNSTABLE_API)
#define ZEXT_LAYOUT_HEADER_UNSTABLE_API ZEXT_LAYOUT_UNSTABLE_API
#else
#define ZEXT_LAYOUT_HEADER_UNSTABLE_API ((zext_layout_t)0)
#endif
#if defined(Z_FEATURE_LOCAL_SUBSCRIBER) && Z_FEATURE_LOCAL_SUBSCRIBER == 1
#define ZEXT_LAYOUT_HEADER_LOCAL_SUBSCRIBER ZEXT_LAYOUT_LOCAL_SUBSCRIBER
#else
#define ZEXT_LAYOUT_HEADER_LOCAL_SUBSCRIBER ((zext_layout_t)0)
#endif
#if defined(Z_FEATURE_LOCAL_QUERYABLE) && Z_FEATURE_LOCAL_QUERYABLE == 1
#define ZEXT_LAYOUT_HEADER_LOCAL_QUERYABLE ZEXT_LAYOUT_LOCAL_QUERYABLE
#else
#define ZEXT_LAYOUT_HEADER_LOCAL_QUERYABLE ((zext_layout_t)0)
#endif
#if defined(Z_FEATURE_ADMIN_SPACE) && Z_FEATURE_ADMIN_SPACE == 1
#define ZEXT_LAYOUT_HEADER_ADMIN_SPACE ZEXT_LAYOUT_ADMIN_SPACE
#else
#define ZEXT_LAYOUT_HEADER_ADMIN_SPACE ((zext_layout_t)0)
#endif
#if UINTPTR_MAX > 0xFFFFFFFFu
#define ZEXT_LAYOUT_HEADER_POINTER_64 ZEXT_LAYOUT_POINTER_64
#else
#define ZEXT_LAYOUT_HEADER_POINTER_64 ((zext_layout_t)0)
#endif
#define ZEXT_LAYOUT                                                          \
    ((zext_layout_t)(ZEXT_LAYOUT_HEADER_MULTI_THREAD |                      \
                     ZEXT_LAYOUT_HEADER_UNSTABLE_API |                      \
                     ZEXT_LAYOUT_HEADER_LOCAL_SUBSCRIBER |                  \
                     ZEXT_LAYOUT_HEADER_LOCAL_QUERYABLE |                   \
                     ZEXT_LAYOUT_HEADER_ADMIN_SPACE |                       \
                     ZEXT_LAYOUT_HEADER_POINTER_64))

/* THE CAPABILITIES. Each capability of the library has a stable
 * id, declared in every build whatever the build has: an id is a
 * constant and costs nothing in the library. An id is never reused and never
 * renumbered; a new capability takes the next number. 0 is no capability.
 * zext_capability_present answers whether the library a program runs on was
 * built with one. Since revision @abi-revision(zext-final-form).
 *
 * A capability whose behaviour every build came to have is retired: its
 * constant is gone, its id is never given again, and zext_capability_present
 * answers false for it, as for any id it does not know. zext/revision.h
 * defines every id and lists the retired ones, each with the revision that
 * retired it. */
typedef uint32_t zext_capability_t;

/* ================================================ types */

/* Which library this is, as zext_library_get_version_info writes it. 24 bytes
 * on a 64-bit target, 16 on a 32-bit one. Since revision
 * @abi-revision(zext-final-form).
 *
 *   abi_major  the library's ABI major (ZEXT_ABI_MAJOR of its header)
 *   revision   the library's revision (ZEXT_ABI_REVISION of its header)
 *   layout     the ZEXT_LAYOUT_* bits of the library's configuration
 *   reserved   zero */
typedef struct zext_version_info_t {
    size_t struct_size;
    uint32_t abi_major;
    uint32_t revision;
    zext_layout_t layout;
#if SIZE_MAX > 0xFFFFFFFFu
    uint8_t reserved[4]; /* zero */
#endif
} zext_version_info_t;

/* ================================================ functions */

/* Which library the program runs on, written into out, whose struct_size the
 * program has set (zext.h, SIZED STRUCTS). Exported by every build of the
 * library, whatever its capabilities, so a program can always ask. Since
 * revision @abi-revision(names-of-the-getters).
 *
 * The check a program makes at start-up, before any other call of this
 * library:
 *
 *     zext_version_info_t info = {.struct_size = sizeof info};
 *     if (zext_library_get_version_info(&info) != Z_OK
 *         || info.abi_major != ZEXT_ABI_MAJOR
 *         || info.revision < ZEXT_ABI_REVISION
 *         || info.layout != ZEXT_LAYOUT) {
 *         ... the library is not one this program was built for: stop ...
 *     }
 *
 * The header says what the program was compiled against and only this call
 * says what it runs on: a library of an older revision may lack a function or
 * a member the header declares, and a library of another configuration lays
 * the program's structs out otherwise, which turns the first sized call into a
 * crash rather than an error. A library of a later revision than the header
 * answers every function and member the header declares, as the header
 * declares it.
 *
 * Z_OK; ZEXT_ERR_NULL for a NULL out; Z_EINVAL for a struct_size short of
 * the base, nothing written. */
ZEXT_API z_result_t ZEXT_CALL
zext_library_get_version_info(zext_version_info_t *out);

/* Whether the library was built with the capability cap (a ZEXT_CAP_*). An
 * id this library does not know, 0 among them, answers false. A program that
 * a library of several builds may run under asks before it calls a function of
 * a capability, where a program that links one known build names the
 * capability's ZEXT_FEATURE_* macro at compile time instead. In a build with
 * the capability-query capability (off in the MCU presets, on in the host
 * profiles that carry the extension functions). Since revision
 * @abi-revision(zext-final-form). */
#if defined(ZEXT_FEATURE_CAPABILITY_QUERY) && ZEXT_FEATURE_CAPABILITY_QUERY == 1
ZEXT_API bool ZEXT_CALL zext_capability_present(zext_capability_t cap);
#endif

/* The conformance digest of this build, read from the configuration it
 * was built with: "sha256:" and 64 lowercase hex digits, NUL-terminated and
 * static. It is the digest of the conformance statement of the configuration
 * the library was built with (build-statement.json in a package: every
 * capability of the ABI and whether the build has it, every limit and policy
 * value), so a
 * tester holding a statement can tell whether this library is that build.
 * In a build with the conformance-digest capability (on in a build that
 * names nothing, off in the zenoh-pico preset). Since revision
 * @abi-revision(names-of-the-getters). */
#if defined(ZEXT_FEATURE_CONFORMANCE_DIGEST) && ZEXT_FEATURE_CONFORMANCE_DIGEST == 1
ZEXT_API const char *ZEXT_CALL zext_library_get_conformance_digest(void);
#endif

/* The type of each function above, for a program that looks the function up in
 * a library it loads itself (GetProcAddress, dlsym): declared in every build,
 * as a type is. Since revision @abi-revision(zext-final-form). */
typedef z_result_t (ZEXT_CALL *zext_pfn_library_get_version_info_t)(
    zext_version_info_t *out);
typedef bool (ZEXT_CALL *zext_pfn_capability_present_t)(zext_capability_t cap);
typedef const char *(ZEXT_CALL *zext_pfn_library_get_conformance_digest_t)(void);

#ifdef __cplusplus
}
#endif

#endif /* INCLUDE_ZEXT_VERSION_H */
