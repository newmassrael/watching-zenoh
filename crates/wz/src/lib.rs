// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//
// wz — top-level facade for the watching-zenoh composable framework.
//
// R311a4 brings the facade from "claimed but unused" to "production
// consumer of itself" by re-exporting the wz-runtime-tokio + wz-runtime-
// core + sce-rust-runtime + sce-rust-lua public surfaces under stable
// `wz::` paths. The companion wz-ap-demo refactor in the same round
// drops its 6 direct sub-crate deps in favour of `wz = { features = …
// preset-ap-client … }`, making the facade the first user-visible
// composable-framework boundary backed by a real Linux + tokio binary.
//
// The re-export shape mirrors the long-term split point between runtime
// profiles. `wz::runtime_tokio` is the AP (Linux + tokio + std) entry;
// when wz-runtime-coop lands as the MCU sibling the facade will gain a
// parallel `wz::runtime_coop` namespace gated on `runtime-coop`. Keeping
// the runtime namespace explicit (not glob-merged into `wz::session`,
// `wz::query`, etc.) preserves the option to evolve the two profiles'
// public APIs independently — an MCU-side `Session` may not be identical
// to the AP-side one even though both implement the wire spec.
//
// `wz::script` is the typed re-export bundle for the SCE script-action
// engine surface. Consumers writing AP binaries instantiate `Engine` +
// `LuaEngine` here without naming the vendor/sce sub-crates directly,
// which gives the facade ownership of the future R-script-encapsulation
// refactor (hiding SCE entirely behind preset-driven defaults) without
// breaking the wz public API at that time.

#![cfg_attr(not(any(test, feature = "runtime-tokio")), no_std)]

#[cfg(test)]
use wz_test_panics as _;

// runtime-tokio and runtime-coop are two runtimes a build may hold together. They used to be
// refused together by a `compile_error!` ("pick one per deploy"), on the ground that Cargo
// features are additive and cannot say "exactly one". That is the same thing a feature of the
// SCE runtime did, and it is the thing that stopped `cargo check --workspace`, where one build
// holds an application crate and a bare-metal crate side by side: the facade is built once, with
// both features on. Each runtime is a namespace of its own (`wz::runtime_tokio`,
// `wz::runtime_coop`), so holding both adds names and removes none; which one a binary RUNS is
// what its `main` constructs, not what the facade refuses.

// R311y30 — `platform-freertos` brings the FreeRTOS cooperative runtime profile
// (FreertosRuntime = CoopRuntime<FreertosClock>), an MCU profile just as
// incompatible with the AP tokio profile as `runtime-coop` is. The runtime axis
// (§5.13) is kept orthogonal to the platform axis (§5.14) — `platform-freertos`
// does NOT imply `runtime-coop` (deploys compose both explicitly, as the MCU
// presets do for platform-bare-metal + runtime-coop), so the existing XOR guard
// above does not catch `runtime-tokio + platform-freertos`. Make that illegal
// combination unrepresentable with its own gate rather than letting two
// incompatible runtime profiles silently co-link. (platform-zephyr gets the
// analogous guard below — R311y32 — now that it flips active.)
#[cfg(all(feature = "runtime-tokio", feature = "platform-freertos"))]
compile_error!(
    "wz: `platform-freertos` (the MCU FreeRTOS cooperative profile) is \
     incompatible with `runtime-tokio` (the AP profile) — enable exactly one \
     runtime profile per deploy. The FreeRTOS profile composes with \
     `runtime-coop` (no_std + the cooperative task pool), not tokio."
);

// R311y32 — the platform-zephyr analogue of the guard above. Same rationale:
// the Zephyr cooperative single-task profile (ZephyrRuntime = CoopRuntime<
// ZephyrClock>) is an MCU profile incompatible with the AP tokio profile, and
// the runtime/platform axes are orthogonal (platform-zephyr does NOT imply
// runtime-coop), so the §5.13 XOR guard does not catch this pair.
#[cfg(all(feature = "runtime-tokio", feature = "platform-zephyr"))]
compile_error!(
    "wz: `platform-zephyr` (the MCU Zephyr cooperative profile) is \
     incompatible with `runtime-tokio` (the AP profile) — enable exactly one \
     runtime profile per deploy. The Zephyr profile composes with \
     `runtime-coop` (no_std + the cooperative task pool), not tokio."
);

