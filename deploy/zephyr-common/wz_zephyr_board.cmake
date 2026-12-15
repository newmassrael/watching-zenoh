# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
#
# wz_zephyr_board.cmake -- what every wz Zephyr application takes from its BOARD
# instead of carrying as a constant.
#
# An application includes this AFTER `find_package(Zephyr)` (so the build's
# Kconfig is known) and calls `wz_zephyr_rust_app()`. Everything that used to be
# written down for one machine, QEMU mps2/an385, is read here from the board's
# own configuration:
#
#   Rust target triple   from CONFIG_CPU_CORTEX_M* and the FPU's ABI. The same
#                        mapping zephyr-lang-rust uses; a CPU or an FPU ABI that has
#                        no Rust target is a configure error, never a guess.
#   tick rate            CONFIG_SYS_CLOCK_TICKS_PER_SEC, handed to cargo as
#                        WZ_TICKS_PER_SEC; the firmware's clock type reads it
#                        (`wz_runtime_zephyr::tick_hz_from_build!`).
#   core clock           CONFIG_SYS_CLOCK_HW_CYCLES_PER_SEC, the clock every tick and
#                        busy wait is derived from, handed to cargo as
#                        WZ_CORE_CLOCK_HZ so that an image can compare it with the
#                        clock the board reports (`wz_runtime_zephyr::core_clock`).
#   random source       the board's entropy device, or the QEMU test generator on
#                        a QEMU board only (wz_board_hooks.c refuses the rest).
#   wall clock           set at boot from this build's own instant.
#
# The Rust staticlib and the kernel's final image link are Zephyr's job; cargo
# only emits the archive, with the kernel and POSIX symbols undefined.

include_guard(GLOBAL)

set(WZ_ZEPHYR_COMMON_DIR ${CMAKE_CURRENT_LIST_DIR})

# The Rust target for the CPU this build selected.
function(wz_rust_target_for_board out)
  set(fpu_hard FALSE)
  if(CONFIG_FPU)
    if(CONFIG_FP_HARDABI)
      set(fpu_hard TRUE)
    else()
      message(FATAL_ERROR
        "wz: this build has an FPU with the soft-FP ABI (CONFIG_FP_SOFTABI). No Rust "
        "target uses the softfp ABI, so the Rust staticlib could not link into the "
        "image. Select CONFIG_FP_HARDABI, or build without the FPU (CONFIG_FPU=n).")
    endif()
  endif()

  if(CONFIG_CPU_CORTEX_M0 OR CONFIG_CPU_CORTEX_M0PLUS OR CONFIG_CPU_CORTEX_M1)
    set(triple thumbv6m-none-eabi)
  elseif(CONFIG_CPU_CORTEX_M3)
    set(triple thumbv7m-none-eabi)
  elseif(CONFIG_CPU_CORTEX_M4 OR CONFIG_CPU_CORTEX_M7)
    set(triple thumbv7em-none-eabi)
  elseif(CONFIG_CPU_CORTEX_M23)
    set(triple thumbv8m.base-none-eabi)
  elseif(CONFIG_CPU_CORTEX_M33 OR CONFIG_CPU_CORTEX_M52 OR CONFIG_CPU_CORTEX_M55
         OR CONFIG_CPU_CORTEX_M85)
    set(triple thumbv8m.main-none-eabi)
  else()
    message(FATAL_ERROR
      "wz: no Rust target is known for this board's CPU (BOARD=${BOARD}). Add its "
      "CONFIG_CPU_* to wz_rust_target_for_board in deploy/zephyr-common/"
      "wz_zephyr_board.cmake.")
  endif()

  # A Cortex-M0/M1/M23 has no FPU; asking for the hard ABI there is a Zephyr
  # configuration this mapping does not know how to honour.
  if(fpu_hard)
    if(triple STREQUAL "thumbv7em-none-eabi" OR triple STREQUAL "thumbv8m.main-none-eabi")
      set(triple "${triple}hf")
    else()
      message(FATAL_ERROR
        "wz: CONFIG_FPU with the hard ABI on a core (${triple}) that has no hard-float "
        "Rust target.")
    endif()
  endif()
  set(${out} ${triple} PARENT_SCOPE)
endfunction()

