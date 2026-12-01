// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The structs a door writes into the program's memory or reads from it, each sized by the program.
//!
//! Such a struct starts with `struct_size`, a `size_t` the program sets to the size of the struct
//! it was compiled with. A field is added at the end of its struct; a program compiled before it
//! hands a shorter struct, whose bytes past its size are not the library's to touch.
//!
//! A door that writes one ([`Out`]) writes no further than `struct_size`, sets it to the bytes it
//! wrote, and refuses a struct shorter than the fields every program of it has
//! ([`SizedOut::BASE`]) with `Z_EINVAL`, writing nothing.
//!
//! A door that reads one ([`read_in`]) reads no further than `struct_size`, a field past it read as
//! zero, which each such struct makes its field's absent value (a call as NULL); it refuses a struct
//! shorter than its base ([`SizedIn::BASE`]) with `Z_EINVAL`, and one longer than this build's
//! whose bytes past it are not all zero with `ZEXT_ERR_UNSUPPORTED`: a program that sets a field
//! expects it to act, and this library does not have it. It is the reading of the Linux kernel's
//! `copy_struct_from_user`.

use core::mem::size_of;
use core::ptr;

use crate::result::{ZResult, Z_EINVAL, Z_ERR_NULL};

/// A struct a door writes into memory the program sized.
///
/// # Safety
/// The implementor is `#[repr(C)]` and its first field is `struct_size: usize`.
#[cfg(any(
    feature = "object-pool",
    feature = "session-memory",
    feature = "event-ring",
    feature = "segment-sender",
    all(
        not(wz_additional_apart),
        any(
            feature = "e2e-receiver",
            feature = "instance-key",
            feature = "message-catalog",
            feature = "replay-cache"
        )
    )
))]
pub(crate) unsafe trait SizedOut: Copy {
    /// The bytes of the fields every program of this struct has: its size when it took
    /// `struct_size`. A field added later lies past them, and leaves this as it is.
    const BASE: usize;
}

/// The program's struct a door writes, its `struct_size` read and found long enough.
#[cfg(any(
    feature = "object-pool",
    feature = "session-memory",
    feature = "event-ring",
    feature = "segment-sender",
    all(
        not(wz_additional_apart),
        any(
            feature = "e2e-receiver",
            feature = "instance-key",
            feature = "message-catalog",
            feature = "replay-cache"
        )
    )
))]
pub(crate) struct Out<T> {
    at: *mut T,
    /// The bytes the door writes: the program's `struct_size`, at most this build's struct.
    room: usize,
}

#[cfg(any(
    feature = "object-pool",
    feature = "session-memory",
    feature = "event-ring",
    feature = "segment-sender",
    all(
        not(wz_additional_apart),
        any(
            feature = "e2e-receiver",
            feature = "instance-key",
            feature = "message-catalog",
            feature = "replay-cache"
        )
    )
))]
impl<T: SizedOut> Out<T> {
    /// The program's struct at `at`: `Z_ERR_NULL` for a null `at`, `Z_EINVAL` for a
    /// `struct_size` under [`SizedOut::BASE`]; nothing is written either way.
    ///
    /// # Safety
    /// `at` is null or points at a struct whose first field is `struct_size`, with that many bytes
    /// writable for as long as the [`Out`] is used. No alignment is assumed.
    pub(crate) unsafe fn of(at: *mut T) -> Result<Self, ZResult> {
        if at.is_null() {
            return Err(Z_ERR_NULL);
        }
        // SAFETY: the caller's: `struct_size` is the first word, read alone since the struct may
        // be shorter than this build's.
        let declared = unsafe { at.cast::<usize>().read_unaligned() };
        if declared < T::BASE {
            return Err(Z_EINVAL);
        }
        Ok(Self {
            at,
            room: declared.min(size_of::<T>()),
        })
    }

    /// Write `value` as far as the program's struct holds, `struct_size` set to the bytes written.
    pub(crate) fn put(&self, value: &T) {
        // SAFETY: `Self::of`'s caller promised `struct_size` writable bytes at `at`, and `room` is
        // at most that and at most `T`'s size; the copy is of bytes, which need no alignment.
        unsafe {
            ptr::copy_nonoverlapping(
                ptr::from_ref(value).cast::<u8>(),
                self.at.cast::<u8>(),
                self.room,
            );
            self.at.cast::<usize>().write_unaligned(self.room);
        }
    }
}

/// A struct a door reads from memory the program sized.
///
/// # Safety
/// The implementor is `#[repr(C)]`, its first field is `struct_size: usize`, and a value of all
/// zero bytes is a valid one, each field's absent value.
#[cfg(any(feature = "app-transport", feature = "time-base"))]
pub(crate) unsafe trait SizedIn: Sized {
    /// The bytes of the fields every program of this struct has; a field added later lies past
    /// them. At least `struct_size` itself.
    const BASE: usize;
}

