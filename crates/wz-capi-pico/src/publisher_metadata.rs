// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A live publisher's metadata, what its writes that state none of their own carry: an encoding,
//! an attachment and a source, changed and read (`zext_publisher_set_metadata`,
//! `zext_publisher_get_metadata`), in the bytes its declaration reserved for them
//! (`zext_publisher_get_capacity`, `zext_publisher_options_t`), of the `publisher-settings`
//! capability (`docs/design/zext-publication-options.md`, section 2).
//!
//! zenoh-pico keeps a publisher's declared encoding and takes an attachment and a source at each
//! write, from the program. Here the library holds them, copied as they are stated into the record
//! the publisher's write filter's row keeps (`crate::publisher_record`), so a write lends them and
//! copies none.

use wz_session_core::sample::EncodingRef;

use crate::encoding::{encoding_view, z_loaned_encoding_t};
use crate::publisher_record::{MetadataAt, MetadataChange, MetadataRoom};
use crate::pubsub::{publisher_on, z_loaned_publisher_t, z_source_info_t};
use crate::result::{ZResult, ZEXT_ERR_UNSUPPORTED, Z_EINVAL, Z_ERR_SYSTEM_OUT_OF_MEMORY, Z_OK};
use crate::sized::{Out, SizedOut};

/// The bits of [`zext_publisher_metadata_t::stated`] and of a capacity's `metadata`
/// (`ZEXT_METADATA_*`).
pub type zext_metadata_stated_t = u32;

/// The `encoding` member is stated.
pub const ZEXT_METADATA_ENCODING: zext_metadata_stated_t = 1;

/// The `attachment` and `attachment_len` members are stated.
pub const ZEXT_METADATA_ATTACHMENT: zext_metadata_stated_t = 1 << 1;

/// The `source_info` member is stated.
pub const ZEXT_METADATA_SOURCE_INFO: zext_metadata_stated_t = 1 << 2;

/// Every bit of `stated` this library has a member for.
const METADATA_KNOWN: u32 =
    ZEXT_METADATA_ENCODING | ZEXT_METADATA_ATTACHMENT | ZEXT_METADATA_SOURCE_INFO;

/// A publisher's metadata, as `zext_publisher_get_metadata` writes it and
/// `zext_publisher_set_metadata` reads it, in a struct the program sized. Each member is BORROWED:
/// from the program for a change, which copies it, and from the publisher for a read, until its
/// metadata is changed again or it is undeclared.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct zext_publisher_metadata_t {
    /// The bytes of the struct the program was compiled with; the read sets it to the bytes it
    /// wrote.
    pub struct_size: usize,
    /// The `ZEXT_METADATA_*` bits of the members that are stated: those held as read, those to
    /// change as handed to the change.
    pub stated: zext_metadata_stated_t,
    /// Zero.
    pub reserved: u32,
    /// The encoding of a put that states none; null for none, which leaves the one the publisher
    /// was declared with.
    pub encoding: *const z_loaned_encoding_t,
    /// The attachment of a write that states none; null for none.
    pub attachment: *const u8,
    /// The bytes of `attachment`; 0 when it is null.
    pub attachment_len: usize,
    /// The source of a write that states none; null for none.
    pub source_info: *const z_source_info_t,
}

impl Default for zext_publisher_metadata_t {
    /// Nothing stated, in a struct of this build's size.
    fn default() -> Self {
        Self {
            struct_size: core::mem::size_of::<Self>(),
            stated: 0,
            reserved: 0,
            encoding: core::ptr::null(),
            attachment: core::ptr::null(),
            attachment_len: 0,
            source_info: core::ptr::null(),
        }
    }
}

// SAFETY: `#[repr(C)]`, `struct_size` first.
unsafe impl SizedOut for zext_publisher_metadata_t {
    const BASE: usize = core::mem::size_of::<Self>();
}

// SAFETY: `#[repr(C)]`, `struct_size` first, and all-zero bytes are its absent values: nothing
// stated.
unsafe impl crate::sized_in::SizedIn for zext_publisher_metadata_t {
    const BASE: usize = core::mem::size_of::<Self>();
}

/// What a publisher's declaration reserved for it for its life, in a struct the program sized:
/// what its metadata may be, and how many matching listeners are its own.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct zext_publisher_capacity_t {
    /// The bytes of the struct the program was compiled with; the bytes written, once written.
    pub struct_size: usize,
    /// The `ZEXT_METADATA_*` bits of the members a change may state: every one but the attachment
    /// of a publisher with no room for one.
    pub metadata: zext_metadata_stated_t,
    /// The most bytes of the schema of the encoding it is changed to.
    pub schema_capacity: u32,
    /// The most bytes of its attachment.
    pub attachment_capacity: u32,
    /// Zero.
    pub reserved: u32,
    /// The matching listeners of the publisher's reserved of the session's, of which no other's is
    /// declared in the place.
    pub matching_listeners: u32,
    /// Zero.
    pub reserved_end: u32,
}

// SAFETY: `#[repr(C)]`, `struct_size` first. The members from `matching_listeners` on were added
// past the struct as it was made.
unsafe impl SizedOut for zext_publisher_capacity_t {
    const BASE: usize = core::mem::offset_of!(Self, matching_listeners);
}