#[cfg(feature = "runtime-tokio")]
pub use wz_runtime_tokio as runtime_tokio;

// §5.26 rest-http-bridge — the REST -> zenoh HTTP/1.1 bridge, re-exported as
// `wz::rest`. The cfg gate here is the atom's composition toggle (the
// audit-catalog-status.sh A3 active-site); the whole wz-rest crate is elided
// when the feature is off.
#[cfg(feature = "rest-http-bridge")]
pub use wz_rest as rest;

// §5.24 storage-backend-filesystem — the durable storage volume over a directory tree, re-exported
// as `wz::storage_filesystem`. It names no engine: a storage host on either engine registers it.
#[cfg(feature = "storage-backend-filesystem")]
pub use wz_storage_filesystem as storage_filesystem;

// The storage manager hosted on a session of the zenoh crate on the cooperative engine, re-exported
// as `wz::storage_host`; the place of a storage added without a volume is `ext::storage_host`.
#[cfg(feature = "zenoh-storage-host")]
pub use wz_storage_host as storage_host;

// §5.27 api-compat-pico — the zenoh-pico-compatible C ABI, re-exported as
// `wz::capi_pico`. The cfg gate here is the atom's composition toggle (the
// audit-catalog-status.sh A3 active-site); the whole wz-capi-pico crate is
// elided when the feature is off.
#[cfg(feature = "api-compat-pico")]
pub use wz_capi_pico as capi_pico;

// §5.27 api-compat-rust — the zenoh family's compatibility crates, re-exported under
// `wz::zenoh_family` so a program that builds with the feature carries them and one that does not
// carries none (the audit-catalog-status.sh A3 active-site). The facade is where the family is
// named in wz's own terms; the crates themselves carry upstream's package names and nothing
// wz-only (C10), which is why the door lives here and not in them. Each member joins this module
// with its slice.
// `zenoh-engine-coop` carries the session crate alone, on the cooperative engine, and
// `zenoh-ext-advanced` adds zenoh-ext's advanced entities to it.
#[cfg(any(feature = "api-compat-rust", feature = "zenoh-engine-coop"))]
pub mod zenoh_family {
    pub use zenoh;
    #[cfg(any(feature = "api-compat-rust", feature = "zenoh-ext-advanced"))]
    pub use zenoh_ext;
    #[cfg(feature = "api-compat-rust")]
    pub use {
        zenoh_buffers, zenoh_codec, zenoh_collections, zenoh_config, zenoh_core, zenoh_keyexpr,
        zenoh_macros, zenoh_protocol, zenoh_result, zenoh_runtime, zenoh_shm, zenoh_sync,
        zenoh_task, zenoh_util,
    };
}

// §5.27 — THE TWO C ABIs ARE MUTUALLY EXCLUSIVE, and this is where that is
// enforced rather than discovered.
//
// zenoh-pico and zenoh-c share the `z_*` symbol namespace: both export
// `z_open`, `z_put`, `z_session_loan`, `z_session_loan_mut`, and so on, with
// DIFFERENT type footprints and different semantics behind them. Linking both
// into one binary is a duplicate-symbol error from `rust-lld`, which is exactly
// how R311y498 found this — a full run-ci sweep reddened eight lanes with
// `duplicate symbol: z_session_loan_mut` after preset-ap-full was given both.
//
// A `compile_error!` rather than a comment: the linker's message names a symbol
// and no reason, so an operator who enabled both features would be reading
// rust-lld output to learn a fact this crate already knows. This makes the
// conflict unrepresentable at the layer that understands it.
#[cfg(all(feature = "api-compat-pico", feature = "api-compat-c"))]
compile_error!(
    "api-compat-pico and api-compat-c cannot be enabled together: zenoh-pico and \
     zenoh-c both export the `z_*` C symbols (z_open, z_put, z_session_loan, ...) \
     with different type layouts, so linking both cdylibs into one binary is a \
     duplicate-symbol error. Pick the ABI this deployment offers."
);

// §5.27 api-compat-c — the zenoh-c-compatible C ABI, re-exported as `wz::capi_c`.
// Same shape and same reason as its pico twin above: the cfg gate here is the
// atom's composition toggle (the A3 active-site) and the whole crate is elided
// when the feature is off.
#[cfg(feature = "api-compat-c")]
pub use wz_capi_c as capi_c;

