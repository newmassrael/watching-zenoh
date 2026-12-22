// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The outbound frame buffer seam (ARCHITECTURE section 9.1).
//!
//! Section 9.1 says the codec "writes directly into a pool slot" and the link
//! then sends that slot, with no intermediate copy:
//!
//! * [`Layout`] is what every outbound encoder writes to, as zenoh-pico's
//!   encoders write one `_z_wbuf_t`: the bytes of the record a link lent, the
//!   transport header first and the message after it. It is the only buffer
//!   between an encoder and the record, and it alone knows where the record
//!   ends.
//! * [`over_slice`] lays a message out over fixed bytes (a record, a pool slot,
//!   an array on the stack) and refuses with
//!   [`CodecError::BufferOverflow`] one that does not fit.
//! * `over_vec` appends what is laid out to a heap vector, which never refuses.
//! * [`WireWriter`] lays out one message, as the writer a send hands its
//!   dispatch. It is the codec's, in a submodule of its own that the size ledger
//!   places with the codec, and is re-exported here.
//! * [`TxBuf`] is the frame of a slot a link lent, as its holder fills it
//!   ([`crate::tx_lease`]).
//!
//! The targets are spelled out in full: this page's text is merged with the
//! outer doc on `pub mod tx_buf;` and the merged text resolves its relative
//! links from the crate root, so a bare name would not be found.
//!
//! [`TxBuf`]: crate::tx_buf::TxBuf
//! [`Layout`]: crate::tx_buf::Layout
//! [`over_slice`]: crate::tx_buf::over_slice
//! [`WireWriter`]: crate::tx_buf::WireWriter
//! [`CodecError::BufferOverflow`]: sce_forge_runtime::codec::CodecError::BufferOverflow

use sce_forge_runtime::codec::CodecError;

mod encode;

pub use crate::lent_layout::{InTurn, Layout};
pub use encode::{encoded_len, kept_body, try_encoded_len, write_body_into, WireWriter};

/// The frame of a lent slot as its holder fills it.
pub trait TxBuf {
    /// What a write this buffer refuses is refused with: [`CodecError`] for a buffer whose room
    /// runs out.
    type Error: core::fmt::Debug;

    /// Bytes written so far.
    fn len(&self) -> usize;

    /// Nothing written yet. An empty buffer is "no frame open" to the batching
    /// writer.
    fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The bytes written so far: what the link is handed.
    fn as_slice(&self) -> &[u8];

    /// Keep only the first `len` bytes. A `len` at or past the current length
    /// changes nothing (the contract of `Vec::truncate`).
    fn truncate(&mut self, len: usize);

    /// Append `bytes`, or refuse them with [`CodecError::BufferOverflow`] and leave the length
    /// as it was.
    fn append(&mut self, bytes: &[u8]) -> Result<(), Self::Error>;

    /// Append one byte.
    fn append_byte(&mut self, byte: u8) -> Result<(), Self::Error> {
        self.append(&[byte])
    }
}

