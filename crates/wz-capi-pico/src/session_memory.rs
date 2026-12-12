// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `zext_session_get_memory` and `zext_session_get_memory_row`: the most memory a session holds,
//! part by part, computed from the limits it opened under.
//!
//! # The rows
//!
//! Every row is read from the session's own snapshot of its limits: the one its open resolved from
//! the config, a document's `zext/limits` included, and handed the engine. The session's tables are
//! the session core's rows (`wz_session_core::session_memory`) for that snapshot. This ABI adds
//! what it holds itself and what each link of the session holds, each from the value the open
//! handed the engine:
//!
//! - the session's handle, once;
//! - each link's transmit storage, each batch at most the batch the session advertises
//!   (`PICO_UNICAST_BATCH_BYTES`), as no batch the two sides of a link agree on is larger: on the
//!   tokio engine as many batches as the queue sizes the snapshot states, one size for each
//!   priority (`PICO_TX_QUEUE_SIZE`); on the cooperative engine each link's transmit ring, which
//!   its arena lends it and its frames are encoded into and written from with no queue behind, of
//!   `LINK_TX_SLOTS` batches, each slot the batch or the room of the widest handshake message where
//!   that is wider (`wz_capi_coop::arena::LINK_HANDSHAKE_BYTES`), as the handshake is sent before
//!   any batch is negotiated;
//! - the links' receive buffers: on the tokio engine each link's read storage the open states
//!   (upstream's default, one buffer of the widest batch, `RX_BUFFER_SIZE`); on the cooperative
//!   engine buffers of the advertised batch, which no batch the two sides of a link agree on
//!   outgrows, as zenoh-pico reads into a buffer of its `BATCH_UNICAST_SIZE`, or of the handshake's
//!   room where that is wider: a pool the links share in a build that listens
//!   (`RX_POOL_BUFFERS`), a buffer each otherwise;
//! - the links' reassembly, each buffer a message of at most `PICO_FRAG_MAX_BYTES`: on the tokio
//!   engine one for each of the two reliabilities a link rejoins apart, as upstream keeps one
//!   buffer for each; on the cooperative engine the session's one pool, which its faces share,
//!   as many as its `REASSEMBLY_CHAINS` whatever the faces (`wz_capi_coop::arena::link_buffers`).
//!   A snapshot that states no bound leaves the row without a count.
//!
//! Then the machines the process holds apart from any session, each counted once, from the rows
//! the process's runtime limits lend them (`wz_session_core::process_limits`), in a build with each:
//!
//! - the process's supervisor of checkpoints, whose storage is the build's
//!   `SUPERVISION_CHECKPOINTS` checkpoints however many of them the runtime has it watch;
//! - one message catalog: as many messages as the runtime's `MESSAGE_CATALOG_ENTRIES` lends it,
//!   each the reader's own row, whose texts are beside it and not counted, so the row is not
//!   enforced;
//! - one reception supervisor: the rows of the program's storage it may use, as many as the
//!   runtime's `E2E_SUPERVISED_STREAMS` lends it. The storage is the program's, so this is the
//!   bound of what is used of it;
//! - one receiving judge's sender slots, as many as the runtime's `E2E_SENDER_SLOTS` lends it, in a
//!   build with `e2e-sender-demux`, each slot its judge;
//! - one instance keyer: its key fields, as many as the runtime's `INSTANCE_KEY_FIELDS` lends it,
//!   each the keyer's own row, whose listed values are beside it and not counted, so the row is not
//!   enforced; and its instances, as many as the runtime's `INSTANCES_PER_MESSAGE` lends it, each the
//!   length of the instance's last value, which is kept in the program's storage.
//!
//! A session that only dials holds one link. A listening session on the tokio engine accepts links
//! to no bound, and a session on a group rejoins the messages of every member, so their link rows
//! have no count; on the cooperative engine a listening session holds at most the faces its open
//! bounds it to and its dial.
//!
//! # What the rows are of
//!
//! The rows are what the limits size. A closure an engine boxes into a table is counted at the
//! box's own layers, as capturing nothing: what it captures is the engine's type. An engine's own
//! state, its runtime, its threads and its tasks, is sized by no limit and is outside the rows, and
//! so are the objects behind the handles a program holds. Whether the build refuses past every
//! row is `zext_session_memory_t::enforced`.

use core::ffi::c_char;

use wz_session_core::limits::SessionLimits;
use wz_session_core::process_limits::ProcessRows;
use wz_session_core::session_init_params::{LinkRxConf, TxQueueConf};
use wz_session_core::session_memory::{session_tables, Captures, MemoryRow, SessionMemory};