/// What a publisher with `room` may hold and `matching_listeners` reserved.
fn capacity_of(room: MetadataRoom, matching_listeners: u32) -> zext_publisher_capacity_t {
    zext_publisher_capacity_t {
        struct_size: core::mem::size_of::<zext_publisher_capacity_t>(),
        metadata: if room.attachment == 0 {
            METADATA_KNOWN & !ZEXT_METADATA_ATTACHMENT
        } else {
            METADATA_KNOWN
        },
        schema_capacity: room.schema,
        attachment_capacity: room.attachment,
        reserved: 0,
        matching_listeners,
        reserved_end: 0,
    }
}

/// The metadata that lies `at`, its members stated.
fn metadata_of(at: &MetadataAt) -> zext_publisher_metadata_t {
    let stated = |held: bool, member: u32| if held { member } else { 0 };
    zext_publisher_metadata_t {
        struct_size: core::mem::size_of::<zext_publisher_metadata_t>(),
        stated: stated(!at.encoding.is_null(), ZEXT_METADATA_ENCODING)
            | stated(!at.attachment.is_null(), ZEXT_METADATA_ATTACHMENT)
            | stated(!at.source_info.is_null(), ZEXT_METADATA_SOURCE_INFO),
        reserved: 0,
        encoding: at.encoding,
        attachment: at.attachment,
        attachment_len: at.attachment_len,
        source_info: at.source_info,
    }
}

/// The change `metadata` states, its encoding `encoding`: a member stated and null holds that member no more, and a source of an
/// all-zero id is none, as a write's own is. `ZEXT_ERR_UNSUPPORTED` for a bit of `stated` this
/// library has no member for or a reserved byte set; `Z_EINVAL` for a length with no attachment;
/// `_Z_ERR_SYSTEM_OUT_OF_MEMORY` for a length no room holds.
///
/// # Safety
/// Each stated member of `metadata` is null or readable, the attachment for its length, for `'a`.
unsafe fn change_of<'a>(
    metadata: &zext_publisher_metadata_t,
    encoding: Option<EncodingRef<'a>>,
) -> Result<MetadataChange<'a>, ZResult> {
    if metadata.reserved != 0 || metadata.stated & !METADATA_KNOWN != 0 {
        return Err(ZEXT_ERR_UNSUPPORTED);
    }
    let stated = |member: u32| metadata.stated & member != 0;
    let attachment = if !stated(ZEXT_METADATA_ATTACHMENT) {
        None
    } else if metadata.attachment.is_null() {
        if metadata.attachment_len != 0 {
            return Err(Z_EINVAL);
        }
        Some(None)
    } else {
        if isize::try_from(metadata.attachment_len).is_err() {
            return Err(Z_ERR_SYSTEM_OUT_OF_MEMORY);
        }
        // SAFETY: the caller's: that many readable bytes, no more than a slice holds.
        Some(Some(unsafe {
            core::slice::from_raw_parts(metadata.attachment, metadata.attachment_len)
        }))
    };
    Ok(MetadataChange {
        encoding: stated(ZEXT_METADATA_ENCODING).then_some(encoding),
        attachment,
        // SAFETY: the caller's: a readable source or null.
        source_info: stated(ZEXT_METADATA_SOURCE_INFO).then(|| unsafe {
            metadata
                .source_info
                .as_ref()
                .and_then(z_source_info_t::checked)
                .copied()
        }),
    })
}

/// Change the members `metadata` states of what `publisher`'s writes carry, from its next write on:
/// each is copied, and carried by every put and delete that states none of its own, the encoding
/// by puts alone. A member stated and null is carried no more; a write in flight on another thread
/// carries wholly what stood before the change or wholly what stands after it.
///
/// Refused, nothing changes: `Z_ERR_NULL` for a null argument; `Z_ERR_SESSION_CLOSED` for a publisher whose session is gone;
/// `Z_EINVAL` for a short struct or a
/// length with no attachment; `ZEXT_ERR_UNSUPPORTED` for a bit of `stated` or a reserved byte this
/// library does not have; `_Z_ERR_SYSTEM_OUT_OF_MEMORY` for a schema or an attachment past the
/// bytes the publisher was declared with, and where the session has no room left for what is
/// stated; `ZEXT_ERR_BUSY` while another thread changes the publisher's metadata, and while a write
/// is still sent with what the change before this one replaced.
///
/// # Safety
/// `publisher` is null or a live loaned publisher; `metadata` is null or a struct of
/// `struct_size` readable bytes whose stated members are each null or readable, the attachment for
/// its length.
#[no_mangle]
pub unsafe extern "C" fn zext_publisher_set_metadata(
    publisher: *const z_loaned_publisher_t,
    metadata: *const zext_publisher_metadata_t,
) -> ZResult {
    crate::ffi::guarded(|| {
        // SAFETY: the caller's: a null or live loaned publisher.
        let handle = match unsafe { publisher_on(publisher) } {
            Ok(handle) => handle,
            Err(code) => return code,
        };
        // SAFETY: the caller's.
        let metadata = match unsafe { crate::sized_in::read_in(metadata) } {
            Ok(metadata) => metadata,
            Err(code) => return code,
        };
        let encoding = if metadata.stated & ZEXT_METADATA_ENCODING == 0 {
            None
        } else {
            // SAFETY: the caller's: a live loan or null.
            unsafe { encoding_view(metadata.encoding) }
        };
        // SAFETY: the caller's.
        match unsafe { change_of(&metadata, encoding) } {
            Ok(_) if metadata.stated == 0 => Z_OK,
            Ok(change) => handle
                .change_metadata(change)
                .map_or_else(|code| code, |()| Z_OK),
            Err(code) => code,
        }
    })
}