/// Run `write` over `room` from its front: how many bytes it laid there, its refusal, or
/// [`CodecError::BufferOverflow`] where they do not fit.
///
/// The one place the end of the bytes is judged: a layout stores nothing past it and goes on
/// counting, so a writer asks nothing of its room and is answered here once.
#[inline(always)]
pub fn over_slice(
    room: &mut [u8],
    write: impl FnOnce(&mut Layout<'_>) -> Result<(), CodecError>,
) -> Result<usize, CodecError> {
    let mut out = Layout::window(room);
    write(&mut out)?;
    out.stored()
}

/// Run `write` with what it lays out appended to what `vector` holds. A refusal leaves the
/// vector as it was.
#[cfg(feature = "alloc")]
pub fn over_vec<T>(
    vector: &mut alloc::vec::Vec<u8>,
    write: impl FnOnce(&mut Layout<'_>) -> Result<T, CodecError>,
) -> Result<T, CodecError> {
    let at = vector.len();
    let mut grow = |bytes: &[u8]| {
        vector.extend_from_slice(bytes);
        Ok(())
    };
    let mut out = Layout::in_turn(crate::tx_buf::InTurn::new(&mut grow));
    let written = write(&mut out);
    if written.is_err() {
        vector.truncate(at);
    }
    written
}

/// Whether this build is the LEND-ONLY profile (`tx-lend-only`, fixed-memory
/// step S4): every frame the session sends is encoded into a slot its link
/// lends, and a send for which none is lent is a counted refusal, never a frame
/// built on the heap.
///
/// A constant and not only a `cfg`, so a crate that is written for the other
/// profile can read the fact: the AP's `wz-runtime-tokio` falls back to a heap
/// frame when its pool is dry, and a session that refused there instead would
/// be a regression no test of the AP's own configuration could see. Such a
/// crate refuses the build that disagrees with [`heap_fallback_profile!`](crate::heap_fallback_profile), raised
/// before its names resolve, and not with an assertion on this constant.
pub const TX_LEND_ONLY: bool = cfg!(feature = "tx-lend-only");

/// Whether this build compiled the per-session slot profile (`session-slot`,
/// fixed-memory step S5): `false` on every build the AP links. (Here, beside
/// [`TX_LEND_ONLY`], because this module is compiled in every build and the
/// session bundle's is not.)
///
/// A crate that shares this one with an MCU build and cannot work on that
/// profile does not assert this constant: it wraps its items in
/// [`heap_session_profile!`](crate::heap_session_profile). The selector does not
/// add to the heap forms, it replaces them (the session handle, the link sink,
/// the received extension chains), so a heap crate that a build graph unified it
/// into fails to type-check, and an assertion on a constant is evaluated after
/// the type check: its message is the one such a build does not print.
pub const SESSION_SLOT: bool = cfg!(feature = "session-slot");

/// The items given, on a build of the heap session profile; on a build that
/// compiled the per-session slot profile (`session-slot`), one `compile_error!`
/// that names the crate refused and the cause, and no item.
///
/// For a crate written for the heap profile only, at its root and given no
/// items (`"crate-name";`). Features unify across the build graph, and a
/// workspace-wide `--all-features` turns this selector on from every crate that
/// has it; without the refusal such a build reports each heap item of the crate
/// that the slot profile lacks, and no line of it names the selector. The
/// refusal is raised while the crate's macros expand, before the crate's items
/// are resolved or type-checked, so it is the first error of the build. Items
/// given to it are dropped with it and add no error of their own, but a root's
/// `mod` declarations are not given: rustfmt does not read a macro's body, and
/// the modules declared in one would be formatted by no `cargo fmt`.
#[cfg(not(feature = "session-slot"))]
#[macro_export]
macro_rules! heap_session_profile {
    ($krate:literal; $($items:tt)*) => { $($items)* };
}

/// See the heap-profile form of this macro: the refusal, on a build that
/// compiled the slot profile.
#[cfg(feature = "session-slot")]
#[macro_export]
macro_rules! heap_session_profile {
    ($krate:literal; $($items:tt)*) => {
        ::core::compile_error!(::core::concat!(
            $krate,
            " is written for the heap session profile, and this build turned on \
             `wz-session-core/session-slot`, the per-session slot profile of an MCU image. \
             The two are exclusive: the slot profile replaces the heap forms of the session \
             and does not add to them. The selector reached this crate by feature \
             unification (a workspace-wide `--all-features`, or a crate of this build that \
             names it on a dependency line); build this crate and the slot image apart."
        ));
    };
}

/// Nothing, on a build whose session falls back to the heap where a lent form cannot carry a
/// frame, a record or a key; on a build that compiled one of the cooperative C library's lend-only
/// selectors (`tx-lend-only`, `rx-lent-only`, `session-keeps-keyexprs`), one `compile_error!`
/// for each, naming the crate refused and the selector.
///
/// For a crate written for that fallback (the AP's), at its root (`"crate-name"`). A selector
/// compiles out names such a crate reads (`send_deferral` under `tx-lend-only`), and an assertion
/// on [`TX_LEND_ONLY`] is evaluated only after the crate's names resolve, so a build the selector
/// reached by feature unification stopped on an unresolved import that names no selector. This
/// refusal is raised while the crate's macros expand, before its names are resolved.
#[macro_export]
macro_rules! heap_fallback_profile {
    ($krate:literal) => {
        $crate::__refuse_tx_lend_only!($krate);
        $crate::__refuse_rx_lent_only!($krate);
        $crate::__refuse_session_keeps_keyexprs!($krate);
    };
}

/// One refusal of [`heap_fallback_profile!`](crate::heap_fallback_profile): nothing without `tx-lend-only`.
#[doc(hidden)]
#[cfg(not(feature = "tx-lend-only"))]
#[macro_export]
macro_rules! __refuse_tx_lend_only {
    ($krate:literal) => {};
}

/// One refusal of [`heap_fallback_profile!`](crate::heap_fallback_profile), on a build with `tx-lend-only`.
#[doc(hidden)]
#[cfg(feature = "tx-lend-only")]
#[macro_export]
macro_rules! __refuse_tx_lend_only {
    ($krate:literal) => {
        ::core::compile_error!(::core::concat!(
            $krate,
            " needs the heap fallback for a send the link lends no slot for, and this build \
             turned on `wz-session-core/tx-lend-only` (the MCU lend-only profile, and the \
             cooperative C library's: wz-capi-pico's `os-host`, `os-zephyr`). The selector \
             reached this crate by feature unification; a C library names one engine."
        ));
    };
}

/// One refusal of [`heap_fallback_profile!`](crate::heap_fallback_profile): nothing without `rx-lent-only`.
#[doc(hidden)]
#[cfg(not(feature = "rx-lent-only"))]
#[macro_export]
macro_rules! __refuse_rx_lent_only {
    ($krate:literal) => {};
}

/// One refusal of [`heap_fallback_profile!`](crate::heap_fallback_profile), on a build with `rx-lent-only`.
#[doc(hidden)]
#[cfg(feature = "rx-lent-only")]
#[macro_export]
macro_rules! __refuse_rx_lent_only {
    ($krate:literal) => {
        ::core::compile_error!(::core::concat!(
            $krate,
            " delivers through the owned projection what the lent form cannot carry, and this \
             build turned on `wz-session-core/rx-lent-only` (the lent-only receive of the \
             cooperative C library: wz-capi-pico's `os-host`, `os-zephyr`). The selector \
             reached this crate by feature unification; a C library names one engine."
        ));
    };
}

/// One refusal of [`heap_fallback_profile!`](crate::heap_fallback_profile): nothing without `session-keeps-keyexprs`.
#[doc(hidden)]
#[cfg(not(feature = "session-keeps-keyexprs"))]
#[macro_export]
macro_rules! __refuse_session_keeps_keyexprs {
    ($krate:literal) => {};
}

/// One refusal of [`heap_fallback_profile!`](crate::heap_fallback_profile), on a build with `session-keeps-keyexprs`.
#[doc(hidden)]
#[cfg(feature = "session-keeps-keyexprs")]
#[macro_export]
macro_rules! __refuse_session_keeps_keyexprs {
    ($krate:literal) => {
        ::core::compile_error!(::core::concat!(
            $krate,
            " reads the key expressions this node declared from the link it declared them \
             through, and this build turned on `wz-session-core/session-keeps-keyexprs` (the \
             cooperative C library's: wz-capi-pico's `os-host`, `os-zephyr`), which compiles \
             that table out. The selector reached this crate by feature unification; a C \
             library names one engine."
        ));
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A message that ends where its bytes do is stored whole, and one with a byte less of room is
    /// refused, whichever store comes last and wherever the room ends in it. Turned red by an
    /// `over_slice` that answers the length of a message that did not fit, or by a layout that
    /// takes a byte past its end.
    #[test]
    fn a_message_is_stored_to_the_last_byte_of_its_room_and_refused_one_byte_short() {
        let write = |out: &mut Layout<'_>| {
            out.byte(0x5d);
            out.vle(0x4000);
            out.bytes(&[1, 2, 3]);
            Ok(())
        };
        let whole = [0x5d, 0x80, 0x80, 0x01, 1, 2, 3];
        let mut storage = [0u8; 8];
        for room in 0..storage.len() {
            let answer = over_slice(&mut storage[..room], write);
            if room < whole.len() {
                assert_eq!(answer, Err(CodecError::BufferOverflow), "{room} bytes");
            } else {
                assert_eq!(answer, Ok(whole.len()));
                assert_eq!(storage[..whole.len()], whole);
            }
            assert_eq!(storage[room], 0, "nothing past {room} bytes");
        }
        assert_eq!(over_slice(&mut storage, write), Ok(whole.len()));
    }

    /// A writer's own refusal is its answer, whether or not what it laid before it fitted. Turned
    /// red by an `over_slice` that answers the room of a message its writer refused.
    #[test]
    fn a_refusal_is_the_writers_answer() {
        let refuse = |out: &mut Layout<'_>| {
            out.bytes(&[1, 2, 3]);
            Err(CodecError::LengthOutOfRange)
        };
        for room in [2, 8] {
            let mut storage = [0u8; 8];
            assert_eq!(
                over_slice(&mut storage[..room], refuse),
                Err(CodecError::LengthOutOfRange)
            );
        }
    }

    /// What is laid out over a vector follows what it holds, and a refused message leaves it as it
    /// was. Turned red by an `over_vec` that writes from the vector's front, or keeps the part a
    /// refused writer laid out.
    #[cfg(feature = "alloc")]
    #[test]
    fn a_vector_is_appended_to_and_keeps_nothing_of_a_refused_message() {
        let mut vector = std::vec![9u8];
        let answer = over_vec(&mut vector, |out| {
            out.byte(1);
            out.vle(300);
            out.bytes(&[2, 3]);
            Ok(out.counted())
        });
        assert_eq!(answer, Ok(5), "the writer's answer");
        assert_eq!(vector, [9, 1, 0xac, 0x02, 2, 3]);
        let refused: Result<(), CodecError> = over_vec(&mut vector, |out| {
            out.byte(7);
            Err(CodecError::LengthOutOfRange)
        });
        assert_eq!(refused, Err(CodecError::LengthOutOfRange));
        assert_eq!(vector, [9, 1, 0xac, 0x02, 2, 3]);
    }

    #[cfg(not(feature = "session-slot"))]
    crate::heap_session_profile! {
        "wz-session-core";
        fn given_to_the_heap_profile() -> u8 {
            7
        }
    }

    // The slot arm is a `compile_error!` and has no test that can compile; the
    // build it refuses is the check (`wz-capi-coop` with the selector unified).
    #[cfg(not(feature = "session-slot"))]
    #[test]
    fn the_heap_profile_compiles_the_items_it_is_given() {
        assert_eq!(given_to_the_heap_profile(), 7);
    }
}
