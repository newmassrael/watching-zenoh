/*
 * SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
 * SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
 *
 * zext_spi.h -- the interface between this library's core and a library of
 * the doors of the additional features built apart from it
 * (docs/capi-pico-additional-library.md). Such a library includes this
 * header after zenoh-pico.h; a program does not, and zext.h does not include
 * it (rule H3 of docs/design/zext-conventions.md), since a program is party to
 * the ABI major and the revision of zext/version.h alone (rule V2).
 */

#ifndef ZEXT_SPI_H
#define ZEXT_SPI_H

#include "zext/version.h"

/* The version of the extension interface (zext_interface_version,
 * zext_interface_major_1, zext_additional_interface). The major moves when a
 * function or a field changes meaning or goes, the minor when one is added,
 * a field always at the end of its struct: a caller written against major M
 * and minor N runs over a library of major M and minor N or later. */
#define ZEXT_INTERFACE_MAJOR 1
#define ZEXT_INTERFACE_MINOR 4

#endif /* ZEXT_SPI_H */
