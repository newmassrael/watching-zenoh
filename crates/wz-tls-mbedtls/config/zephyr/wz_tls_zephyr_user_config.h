/* SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
 * SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
 *
 * Read by Mbed TLS after Zephyr's own configuration (CONFIG_MBEDTLS_USER_CONFIG_FILE), in every
 * Zephyr image that carries the secure channel of decision D9 (docs/session-lifecycle-intent.md):
 * the kit's fit image and the fixed client built with CONFIG_WZ_TLS. An image adds this directory
 * to the include path of Mbed TLS's interface library (`mbedtls_iface`).
 *
 * Zephyr's configuration defines the X.509 creation core only beside the CSR writer
 * (zephyr/modules/mbedtls/configs/config-mbedtls.h), and the certificate writer needs it too:
 * without this definition a build with CONFIG_MBEDTLS_X509_CRT_WRITE_C stops on Mbed TLS's own
 * prerequisite check. The device writes its own self-signed certificate, so it is needed.
 */

#ifndef WZ_TLS_ZEPHYR_USER_CONFIG_H
#define WZ_TLS_ZEPHYR_USER_CONFIG_H

#if defined(MBEDTLS_X509_CRT_WRITE_C) && !defined(MBEDTLS_X509_CREATE_C)
#define MBEDTLS_X509_CREATE_C
#endif

/* The host name a dial names goes into its hello, as on every other profile
 * (wz_tls_mbedtls_config.h): Zephyr's configuration leaves it out unless an image asks. */
#if defined(MBEDTLS_X509_CRT_PARSE_C) && !defined(MBEDTLS_SSL_SERVER_NAME_INDICATION)
#define MBEDTLS_SSL_SERVER_NAME_INDICATION
#endif

#endif /* WZ_TLS_ZEPHYR_USER_CONFIG_H */