use crate::ffi::guarded;
use crate::result::{ZResult, Z_EINVAL, Z_ERR_NULL, Z_OK};
use crate::session::{session_handle, z_loaned_session_t, SessionPlace};
use crate::sized::{Out, SizedOut};

/// The most memory a session holds, as `zext_session_get_memory` reports it, into a struct the
/// program sized (`crate::sized`).
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct zext_session_memory_t {
    /// The bytes of the struct the program was compiled with; the door sets it to the bytes it
    /// wrote.
    pub struct_size: usize,
    /// The sum of the rows that have a count: the most the session holds when `bounded` is true.
    pub total_bytes: usize,
    /// How many rows `zext_session_get_memory_row` reports.
    pub rows: usize,
    /// True when every row has a count, so that `total_bytes` is the session's worst case.
    pub bounded: bool,
    /// True when, besides, the build refuses past every row's count and entry size.
    pub enforced: bool,
    pub reserved: [u8; 6],
}

/// One part of what a session holds, as `zext_session_get_memory_row` reports it, into a struct the
/// program sized (`crate::sized`).
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct zext_session_memory_row_t {
    /// The bytes of the struct the program was compiled with; the door sets it to the bytes it
    /// wrote.
    pub struct_size: usize,
    /// What holds the bytes: a static string of the library.
    pub part: *const c_char,
    /// The limit, or the build's value, whose number sizes the row: a static string of the
    /// library, empty for a part every session has once.
    pub basis: *const c_char,
    /// How many items the row counts; 0 when `bounded` is false.
    pub count: usize,
    /// The bytes of one item.
    pub entry_bytes: usize,
    /// `count` times `entry_bytes`; 0 when `bounded` is false.
    pub total_bytes: usize,
    /// True when the row has a count.
    pub bounded: bool,
    /// True when the build refuses past the row's count and entry size.
    pub enforced: bool,
    pub reserved: [u8; 6],
}

/// What a session's open decided that its report is computed from: the limits it opened under, and
/// the numbers its links were opened with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct MemoryBasis {
    /// The limits the session runs under.
    pub(crate) limits: SessionLimits,
    /// The batches the session's links hold to transmit from (`MemoryBasis::of`); `None` where
    /// its open bounds its links to none.
    pub(crate) transmit: Option<usize>,
    /// The bytes of one transmit slot: the batch the session advertises, or UDP's link MTU where
    /// that is shorter and the build's links open no stream (`crate::session::LINKS_OPEN_STREAMS`).
    pub(crate) slot_bytes: usize,
    /// The buffers the session's links receive into; `None` as `transmit`.
    pub(crate) receive: Option<usize>,
    /// The bytes of one receive buffer.
    pub(crate) rx_bytes: usize,
    /// The buffers the session's links rejoin fragmented messages in; `None` as `transmit`.
    pub(crate) reassembly: Option<usize>,
    /// The longest message one link rejoins from fragments; `None` where the limits state no bound.
    pub(crate) message_bytes: Option<usize>,
}

impl Default for MemoryBasis {
    /// A session whose open stated nothing: the build's limits and no bound on its links, so its
    /// report has no total rather than a total too small.
    fn default() -> Self {
        Self {
            limits: SessionLimits::defaults(),
            transmit: None,
            slot_bytes: 0,
            receive: None,
            rx_bytes: 0,
            reassembly: None,
            message_bytes: None,
        }
    }
}

impl MemoryBasis {
    /// The basis of a session as [`Self::of`] states it on the cooperative engine, whose open
    /// reserves its links' buffers in its arena: the receive buffers and the slots its plan lends
    /// them, each of the advertised batch, which no batch the two sides of a link agree on is
    /// larger than, or of the handshake's room where that is wider, and the reassembly buffers of the session's one pool
    /// (`wz_capi_coop::arena::link_buffers`, the plan's own reckoning), whatever its faces. The
    /// engine queues no batch and reads no stream into a buffer of `rx`'s size, and the pool is the
    /// same whether the session dials, so none of these is read.
    pub(crate) fn of(
        limits: &SessionLimits,
        links: Option<usize>,
        _dials: bool,
        batch: u16,
        _tx_queue: &TxQueueConf,
        _rx: &LinkRxConf,
    ) -> Self {
        let buffers = links.and_then(|links| {
            wz_capi_coop::arena::link_buffers(
                links,
                batch,
                crate::session::LINKS_OPEN_STREAMS,
                limits,
            )
            .ok()
        });
        let bytes = buffers.map_or(usize::from(batch), |buffers| buffers.bytes);
        let slot = buffers.map_or(bytes, |buffers| buffers.slot);
        Self {
            limits: *limits,
            transmit: buffers.map(|buffers| buffers.transmit),
            slot_bytes: slot,
            receive: buffers.map(|buffers| buffers.receive),
            rx_bytes: bytes,
            reassembly: buffers.map(|buffers| buffers.chains),
            message_bytes: limits.pico_frag_max_bytes().most(),
        }
    }
}

