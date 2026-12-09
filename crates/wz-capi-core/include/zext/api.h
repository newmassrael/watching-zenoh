/*
 * SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
 * SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
 *
 * zext/api.h -- the two marks every function of this library is declared with,
 * ZEXT_API <ret> ZEXT_CALL zext_X(...), and every function type that crosses
 * the ABI with ZEXT_CALL: each zext_pfn_X_t, and each function the program
 * hands the library (a closure's call, a vtable member such as
 * zext_transport_t's, a zext_*_fn, a function parameter).
 *
 * ZEXT_API is __declspec(dllimport) on Windows, where a program reaches the
 * library in its DLL: the compiler calls a function through the import address
 * table, with no stub the linker adds, and a function has one address in every
 * module. It is empty elsewhere, where a program calls a shared library's
 * functions through the PLT whatever their declaration says. The library's
 * own build needs no mark: its functions are written in Rust, whose compiler
 * exports them, and no C file of the library defines one. zenoh-pico
 * marks none of its functions, since its Windows DLL exports every symbol of
 * its build (its CMake build sets CMAKE_WINDOWS_EXPORT_ALL_SYMBOLS) and a
 * program reaches them through the linker's stubs. A program that links the library statically
 * defines ZEXT_API empty before it includes zext.h.
 *
 * ZEXT_CALL is __cdecl on 32-bit x86 Windows, the convention the functions are
 * compiled with and the library calls the program's functions with (Rust's
 * extern "C" there), so a program whose default convention is another (/Gz,
 * /Gr, /Gv) still calls the functions as they are compiled, and a function of
 * another convention handed to the library, or given to a zext_pfn_X_t, does
 * not compile. Every other target has one C convention, and ZEXT_CALL
 * is empty there.
 */

#ifndef INCLUDE_ZEXT_API_H
#define INCLUDE_ZEXT_API_H

/* The mark every function is declared with: __declspec(dllimport) on Windows,
 * empty elsewhere. A program that links the library statically defines it
 * empty before it includes zext.h. */
#ifndef ZEXT_API
#if defined(_WIN32)
#define ZEXT_API __declspec(dllimport)
#else
#define ZEXT_API
#endif
#endif

/* The calling convention of every function of the library and of every
 * function the program hands it: __cdecl on 32-bit x86 Windows, empty
 * elsewhere. */
#if defined(_WIN32) && (defined(_M_IX86) || defined(__i386__))
#define ZEXT_CALL __cdecl
#else
#define ZEXT_CALL
#endif

#endif /* INCLUDE_ZEXT_API_H */