/// Write the metadata `publisher`'s writes carry into `out`, `stated` naming the members it holds
/// and each member where the publisher keeps it, valid until its metadata is changed again or it
/// is undeclared; the encoding it was declared with is not among them
/// (`zext_publisher_get_encoding`). Handed back to a change whole, it changes nothing. `Z_OK`;
/// `Z_ERR_NULL` for a null `publisher` or `out`; `Z_EINVAL` for a `struct_size` short of the
/// struct; `Z_ERR_SESSION_CLOSED` for a publisher whose session is gone. Nothing is written when refused.
///
/// # Safety
/// `publisher` is null or a live loaned publisher; `out` is null or a struct of `struct_size`
/// writable bytes.
#[no_mangle]
pub unsafe extern "C" fn zext_publisher_get_metadata(
    publisher: *const z_loaned_publisher_t,
    out: *mut zext_publisher_metadata_t,
) -> ZResult {
    crate::ffi::guarded(|| {
        // SAFETY: the caller's: a null or live loaned publisher.
        let handle = match unsafe { publisher_on(publisher) } {
            Ok(handle) => handle,
            Err(code) => return code,
        };
        // SAFETY: the caller's.
        let out = match unsafe { Out::of(out) } {
            Ok(out) => out,
            Err(code) => return code,
        };
        out.put(
            &handle
                .metadata()
                .map_or_else(zext_publisher_metadata_t::default, |at| metadata_of(&at)),
        );
        Z_OK
    })
}

/// Write what `publisher`'s declaration reserved for it into `out` (`zext_publisher_options_t`):
/// the members a change of its metadata may state, the most bytes of an encoding's schema and of
/// an attachment, and the matching listeners, 0 for a publisher declared with none. `Z_OK`; `Z_ERR_NULL` for a
/// null `publisher` or `out`; `Z_EINVAL` for a `struct_size` short of the struct; `Z_ERR_SESSION_CLOSED` for a publisher whose session is gone.
/// Nothing is written when refused.
///
/// # Safety
/// `publisher` is null or a live loaned publisher; `out` is null or a struct of `struct_size`
/// writable bytes.
#[no_mangle]
pub unsafe extern "C" fn zext_publisher_get_capacity(
    publisher: *const z_loaned_publisher_t,
    out: *mut zext_publisher_capacity_t,
) -> ZResult {
    crate::ffi::guarded(|| {
        // SAFETY: the caller's: a null or live loaned publisher.
        let handle = match unsafe { publisher_on(publisher) } {
            Ok(handle) => handle,
            Err(code) => return code,
        };
        // SAFETY: the caller's.
        let out = match unsafe { Out::of(out) } {
            Ok(out) => out,
            Err(code) => return code,
        };
        out.put(&capacity_of(
            handle.metadata_room(),
            handle.reserved_listeners(),
        ));
        Z_OK
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::result::Z_ERR_NULL;

    /// The structs have no padding on this target: their members' bytes add up to their sizes.
    /// Turned red by a member added or resized without the reserved bytes moving with it.
    #[test]
    fn the_structs_have_no_padding() {
        use core::mem::size_of;
        assert_eq!(
            size_of::<zext_publisher_metadata_t>(),
            2 * size_of::<usize>() + 8 + 3 * size_of::<*const u8>()
        );
        assert_eq!(
            size_of::<zext_publisher_capacity_t>(),
            size_of::<usize>() + 24
        );
        assert_eq!(
            <zext_publisher_capacity_t as SizedOut>::BASE,
            size_of::<usize>() + 16,
            "a program built before `matching_listeners` has the members before it"
        );
    }

    /// What a change states is read member by member: one not stated is left, one stated and null
    /// is held no more, and a source of an all-zero id is none. Refused: a bit or a reserved byte
    /// this library does not have, and a length with no attachment, which a length past what a
    /// slice holds is not. Turned red by a member read unstated, or a refusal taken.
    #[test]
    fn a_change_reads_only_what_it_states() {
        let source = z_source_info_t {
            _source_id: crate::entity::z_entity_global_id_t {
                zid: crate::zid::z_id_t { id: [9; 16] },
                eid: 1,
            },
            _source_sn: 2,
        };
        let full = zext_publisher_metadata_t {
            attachment: b"ab".as_ptr(),
            attachment_len: 2,
            source_info: &source,
            ..zext_publisher_metadata_t::default()
        };
        // SAFETY: every member is null or a live local of this frame; the encoding is null, read as
        // none.
        let of = |metadata: &zext_publisher_metadata_t| unsafe { change_of(metadata, None) };
        let read = of(&full).expect("nothing stated");
        assert!(read.encoding.is_none() && read.attachment.is_none());
        assert!(read.source_info.is_none());
        let read = of(&zext_publisher_metadata_t {
            stated: METADATA_KNOWN,
            ..full
        })
        .expect("stated");
        assert_eq!(read.encoding, Some(None), "null: held no more");
        assert_eq!(read.attachment, Some(Some(&b"ab"[..])));
        assert_eq!(
            read.source_info
                .flatten()
                .map(|info| (info._source_id.eid, info._source_sn)),
            Some((1, 2))
        );
        let unset = z_source_info_t::empty();
        let read = of(&zext_publisher_metadata_t {
            stated: METADATA_KNOWN,
            attachment: core::ptr::null(),
            attachment_len: 0,
            source_info: &unset,
            ..full
        })
        .expect("stated");
        assert_eq!(read.attachment, Some(None));
        assert!(read.source_info.is_some_and(|info| info.is_none()));
        for (refused, code) in [
            (
                zext_publisher_metadata_t {
                    stated: 1 << 3,
                    ..full
                },
                ZEXT_ERR_UNSUPPORTED,
            ),
            (
                zext_publisher_metadata_t {
                    reserved: 1,
                    ..full
                },
                ZEXT_ERR_UNSUPPORTED,
            ),
            (
                zext_publisher_metadata_t {
                    stated: ZEXT_METADATA_ATTACHMENT,
                    attachment: core::ptr::null(),
                    ..full
                },
                Z_EINVAL,
            ),
            (
                zext_publisher_metadata_t {
                    stated: ZEXT_METADATA_ATTACHMENT,
                    attachment_len: usize::MAX,
                    ..full
                },
                Z_ERR_SYSTEM_OUT_OF_MEMORY,
            ),
        ] {
            assert_eq!(of(&refused).err(), Some(code), "{refused:?}");
        }
    }

    /// A publisher with no room for an attachment says it takes none, and one with some says how
    /// much. Turned red by a capacity that promises what a change refuses.
    #[test]
    fn a_capacity_names_what_a_change_may_state() {
        let none = capacity_of(MetadataRoom::NONE, 0);
        assert_eq!(
            none.metadata,
            ZEXT_METADATA_ENCODING | ZEXT_METADATA_SOURCE_INFO
        );
        assert_eq!((none.schema_capacity, none.attachment_capacity), (0, 0));
        let some = capacity_of(
            MetadataRoom {
                schema: 5,
                attachment: 7,
            },
            2,
        );
        assert_eq!(some.metadata, METADATA_KNOWN);
        assert_eq!((some.schema_capacity, some.attachment_capacity), (5, 7));
        assert_eq!((none.matching_listeners, some.matching_listeners), (0, 2));
    }

    /// The three doors refuse a null publisher, writing nothing. Turned red by a door that
    /// dereferences it.
    #[test]
    fn a_null_publisher_is_refused() {
        let mut metadata = zext_publisher_metadata_t::default();
        let mut capacity = zext_publisher_capacity_t::default();
        // SAFETY: a null publisher and live locals.
        unsafe {
            assert_eq!(
                zext_publisher_set_metadata(core::ptr::null(), &metadata),
                Z_ERR_NULL
            );
            assert_eq!(
                zext_publisher_get_metadata(core::ptr::null(), &mut metadata),
                Z_ERR_NULL
            );
            assert_eq!(
                zext_publisher_get_capacity(core::ptr::null(), &mut capacity),
                Z_ERR_NULL
            );
        }
        assert_eq!(capacity, zext_publisher_capacity_t::default());
    }
}
#[cfg(all(
    test,
    feature = "peer",
    feature = "config-limits",
    feature = "app-transport",
    feature = "session-step",
    feature = "config-drive",
    feature = "multi-thread",
    feature = "connectivity",
    feature = "time-base"
))]
mod sessions {
    use core::ffi::c_void;
    use std::sync::{Arc, Mutex};