/// The rows this ABI adds to the session core's: the handle and the link rows of the module docs.
const ABI_ROWS: usize = 4;

/// The rows of the machines the process holds apart from any session, one for each this build has.
const PROCESS_ROWS: usize = cfg!(feature = "supervision") as usize
    + cfg!(feature = "message-catalog") as usize
    + cfg!(feature = "e2e-supervision") as usize
    + cfg!(feature = "e2e-sender-demux") as usize
    + 2 * cfg!(feature = "instance-key") as usize;

const _: () = assert!(
    wz_session_core::session_memory::SESSION_TABLE_ROWS + ABI_ROWS + PROCESS_ROWS
        <= wz_session_core::session_memory::MEMORY_ROWS
);

/// How many links a session whose open listens on `listen` (none for one that only dials) holds
/// at most on the cooperative engine under `limits`: one for a dial, and one for each of the
/// `dialled_besides` faces a peer that dials several endpoints holds beside it
/// (`crate::session::faces_beside_dial_role`); for a listener, the faces
/// besides its dial that its `MAX_FACES` admits (`crate::session::faces_besides_dial`) and the
/// dial's own link only when it `dials`, as the engine's arena lends the dial role a link only
/// to a session that lists an endpoint to dial (its `dials`), so a listener holds its
/// `MAX_FACES` either way; none for a group, which rejoins the messages of every member, nor for
/// a value over the build's, which the open refuses.
pub(crate) fn links_of(
    listen: Option<&str>,
    dials: bool,
    dialled_besides: usize,
    limits: &SessionLimits,
) -> Option<usize> {
    let Some(endpoint) = listen else {
        return dialled_besides.checked_add(1);
    };
    #[cfg(feature = "peer")]
    if crate::session::is_group_endpoint(endpoint) {
        return None;
    }
    #[cfg(not(feature = "peer"))]
    let _ = endpoint;
    crate::session::faces_besides_dial(
        Some(wz_capi_coop::arena::admitted_faces(limits).ok()?),
        dials,
    )
    .checked_add(usize::from(dials))
}

const LINK_TX_BASIS: &core::ffi::CStr = c"LINK_TX_SLOTS";

const LINK_RX_BASIS: &core::ffi::CStr = if wz_capi_coop::arena::LINKS_SHARE_POOLS {
    c"RX_POOL_BUFFERS"
} else {
    c"PICO_UNICAST_BATCH_BYTES"
};

const LINK_REASSEMBLY_BASIS: &core::ffi::CStr = c"REASSEMBLY_CHAINS";

impl MemoryBasis {
    /// The session's report: the session core's rows for its limits, this ABI's, and those of the
    /// machines of the process under the rows its runtime limits lend them.
    pub(crate) fn report(&self) -> SessionMemory {
        self.report_with(&wz_session_core::process_limits::snapshot::held())
    }

    /// [`Self::report`], the process's machines lent `process`.
    fn report_with(&self, process: &ProcessRows) -> SessionMemory {
        let mut memory = session_tables(&self.limits, &Captures::default());
        let rows = [
            MemoryRow {
                part: c"session handle",
                basis: c"",
                count: Some(1),
                // The handle's place: the handle and the count of the session's closures beside it.
                entry_bytes: core::mem::size_of::<SessionPlace>(),
                enforced: true,
            },
            MemoryRow {
                part: c"link transmit queues",
                basis: LINK_TX_BASIS,
                count: self.transmit,
                entry_bytes: self.slot_bytes,
                enforced: self.transmit.is_some(),
            },
            MemoryRow {
                part: c"link receive buffers",
                basis: LINK_RX_BASIS,
                count: self.receive,
                entry_bytes: self.rx_bytes,
                enforced: self.receive.is_some(),
            },
            MemoryRow {
                part: c"link reassembly",
                basis: LINK_REASSEMBLY_BASIS,
                count: self.message_bytes.and(self.reassembly),
                entry_bytes: self.message_bytes.unwrap_or(0),
                enforced: self.reassembly.is_some() && self.message_bytes.is_some(),
            },
        ];
        for row in rows {
            put(&mut memory, row);
        }
        push_process_rows(&mut memory, process);
        memory
    }
}

