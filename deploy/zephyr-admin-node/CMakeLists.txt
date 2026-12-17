# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
#
# zephyr-admin-node -- a wz node a zenoh host reconfigures at runtime, as a Zephyr
# application. Path B, like deploy/zephyr-app: Zephyr compiles the kernel, cargo
# emits the wz Rust staticlib, Zephyr's final image link joins them.
# `west build -b <board> deploy/zephyr-admin-node` is the entry point.
#
# The board is an ARGUMENT. The Rust target triple, the tick rate and the random
# source come from the board's Kconfig (deploy/zephyr-common/wz_zephyr_board.cmake),
# the node's address and identity from the board's network interface at run time
# (Zephyr's stack) or from the board's Kconfig (the lwIP backend, which has no
# Zephyr interface to ask), and the network stack from CONFIG_WZ_NET_BACKEND_*. What
# only one board needs is in boards/<board>.conf.

cmake_minimum_required(VERSION 3.20.0)
# The CYT4BF's Zephyr drivers over the wz crates: their devicetree bindings must be on the
# search path before Zephyr reads the devicetree.
include(${CMAKE_CURRENT_SOURCE_DIR}/../zephyr-eth-wzmac/zeth.cmake)
find_package(Zephyr REQUIRED HINTS $ENV{ZEPHYR_BASE})
project(wz_zephyr_admin_node C)

include(${CMAKE_CURRENT_SOURCE_DIR}/../zephyr-common/wz_zephyr_board.cmake)

target_sources(app PRIVATE src/main.c)

# What the node's axes (the network stack, the role, the memory profile) build the crate with:
# generated from deploy/wz-config.toml with the axes' Kconfig (Kconfig.axes). What the board and
# its drivers add is stated below.
include(${CMAKE_CURRENT_SOURCE_DIR}/wz_axes.cmake)
set(backend_feature ${wz_axes_features})
set(no_default_features ${wz_axes_no_default_features})
# The batch the node's sessions negotiate (CONFIG_WZ_BATCH_BYTES), which sizes its receive and frame
# buffers: the Rust side reads it when it compiles.
set(backend_env WZ_BATCH_BYTES=${CONFIG_WZ_BATCH_BYTES})
# The rows each record of the lifecycle monitor's decisions keeps on the fixed-memory profile
# (CONFIG_WZ_DECISION_ROWS): the Rust side sizes the rings by it when it compiles.
if(CONFIG_WZ_FIXED_MEMORY)
  list(APPEND backend_env WZ_DECISION_ROWS=${CONFIG_WZ_DECISION_ROWS})
endif()

# The channel library every sealed link is made with: its C side is compiled here, against Zephyr's
# own Mbed TLS (the crate is built without its `vendored`), and the calls into it a session makes
# whatever seals it are the Rust side's to find at the image link. A macro, so that it adds to the
# caller's `backend_undefined`.
macro(wz_channel_library)
  # The arena Mbed TLS allocates from, which the node reports the peak of as a share of.
  list(APPEND backend_env WZ_TLS_ARENA_BYTES=${CONFIG_MBEDTLS_HEAP_SIZE})
  set(tls_src ${CMAKE_CURRENT_SOURCE_DIR}/../../crates/wz-tls-mbedtls)
  target_sources(app PRIVATE ${tls_src}/csrc/wz_tls.c)
  target_include_directories(app PRIVATE ${tls_src}/csrc)
  target_include_directories(mbedtls_iface INTERFACE ${tls_src}/config/zephyr)
  list(APPEND backend_undefined
    wz_tls_start wz_tls_arena_peak
    wz_tls_session_set_io_ctx wz_tls_session_handshake wz_tls_session_write wz_tls_session_read
    wz_tls_session_pending wz_tls_session_close_notify wz_tls_session_free)
endmacro()

# The secure channel (decision D9 of docs/session-lifecycle-intent.md): the channel library, and the
# stream calls and the certificate's calls. The client that dials with it and the admin node that
# accepts with it both name them.
macro(wz_secure_channel)
  wz_channel_library()
  list(APPEND backend_undefined
    connect send recv getpeername shutdown setsockopt
    wz_tls_arena_peak_reset
    wz_tls_identity_generate wz_tls_identity_zid wz_tls_identity_cert wz_tls_identity_free
    wz_tls_session_open wz_tls_session_peer_zid wz_tls_session_suite)
endmacro()