# The board hooks (wz_board_hooks.c) a Rust side that opens Zephyr's sockets references, for an
# application's UNDEFINED list: the receive timeout and its expiry and the errno of a refused send
# (a datagram socket), and the refusal of a family the stack lacks (every socket). Defined under
# CONFIG_NET_SOCKETS, whatever the family.
set(WZ_SOCKET_HOOKS
  wz_net_set_rcvtimeo_ms wz_net_recv_timed_out wz_net_socket_family_refused wz_net_errno)

# wz_node_address_hooks(<out>): the board hook a Rust side that reads the node's own address
# (`wz_runtime_zephyr::net::board_ip`) references, of the family the image chose for it
# (CONFIG_WZ_NODE_IPV6, else IPv4), and none on an image with neither family. Each hook is defined
# by wz_board_hooks.c only under its family's CONFIG_NET_IPV*, so an image names the one its family
# has and never the other: an IPv6-only image (CONFIG_NET_IPV4=n) asking to keep the IPv4 hook
# would keep a symbol nobody defines.
function(wz_node_address_hooks out)
  if(CONFIG_WZ_NODE_IPV6 AND CONFIG_NET_IPV6)
    set(${out} wzApplicationGetIpv6Address PARENT_SCOPE)
  elseif(CONFIG_NET_IPV4)
    set(${out} wzApplicationGetIpv4Address PARENT_SCOPE)
  else()
    set(${out} "" PARENT_SCOPE)
  endif()
endfunction()