    use super::*;

    use crate::abi::{z_loaned_keyexpr_t, z_owned_bytes_t};
    use crate::encoding::{
        encoding_view, z_encoding_drop, z_encoding_from_str, z_encoding_loan, z_encoding_move,
        z_owned_encoding_t,
    };
    use crate::encoding_parts::zext_encoding_parts_t;
    use crate::publication::{zext_declare_publisher, zext_publisher_options_t};
    use crate::publisher_settings::zext_publisher_get_encoding;
    use crate::pubsub::{
        z_publisher_delete, z_publisher_put_options_default, z_publisher_put_options_t,
        z_sample_attachment, z_sample_encoding, z_sample_kind, z_sample_kind_t,
        z_sample_source_info, Z_SAMPLE_KIND_DELETE, Z_SAMPLE_KIND_PUT,
    };
    use crate::sim_world::{Node, World};
    use crate::{
        z_bytes_copy_from_str, z_bytes_move, z_closure_sample, z_closure_sample_move,
        z_declare_subscriber, z_loaned_sample_t, z_owned_closure_sample_t, z_owned_publisher_t,
        z_owned_subscriber_t, z_publisher_drop, z_publisher_loan, z_publisher_move,
        z_publisher_options_default, z_publisher_options_t, z_publisher_put, z_session_loan,
        z_subscriber_drop, z_subscriber_move, Z_CONFIG_CONNECT_KEY, Z_CONFIG_LISTEN_KEY,
    };

    /// What a subscriber heard of a sample: its kind, its encoding's id and schema, its
    /// attachment (pico's empty bytes are none), and its source's entity and sequence numbers.
    #[derive(Clone, Debug, PartialEq, Eq)]
    struct Heard {
        kind: z_sample_kind_t,
        encoding: (u32, Option<std::vec::Vec<u8>>),
        attachment: Option<std::vec::Vec<u8>>,
        source: Option<(u32, u32)>,
    }

    type List = Mutex<std::vec::Vec<Heard>>;