// R311ax — runtime-coop namespace lands. Symmetric shape with the
// AP-side `runtime_tokio` re-export so a generic consumer reading
// `wz::runtime_tokio::TokioRuntime` and `wz::runtime_coop::CoopRuntime`
// sees the same surface depth regardless of profile.
#[cfg(feature = "runtime-coop-core")]
pub use wz_runtime_coop as runtime_coop;

// The cooperative engine on a host, which the catalog's features carve
// (docs/design/codec-catalog-on-coop.md).
#[cfg(feature = "runtime-coop-host")]
pub use wz_capi_coop as capi_coop;

#[cfg(all(test, feature = "runtime-coop-host", feature = "scouting-autoconnect"))]
mod coop_autoconnect_tests {
    /// `scouting-autoconnect` carries the cooperative engine's autoconnect: the peer's dial of
    /// what its scouting finds is reached through the engine the catalog names. Turned red by a
    /// `scouting-autoconnect` that hands the engine nothing.
    #[test]
    fn the_catalogs_autoconnect_is_the_cooperative_engines() {
        let reached: fn(&crate::capi_coop::scout::autoconnect::Connecting) -> bool =
            crate::capi_coop::scout::autoconnect::Connecting::has_reached;
        let _ = reached;
    }
}

// R311y28 — platform-freertos: the FreeRTOS COOPERATIVE SINGLE-TASK profile
// re-export. This is the ONE platform-* feature that gates real code, and the
// reason is a target_os limitation: a bare-metal deploy and a FreeRTOS deploy
// are BOTH `target_os = "none"` on thumbv7m-none-eabi, so `target_os` (which
// routes platform-linux/macos/windows) CANNOT distinguish them. The RTOS is an
// opt-in chosen by the runtime+link adapter, so it is a genuine cfg(feature)
// knob — making platform-freertos an A3 ACTIVE atom (unlike platform-bare-metal,
// which the target-triple + no_std select with no toggle = FOUNDATIONAL).
//
// ON pulls wz-runtime-freertos under `wz::runtime_freertos`: FreertosClock
// (a ClockSource over the kernel's ticks), the heap_4 FreertosAllocator, and
// FreertosRuntime = CoopRuntime<FreertosClock> — the runtime axis stays
// orthogonal (the deploy composes this with `runtime-coop`, which supplies the
// reused wz-runtime-coop executor). The profile runs that executor inside ONE
// FreeRTOS task = zenoh-pico's Z_FEATURE_MULTI_THREAD=0 single-thread mode;
// native multi-task (xTaskCreate per read/lease thread, pico's default) is a
// deliberate re-openable FUTURE profile, not what this builds.
#[cfg(feature = "platform-freertos")]
pub use wz_runtime_freertos as runtime_freertos;

// R311y32 — platform-zephyr: the Zephyr COOPERATIVE SINGLE-TASK profile
// re-export, the exact analogue of platform-freertos. Same target_os rationale:
// a bare-metal deploy and a Zephyr deploy are BOTH `target_os = "none"` on
// thumbv7m-none-eabi, so target_os cannot distinguish them — the RTOS is an
// opt-in cfg(feature) knob, making platform-zephyr an A3 ACTIVE atom.
//
// ON pulls wz-runtime-zephyr under `wz::runtime_zephyr`: ZephyrClock (a
// ClockSource over sys_clock_tick_get), the k_malloc ZephyrAllocator, and
// ZephyrRuntime = CoopRuntime<ZephyrClock> — the runtime axis stays orthogonal
// (the deploy composes this with `runtime-coop`, which supplies the reused
// wz-runtime-coop executor). The profile runs that executor inside ONE Zephyr
// thread = zenoh-pico's Z_FEATURE_MULTI_THREAD=0 single-thread mode; native
// multi-task is a deliberate re-openable FUTURE profile, not what this builds.
// The kernel-symbol link + QEMU mps2/an385 boot is deploy/zephyr-app (Z2,
// run-ci Layer Qz + the GitHub zephyr-mcu job).
#[cfg(feature = "platform-zephyr-fixed")]
pub use wz_runtime_zephyr as runtime_zephyr;

