/*
 * SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
 * SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
 *
 * The widths, the layout and the tick rate src/lib.rs states, held against the kernel's headers under
 * the FreeRTOSConfig.h the image is built with. A config of another tick width would fill
 * TimeOut_t in another shape, and the clock over it would read a wrong time with nothing failing.
 * No code comes of this file.
 */
#include <stddef.h>
#include <stdint.h>

#include "FreeRTOS.h"
#include "task.h"

_Static_assert( sizeof( BaseType_t ) == sizeof( int32_t ), "freertos-sys declares BaseType_t as i32" );
_Static_assert( sizeof( TickType_t ) == sizeof( uint32_t ),
                "freertos-sys declares TickType_t as u32: set configTICK_TYPE_WIDTH_IN_BITS to TICK_TYPE_WIDTH_32_BITS" );
_Static_assert( configTICK_RATE_HZ == WZ_TICK_RATE_HZ, "freertos-sys hands Rust another TICK_RATE_HZ" );
_Static_assert( offsetof( TimeOut_t, xOverflowCount ) == 0, "freertos-sys TimeOut_t: xOverflowCount" );
_Static_assert( offsetof( TimeOut_t, xTimeOnEntering ) == 4, "freertos-sys TimeOut_t: xTimeOnEntering" );
_Static_assert( sizeof( TimeOut_t ) == 8, "freertos-sys TimeOut_t: size" );