# The client's `dtls/` link: the channel library compiled with its pre-shared keys and its DTLS
# (`WZ_TLS_PSK`, `WZ_TLS_DTLS`, which the crate's build defines on a host), and the calls that open
# and time a session over datagrams. The datagrams themselves are the sockets' calls named below.
macro(wz_datagram_channel)
  wz_channel_library()
  target_compile_definitions(app PRIVATE WZ_TLS_PSK=1 WZ_TLS_DTLS=1)
  list(APPEND backend_undefined wz_tls_dtls_open_psk wz_tls_dtls_timer_ms wz_tls_dtls_payload_max)
endmacro()

if(CONFIG_WZ_NET_BACKEND_ZEPHYR_SOCKETS)
  # The POSIX socket layer the sockets seam calls (`zephyr_sys::socket`), the socket hooks, and
  # the two board hooks that read the interface (wz_board_hooks.c): the node's own address, of the
  # family the image chose for it (IPv4, IPv6, or IPv6 on a stack with both), and its zid.
  wz_node_address_hooks(node_address_hooks)
  set(backend_undefined
    socket bind getsockname sendto recvfrom poll close
    ${WZ_SOCKET_HOOKS}
    ${node_address_hooks} wzApplicationGetZid)

  # The runtime takes no interrupt lock (CONFIG_WZ_SINGLE_CONTEXT): only the node's thread calls into it.
  if(CONFIG_WZ_SINGLE_CONTEXT)
    list(APPEND backend_feature single-context)
  endif()

  # A Request may carry a Put or a Del, as zenoh-pico's decoder takes it (CONFIG_WZ_REQUEST_PUT_DEL).
  if(CONFIG_WZ_REQUEST_PUT_DEL)
    list(APPEND backend_feature request-put-del)
  endif()

  # The Open body's initial sequence number as a compact function of the two zids
  # (CONFIG_WZ_INITIAL_SN_COMPACT), without the Keccak permutation of zenoh's own derivation.
  if(CONFIG_WZ_INITIAL_SN_COMPACT)
    list(APPEND backend_feature initial-sn-compact)
  endif()

  # The admin node on the fixed-memory profile (its features come with the axes): it takes a
  # session only through the secure channel, and the zids that may command each lifecycle verb are
  # stated here, once, as texts the Rust side reads when it compiles (a text that is no list of
  # lowercase hex zids does not build).
  if(CONFIG_WZ_FIXED_MEMORY AND NOT CONFIG_WZ_ROLE_CLIENT)
    if(NOT CONFIG_WZ_TLS)
      message(FATAL_ERROR "wz: the admin node over Zephyr's sockets takes a session only through "
                          "the secure channel: it needs CONFIG_WZ_TLS (overlays/qemu_admin_fixed_tls.conf).")
    endif()
    wz_secure_channel()
    # The listening half of the stream calls (`bind` is named above), and the channel library's
    # ES256 and random generator, which verify the sealed commands the verbs are sent and draw the
    # echo of each start (decisions D17 and D25), and its signature under the node's own key, which
    # seals the replies to them (decision D21).
    list(APPEND backend_undefined listen accept wz_tls_es256_verify wz_tls_random
      wz_tls_identity_es256_point wz_tls_identity_es256_sign)
    list(APPEND backend_env
      WZ_COMMANDERS_OPEN=${CONFIG_WZ_COMMANDERS_OPEN}
      WZ_COMMANDERS_CLOSE=${CONFIG_WZ_COMMANDERS_CLOSE}
      WZ_COMMANDERS_RESET=${CONFIG_WZ_COMMANDERS_RESET}
      WZ_COMMANDERS_STATUS=${CONFIG_WZ_COMMANDERS_STATUS}
      WZ_PEER_NODE_ZID=${CONFIG_WZ_PEER_NODE_ZID}
      WZ_PEER_NODE_LOCATOR=${CONFIG_WZ_PEER_NODE_LOCATOR})
  endif()

  # The client node (its features come with the axes): the router it dials is stated here, once,
  # as a constant the Rust side checks when it compiles.
  if(CONFIG_WZ_ROLE_CLIENT)
    list(APPEND backend_env WZ_CLIENT_ENDPOINT=${CONFIG_WZ_CLIENT_ENDPOINT})
    # How long the link may sleep when nothing is due (0: the tick), and whether one send window is
    # one datagram. The client is the slot profile's whichever way its storage is given (a static
    # of the image, or a block of the kernel heap: CONFIG_WZ_STORAGE_HEAP), and the slot stack's
    # link is the one it has.
    if(CONFIG_WZ_FIXED_MEMORY OR CONFIG_WZ_STORAGE_HEAP)
      list(APPEND backend_env WZ_IDLE_WAIT_MS=${CONFIG_WZ_IDLE_WAIT_MS})
      # The client subscribes (CONFIG_WZ_SUBSCRIBE): the declaration of a subscriber and the
      # registry that keeps the latest sample of each.
      if(CONFIG_WZ_SUBSCRIBE)
        list(APPEND backend_feature subscribe)
      endif()
      if(CONFIG_WZ_TX_BATCHING)
        list(APPEND backend_feature batching)
      endif()
      # The client asks (the getter every slot-profile node shares): the query, how many times and
      # how, stated here once as constants the Rust side checks when it compiles.
      # The client dials over the secure channel (decision D9): the channel's C side is compiled
      # here, against Zephyr's own Mbed TLS (the crate is built without its `vendored`), and the
      # stream calls and the channel's calls are the Rust side's to find at the image link.
      if(CONFIG_WZ_TLS)
        list(APPEND backend_feature tls)
        wz_secure_channel()
      endif()
      # The client dials over `dtls/` with the pre-shared key the build states, which the Rust side
      # reads when it compiles.
      if(CONFIG_WZ_DTLS)
        list(APPEND backend_feature dtls)
        wz_datagram_channel()
        list(APPEND backend_env
          WZ_DTLS_PSK_KEY=${CONFIG_WZ_DTLS_PSK_KEY}
          WZ_DTLS_PSK_IDENTITY=${CONFIG_WZ_DTLS_PSK_IDENTITY})
      endif()
      if(CONFIG_WZ_GET)
        list(APPEND backend_feature get)
        list(APPEND backend_env
          WZ_GET_KEY=${CONFIG_WZ_GET_KEY}
          WZ_GET_COUNT=${CONFIG_WZ_GET_COUNT}
          WZ_GET_WARMUP=${CONFIG_WZ_GET_WARMUP}
          WZ_GET_INFLIGHT=${CONFIG_WZ_GET_INFLIGHT}
          WZ_GET_TIMEOUT_MS=${CONFIG_WZ_GET_TIMEOUT_MS})
      endif()
    endif()
  endif()

  # The CYT4BF's ETH0 under Zephyr's own stack: the Ethernet driver over the wz MAC crate
  # and the TRNG as the entropy device (overlays/t2g_zeth.overlay states both). The
  # board's pieces they call are the ones the lwIP backend compiles below.
  if(CONFIG_WZ_ZETH)
    wz_zeth_driver()
    list(APPEND backend_feature mac-cyt4bf zeth-driver)
    set(pdl_src ${ZEPHYR_HAL_INFINEON_MODULE_DIR}/mtb-pdl-cat1/drivers/source)
    target_sources(app PRIVATE
      src/trng_cat1c.c
      ${pdl_src}/cy_crypto_core_trng.c
      ${pdl_src}/cy_crypto_core_hw.c
      src/clock_cat1c.c)
    if(CONFIG_WZ_CYT4BF_PINS_T2G_LITE)
      target_sources(app PRIVATE boards/kit_t2g_b_h_lite/eth0_rmii_pins.c)
    else()
      message(FATAL_ERROR "wz: CONFIG_WZ_ZETH needs a pin routing (CONFIG_WZ_CYT4BF_PINS_*).")
    endif()
    list(APPEND backend_undefined
      wz_board_eth_pins_init wz_board_entropy_fill
      wz_zeth_open wz_zeth_transmit wz_zeth_receive wz_zeth_poll_link wz_zeth_link_up)
  endif()

