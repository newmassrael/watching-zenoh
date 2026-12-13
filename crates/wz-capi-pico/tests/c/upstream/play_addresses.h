/*
 * SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
 * SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
 *
 * What the units beside a zenoh-pico program share of the addresses of its play (play_addresses.c).
 */

#ifndef WZ_PLAY_ADDRESSES_H
#define WZ_PLAY_ADDRESSES_H

#ifdef __cplusplus
extern "C" {
#endif

/* `value` with each address the program's text names replaced by the play's own, in storage the caller
 * frees; NULL where nothing of it is replaced. */
char *wz_play_own(const char *value);

#ifdef __cplusplus
}
#endif

#endif