/// Add the rows of the machines the process holds apart from any session to `memory`, `process`
/// the rows its runtime limits lend them (the module docs): one for each machine the build has.
// A build without some of the machines leaves `memory` or `process` unread.
#[allow(unused_variables)]
fn push_process_rows(memory: &mut SessionMemory, process: &ProcessRows) {
    #[cfg(feature = "supervision")]
    put(
        memory,
        MemoryRow {
            part: c"process supervisor",
            basis: c"SUPERVISION_CHECKPOINTS",
            count: Some(1),
            entry_bytes: core::mem::size_of::<wz_session_core::supervisor::BuildSupervisor>(),
            enforced: true,
        },
    );
    #[cfg(feature = "message-catalog")]
    put(
        memory,
        MemoryRow {
            part: c"message catalog entries",
            basis: c"MESSAGE_CATALOG_ENTRIES",
            count: Some(process.message_catalog_entries),
            entry_bytes: core::mem::size_of::<wz_app_frame::message_catalog::Message>(),
            enforced: false,
        },
    );
    #[cfg(feature = "e2e-supervision")]
    put(
        memory,
        MemoryRow {
            part: c"stream supervisor rows",
            basis: c"E2E_SUPERVISED_STREAMS",
            count: Some(process.e2e_supervised_streams),
            entry_bytes: core::mem::size_of::<wz_session_core::stream_supervisor::StreamSlot>(),
            enforced: true,
        },
    );
    #[cfg(feature = "e2e-sender-demux")]
    put(
        memory,
        MemoryRow {
            part: c"e2e receiver sender slots",
            basis: c"E2E_SENDER_SLOTS",
            count: Some(process.e2e_sender_slots()),
            entry_bytes: wz_app_frame::e2e_receiver::SLOT_BYTES,
            enforced: true,
        },
    );
    #[cfg(feature = "instance-key")]
    put(
        memory,
        MemoryRow {
            part: c"instance keyer fields",
            basis: c"INSTANCE_KEY_FIELDS",
            count: Some(process.instance_key_fields()),
            entry_bytes: wz_app_frame::instance_key::KEY_FIELD_BYTES,
            enforced: false,
        },
    );
    #[cfg(feature = "instance-key")]
    put(
        memory,
        MemoryRow {
            part: c"instance keyer instances",
            basis: c"INSTANCES_PER_MESSAGE",
            count: Some(process.instances_per_message()),
            entry_bytes: wz_app_frame::instance_key::INSTANCE_BYTES,
            enforced: true,
        },
    );
}

/// Add `row` to a report the session core's tables began. The rows of those tables, this ABI's and
/// the process's fit a report together, as the assertion beside `PROCESS_ROWS` checks when the
/// build is made, so a push here is never refused.
fn put(memory: &mut SessionMemory, row: MemoryRow) {
    let _ = memory.push(row);
}

impl Default for zext_session_memory_t {
    /// Nothing reported, in a struct of this build's size.
    fn default() -> Self {
        Self {
            struct_size: core::mem::size_of::<Self>(),
            total_bytes: 0,
            rows: 0,
            bounded: false,
            enforced: false,
            reserved: [0; 6],
        }
    }
}

// The C header's layout, with no padding, on every target: a word of W bytes, 8 or 4, and the
// two truths and their reserved bytes a tail of 8, a whole number of words on both.
const _: () = {
    use core::mem::{offset_of, size_of};
    const W: usize = size_of::<usize>();
    assert!(W == 8 || W == 4);
    assert!(offset_of!(zext_session_memory_t, struct_size) == 0);
    assert!(offset_of!(zext_session_memory_t, total_bytes) == W);
    assert!(offset_of!(zext_session_memory_t, rows) == 2 * W);
    assert!(offset_of!(zext_session_memory_t, bounded) == 3 * W);
    assert!(offset_of!(zext_session_memory_t, enforced) == 3 * W + 1);
    assert!(offset_of!(zext_session_memory_t, reserved) == 3 * W + 2);
    assert!(size_of::<zext_session_memory_t>() == 3 * W + 8);
    assert!(offset_of!(zext_session_memory_row_t, struct_size) == 0);
    assert!(offset_of!(zext_session_memory_row_t, part) == W);
    assert!(offset_of!(zext_session_memory_row_t, basis) == 2 * W);
    assert!(offset_of!(zext_session_memory_row_t, count) == 3 * W);
    assert!(offset_of!(zext_session_memory_row_t, entry_bytes) == 4 * W);
    assert!(offset_of!(zext_session_memory_row_t, total_bytes) == 5 * W);
    assert!(offset_of!(zext_session_memory_row_t, bounded) == 6 * W);
    assert!(offset_of!(zext_session_memory_row_t, enforced) == 6 * W + 1);
    assert!(offset_of!(zext_session_memory_row_t, reserved) == 6 * W + 2);
    assert!(size_of::<zext_session_memory_row_t>() == 6 * W + 8);
};