// R311y33 — the two RTOS cooperative profiles are themselves mutually exclusive:
// a single deploy links exactly ONE kernel (and ONE #[global_allocator] bridging
// that kernel's heap). platform-freertos + platform-zephyr co-enabled would pull
// two ZephyrAllocator/FreertosAllocator + two kernel-symbol sets that only clash
// at the final image link — make the nonsensical combo unrepresentable at
// cargo-check time instead (the same treatment as the runtime-tokio guards).
#[cfg(all(feature = "platform-freertos", feature = "platform-zephyr"))]
compile_error!(
    "wz: `platform-freertos` and `platform-zephyr` are mutually exclusive — a \
     deploy links exactly one RTOS kernel + one #[global_allocator]. Enable the \
     one MCU platform profile this deploy targets."
);

// The same two guards for the Zephyr profile's no-heap form (`platform-zephyr` implies
// it, and is already refused above, so the form alone is what is left to refuse here).
#[cfg(all(
    feature = "runtime-tokio",
    feature = "platform-zephyr-fixed",
    not(feature = "platform-zephyr")
))]
compile_error!(
    "wz: `platform-zephyr-fixed` (the MCU Zephyr cooperative profile with no heap) is \
     incompatible with `runtime-tokio` (the AP profile) — enable exactly one \
     runtime profile per deploy."
);

#[cfg(all(
    feature = "platform-freertos",
    feature = "platform-zephyr-fixed",
    not(feature = "platform-zephyr")
))]
compile_error!(
    "wz: `platform-freertos` and `platform-zephyr-fixed` are mutually exclusive — a \
     deploy links exactly one RTOS kernel. Enable the one MCU platform profile this \
     deploy targets."
);

// R311az-3a / R311az-3b-ii — §5.C link tier re-export under the MCU
// profile. The `link_lwip` namespace is symmetric with `runtime_coop`:
// consumers get `wz::link_lwip::LwipLink` + `wz::link_lwip::LwipUdpSocket`
// alongside `wz::runtime_coop::CoopRuntime`. The `lwip_real_build` cfg
// (set by build.rs via the lwip-sys `DEP_LWIP_LWIP_REAL_BUILD` metadata)
// mirrors wz-link-lwip's own crate-level gate so the re-export is
// populated exactly when the underlying crate body is non-empty:
//   - host build:                     re-exported + body populated
//   - cross + WZ_LWIP_PORT set:       re-exported + body populated
//   - cross + WZ_LWIP_PORT unset:     not re-exported (body is empty)
// Replaces R311az-3a's `cfg(not(target_os = "none"))` gate so the
// preset-cortex-m4-default catalog truthfulness reaches FULL closure
// when WZ_LWIP_PORT is supplied by the deploy.
#[cfg(all(feature = "runtime-coop-fixed", lwip_real_build))]
pub use wz_link_lwip as link_lwip;

// Stage 4b — the MCU session shell re-export. `wz::session_lwip` binds the
// runtime + link tiers to the session SSOT: lwIP's links as the engine's own
// (`datagram`) and the MCU session's entry points (`session_drive`). Gated on
// the same `lwip_real_build` condition as `link_lwip` (the crate names
// LwipUdpSocket, present only in a real lwIP build), so the namespace is
// populated exactly when the underlying crate body is non-empty.
#[cfg(all(feature = "session-lwip-shell", lwip_real_build))]
pub use wz_session_lwip as session_lwip;

// `runtime_core` re-export is needed by BOTH profiles (the trait
// crate authoring §5.P Runtime / TimeSource / Allocator). The
// cfg(any(..)) merges the two opt-in paths so consumers always
// reach the trait surface through `wz::runtime_core::*` no matter
// which concrete profile they picked.
#[cfg(any(feature = "runtime-tokio", feature = "runtime-coop-core"))]
pub use wz_runtime_core as runtime_core;

// R311il — the `wz::script` re-export (sce-rust-lua `LuaEngine` +
// `IScriptEngine`) was removed. With the session FSM engine-free, no wz
// statechart is Lua-bound, so the facade no longer forces a Lua VM into
// AP builds. The framework is now fully Lua-free (the script engine is
// neither used internally nor exposed); a consumer wanting a Lua engine
// adds `sce-rust-lua` to its own manifest directly.