/// The program's struct at `at`, read no further than its `struct_size` into a struct of this
/// build's layout whose fields past it are zero: `Z_ERR_NULL` for a null `at`, `Z_EINVAL` for a
/// `struct_size` under [`SizedIn::BASE`], `ZEXT_ERR_UNSUPPORTED` for one past this build's struct
/// whose bytes past it are not all zero.
///
/// # Safety
/// `at` is null or points at a struct whose first field is `struct_size`, with that many bytes
/// readable. No alignment is assumed.
#[cfg(any(feature = "app-transport", feature = "time-base"))]
pub(crate) unsafe fn read_in<T: SizedIn>(at: *const T) -> Result<T, ZResult> {
    const { assert!(T::BASE >= size_of::<usize>() && T::BASE <= size_of::<T>()) };
    if at.is_null() {
        return Err(Z_ERR_NULL);
    }
    // SAFETY: the caller's: `struct_size` is the first word, read alone since the struct may be
    // shorter than this build's.
    let declared = unsafe { at.cast::<usize>().read_unaligned() };
    if declared < T::BASE {
        return Err(Z_EINVAL);
    }
    let own = size_of::<T>();
    if let Some(past) = declared.checked_sub(own).filter(|past| *past > 0) {
        // SAFETY: the caller promised `declared` readable bytes, and `own + past` is `declared`.
        let tail = unsafe { core::slice::from_raw_parts(at.cast::<u8>().add(own), past) };
        if tail.iter().any(|byte| *byte != 0) {
            return Err(crate::result::ZEXT_ERR_UNSUPPORTED);
        }
    }
    let mut value = core::mem::MaybeUninit::<T>::zeroed();
    // SAFETY: `declared.min(own)` bytes are readable at `at` (the caller's) and writable in
    // `value`; all-zero bytes are a valid `T` and the bytes copied over them are those of a `T`
    // the program laid out, its first word the size it declared.
    unsafe {
        ptr::copy_nonoverlapping(
            at.cast::<u8>(),
            value.as_mut_ptr().cast::<u8>(),
            declared.min(own),
        );
        Ok(value.assume_init())
    }
}

/// The checks every door that reads a sized struct is held to: `full`, this build's struct whole,
/// is taken; its first [`SizedIn::BASE`] bytes in a buffer exactly that long, `struct_size` the
/// base, are taken (a read past them is a fault the sanitizer and Miri lanes see); a `struct_size`
/// a byte under the base, and 0, answer `Z_EINVAL`; a struct longer than this build's is taken
/// when its bytes past it are zero and answers `ZEXT_ERR_UNSUPPORTED` when one is not. `door`
/// is called with each and answers its code, letting go of what it made.
#[cfg(test)]
#[cfg(any(feature = "app-transport", feature = "time-base"))]
pub(crate) fn the_size_rule_holds<T: SizedIn>(
    full: &T,
    taken: ZResult,
    mut door: impl FnMut(*const T) -> ZResult,
) {
    use crate::result::ZEXT_ERR_UNSUPPORTED;
    let own = size_of::<T>();
    let mut bytes = vec![0u8; own];
    // SAFETY: `bytes` holds `own` bytes, a copy of `full`'s.
    unsafe { ptr::copy_nonoverlapping(ptr::from_ref(full).cast::<u8>(), bytes.as_mut_ptr(), own) };
    let sized = |size: usize, mut bytes: Vec<u8>| {
        if let Some(word) = bytes.get_mut(..size_of::<usize>()) {
            word.copy_from_slice(&size.to_ne_bytes());
        }
        bytes.into_boxed_slice()
    };
    let whole = sized(own, bytes.clone());
    assert_eq!(door(whole.as_ptr().cast()), taken, "this build's struct");
    let base = sized(T::BASE, bytes[..T::BASE].to_vec());
    assert_eq!(base.len(), T::BASE);
    assert_eq!(
        door(base.as_ptr().cast()),
        taken,
        "a struct of the base alone"
    );
    for short in [T::BASE - 1, 0] {
        let held = sized(short, bytes.clone());
        assert_eq!(
            door(held.as_ptr().cast()),
            Z_EINVAL,
            "a struct_size of {short}"
        );
    }
    let mut longer = bytes.clone();
    longer.extend_from_slice(&[0; 16]);
    let zero_tail = sized(own + 16, longer.clone());
    assert_eq!(
        door(zero_tail.as_ptr().cast()),
        taken,
        "a longer struct, its tail zero"
    );
    if let Some(last) = longer.last_mut() {
        *last = 1;
    }
    let set_tail = sized(own + 16, longer);
    assert_eq!(
        door(set_tail.as_ptr().cast()),
        ZEXT_ERR_UNSUPPORTED,
        "a longer struct with a field this build does not have"
    );
}

