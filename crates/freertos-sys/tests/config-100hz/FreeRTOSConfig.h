/*
 * SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
 * SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
 *
 * The reference config at another tick rate, for tests/tick_rate.rs.
 */
#include "../../port/cross-test/FreeRTOSConfig.h"

#undef configTICK_RATE_HZ
#define configTICK_RATE_HZ                       ( ( TickType_t ) 100 )
