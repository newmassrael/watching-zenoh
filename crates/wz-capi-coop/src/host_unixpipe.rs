// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The `unixpipe/` links a session opens over the host's named FIFOs, beside the links of its
//! sockets.
//!
//! The FIFOs are `wz_runtime_posix::unixpipe`'s, made and locked as zenoh's unixpipe link makes
//! and locks its own, and the link and its handshake `wz_runtime_coop::unixpipe_link`'s, over the
//! invitation upstream's listener reads
//! (`io/zenoh-links/zenoh-link-unixpipe/src/unix/unicast.rs` @ `let suffix = Invitation::receive(request_channel).await?;`).
//! What this module adds is how an ABI composes them over the host's links, one way for every ABI:
//! a unixpipe link holds two FIFOs, which are no socket of the host's links, so the links it wraps
//! are placed in [`PipePlace`], the place of their own sockets with the FIFOs beside them, before
//! [`with_unixpipe`] wraps them.

/// The two FIFOs a `unixpipe/` link of [`WithUnixpipe`] holds, in the place of the links it wraps.
pub type PipeStream = wz_runtime_posix::unixpipe::PosixFifoStream;

/// The place `P` of a stack's sockets with the FIFOs of a unixpipe link beside them: what the
/// links [`with_unixpipe`] wraps are placed in (`ComposedLinks::PlacedIn`).
pub type PipePlace<P> = crate::OneOf<P, crate::OneStream<PipeStream>>;

/// The links `S` with links over the host's named FIFOs beside them, which `unixpipe/` locators
/// are dialled and listened on with.
pub type WithUnixpipe<S> = wz_runtime_posix::unixpipe::PosixUnixpipeLinks<S, crate::LinkCount>;

/// `links`, and links over the host's named FIFOs beside them. `links` are placed in a
/// [`PipePlace`] of their own place, or the unixpipe links' `SessionLinks` does not hold for the
/// result.
pub fn with_unixpipe<S>(links: S) -> WithUnixpipe<S> {
    wz_runtime_posix::unixpipe::PosixUnixpipeLinks::<()>::new(
        (),
        wz_runtime_posix::unixpipe::PosixFifoOpen,
    )
    .counted_by::<crate::LinkCount, S>(links)
}
