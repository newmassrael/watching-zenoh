/*
 * SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
 * SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
 *
 * configTICK_RATE_HZ as the compiler works it out, written into its assembly for tick_rate.rs to
 * read. The macro is an expression over the kernel's types, which nothing but a C compiler reads.
 * It is compiled for a host too, where the kernel's port is not, so it takes the config alone;
 * abi_check.c holds what it read against the kernel's own headers. No image holds this file.
 */
#include <stdint.h>

typedef uint32_t TickType_t;

#include "FreeRTOSConfig.h"

void wz_tick_rate_probe( void );

void wz_tick_rate_probe( void )
{
    __asm__ volatile ( "\n.ascii \"wz_tick_rate_hz=%c0;\"" : : "i" ( ( long long ) ( configTICK_RATE_HZ ) ) );
}