// SAFETY: `#[repr(C)]`, `struct_size` first.
unsafe impl SizedOut for zext_session_memory_t {
    const BASE: usize = core::mem::size_of::<Self>();
}

// SAFETY: `#[repr(C)]`, `struct_size` first.
unsafe impl SizedOut for zext_session_memory_row_t {
    const BASE: usize = core::mem::size_of::<Self>();
}

/// `row` as the C door hands it over.
fn row_of(row: &MemoryRow) -> zext_session_memory_row_t {
    let total = row.total();
    zext_session_memory_row_t {
        struct_size: core::mem::size_of::<zext_session_memory_row_t>(),
        part: row.part.as_ptr(),
        basis: row.basis.as_ptr(),
        count: total.and(row.count).unwrap_or(0),
        entry_bytes: row.entry_bytes,
        total_bytes: total.unwrap_or(0),
        bounded: total.is_some(),
        enforced: total.is_some() && row.enforced,
        reserved: [0; 6],
    }
}

/// Write the most memory `session` holds into `*out`: the sum of the rows that have a count,
/// how many rows there are, and whether every row has a count and whether the build refuses past
/// every one. A closed session reports what it held while open.
///
/// Returns `Z_OK`; `Z_ERR_NULL` for a null `out`, a null session or one with no handle;
/// `Z_EINVAL` for a `struct_size` short of the struct, nothing written then.
///
/// # Safety
/// `session` is null or a loaned session of this library; `out` is null or a struct of
/// `struct_size` writable bytes.
#[no_mangle]
pub unsafe extern "C" fn zext_session_get_memory(
    session: *const z_loaned_session_t,
    out: *mut zext_session_memory_t,
) -> ZResult {
    guarded(|| {
        let out = match Out::of(out) {
            Ok(out) => out,
            Err(code) => return code,
        };
        let Some(handle) = session_handle(session) else {
            return Z_ERR_NULL;
        };
        let memory = handle.memory.report();
        let total = memory.total();
        out.put(&zext_session_memory_t {
            struct_size: 0,
            total_bytes: memory.bounded_bytes(),
            rows: memory.rows().len(),
            bounded: total.is_some(),
            enforced: memory.is_enforced(),
            reserved: [0; 6],
        });
        Z_OK
    })
}

/// Write row `index` of what `session` holds into `*out`, rows counted from 0 in the order
/// `zext_session_get_memory` sums them.
///
/// Returns `Z_OK`; `Z_ERR_NULL` for a null `out`, a null session or one with no handle;
/// `Z_EINVAL` for an index past the last row, leaving `*out` as it was, and for a `struct_size`
/// short of the struct, nothing written then.
///
/// # Safety
/// `session` is null or a loaned session of this library; `out` is null or a struct of
/// `struct_size` writable bytes.
#[no_mangle]
pub unsafe extern "C" fn zext_session_get_memory_row(
    session: *const z_loaned_session_t,
    index: usize,
    out: *mut zext_session_memory_row_t,
) -> ZResult {
    guarded(|| {
        let out = match Out::of(out) {
            Ok(out) => out,
            Err(code) => return code,
        };
        let Some(handle) = session_handle(session) else {
            return Z_ERR_NULL;
        };
        let memory = handle.memory.report();
        let Some(row) = memory.rows().get(index) else {
            return Z_EINVAL;
        };
        out.put(&row_of(row));
        Z_OK
    })
}

#[cfg(test)]
mod tests {
    use core::ffi::CStr;

    use super::*;

    /// Both doors refuse, untouched, a struct a byte short of theirs, before the session is read.
    /// Turned red by a write before the size is read.
    #[test]
    fn a_report_short_of_its_struct_is_refused_untouched() {
        crate::sized::a_short_struct_is_refused_untouched::<zext_session_memory_t, _>(
            |out| {
                // SAFETY: `out` is a live struct of this build's size; no session is named.
                unsafe { zext_session_get_memory(core::ptr::null(), out) }
            },
            Z_EINVAL,
        );
        crate::sized::a_short_struct_is_refused_untouched::<zext_session_memory_row_t, _>(
            |out| {
                // SAFETY: as above.
                unsafe { zext_session_get_memory_row(core::ptr::null(), 0, out) }
            },
            Z_EINVAL,
        );
    }

