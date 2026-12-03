/*
 * SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
 * SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
 *
 * getopt for MSVC, which has no <getopt.h>: zenoh-pico's TLS examples include it before <unistd.h>.
 * The call and its globals are those of this directory's unistd.h, which every Unix example includes
 * too, so there is one definition of them in a program whichever header comes first.
 */

#ifndef WZ_UPSTREAM_HARNESS_GETOPT_H
#define WZ_UPSTREAM_HARNESS_GETOPT_H

#include "unistd.h"

#endif /* WZ_UPSTREAM_HARNESS_GETOPT_H */