# wz_zephyr_rust_app(
#   RUST_DIR <dir>            the staticlib crate (holds Cargo.toml)
#   LIB      <stem>           the staticlib's name: lib<stem>.a
#   [FEATURES <f>...]         cargo features to turn on
#   [NO_DEFAULT_FEATURES]     build without the crate's default features: a profile
#                             that names its own (the fixed-memory node, which has
#                             no allocator) must not inherit the heap profile's
#   [CARGO_ENV <VAR=val>...]  extra environment for the cargo build
#   [UNDEFINED <sym>...]      kernel / POSIX symbols only this application's Rust
#                             side references, to keep through the image link
# )
#
# Sets WZ_RUST_TARGET in the caller's scope, builds the crate as an always-run
# custom target, and links it into `app` with the symbol contract below.
function(wz_zephyr_rust_app)
  cmake_parse_arguments(WZ "NO_DEFAULT_FEATURES" "RUST_DIR;LIB" "FEATURES;CARGO_ENV;UNDEFINED" ${ARGN})
  if(NOT WZ_RUST_DIR OR NOT WZ_LIB)
    message(FATAL_ERROR "wz_zephyr_rust_app needs RUST_DIR and LIB")
  endif()

  wz_rust_target_for_board(rust_target)
  set(WZ_RUST_TARGET ${rust_target} PARENT_SCOPE)
  # Layer Qzb reads this line back and requires it to equal the board table's
  # `rust_target`: the table says what toolchain a board needs, this derivation
  # says what the build will use, and they must not drift apart.
  message(STATUS "wz: Rust target ${rust_target}")

  if(NOT CONFIG_SYS_CLOCK_TICKS_PER_SEC)
    message(FATAL_ERROR "wz: CONFIG_SYS_CLOCK_TICKS_PER_SEC is unset; the clock has no rate.")
  endif()

  set(rust_lib ${WZ_RUST_DIR}/target/${rust_target}/release/lib${WZ_LIB}.a)
  set(cargo_features "")
  if(WZ_NO_DEFAULT_FEATURES)
    list(APPEND cargo_features --no-default-features)
  endif()
  if(WZ_FEATURES)
    list(JOIN WZ_FEATURES "," joined)
    list(APPEND cargo_features --features ${joined})
  endif()

  # The limits the image states for itself (deploy/Kconfig.limits): every CONFIG_WZ_LIMIT_<NAME>
  # of the build's Kconfig becomes WZ_LIMIT_<NAME> in the cargo build's environment, where
  # wz-session-core's caps.rs reads it. An application whose Kconfig does not include the limits
  # has none, and its crates are sized by their defaults.
  set(wz_limit_env "")
  get_cmake_property(wz_all_variables VARIABLES)
  foreach(wz_variable ${wz_all_variables})
    if(wz_variable MATCHES "^CONFIG_WZ_LIMIT_(.+)$")
      list(APPEND wz_limit_env "WZ_LIMIT_${CMAKE_MATCH_1}=${${wz_variable}}")
    endif()
  endforeach()

  # The IP families of the build (deploy/zephyr-common/Kconfig.wz): whether Zephyr's stack has
  # IPv4 and IPv6, and whether the node's own address is IPv6. `wz-runtime-zephyr`'s build script
  # reads them as cfgs, so the calls of one family and the board's address hook of that family are
  # compiled only into an image whose stack has it.
  if(CONFIG_NET_IPV4)
    set(wz_net_ipv4 1)
  else()
    set(wz_net_ipv4 0)
  endif()
  if(CONFIG_NET_IPV6)
    set(wz_net_ipv6 1)
  else()
    set(wz_net_ipv6 0)
  endif()
  if(CONFIG_WZ_NODE_IPV6)
    set(wz_node_ipv6 1)
  else()
    set(wz_node_ipv6 0)
  endif()
  # Whether the stack takes SO_KEEPALIVE, which a stream is asked for only then.
  if(CONFIG_NET_TCP_KEEPALIVE)
    set(wz_net_tcp_keepalive 1)
  else()
    set(wz_net_tcp_keepalive 0)
  endif()

  # Always-run (ALL + no OUTPUT) so Rust source edits are picked up; cargo's own
  # incremental check keeps the no-change case cheap. BYPRODUCTS registers the
  # archive as this target's product so ninja can depend on it. The environment
  # is part of the compile (`env!` is tracked), so changing the board's tick rate
  # rebuilds the firmware crate.
  add_custom_target(wz_rust_lib ALL
    BYPRODUCTS ${rust_lib}
    COMMAND ${CMAKE_COMMAND} -E env
            WZ_TICKS_PER_SEC=${CONFIG_SYS_CLOCK_TICKS_PER_SEC}
            WZ_CORE_CLOCK_HZ=${CONFIG_SYS_CLOCK_HW_CYCLES_PER_SEC}
            WZ_NET_IPV4=${wz_net_ipv4}
            WZ_NET_IPV6=${wz_net_ipv6}
            WZ_NODE_IPV6=${wz_node_ipv6}
            WZ_NET_TCP_KEEPALIVE=${wz_net_tcp_keepalive}
            ${wz_limit_env}
            ${WZ_CARGO_ENV}
            cargo build --release --target ${rust_target}
            --manifest-path ${WZ_RUST_DIR}/Cargo.toml ${cargo_features}
    WORKING_DIRECTORY ${WZ_RUST_DIR}
    COMMENT "cargo build wz Rust staticlib for ${rust_target} (tick rate ${CONFIG_SYS_CLOCK_TICKS_PER_SEC} Hz)"
    USES_TERMINAL
    VERBATIM
  )
  add_dependencies(app wz_rust_lib)

  # The instant the board sets its realtime clock to at boot (wz_board_hooks.c),
  # standing in for an SNTP sync on a board with no RTC: this build's own time, in
  # seconds since the Unix epoch, UTC.
  string(TIMESTAMP epoch_secs "%s" UTC)
  target_compile_definitions(app PRIVATE WZ_BOARD_EPOCH_SECS=${epoch_secs})
  target_sources(app PRIVATE ${WZ_ZEPHYR_COMMON_DIR}/wz_board_hooks.c)

  # Link the staticlib + force-keep what only the Rust side references. Zephyr's
  # libraries are scanned BEFORE the appended librustlib.a, so without
  # `--undefined` the linker would drop kernel symbols and the board hooks (no C
  # caller) and the Rust references would dangle. This is Zephyr's own idiom (it
  # does the same for e.g. _sw_isr_table): an explicit symbol contract.
  set(kept
    sys_clock_tick_get k_malloc k_free
    wz_log wz_yield_ms wz_delay_us wz_irq_lock wz_irq_unlock
    wzApplicationGetRandom wzApplicationGetTimeSinceEpoch)
  if(CONFIG_WZ_OS)
    list(APPEND kept
      wz_os_mutex_init wz_os_mutex_lock wz_os_mutex_try_lock wz_os_mutex_unlock wz_os_mutex_destroy
      wz_os_condvar_init wz_os_condvar_wait wz_os_condvar_wait_ms wz_os_condvar_notify_one
      wz_os_condvar_notify_all wz_os_condvar_destroy
      wz_os_thread_current wz_os_thread_spawn wz_os_thread_join wz_os_thread_is_finished
      wz_os_sleep_ms)
  endif()
  if(CONFIG_WZ_PICO_OS)
    list(APPEND kept
      wz_pico_sleep_us wz_pico_sleep_ms wz_pico_sleep_s wz_pico_random_fill wz_pico_condvar_init
      clock_gettime localtime strftime
      pthread_mutex_init pthread_mutex_destroy pthread_mutex_lock pthread_mutex_trylock
      pthread_mutex_unlock pthread_cond_destroy pthread_cond_signal pthread_cond_wait
      pthread_cond_timedwait pthread_create pthread_join pthread_detach)
  endif()
  # CONFIG_WZ_LIBC_MEMCPY_FIRST: the C library goes BEFORE the staticlib, in addition to where
  # Zephyr puts it (last), so that its strong `memcpy` family is the image's and not the
  # staticlib's weak generic one (see the symbol's help for the measurement, which says when it
  # pays). The library is still named last for what only the staticlib references.
  if(CONFIG_WZ_LIBC_MEMCPY_FIRST)
    target_link_libraries(app PUBLIC -lc ${rust_lib})
  else()
    target_link_libraries(app PUBLIC ${rust_lib})
  endif()
  foreach(sym IN LISTS kept WZ_UNDEFINED)
    target_link_libraries(app PUBLIC -Wl,--undefined=${sym})
  endforeach()

  # CONFIG_WZ_CODE_IN_RAM: the staticlib's code is linked into the `.ramfunc` output section,
  # which the image copies from flash into RAM at boot. The snippet is the one line that names
  # the archive; the member filter `*<archive>:*` takes every object of it.
  if(CONFIG_WZ_CODE_IN_RAM)
    get_filename_component(rust_lib_name ${rust_lib} NAME)
    set(code_in_ram_ld ${CMAKE_CURRENT_BINARY_DIR}/wz_code_in_ram.ld)
    file(WRITE ${code_in_ram_ld} "*${rust_lib_name}:*(.text .text.*)\n")
    zephyr_linker_sources(RAMFUNC_SECTION ${code_in_ram_ld})
  endif()