    /// A row with no count is handed over as unbounded, with no count and no total, and never as
    /// enforced; a row with one carries its count, its entry and their product.
    #[test]
    fn a_row_is_handed_over_with_its_bound() {
        let unbounded = row_of(&MemoryRow {
            part: c"subscribers",
            basis: c"MAX_SUBSCRIPTIONS",
            count: None,
            entry_bytes: 48,
            enforced: true,
        });
        assert_eq!(
            (
                unbounded.count,
                unbounded.total_bytes,
                unbounded.bounded,
                unbounded.enforced
            ),
            (0, 0, false, false)
        );
        assert_eq!(unbounded.entry_bytes, 48);
        let bounded = row_of(&MemoryRow {
            part: c"link reassembly",
            basis: c"PICO_FRAG_MAX_BYTES",
            count: Some(2),
            entry_bytes: 4096,
            enforced: true,
        });
        assert_eq!(
            (
                bounded.count,
                bounded.total_bytes,
                bounded.bounded,
                bounded.enforced
            ),
            (2, 8192, true, true)
        );
        // SAFETY: the pointers are the static strings the row names.
        let (part, basis) =
            unsafe { (CStr::from_ptr(bounded.part), CStr::from_ptr(bounded.basis)) };
        assert_eq!((part, basis), (c"link reassembly", c"PICO_FRAG_MAX_BYTES"));
    }

    /// A session that only dials holds one link; a listener on the tokio engine holds links to no
    /// bound, and on the cooperative engine its faces' bound, its dial one of them when it dials
    /// and holding no link when it does not: the build's `MAX_FACES` for a session that states
    /// none, and the value a session lowers it to. A build without `peer` takes no face beside
    /// its dial role's (`wz_capi_coop::arena::admitted_faces`), so its listener is lent none and a
    /// listener that dials holds its dial's link alone.
    #[test]
    fn a_dial_holds_one_link_and_a_listener_its_engines_bound() {
        let accepted = |bound: usize| if cfg!(feature = "peer") { bound } else { 0 };
        let limits = SessionLimits::defaults();
        assert_eq!(links_of(None, true, 0, &limits), Some(1));
        {
            assert_eq!(
                links_of(Some("tcp/127.0.0.1:7447"), false, 0, &limits),
                Some(accepted(wz_session_core::caps::MAX_FACES))
            );
            let mut lowered = SessionLimits::defaults();
            if lowered
                .select_max_faces(wz_session_core::limit_binding::Quota::at_most(10))
                .is_ok()
            {
                // A listener that dials nothing lends its dial role no link.
                assert_eq!(
                    links_of(Some("tcp/127.0.0.1:7447"), false, 0, &lowered),
                    Some(accepted(10))
                );
                // A listener that dials a peer holds it as one of its ten, as pico's does.
                assert_eq!(
                    links_of(Some("tcp/127.0.0.1:7447"), true, 0, &lowered),
                    Some(accepted(9) + 1)
                );
                assert_eq!(
                    links_of(None, true, 0, &lowered),
                    Some(1),
                    "a dial holds one link still"
                );
                // A peer that dials three endpoints, each a peer of its own, holds a link for each.
                assert_eq!(links_of(None, true, 2, &lowered), Some(3));
            }
        }
        #[cfg(feature = "peer")]
        assert_eq!(
            links_of(Some("udp/224.0.0.224:7446#iface=lo"), false, 0, &limits),
            None
        );
    }

    /// A session whose open stated nothing reports the session core's rows, this ABI's four and
    /// one for each machine of the process the build has, and no total, as its links have no
    /// bound; its handle is the row of one.
    #[test]
    fn a_basis_with_no_bound_on_its_links_reports_no_total() {
        let memory = MemoryBasis::default().report();
        let tables = session_tables(&SessionLimits::defaults(), &Captures::default());
        assert_eq!(
            memory.rows().len(),
            tables.rows().len() + ABI_ROWS + PROCESS_ROWS
        );
        assert_eq!(&memory.rows()[..tables.rows().len()], tables.rows());
        let handle = memory.rows()[tables.rows().len()];
        assert_eq!(handle.part, c"session handle");
        assert_eq!(handle.total(), Some(core::mem::size_of::<SessionPlace>()));
        assert_eq!(memory.total(), None);
    }