    unsafe extern "C" fn hear(sample: *const z_loaned_sample_t, context: *mut c_void) {
        let encoding = encoding_view(z_sample_encoding(sample)).map_or((0, None), |view| {
            (view.packed_id >> 1, view.schema.map(<[u8]>::to_vec))
        });
        let source = z_sample_source_info(sample);
        let heard = Heard {
            kind: z_sample_kind(sample),
            encoding,
            attachment: crate::bytes::bytes_ref(z_sample_attachment(sample))
                .map(|bytes| bytes.as_slice().to_vec())
                .filter(|bytes| !bytes.is_empty()),
            source: source
                .as_ref()
                .map(|info| (info._source_id.eid, info._source_sn)),
        };
        (*context.cast::<List>())
            .lock()
            .expect("the list")
            .push(heard);
    }

    /// A session of `world`, listening when `key` is `Z_CONFIG_LISTEN_KEY` and dialling the
    /// listener otherwise.
    fn open(world: &Arc<World>, key: u8) -> Node {
        world.limit_next_open("MAX_SUBSCRIPTIONS=4,MAX_PUBLISHERS=2,MAX_DECLARED_KEYEXPRS=8");
        if key == Z_CONFIG_LISTEN_KEY {
            world.listening()
        } else {
            world.dialling()
        }
    }

    fn key(text: &'static str) -> z_loaned_keyexpr_t {
        z_loaned_keyexpr_t::borrowed(text.as_ptr(), text.len())
    }

    fn encoding(text: &core::ffi::CStr) -> z_owned_encoding_t {
        let mut owned = z_owned_encoding_t::null_value();
        // SAFETY: a live block and a NUL-terminated text.
        assert_eq!(
            unsafe { z_encoding_from_str(&mut owned, text.as_ptr()) },
            Z_OK
        );
        owned
    }

    /// A value the doors read whole from a struct of its own size.
    fn stating(stated: u32) -> zext_publisher_metadata_t {
        zext_publisher_metadata_t {
            stated,
            ..zext_publisher_metadata_t::default()
        }
    }

    /// Attach `bytes`.
    fn attaching(bytes: &[u8]) -> zext_publisher_metadata_t {
        zext_publisher_metadata_t {
            attachment: bytes.as_ptr(),
            attachment_len: bytes.len(),
            ..stating(ZEXT_METADATA_ATTACHMENT)
        }
    }

    unsafe fn put(publisher: &z_owned_publisher_t, options: *const z_publisher_put_options_t) {
        let mut bytes: z_owned_bytes_t = core::mem::zeroed();
        assert_eq!(z_bytes_copy_from_str(&mut bytes, c"x".as_ptr()), Z_OK);
        assert_eq!(
            z_publisher_put(
                z_publisher_loan(publisher),
                z_bytes_move(&mut bytes),
                options
            ),
            Z_OK
        );
    }

    /// A publisher on `at` of the session `zs`, declared with `text` as its encoding and
    /// `options` beside.
    unsafe fn publisher(
        zs: *const crate::session::z_loaned_session_t,
        at: &z_loaned_keyexpr_t,
        options: &zext_publisher_options_t,
    ) -> (ZResult, z_owned_publisher_t) {
        let mut typed = encoding(c"text/plain;utf8");
        let mut declared: z_publisher_options_t = core::mem::zeroed();
        z_publisher_options_default(&mut declared);
        declared.encoding = z_encoding_move(&mut typed).cast();
        let mut owned: z_owned_publisher_t = core::mem::zeroed();
        let code = zext_declare_publisher(zs, &mut owned, at, &declared, options);
        (code, owned)
    }

    unsafe fn read(publisher: &z_owned_publisher_t) -> zext_publisher_metadata_t {
        let mut out = zext_publisher_metadata_t::default();
        assert_eq!(
            zext_publisher_get_metadata(z_publisher_loan(publisher), &mut out),
            Z_OK
        );
        out
    }