endfunction()

# CONFIG_WZ_POLL_PATH_IN_ITCM: the files a receive thread that polls without sleeping spends its time
# in, linked into the ITCM (see the symbol's help for the profile that names them). Whole files, as
# Zephyr's relocation takes them; the driver's own file is the app's, so it is named by its path in
# the app's source tree.
if(CONFIG_WZ_POLL_PATH_IN_ITCM)
  zephyr_code_relocate(
    FILES
      ${ZEPHYR_BASE}/kernel/mutex.c
      ${ZEPHYR_BASE}/kernel/timeout.c
      ${ZEPHYR_BASE}/kernel/sched.c
      ${ZEPHYR_BASE}/kernel/scheduler.c
      ${ZEPHYR_BASE}/arch/arm/core/mpu/arm_core_mpu.c
      ${ZEPHYR_BASE}/drivers/timer/cortex_m_systick.c
    LOCATION ITCM_TEXT
    # Without it the linker script keeps every function of these files, the unused ones too:
    # measured, the image grew by 1,532 bytes for it.
    NOKEEP
  )
endif()

# CONFIG_WZ_MEMORY_REPORT: the kernel heap's peak and every thread's stack, said the same way by
# every image a compare run holds to another, whatever its program (wz_memory_report.c). It is
# not a Rust image's alone, so it is added here and not in wz_zephyr_rust_app.
if(CONFIG_WZ_MEMORY_REPORT)
  target_sources(app PRIVATE ${WZ_ZEPHYR_COMMON_DIR}/wz_memory_report.c)
endif()

# CONFIG_WZ_OS: the kernel's answers to the `os` module of a `wz-capi-port` built without `std`
# (wz_os_zephyr.c). Only the Rust half calls them, so wz_zephyr_rust_app's kept symbols name them
# when the image has them.
if(CONFIG_WZ_OS)
  target_sources(app PRIVATE ${WZ_ZEPHYR_COMMON_DIR}/wz_os_zephyr.c)
endif()

# CONFIG_WZ_PICO_OS: the pico C ABI's host layer on Zephyr (wz_pico_os_zephyr.c), the same way.
if(CONFIG_WZ_PICO_OS)
  target_sources(app PRIVATE ${WZ_ZEPHYR_COMMON_DIR}/wz_pico_os_zephyr.c)
endif()