elseif(CONFIG_WZ_NET_BACKEND_LWIP_MAC)
  set(backend_undefined "")

  if(CONFIG_WZ_MAC_CYT4BF)
    list(APPEND backend_feature mac-cyt4bf)
    # The chip's TRNG is the session's random source (CONFIG_WZ_ENTROPY_BOARD_HOOK,
    # selected by CONFIG_WZ_MAC_CYT4BF): Zephyr has no entropy driver for it, so the
    # PDL's TRNG driver is compiled here, from the module Zephyr already carries.
    set(pdl_src ${ZEPHYR_HAL_INFINEON_MODULE_DIR}/mtb-pdl-cat1/drivers/source)
    target_sources(app PRIVATE
      src/trng_cat1c.c
      ${pdl_src}/cy_crypto_core_trng.c
      ${pdl_src}/cy_crypto_core_hw.c)
    # The core clock the image checks at boot is read from the clock registers
    # (CONFIG_WZ_CORE_CLOCK_BOARD_HOOK, selected by CONFIG_WZ_MAC_CYT4BF) through the
    # PDL's sysclk driver, which Zephyr's HAL module already compiles for this family.
    target_sources(app PRIVATE src/clock_cat1c.c)
    if(CONFIG_WZ_CYT4BF_PINS_T2G_LITE)
      target_sources(app PRIVATE boards/kit_t2g_b_h_lite/eth0_rmii_pins.c)
    else()
      message(FATAL_ERROR "wz: CONFIG_WZ_MAC_CYT4BF needs a pin routing (CONFIG_WZ_CYT4BF_PINS_*).")
    endif()
    list(APPEND backend_undefined wz_board_eth_pins_init wz_board_entropy_fill)
    # The transmit pool the MAC reads in place. Its slots are in the non-cacheable
    # section, which only exists with CONFIG_NOCACHE_MEMORY (the board's conf turns
    # it on for the rings), so the build refuses the pool without it rather than
    # place the slots in cached memory.
    if(CONFIG_WZ_CYT4BF_TX_POOL)
      if(NOT CONFIG_NOCACHE_MEMORY)
        message(FATAL_ERROR "wz: CONFIG_WZ_CYT4BF_TX_POOL places its slots in the non-cacheable "
                            "section, which needs CONFIG_NOCACHE_MEMORY=y.")
      endif()
      list(APPEND backend_feature tx-pool)
    endif()
    # The receive pool the MAC's receive ring draws its buffers from, in the same
    # section for the same reason: the controller writes its slots and the board
    # invalidates no cache.
    if(CONFIG_WZ_CYT4BF_RX_POOL)
      if(NOT CONFIG_NOCACHE_MEMORY)
        message(FATAL_ERROR "wz: CONFIG_WZ_CYT4BF_RX_POOL places its slots in the non-cacheable "
                            "section, which needs CONFIG_NOCACHE_MEMORY=y.")
      endif()
      list(APPEND backend_feature rx-pool)
    endif()
    # The SPI master on the MikroBUS socket, which the SPI probe and the 10BASE-T1S
    # interface both use, and not together: both open SCB3. The refusal is made here and
    # not as a Kconfig dependency because an unmet dependency only turns the symbol off
    # with a warning, and the build would go on without the interface. The PDL's SCB
    # SPI and clock drivers are compiled by Zephyr's own HAL module once
    # CONFIG_USE_INFINEON_SPI is on (both select it), so only this image's thin driver
    # and the board's pin routing are added here.
    if(CONFIG_WZ_T2G_SPI_PROBE AND CONFIG_WZ_T1S)
      message(FATAL_ERROR "wz: CONFIG_WZ_T2G_SPI_PROBE and CONFIG_WZ_T1S both open SCB3; "
                          "a build has one of them (the 10BASE-T1S bring-up reads the chip's "
                          "identity itself and logs it).")
    endif()
    if(CONFIG_WZ_T2G_SPI_PROBE OR CONFIG_WZ_T1S)
      target_sources(app PRIVATE src/scb_spi.c)
      if(CONFIG_WZ_CYT4BF_PINS_T2G_LITE)
        target_sources(app PRIVATE boards/kit_t2g_b_h_lite/mikrobus_spi_pins.c)
      else()
        message(FATAL_ERROR "wz: the MikroBUS SPI master needs a pin routing (CONFIG_WZ_CYT4BF_PINS_*).")
      endif()
      list(APPEND backend_undefined
        wz_board_spi_pins_init wz_scb_spi_clock_claim wz_scb_spi_start wz_scb_spi_exchange)
    endif()
    if(CONFIG_WZ_T2G_SPI_PROBE)
      list(APPEND backend_feature spi-probe)
      set(spi_probe_env WZ_SPI_PROBE_HZ=${CONFIG_WZ_SPI_PROBE_HZ})
    else()
      set(spi_probe_env "")
    endif()
    # The 10BASE-T1S interface: the chip's two control lines as the board routes them,
    # beside the SPI master above. What it states (addresses, PLCA, rates) is handed to
    # the Rust side below, after the station address is known.
    if(CONFIG_WZ_T1S)
      list(APPEND backend_feature t1s-lan865x)
      if(CONFIG_WZ_CYT4BF_PINS_T2G_LITE)
        target_sources(app PRIVATE boards/kit_t2g_b_h_lite/mikrobus_t1s_lines.c)
      else()
        message(FATAL_ERROR "wz: CONFIG_WZ_T1S needs a pin routing (CONFIG_WZ_CYT4BF_PINS_*).")
      endif()
      list(APPEND backend_undefined
        wz_board_t1s_lines_init wz_board_t1s_reset_set wz_board_t1s_irq_asserted)
    endif()
  else()
    message(FATAL_ERROR "wz: the lwIP backend needs a MAC (CONFIG_WZ_MAC_*).")
  endif()

  # lwIP's C is built by the CARGO build (lwip-sys), against this image's port: its
  # options and its compiler shim (lwip-port/). Everything the board states reaches
  # the Rust side through the environment, as compile-time constants, and a build
  # that leaves one unset does not compile.
  if(CONFIG_WZ_CYT4BF_REF_CLOCK_INTERNAL)
    set(ref_clock_divider ${CONFIG_WZ_CYT4BF_REF_CLOCK_DIVIDER})
  else()
    set(ref_clock_divider 0)
  endif()
  # The station address is either given (the build then hands it over, and the
  # Rust side reads it as a constant) or drawn at boot (the build hands over
  # nothing, and the Rust side draws). There is no value a build falls back to: one
  # every build shares is one two boards on a network would both answer to.
  if(CONFIG_WZ_MAC_SOURCE_EXPLICIT)
    if("${CONFIG_WZ_MAC_ADDRESS}" STREQUAL "")
      message(FATAL_ERROR "wz: CONFIG_WZ_MAC_SOURCE_EXPLICIT needs CONFIG_WZ_MAC_ADDRESS, "
                          "an address of its own for this board.")
    endif()
    set(mac_env WZ_MAC_ADDRESS=${CONFIG_WZ_MAC_ADDRESS})
  else()
    set(mac_env "")
  endif()

  # The 10BASE-T1S interface's values, each one the lab's to state: the build refuses an
  # empty or impossible one by name instead of handing the Rust side a number nobody
  # chose. (A Kconfig `int` with no default and no range is empty until it is set; a
  # range would give it the range's lowest value, which is a default by another name.)
  set(t1s_env "")
  if(CONFIG_WZ_T1S)
    if("${CONFIG_WZ_T1S_IPV4}" STREQUAL "")
      message(FATAL_ERROR "wz: CONFIG_WZ_T1S needs CONFIG_WZ_T1S_IPV4, an address of its own "
                          "on the segment (it has no default).")
    endif()
    if(CONFIG_WZ_T1S_PLCA)
      foreach(plca_value IN ITEMS ID COUNT)
        if(NOT "${CONFIG_WZ_T1S_PLCA_NODE_${plca_value}}" MATCHES "^[0-9]+$")
          message(FATAL_ERROR "wz: CONFIG_WZ_T1S_PLCA needs CONFIG_WZ_T1S_PLCA_NODE_${plca_value}, "
                              "a decimal number (it has no default); found "
                              "'${CONFIG_WZ_T1S_PLCA_NODE_${plca_value}}'.")
        endif()
      endforeach()
      if(CONFIG_WZ_T1S_PLCA_NODE_ID GREATER 254)
        message(FATAL_ERROR "wz: CONFIG_WZ_T1S_PLCA_NODE_ID is ${CONFIG_WZ_T1S_PLCA_NODE_ID}; "
                            "0 is the coordinator, 1 to 254 a follower, and 255 means PLCA off "
                            "(CONFIG_WZ_T1S_PLCA=n asks for that).")
      endif()
      if(CONFIG_WZ_T1S_PLCA_NODE_COUNT LESS 1 OR CONFIG_WZ_T1S_PLCA_NODE_COUNT GREATER 255)
        message(FATAL_ERROR "wz: CONFIG_WZ_T1S_PLCA_NODE_COUNT is ${CONFIG_WZ_T1S_PLCA_NODE_COUNT}; "
                            "it is 1 to 255.")
      endif()
      if(NOT CONFIG_WZ_T1S_PLCA_NODE_ID LESS CONFIG_WZ_T1S_PLCA_NODE_COUNT)
        message(FATAL_ERROR "wz: CONFIG_WZ_T1S_PLCA_NODE_COUNT (${CONFIG_WZ_T1S_PLCA_NODE_COUNT}) "
                            "must exceed CONFIG_WZ_T1S_PLCA_NODE_ID (${CONFIG_WZ_T1S_PLCA_NODE_ID}): "
                            "the node count is the highest id on the segment plus one.")
      endif()
      set(t1s_plca_on 1)
      set(t1s_plca_id ${CONFIG_WZ_T1S_PLCA_NODE_ID})
      set(t1s_plca_count ${CONFIG_WZ_T1S_PLCA_NODE_COUNT})
    else()
      set(t1s_plca_on 0)
      set(t1s_plca_id 0)
      set(t1s_plca_count 0)
    endif()
    if(CONFIG_WZ_MAC_SOURCE_EXPLICIT)
      if("${CONFIG_WZ_T1S_MAC_ADDRESS}" STREQUAL "")
        message(FATAL_ERROR "wz: CONFIG_WZ_MAC_SOURCE_EXPLICIT with CONFIG_WZ_T1S needs "
                            "CONFIG_WZ_T1S_MAC_ADDRESS, an address of its own for this interface.")
      endif()
      string(TOLOWER "${CONFIG_WZ_T1S_MAC_ADDRESS}" t1s_mac_lower)
      string(TOLOWER "${CONFIG_WZ_MAC_ADDRESS}" rmii_mac_lower)
      if(t1s_mac_lower STREQUAL rmii_mac_lower)
        message(FATAL_ERROR "wz: CONFIG_WZ_T1S_MAC_ADDRESS is the onboard port's address "
                            "(${CONFIG_WZ_MAC_ADDRESS}); two interfaces of one node need two.")
      endif()
      list(APPEND t1s_env WZ_T1S_MAC_ADDRESS=${CONFIG_WZ_T1S_MAC_ADDRESS})
    endif()
    if(CONFIG_WZ_T1S_RESET_LINE)
      set(t1s_reset_wait_ms ${CONFIG_WZ_T1S_RESET_WAIT_MS})
    else()
      set(t1s_reset_wait_ms 0)
    endif()
    if(CONFIG_WZ_T1S_ACCEPT_ALL_MULTICAST)
      set(t1s_multicast 1)
    else()
      set(t1s_multicast 0)
    endif()
    if(CONFIG_WZ_T1S_BUILD_VALUES_ONLY)
      set(t1s_build_values 1)
    else()
      set(t1s_build_values 0)
    endif()
    list(APPEND t1s_env
      WZ_T1S_BUILD_VALUES=${t1s_build_values}
      WZ_T1S_SPI_HZ=${CONFIG_WZ_T1S_SPI_HZ}
      WZ_T1S_SERVICE_MS=${CONFIG_WZ_T1S_SERVICE_MS}
      WZ_T1S_RESET_WAIT_MS=${t1s_reset_wait_ms}
      WZ_T1S_PLCA_ON=${t1s_plca_on}
      WZ_T1S_PLCA_ID=${t1s_plca_id}
      WZ_T1S_PLCA_COUNT=${t1s_plca_count}
      WZ_T1S_MULTICAST=${t1s_multicast}
      WZ_T1S_IPV4=${CONFIG_WZ_T1S_IPV4}
      WZ_T1S_NETMASK=${CONFIG_WZ_T1S_NETMASK}
      WZ_T1S_GATEWAY=${CONFIG_WZ_T1S_GATEWAY})
  endif()

  list(APPEND backend_env
    WZ_LWIP_PORT=${CMAKE_CURRENT_SOURCE_DIR}/lwip-port
    ${mac_env}
    ${spi_probe_env}
    ${t1s_env}
    WZ_STATIC_IPV4=${CONFIG_WZ_STATIC_IPV4}
    WZ_STATIC_NETMASK=${CONFIG_WZ_STATIC_NETMASK}
    WZ_STATIC_GATEWAY=${CONFIG_WZ_STATIC_GATEWAY}
    WZ_LINK_WAIT_MS=${CONFIG_WZ_LINK_WAIT_MS}
    WZ_REF_CLOCK_DIVIDER=${ref_clock_divider})

else()
  message(FATAL_ERROR "wz: no network backend is selected (CONFIG_WZ_NET_BACKEND_*).")
endif()

wz_zephyr_rust_app(
  RUST_DIR ${CMAKE_CURRENT_SOURCE_DIR}/rust
  LIB      wz_zephyr_admin_node
  FEATURES ${backend_feature}
  ${no_default_features}
  CARGO_ENV ${backend_env} ${wz_axes_policy_env}
  UNDEFINED ${backend_undefined}
)