    /// A publisher's writes carry the metadata it was changed to wherever they state none of
    /// their own: its puts the encoding, and its puts and deletes alike the attachment and the
    /// source, a bare put among them. A member a write states is the write's; one a change states
    /// none of is carried no more, an encoding so left giving way to the declared one; a change
    /// past the bytes the publisher was declared with is refused and changes nothing. What is
    /// read back is what was stated, and is taken whole. Turned red by a bare put sent the plain
    /// way past the metadata, a member laid over a write's own, or a refusal that kept a part.
    #[test]
    fn a_publisher_is_heard_with_the_metadata_it_was_changed_to() {
        let world = World::new();
        let heard = List::default();
        let ctx = core::ptr::from_ref(&heard).cast_mut().cast::<c_void>();
        let count = || heard.lock().expect("the list").len();
        // SAFETY: every pointer is to a live value of this frame; each owned block starts null
        // and is let go before the frame ends.
        unsafe {
            let listener = open(&world, Z_CONFIG_LISTEN_KEY);
            let mut closure: z_owned_closure_sample_t = core::mem::zeroed();
            assert_eq!(z_closure_sample(&mut closure, Some(hear), None, ctx), Z_OK);
            let mut subscriber: z_owned_subscriber_t = core::mem::zeroed();
            let at = key("demo/pubmeta/a");
            assert_eq!(
                z_declare_subscriber(
                    z_session_loan(&*listener),
                    &mut subscriber,
                    &at,
                    z_closure_sample_move(&mut closure),
                    core::ptr::null(),
                ),
                Z_OK
            );
            let dialler = open(&world, Z_CONFIG_CONNECT_KEY);
            let zs = z_session_loan(&*dialler);
            let (code, mut owned) = publisher(
                zs,
                &at,
                &zext_publisher_options_t {
                    schema_capacity: 4,
                    attachment_capacity: 6,
                    ..zext_publisher_options_t::default()
                },
            );
            assert_eq!(code, Z_OK);
            let loaned = z_publisher_loan(&owned);
            let set = |metadata: &zext_publisher_metadata_t| {
                zext_publisher_set_metadata(loaned, metadata)
            };
            world.turns_until("the first put", || {
                put(&owned, core::ptr::null());
                count() > 0
            });
            world.turns_to_rest();
            // Make one write and hand back the sample it was heard as.
            let one = |write: &dyn Fn()| {
                let before = count();
                write();
                world.turns_until("one write", || count() > before);
                assert_eq!(count(), before + 1);
                let list = heard.lock().expect("the list");
                list.last().expect("one heard").clone()
            };
            let bare = || one(&|| put(&owned, core::ptr::null()));
            let plain = Heard {
                kind: Z_SAMPLE_KIND_PUT,
                encoding: {
                    let text = encoding(c"text/plain;utf8");
                    let view = encoding_view(z_encoding_loan(&text)).expect("a value");
                    (view.packed_id >> 1, Some(b"utf8".to_vec()))
                },
                attachment: None,
                source: None,
            };
            assert_eq!(bare(), plain, "CONTROL: as it was declared");

            let mut capacity = zext_publisher_capacity_t {
                struct_size: core::mem::size_of::<zext_publisher_capacity_t>(),
                ..zext_publisher_capacity_t::default()
            };
            assert_eq!(zext_publisher_get_capacity(loaned, &mut capacity), Z_OK);
            assert_eq!(
                (
                    capacity.metadata,
                    capacity.schema_capacity,
                    capacity.attachment_capacity
                ),
                (METADATA_KNOWN, 4, 6)
            );
            assert_eq!(read(&owned).stated, 0, "nothing held yet");

            let mut json = encoding(c"application/json;v1");
            let json_id = encoding_view(z_encoding_loan(&json))
                .expect("a value")
                .packed_id
                >> 1;
            let source = z_source_info_t {
                _source_id: crate::entity::z_entity_global_id_t {
                    zid: crate::zid::z_id_t { id: [9; 16] },
                    eid: 5,
                },
                _source_sn: 11,
            };
            let whole = zext_publisher_metadata_t {
                stated: METADATA_KNOWN,
                encoding: z_encoding_loan(&json),
                source_info: &source,
                ..attaching(b"sealed")
            };
            assert_eq!(set(&whole), Z_OK);
            let carried = Heard {
                kind: Z_SAMPLE_KIND_PUT,
                encoding: (json_id, Some(b"v1".to_vec())),
                attachment: Some(b"sealed".to_vec()),
                source: Some((5, 11)),
            };
            assert_eq!(bare(), carried);
            z_encoding_drop(z_encoding_move(&mut json));
            assert_eq!(bare(), carried, "the publisher keeps its own copy");
            let deleted = one(&|| {
                assert_eq!(z_publisher_delete(loaned, core::ptr::null()), Z_OK);
            });
            assert_eq!(deleted.kind, Z_SAMPLE_KIND_DELETE);
            assert_eq!(
                (deleted.attachment, deleted.source),
                (carried.attachment.clone(), carried.source)
            );
            let own = one(&|| {
                let mut attached: z_owned_bytes_t = core::mem::zeroed();
                assert_eq!(z_bytes_copy_from_str(&mut attached, c"mine".as_ptr()), Z_OK);
                let mut options: z_publisher_put_options_t = core::mem::zeroed();
                z_publisher_put_options_default(&mut options);
                options.attachment = z_bytes_move(&mut attached);
                put(&owned, &options);
            });
            assert_eq!(
                own,
                Heard {
                    attachment: Some(b"mine".to_vec()),
                    ..carried.clone()
                },
                "a write's own member is the write's"
            );

            // Read back, and taken whole.
            let back = read(&owned);
            assert_eq!(back.stated, METADATA_KNOWN);
            assert_eq!(
                core::slice::from_raw_parts(back.attachment, back.attachment_len),
                b"sealed"
            );
            assert_eq!((*back.source_info)._source_sn, 11);
            assert_eq!(set(&back), Z_OK);
            let mut parts = core::mem::MaybeUninit::<zext_encoding_parts_t>::zeroed().assume_init();
            parts.struct_size = core::mem::size_of::<zext_encoding_parts_t>();
            assert_eq!(zext_publisher_get_encoding(loaned, &mut parts), Z_OK);
            assert_eq!(u32::from(parts.id), json_id);
            assert_eq!(
                core::slice::from_raw_parts(parts.schema, parts.schema_len),
                b"v1"
            );

            // Refused, nothing changes.
            let long = encoding(c"text/plain;utf16");
            for refused in [
                attaching(b"too long"),
                zext_publisher_metadata_t {
                    encoding: z_encoding_loan(&long),
                    ..stating(ZEXT_METADATA_ENCODING | ZEXT_METADATA_SOURCE_INFO)
                },
            ] {
                assert_eq!(set(&refused), Z_ERR_SYSTEM_OUT_OF_MEMORY, "{refused:?}");
            }
            assert_eq!(bare(), carried, "every refusal left it as it was");
            crate::sized_in::the_size_rule_holds(&stating(0), Z_OK, |at| {
                zext_publisher_set_metadata(loaned, at)
            });
            crate::sized::a_short_struct_is_refused_untouched(
                |at| zext_publisher_get_metadata(loaned, at),
                Z_EINVAL,
            );
            crate::sized::a_short_struct_is_refused_untouched(
                |at| zext_publisher_get_capacity(loaned, at),
                Z_EINVAL,
            );

            // Taken away one by one.
            assert_eq!(set(&stating(ZEXT_METADATA_ENCODING)), Z_OK);
            assert_eq!(
                bare(),
                Heard {
                    encoding: plain.encoding.clone(),
                    ..carried
                },
                "the declared encoding again"
            );
            assert_eq!(
                set(&stating(
                    ZEXT_METADATA_ATTACHMENT | ZEXT_METADATA_SOURCE_INFO
                )),
                Z_OK
            );
            assert_eq!(bare(), plain);
            assert_eq!(read(&owned).stated, 0);

            // A publisher declared with no room takes no attachment and no schema, and an
            // encoding of an id alone.
            let other = key("demo/pubmeta/b");
            let (code, mut roomless) = publisher(zs, &other, &zext_publisher_options_t::default());
            assert_eq!(code, Z_OK);
            let loaned = z_publisher_loan(&roomless);
            assert_eq!(zext_publisher_get_capacity(loaned, &mut capacity), Z_OK);
            assert_eq!(
                capacity.metadata,
                ZEXT_METADATA_ENCODING | ZEXT_METADATA_SOURCE_INFO
            );
            for bytes in [&b"a"[..], b""] {
                assert_eq!(
                    zext_publisher_set_metadata(loaned, &attaching(bytes)),
                    Z_ERR_SYSTEM_OUT_OF_MEMORY
                );
            }
            let cbor = encoding(c"application/cbor");
            assert_eq!(
                zext_publisher_set_metadata(
                    loaned,
                    &zext_publisher_metadata_t {
                        encoding: z_encoding_loan(&cbor),
                        ..stating(ZEXT_METADATA_ENCODING)
                    }
                ),
                Z_OK
            );
            assert_eq!(read(&roomless).stated, ZEXT_METADATA_ENCODING);
            z_publisher_drop(z_publisher_move(&mut roomless));

            // Room the session has not refuses the declaration, which leaves nothing behind.
            for _ in 0..3 {
                let (code, refused) = publisher(
                    zs,
                    &other,
                    &zext_publisher_options_t {
                        schema_capacity: u32::MAX,
                        attachment_capacity: u32::MAX,
                        ..zext_publisher_options_t::default()
                    },
                );
                assert_eq!(code, Z_ERR_SYSTEM_OUT_OF_MEMORY);
                assert!(refused.handle.is_null());
            }
            let (code, mut again) = publisher(zs, &other, &zext_publisher_options_t::default());
            assert_eq!(code, Z_OK, "the refused ones gave their places back");
            z_publisher_drop(z_publisher_move(&mut again));

            let mut long = long;
            z_encoding_drop(z_encoding_move(&mut long));
            z_publisher_drop(z_publisher_move(&mut owned));
            z_subscriber_drop(z_subscriber_move(&mut subscriber));
            world.end([dialler, listener]);
        }
    }

