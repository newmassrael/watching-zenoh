/* SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
 * SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
 *
 * zephyr-app C entry — the Zephyr half of the Path-B integration. Zephyr boots,
 * owns the vector table + the systick, and runs `main()` on the main thread;
 * `main()` hands that thread to the wz Rust staticlib (`wz_app_main`), which
 * hosts CoopRuntime<ZephyrClock> (the cooperative single-task profile).
 *
 * The seams the Rust side calls through (printk, k_msleep, irq_lock, the
 * board's random source and wall clock) are shared by every wz Zephyr image and
 * live in deploy/zephyr-common/wz_board_hooks.c, not here.
 *
 * The CI verdict is the `ZEPHYR-WZ PASS` console sentinel under a QEMU timeout
 * (Zephyr-idiomatic console-regex pass, like twister) — there is no semihosting
 * exit on this board's qemu launch.
 */

#include <errno.h>

#include <zephyr/kernel.h>
#include <zephyr/sys/printk.h>
#ifdef CONFIG_WZ_APP_SEND_WAIT
#include <zephyr/net/net_pkt.h>

/* In the Rust staticlib: one datagram offered to the stack through the profile's datagram socket.
 * 0 = the stack took it, an errno = it refused it with that, -1 = no socket. */
extern int wz_app_offer_datagram(void);

/* A send that may not wait holds its thread for no wait of the stack's own. With every TX packet
 * taken, the datagram is refused with ENOBUFS within the tick the call began in; a stack that
 * allocates the packet with its own wait (net_context.c, PKT_WAIT_TIME) returns a second later.
 * CONTROL: the same send is taken before the packets are, and after they are given back. */
static int send_wait_main(void)
{
	static struct net_pkt *taken[CONFIG_NET_PKT_TX_COUNT + 1];
	size_t count = 0;
	int64_t began;
	int64_t held;
	int before;
	int refused;
	int after;

	before = wz_app_offer_datagram();
	/* The stack's threads deliver that datagram and free its packet. */
	k_msleep(100);
	while (count < ARRAY_SIZE(taken) && (taken[count] = net_pkt_alloc(K_NO_WAIT)) != NULL) {
		count++;
	}

	began = k_uptime_ticks();
	refused = wz_app_offer_datagram();
	held = k_uptime_ticks() - began;

	for (size_t i = 0; i < count; i++) {
		net_pkt_unref(taken[i]);
	}
	after = wz_app_offer_datagram();

	printk("wz: took %u of %u TX packets; a send before %d, with none left %d (held %u ms), "
	       "after %d\n",
	       (unsigned int)count, (unsigned int)CONFIG_NET_PKT_TX_COUNT, before, refused,
	       (unsigned int)k_ticks_to_ms_floor64(held), after);
	return before == 0 && count == CONFIG_NET_PKT_TX_COUNT && refused == ENOBUFS && held <= 1 &&
			       after == 0
		       ? 0
		       : 1;
}
#endif

/* Implemented in the wz Rust staticlib (libwz_zephyr_app.a). Returns 0 = PASS. */
extern int wz_app_main(void);

/* wz_board_hooks.c: set the realtime clock to this build's instant. */
extern int wz_board_set_boot_clock(void);

int main(void)
{
#ifdef CONFIG_WZ_APP_SEND_WAIT
	printk("ZEPHYR-WZ-SEND %s\n", send_wait_main() == 0 ? "PASS" : "FAIL");
	return 0;
#endif
	printk("zephyr-app: boot ok; entering wz_app_main\n");

	/* The board's clock, set once at boot as an SNTP sync would set it. */
	if (wz_board_set_boot_clock() != 0) {
		printk("ZEPHYR-WZ FAIL rc=-1 (the board could not set its clock)\n");
		return 0;
	}

	int rc = wz_app_main();
	if (rc == 0) {
		printk("ZEPHYR-WZ PASS\n");
	} else {
		printk("ZEPHYR-WZ FAIL rc=%d\n", rc);
	}
	return 0;
}