    /// The rows of the process's machines follow the rows its runtime lends them: a runtime that
    /// lends fewer catalog entries, stream rows, sender slots, key fields and instances reports
    /// fewer bytes for them, and the supervisor's storage, which the build's value sizes, stays as
    /// it was.
    #[test]
    fn the_process_rows_follow_what_the_runtime_lends() {
        let lowered = ProcessRows {
            supervision_checkpoints: 1,
            message_catalog_entries: 1,
            e2e_supervised_streams: 1,
            #[cfg(feature = "e2e-sender-demux")]
            e2e_sender_slots: 1,
            #[cfg(feature = "instance-key")]
            instance_key_fields: 1,
            #[cfg(feature = "instance-key")]
            instances_per_message: 1,
            ..ProcessRows::BUILD
        };
        let basis = MemoryBasis::default();
        let (build, low) = (
            basis.report_with(&ProcessRows::BUILD),
            basis.report_with(&lowered),
        );
        let row = |memory: &SessionMemory, part: &CStr| {
            memory
                .rows()
                .iter()
                .find(|row| row.part == part)
                .map(|row| (row.count, row.entry_bytes))
        };
        assert_eq!(
            row(&build, c"process supervisor"),
            row(&low, c"process supervisor")
        );
        #[cfg(feature = "message-catalog")]
        {
            let entry = core::mem::size_of::<wz_app_frame::message_catalog::Message>();
            assert_eq!(
                row(&build, c"message catalog entries"),
                Some((Some(ProcessRows::BUILD.message_catalog_entries), entry))
            );
            assert_eq!(
                row(&low, c"message catalog entries"),
                Some((Some(1), entry))
            );
        }
        #[cfg(feature = "e2e-supervision")]
        {
            let entry = core::mem::size_of::<wz_session_core::stream_supervisor::StreamSlot>();
            assert_eq!(
                row(&build, c"stream supervisor rows"),
                Some((Some(ProcessRows::BUILD.e2e_supervised_streams), entry))
            );
            assert_eq!(row(&low, c"stream supervisor rows"), Some((Some(1), entry)));
        }
        #[cfg(feature = "e2e-sender-demux")]
        {
            let entry = wz_app_frame::e2e_receiver::SLOT_BYTES;
            assert_eq!(
                row(&build, c"e2e receiver sender slots"),
                Some((Some(ProcessRows::BUILD.e2e_sender_slots()), entry))
            );
            assert_eq!(
                row(&low, c"e2e receiver sender slots"),
                Some((Some(1), entry))
            );
        }
        #[cfg(feature = "instance-key")]
        {
            use wz_app_frame::instance_key::{INSTANCE_BYTES, KEY_FIELD_BYTES};
            assert_eq!(
                row(&build, c"instance keyer fields"),
                Some((
                    Some(ProcessRows::BUILD.instance_key_fields()),
                    KEY_FIELD_BYTES
                ))
            );
            assert_eq!(
                row(&low, c"instance keyer fields"),
                Some((Some(1), KEY_FIELD_BYTES))
            );
            assert_eq!(
                row(&build, c"instance keyer instances"),
                Some((
                    Some(ProcessRows::BUILD.instances_per_message()),
                    INSTANCE_BYTES
                ))
            );
            assert_eq!(
                row(&low, c"instance keyer instances"),
                Some((Some(1), INSTANCE_BYTES))
            );
        }
        assert_eq!(
            low.rows().len(),
            build.rows().len(),
            "a machine's row is there whatever it is lent"
        );
    }

    /// The link rows are the counts of the basis, each of its entry's bytes.
    #[test]
    fn the_link_rows_are_the_counts_of_the_basis() {
        let basis = MemoryBasis {
            transmit: Some(48),
            slot_bytes: 2048,
            receive: Some(3),
            rx_bytes: 65535,
            reassembly: Some(6),
            message_bytes: Some(4096),
            ..MemoryBasis::default()
        };
        let memory = basis.report();
        let link = |part: &CStr| {
            *memory
                .rows()
                .iter()
                .find(|row| row.part == part)
                .expect("the report has the part")
        };
        assert_eq!(link(c"link transmit queues").total(), Some(48 * 2048));
        assert_eq!(link(c"link receive buffers").total(), Some(3 * 65535));
        assert_eq!(link(c"link reassembly").total(), Some(6 * 4096));
    }

    /// The batch a session of the build's limits advertises.
    fn advertised(limits: &SessionLimits) -> u16 {
        u16::try_from(limits.pico_unicast_batch_bytes()).expect("a batch is a u16")
    }

    /// A batch a session states below the widest a link can read: zenoh-pico's own default
    /// (`vendor/zenoh-pico/cmake/feature_config.cmake` @ `set(BATCH_UNICAST_SIZE 2048`).
    const STATED_BATCH: usize = 2048;

    /// The build's limits, lowered to [`STATED_BATCH`] where the build's own batch is the widest
    /// a link can read (a host profile states zenoh-pico's host value, 65535): a link that reads
    /// its advertised batch and one that reads the widest are told apart only where the two
    /// differ, and a document lowers a build's batch the same way.
    fn limits_below_the_widest() -> SessionLimits {
        let mut limits = SessionLimits::defaults();
        if limits.pico_unicast_batch_bytes() >= wz_session_core::session_init_params::RX_BUFFER_SIZE
        {
            limits
                .select_pico_unicast_batch_bytes(STATED_BATCH)
                .expect("a build's batch is one a session may lower");
        }
        limits
    }