    /// A publisher whose metadata is changed sends its puts from a plan again, with the metadata it
    /// was given and without it once it carries none: the first after each change plans the way.
    /// A put the plan sends copies the body the change laid, where the build's links read none of its
    /// fields. A build whose writes state no levels of their own sends one that carries metadata with
    /// options, from no plan (`OwnLevels::by`). Turned red by a plan of puts that carry none standing
    /// past a change that gives it metadata, or one of puts that carry some once that is taken away
    /// (`WriteFilter::follow_plain`), and by a put that makes its body anew (`WriteFilter::send_laid`).
    #[test]
    fn a_publisher_whose_metadata_is_changed_is_planned_again() {
        use crate::pubsub::send_rows::{kept, laid};
        use wz_session_core::lent_push::SENDS_LAID_BODIES;
        use wz_session_core::qos::OwnLevels;
        let world = World::new();
        let heard = List::default();
        let ctx = core::ptr::from_ref(&heard).cast_mut().cast::<c_void>();
        let count = || heard.lock().expect("the list").len();
        // SAFETY: every pointer is to a live value of this frame; each owned block starts null
        // and is let go before the frame ends.
        unsafe {
            let listener = open(&world, Z_CONFIG_LISTEN_KEY);
            let mut closure: z_owned_closure_sample_t = core::mem::zeroed();
            assert_eq!(z_closure_sample(&mut closure, Some(hear), None, ctx), Z_OK);
            let mut subscriber: z_owned_subscriber_t = core::mem::zeroed();
            let at = key("demo/pubmeta/plan");
            assert_eq!(
                z_declare_subscriber(
                    z_session_loan(&*listener),
                    &mut subscriber,
                    &at,
                    z_closure_sample_move(&mut closure),
                    core::ptr::null(),
                ),
                Z_OK
            );
            let dialler = open(&world, Z_CONFIG_CONNECT_KEY);
            let mut owned: z_owned_publisher_t = core::mem::zeroed();
            assert_eq!(
                zext_declare_publisher(
                    z_session_loan(&*dialler),
                    &mut owned,
                    &at,
                    core::ptr::null(),
                    &zext_publisher_options_t {
                        attachment_capacity: 6,
                        ..zext_publisher_options_t::default()
                    },
                ),
                Z_OK
            );
            let from_a_plan = || {
                let before = kept();
                put(&owned, core::ptr::null());
                kept() - before
            };
            world.turns_until("a put from its plan", || from_a_plan() > 0);
            world.turns_to_rest();
            let two_after = |metadata: &zext_publisher_metadata_t| {
                assert_eq!(
                    zext_publisher_set_metadata(z_publisher_loan(&owned), metadata),
                    Z_OK
                );
                let (before, copied) = (count(), laid());
                let planned = [from_a_plan(), from_a_plan()];
                let copied = laid() - copied;
                world.turns_until("the two puts", || count() == before + 2);
                let carried = heard.lock().expect("the list")[before..]
                    .iter()
                    .filter(|heard| heard.attachment.as_deref() == Some(&b"sealed"[..]))
                    .count();
                (planned, copied, carried)
            };
            let plans = usize::from(OwnLevels::by(0).is_some());
            let copies = plans * usize::from(SENDS_LAID_BODIES);
            assert_eq!(two_after(&attaching(b"sealed")), ([0, plans], copies, 2));
            assert_eq!(
                two_after(&stating(ZEXT_METADATA_ATTACHMENT)),
                ([0, 1], 0, 0),
                "planned again once it carries none"
            );
            z_publisher_drop(z_publisher_move(&mut owned));
            z_subscriber_drop(z_subscriber_move(&mut subscriber));
            world.end([dialler, listener]);
        }
    }