/// What wz has and the zenoh crate does not, in a namespace of its own apart from upstream's.
///
/// The Rust compatibility surface carries upstream's names only, as the drop-in C headers do,
/// so a program that reaches for something here says by its path that it is not portable to
/// zenoh. The C doors of the same switches and behaviour are `zext_*`.
pub mod ext {
    /// The open's own layer of policies and what an open resolved, through the Rust API.
    ///
    /// A configuration states the policies an open runs under in its `zext` member (`zext/profile`,
    /// `zext/policies`), as the zenoh-c and zenoh-pico ABIs read the same document. Over it,
    /// `Config::state_policy` and `Config::state_profile` state the open's own layer
    /// ([`Origin::Api`](crate::ext::policies::Origin::Api)), and `Session::resolved_policies`
    /// answers the snapshot the open resolved with the layer each value came from
    /// ([`Resolved`](crate::ext::policies::Resolved),
    /// [`Provenance`](crate::ext::policies::Provenance)). The methods are the `open-policies`
    /// door of the compatibility crate, which this module turns on.
    #[cfg(feature = "api-compat-rust")]
    pub mod policies {
        pub use zenoh::config::{Origin, Provenance, Resolved};
    }

    /// Where a node of the Rust API places a storage its admin space adds without naming a
    /// volume. `Session::place_unnamed_storages` states it: the in-memory volume by default, or a
    /// filesystem volume with each storage in the directory of its name, a name that cannot be
    /// one refused. The storage manager's document records the storage in upstream's form
    /// (`volume: { id, dir }`), and a storage whose add names a volume keeps it. The method is
    /// the `storage-placement` door of the compatibility crate, which this module turns on.
    #[cfg(feature = "zenoh-storage-host")]
    pub mod storage_host {
        pub use zenoh::internal::plugins::UnnamedStorageVolume;
    }

    /// What the peers of a session's links declare and retract, a declaration at a time with the
    /// id each was declared under, its key and the peer, through the Rust API
    /// (`Session::declare_declaration_watch`). The C doors are the declaration listeners of the C
    /// ABIs, over the same watch of the engine.
    #[cfg(all(
        feature = "zenoh-declaration-watch",
        any(feature = "api-compat-rust", feature = "zenoh-engine-coop")
    ))]
    pub mod declaration_watch {
        pub use crate::zenoh_family::zenoh::declaration_watch::{
            DeclarationEvent, DeclarationKind, DeclarationWatch, DeclarationWatchBuilder,
            DeclarationWatchUndeclaration,
        };
    }

    /// The lifecycle queries of a session's node, through the Rust API
    /// (`Session::host_session_lifecycle`): a commander the node's policy grants closes or resets
    /// the sessions the node has with a peer, and reads what it holds with one.
    #[cfg(all(
        feature = "zenoh-session-lifecycle",
        any(feature = "api-compat-rust", feature = "zenoh-engine-coop")
    ))]
    pub mod session_lifecycle {
        pub use crate::zenoh_family::zenoh::session_lifecycle::{HostedLifecycle, LifecyclePolicy};
    }

    /// Tell the peer of `session` everything the session holds again: its subscriptions,
    /// queryables, tokens and interests, as the session tells a peer whose link has just come up.
    /// Nothing the session holds changes; each entity keeps its id and its route. For a program
    /// that holds that the peer lost declarations the session made. The count of declarations
    /// sent, or why none was: a build without `session-reconnect` keeps no record of them
    /// (`FeatureDisabled`), and a refused send stops the telling where it was. The C door is
    /// `zext_session_redeclare`.
    #[cfg(all(feature = "runtime-tokio", feature = "transport-unicast"))]
    pub fn redeclare(
        session: &crate::runtime_tokio::session::TokioSession,
    ) -> Result<usize, crate::runtime_tokio::session_glue::ReplayDeclarationsError> {
        session.actions().replay_declarations()
    }

    #[cfg(all(test, feature = "runtime-tokio", feature = "transport-unicast"))]
    mod tests {
        /// The door is the session's own replay, under the types a program names it by: a
        /// change of either the session type or the error it answers fails here.
        #[test]
        fn the_redeclare_door_takes_a_session_and_answers_the_replays_result() {
            let door: fn(
                &crate::runtime_tokio::session::TokioSession,
            ) -> Result<
                usize,
                crate::runtime_tokio::session_glue::ReplayDeclarationsError,
            > = super::redeclare;
            let _ = door;
        }
    }
}