/// The check every door of a sized struct has: one handed a `struct_size` a byte short of the
/// base answers `refused` (`Z_EINVAL` from a door that answers a code) and changes no byte of the
/// struct, `struct_size` among them.
#[cfg(test)]
#[cfg(any(
    feature = "object-pool",
    feature = "session-memory",
    feature = "event-ring",
    feature = "segment-sender",
    all(
        not(wz_additional_apart),
        any(
            feature = "e2e-receiver",
            feature = "instance-key",
            feature = "message-catalog",
            feature = "replay-cache"
        )
    )
))]
pub(crate) fn a_short_struct_is_refused_untouched<T: SizedOut, R: PartialEq + core::fmt::Debug>(
    door: impl FnOnce(*mut T) -> R,
    refused: R,
) {
    let mut held = core::mem::MaybeUninit::<T>::uninit();
    let at = held.as_mut_ptr();
    // SAFETY: `held` is this function's, `size_of::<T>()` bytes; its first word is `struct_size`.
    unsafe {
        ptr::write_bytes(at.cast::<u8>(), 0xA5, size_of::<T>());
        at.cast::<usize>().write_unaligned(T::BASE - 1);
    }
    assert_eq!(door(at), refused);
    // SAFETY: as above; every byte was written before the door ran.
    let (size, rest) = unsafe {
        (
            at.cast::<usize>().read_unaligned(),
            core::slice::from_raw_parts(
                at.cast::<u8>().add(size_of::<usize>()),
                size_of::<T>() - size_of::<usize>(),
            ),
        )
    };
    assert_eq!(size, T::BASE - 1, "a refused struct keeps its size");
    assert!(
        rest.iter().all(|byte| *byte == 0xA5),
        "a refused struct is left as it was"
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A struct as it is after a field was added past its base.
    #[repr(C)]
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    struct Grown {
        struct_size: usize,
        first: u64,
        added: u64,
    }

    // SAFETY: `#[repr(C)]`, `struct_size` first.
    #[cfg(any(
        feature = "object-pool",
        feature = "session-memory",
        feature = "event-ring",
        feature = "segment-sender",
        all(
            not(wz_additional_apart),
            any(
                feature = "e2e-receiver",
                feature = "instance-key",
                feature = "message-catalog",
                feature = "replay-cache"
            )
        )
    ))]
    unsafe impl SizedOut for Grown {
        const BASE: usize = core::mem::offset_of!(Grown, added);
    }

    #[cfg(any(
        feature = "object-pool",
        feature = "session-memory",
        feature = "event-ring",
        feature = "segment-sender",
        all(
            not(wz_additional_apart),
            any(
                feature = "e2e-receiver",
                feature = "instance-key",
                feature = "message-catalog",
                feature = "replay-cache"
            )
        )
    ))]
    const VALUE: Grown = Grown {
        struct_size: 0,
        first: 7,
        added: 9,
    };

    /// A program compiled before `added` has its `first` written and not a byte past its size,
    /// and is told the bytes written. Turned red by a write of the whole of this build's struct.
    #[cfg(any(
        feature = "object-pool",
        feature = "session-memory",
        feature = "event-ring",
        feature = "segment-sender",
        all(
            not(wz_additional_apart),
            any(
                feature = "e2e-receiver",
                feature = "instance-key",
                feature = "message-catalog",
                feature = "replay-cache"
            )
        )
    ))]
    #[test]
    fn an_older_struct_has_only_its_own_fields_written() {
        let mut held = Grown {
            struct_size: Grown::BASE,
            first: 0,
            added: 0xA5A5,
        };
        // SAFETY: `held` is a live struct of more bytes than its `struct_size`.
        let out = unsafe { Out::of(&mut held) }.expect("a struct of the base is written");
        out.put(&VALUE);
        assert_eq!(
            held,
            Grown {
                struct_size: Grown::BASE,
                first: 7,
                added: 0xA5A5,
            }
        );
    }

    /// A struct of this build's size, or a later build's larger one, has every field this build
    /// has written, and `struct_size` says how many bytes that was.
    #[cfg(any(
        feature = "object-pool",
        feature = "session-memory",
        feature = "event-ring",
        feature = "segment-sender",
        all(
            not(wz_additional_apart),
            any(
                feature = "e2e-receiver",
                feature = "instance-key",
                feature = "message-catalog",
                feature = "replay-cache"
            )
        )
    ))]
    #[test]
    fn a_struct_of_this_size_or_larger_has_every_field_written() {
        #[repr(C)]
        struct Later {
            grown: Grown,
            later: u64,
        }
        let mut held = Later {
            grown: Grown {
                struct_size: size_of::<Later>(),
                first: 0,
                added: 0,
            },
            later: 0xA5A5,
        };
        // SAFETY: `held` holds `struct_size` bytes from its first field on.
        let out = unsafe { Out::of(ptr::addr_of_mut!(held).cast::<Grown>()) }.expect("written");
        out.put(&VALUE);
        assert_eq!(held.grown.struct_size, size_of::<Grown>());
        assert_eq!(
            held.grown,
            Grown {
                struct_size: size_of::<Grown>(),
                ..VALUE
            }
        );
        assert_eq!(
            held.later, 0xA5A5,
            "past this build's struct is the program's"
        );
    }

    /// A struct short of the base, by a byte or entirely, is refused untouched; a null one is
    /// refused as null. Turned red by a door that writes before it reads the size.
    #[cfg(any(
        feature = "object-pool",
        feature = "session-memory",
        feature = "event-ring",
        feature = "segment-sender",
        all(
            not(wz_additional_apart),
            any(
                feature = "e2e-receiver",
                feature = "instance-key",
                feature = "message-catalog",
                feature = "replay-cache"
            )
        )
    ))]
    #[test]
    fn a_struct_short_of_the_base_is_refused() {
        a_short_struct_is_refused_untouched::<Grown, _>(
            |at| {
                // SAFETY: `at` is a live struct of this build's size.
                unsafe { Out::of(at) }.map_or_else(|code| code, |_| 0)
            },
            Z_EINVAL,
        );
        let mut empty = Grown {
            struct_size: 0,
            first: 1,
            added: 2,
        };
        // SAFETY: as above.
        assert_eq!(unsafe { Out::of(&mut empty) }.err(), Some(Z_EINVAL));
        assert_eq!((empty.first, empty.added), (1, 2));
        // SAFETY: a null pointer is the case under test.
        assert_eq!(
            unsafe { Out::<Grown>::of(ptr::null_mut()) }.err(),
            Some(Z_ERR_NULL)
        );
    }

    // SAFETY: `#[repr(C)]`, `struct_size` first, and all-zero bytes are a `Grown`.
    #[cfg(any(feature = "app-transport", feature = "time-base"))]
    unsafe impl SizedIn for Grown {
        const BASE: usize = core::mem::offset_of!(Grown, added);
    }

    /// A struct of the base, in a buffer exactly that long, is read with the field past it zero;
    /// this build's struct is read whole. Turned red by a read of this build's struct whatever the
    /// program's size, which reads past the shorter buffer.
    #[cfg(any(feature = "app-transport", feature = "time-base"))]
    #[test]
    fn a_struct_is_read_no_further_than_its_size() {
        let full = Grown {
            struct_size: size_of::<Grown>(),
            first: 7,
            added: 9,
        };
        // SAFETY: `full` is a live struct of its `struct_size`.
        assert_eq!(unsafe { read_in(&full) }, Ok(full));
        let mut bytes = vec![0xA5u8; Grown::BASE].into_boxed_slice();
        bytes[..size_of::<usize>()].copy_from_slice(&Grown::BASE.to_ne_bytes());
        bytes[size_of::<usize>()..].copy_from_slice(&7u64.to_ne_bytes());
        // SAFETY: `bytes` holds exactly `struct_size` bytes.
        let read = unsafe { read_in(bytes.as_ptr().cast::<Grown>()) };
        assert_eq!(
            read,
            Ok(Grown {
                struct_size: Grown::BASE,
                first: 7,
                added: 0,
            })
        );
    }

    /// The rule's whole check over the reading itself: short, zero, longer with and without a
    /// field this build does not have. Turned red by a reading that skips the tail's check.
    #[cfg(any(feature = "app-transport", feature = "time-base"))]
    #[test]
    fn the_reading_holds_the_size_rule() {
        let full = Grown {
            struct_size: size_of::<Grown>(),
            first: 7,
            added: 9,
        };
        the_size_rule_holds(&full, 0, |at| {
            // SAFETY: the rule's buffers hold their `struct_size` bytes.
            unsafe { read_in(at) }.map_or_else(|code| code, |_| 0)
        });
        // SAFETY: a null pointer is the case under test.
        assert_eq!(
            unsafe { read_in::<Grown>(ptr::null()) }.err(),
            Some(Z_ERR_NULL)
        );
    }
}