    /// A publisher's reserved matching listener is its own to declare: another's is refused while
    /// it alone is left, declared or reserved, and a publisher that goes leaves its place. What was
    /// reserved is read back. Turned red by a door that reserves none, or by a refused publisher
    /// that leaves its reservation behind.
    #[test]
    fn a_publishers_reserved_listener_is_declared_by_no_other() {
        use crate::matching::{
            z_closure_matching_status_move, z_matching_listener_move, z_matching_status_t,
            z_moved_closure_matching_status_t, z_owned_closure_matching_status_t,
            z_owned_matching_listener_t, z_publisher_declare_matching_listener,
            z_undeclare_matching_listener,
        };
        unsafe extern "C" fn ignore(_status: *const z_matching_status_t, _context: *mut c_void) {}
        let world = World::new();
        world.limit_next_open("MAX_PUBLISHERS=3,MAX_DECLARED_KEYEXPRS=8,MAX_MATCHING_LISTENERS=1");
        let session = world.listening();
        let listen = |owned: &z_owned_publisher_t| {
            let mut closure = z_owned_closure_matching_status_t {
                context: core::ptr::null_mut(),
                call: Some(ignore),
                drop: None,
            };
            let mut listener = z_owned_matching_listener_t::null_value();
            // SAFETY: live values of this frame, the closure spent by the call.
            let code = unsafe {
                let moved: *mut z_moved_closure_matching_status_t =
                    z_closure_matching_status_move(&mut closure);
                z_publisher_declare_matching_listener(z_publisher_loan(owned), &mut listener, moved)
            };
            (code, listener)
        };
        let reserving = |matching_listeners| zext_publisher_options_t {
            matching_listeners,
            ..zext_publisher_options_t::default()
        };
        // SAFETY: every pointer is to a live value of this frame; each owned block starts null
        // and is let go before the frame ends.
        unsafe {
            let zs = z_session_loan(&*session);
            let at = key("demo/publisten/a");
            for past in [2, u32::MAX] {
                let (code, refused) = publisher(zs, &at, &reserving(past));
                assert_eq!(code, Z_ERR_SYSTEM_OUT_OF_MEMORY, "{past}");
                assert!(refused.handle.is_null());
            }
            let (code, mut owned) = publisher(zs, &at, &reserving(1));
            assert_eq!(code, Z_OK);
            let (code, mut plain) = publisher(zs, &at, &reserving(0));
            assert_eq!(code, Z_OK);
            let reserved = |owned: &z_owned_publisher_t| {
                let mut capacity = zext_publisher_capacity_t {
                    struct_size: core::mem::size_of::<zext_publisher_capacity_t>(),
                    ..zext_publisher_capacity_t::default()
                };
                assert_eq!(
                    zext_publisher_get_capacity(z_publisher_loan(owned), &mut capacity),
                    Z_OK
                );
                capacity.matching_listeners
            };
            assert_eq!((reserved(&owned), reserved(&plain)), (1, 0));
            assert_eq!(listen(&plain).0, Z_ERR_SYSTEM_OUT_OF_MEMORY, "reserved");
            let (code, _) = publisher(zs, &at, &reserving(1));
            assert_eq!(code, Z_ERR_SYSTEM_OUT_OF_MEMORY, "reserved");
            let (code, mut listener) = listen(&owned);
            assert_eq!(code, Z_OK, "its own");
            assert_eq!(
                z_undeclare_matching_listener(z_matching_listener_move(&mut listener)),
                Z_OK
            );
            z_publisher_drop(z_publisher_move(&mut owned));
            let (code, mut listener) = listen(&plain);
            assert_eq!(code, Z_OK, "the publisher that went left its place");
            assert_eq!(
                z_undeclare_matching_listener(z_matching_listener_move(&mut listener)),
                Z_OK
            );
            z_publisher_drop(z_publisher_move(&mut plain));
        }
        world.end([session]);
    }
}