    /// The link rows count what the engine holds: on the tokio engine every priority's queue, a
    /// buffer of the stated read storage and two reassemblies for each link; on the cooperative
    /// engine what its arena's plan lends, a receive buffer and a slot of the advertised batch,
    /// never the widest, and the session's one table of reassembly buffers. Turned red on the
    /// cooperative engine by a receive row of `RX_BUFFER_SIZE` or a count for each link of a
    /// build whose links share pools.
    #[test]
    fn the_link_rows_count_what_the_engine_holds() {
        let limits = limits_below_the_widest();
        let queue = TxQueueConf::pico_of_snapshot(
            &wz_session_core::policy::SessionPolicy::defaults(),
            &limits,
        );
        let rx = LinkRxConf::default();
        let batch = advertised(&limits);
        let links = 11;
        let memory = MemoryBasis::of(&limits, Some(links), true, batch, &queue, &rx).report();
        let row = |part: &CStr| {
            *memory
                .rows()
                .iter()
                .find(|row| row.part == part)
                .expect("the report has the part")
        };
        let (transmit, receive, reassembly) = (
            row(c"link transmit queues"),
            row(c"link receive buffers"),
            row(c"link reassembly"),
        );
        assert_eq!(
            (transmit.basis, receive.basis, reassembly.basis),
            (LINK_TX_BASIS, LINK_RX_BASIS, LINK_REASSEMBLY_BASIS)
        );
        {
            let buffers = wz_capi_coop::arena::link_buffers(
                links,
                batch,
                crate::session::LINKS_OPEN_STREAMS,
                &limits,
            )
            .expect("the build's batch and pools");
            assert_eq!(
                (transmit.count, transmit.entry_bytes),
                (Some(buffers.transmit), buffers.slot)
            );
            assert_eq!(
                (receive.count, receive.entry_bytes),
                (Some(buffers.receive), usize::from(batch))
            );
            assert_ne!(
                receive.entry_bytes,
                wz_session_core::session_init_params::RX_BUFFER_SIZE,
                "a link reads a batch it advertised, not the widest"
            );
            if wz_capi_coop::arena::LINKS_SHARE_POOLS {
                assert!(receive.count <= Some(limits.rx_pool_buffers().min(links)));
            } else {
                assert_eq!(receive.count, Some(links));
            }
            if reassembly.count.is_some() {
                assert_eq!(reassembly.count, Some(buffers.chains));
            }
        }
    }

    /// A session whose links have no bound (a listener on the tokio engine, a group) reports no
    /// count on any link row, so its report has no total.
    #[test]
    fn a_session_whose_links_have_no_bound_counts_no_link_row() {
        let limits = SessionLimits::defaults();
        let queue = TxQueueConf::pico_of_snapshot(
            &wz_session_core::policy::SessionPolicy::defaults(),
            &limits,
        );
        let basis = MemoryBasis::of(
            &limits,
            None,
            false,
            advertised(&limits),
            &queue,
            &LinkRxConf::default(),
        );
        assert_eq!(
            (basis.transmit, basis.receive, basis.reassembly),
            (None, None, None)
        );
        assert_eq!(basis.report().total(), None);
    }

    /// A reassembly the limits hold to no bound has no count and is not enforced, so the report
    /// has no total; the rows that have one still sum to the bounded bytes, the reassembly's
    /// bytes left out.
    #[test]
    fn a_reassembly_with_no_bound_leaves_the_report_without_a_total() {
        let bounded = MemoryBasis {
            transmit: Some(16),
            slot_bytes: 2048,
            receive: Some(1),
            rx_bytes: 65535,
            reassembly: Some(2),
            message_bytes: Some(4096),
            ..MemoryBasis::default()
        };
        let unbounded = MemoryBasis {
            message_bytes: None,
            ..bounded
        };
        let memory = unbounded.report();
        let reassembly = *memory
            .rows()
            .iter()
            .find(|row| row.part == c"link reassembly")
            .expect("the report has the part");
        assert_eq!(
            (reassembly.count, reassembly.total(), reassembly.enforced),
            (None, None, false)
        );
        assert_eq!(memory.total(), None);
        assert!(!memory.is_enforced());
        assert_eq!(
            memory.bounded_bytes(),
            bounded.report().bounded_bytes() - 2 * 4096
        );
    }
}
