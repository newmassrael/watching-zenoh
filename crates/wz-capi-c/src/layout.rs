// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The layout report: this build's footprint of each zenoh-c type it lays out, with the type's
//! name, read by a gate in another language out of the library itself rather than out of a copy
//! of the table (`wz_capi_c_layout`, `wz_capi_c_layout_name`).
//!
//! zenoh-c has no such doors: its program learns a type's size from `zenoh_opaque.h` at compile
//! time, and so does a program of this library. The report is for the tools that hold this
//! library's types to upstream's (`scripts/lib/capi_c_opaque_arms.py`, Layer C1cc's footprint
//! leg), so it is a capability off by default (`layout-doors`) that the builds those tools read
//! turn on. The const assertions in [`crate::abi`] hold the types in every build.

use crate::abi::*;

/// This build's footprint table, in [`layout_names`] order.
fn layout_values() -> Vec<usize> {
    use std::mem::{align_of, size_of};
    #[allow(unused_mut)]
    let mut values: Vec<usize> = vec![
        size_of::<z_owned_session_t>(),
        size_of::<z_owned_bytes_t>(),
        size_of::<z_view_keyexpr_t>(),
        size_of::<z_owned_config_t>(),
        align_of::<z_owned_session_t>(),
        size_of::<z_owned_subscriber_t>(),
        size_of::<z_owned_string_t>(),
        size_of::<z_owned_closure_sample_t>(),
        size_of::<z_owned_publisher_t>(),
        size_of::<crate::publisher::z_publisher_options_t>(),
        size_of::<crate::publisher::z_publisher_put_options_t>(),
        size_of::<z_owned_encoding_t>(),
        size_of::<crate::zid::z_owned_closure_zid_t>(),
        size_of::<crate::matching::z_owned_closure_matching_status_t>(),
        size_of::<crate::zid::z_id_t>(),
        align_of::<crate::zid::z_id_t>(),
        size_of::<crate::platform::z_clock_t>(),
        size_of::<crate::matching::z_matching_status_t>(),
        size_of::<z_owned_sample_t>(),
        size_of::<z_owned_string_array_t>(),
        size_of::<z_owned_bytes_writer_t>(),
        size_of::<ze_owned_serializer_t>(),
        size_of::<z_owned_ring_handler_sample_t>(),
        size_of::<z_owned_mutex_t>(),
        size_of::<z_owned_condvar_t>(),
        align_of::<z_owned_condvar_t>(),
        size_of::<z_loaned_condvar_t>(),
        align_of::<z_loaned_condvar_t>(),
        size_of::<z_owned_slice_t>(),
        size_of::<crate::bytes::z_bytes_reader_t>(),
        size_of::<crate::bytes::z_bytes_slice_iterator_t>(),
        size_of::<crate::serde::ze_deserializer_t>(),
        size_of::<crate::sub::z_subscriber_options_t>(),
        size_of::<crate::put::z_put_options_t>(),
        size_of::<crate::put::z_delete_options_t>(),
        size_of::<crate::timestamp::z_timestamp_t>(),
        align_of::<crate::timestamp::z_timestamp_t>(),
        size_of::<z_owned_keyexpr_t>(),
        size_of::<z_owned_fifo_handler_sample_t>(),
        size_of::<z_owned_task_t>(),
        size_of::<crate::task::z_task_attr_t>(),
        size_of::<crate::publisher::z_publisher_delete_options_t>(),
        size_of::<crate::log::zc_owned_closure_log_t>(),
        size_of::<crate::matching::z_loaned_closure_matching_status_t>(),
    ];
    #[cfg(not(feature = "zenoh-c-no-unstable-api"))]
    values.extend_from_slice(&[
        size_of::<crate::entity::z_entity_global_id_t>(),
        align_of::<crate::entity::z_entity_global_id_t>(),
    ]);
    #[cfg(feature = "scout")]
    values.extend_from_slice(&[
        size_of::<crate::scout::z_scout_options_t>(),
        size_of::<z_owned_hello_t>(),
        size_of::<z_owned_closure_hello_t>(),
    ]);
    #[cfg(feature = "liveliness")]
    values.extend_from_slice(&[
        size_of::<crate::liveliness::z_liveliness_subscriber_options_t>(),
        size_of::<z_owned_liveliness_token_t>(),
    ]);
    #[cfg(feature = "liveliness-get")]
    values.push(size_of::<crate::liveliness::z_liveliness_get_options_t>());
    #[cfg(feature = "query")]
    values.extend_from_slice(&[
        size_of::<crate::get::z_get_options_t>(),
        size_of::<crate::querier::z_querier_options_t>(),
        size_of::<crate::querier::z_querier_get_options_t>(),
        size_of::<crate::get::z_query_consolidation_t>(),
        size_of::<z_owned_querier_t>(),
        size_of::<z_owned_reply_t>(),
        size_of::<z_owned_reply_err_t>(),
        size_of::<z_owned_fifo_handler_reply_t>(),
        size_of::<z_owned_ring_handler_reply_t>(),
        size_of::<z_owned_closure_reply_t>(),
    ]);
    #[cfg(feature = "queryable")]
    values.extend_from_slice(&[
        size_of::<crate::query::z_queryable_options_t>(),
        size_of::<crate::query::z_query_reply_options_t>(),
        size_of::<crate::query::z_query_reply_del_options_t>(),
        size_of::<crate::query::z_query_reply_err_options_t>(),
        size_of::<z_owned_queryable_t>(),
        size_of::<z_owned_query_t>(),
        size_of::<z_owned_fifo_handler_query_t>(),
        size_of::<z_owned_ring_handler_query_t>(),
        size_of::<z_owned_closure_query_t>(),
    ]);
    #[cfg(all(feature = "advanced", not(feature = "zenoh-c-no-unstable-api")))]
    values.extend_from_slice(&[
        size_of::<crate::advanced::ze_miss_t>(),
        size_of::<crate::advanced::ze_owned_closure_miss_t>(),
        size_of::<crate::advanced::ze_owned_advanced_publisher_t>(),
        size_of::<crate::advanced::ze_owned_advanced_subscriber_t>(),
        size_of::<crate::advanced::ze_owned_sample_miss_listener_t>(),
        size_of::<crate::advanced::ze_advanced_publisher_cache_options_t>(),
        size_of::<crate::advanced::ze_advanced_publisher_sample_miss_detection_options_t>(),
        size_of::<crate::advanced::ze_advanced_publisher_options_t>(),
        size_of::<crate::advanced::ze_advanced_publisher_put_options_t>(),
        size_of::<crate::advanced::ze_advanced_subscriber_history_options_t>(),
        size_of::<crate::advanced::ze_advanced_subscriber_last_sample_miss_detection_options_t>(),
        size_of::<crate::advanced::ze_advanced_subscriber_recovery_options_t>(),
        size_of::<crate::advanced::ze_advanced_subscriber_options_t>(),
    ]);
    #[cfg(all(
        feature = "zenoh-c-shared-memory",
        not(feature = "zenoh-c-no-unstable-api")
    ))]
    values.extend_from_slice(&[
        size_of::<crate::shm::z_owned_shm_t>(),
        size_of::<crate::shm::z_owned_shm_mut_t>(),
        size_of::<crate::shm::z_owned_shm_provider_t>(),
        size_of::<crate::shm::z_owned_shared_shm_provider_t>(),
        size_of::<crate::shm::z_alloc_alignment_t>(),
        size_of::<crate::shm::z_buf_layout_alloc_result_t>(),
        size_of::<crate::shm::z_buf_alloc_result_t>(),
        size_of::<crate::shm::zc_context_t>(),
        size_of::<crate::shm::zc_threadsafe_context_t>(),
        size_of::<crate::shm::z_chunk_descriptor_t>(),
        size_of::<crate::shm::z_allocated_chunk_t>(),
        size_of::<crate::shm::zc_shm_provider_backend_callbacks_t>(),
        size_of::<crate::shm::z_owned_ptr_in_segment_t>(),
        size_of::<crate::shm::z_owned_chunk_alloc_result_t>(),
    ]);
    values
}

/// The NUL-terminated name of layout entry `index`, or NULL past the end.
///
/// R311y540. Exported so a gate written in another language reads the names out
/// of the SAME artifact it reads the values from. The alternative is a second
/// copy of `WZ_CAPI_C_LAYOUT_NAMES` in the tool, which is the drift hazard the
/// array form of `wz_capi_c_layout` was introduced to remove — putting it back
/// one language over would have undone that.
///
/// The strings are `'static` and NUL-terminated here rather than in the const
/// table, so the table itself stays readable as plain Rust.
///
/// # Safety
/// Takes no pointers; the returned pointer is `'static` and must not be freed.
#[no_mangle]
pub unsafe extern "C" fn wz_capi_c_layout_name(index: usize) -> *const std::ffi::c_char {
    static NUL_TERMINATED: wz_host_sync::OnceLock<Vec<Option<std::ffi::CString>>> =
        wz_host_sync::OnceLock::new();
    let table = NUL_TERMINATED.get_or_init(|| {
        layout_names()
            .into_iter()
            // The names are ASCII literals in `crate::abi` and hold no NUL; one that did would
            // read as an empty name at its own index rather than move the names after it.
            .map(|name| std::ffi::CString::new(name).ok())
            .collect()
    });
    table.get(index).map_or(std::ptr::null(), |name| {
        name.as_deref().unwrap_or(c"").as_ptr()
    })
}

/// Report this build's footprints — the drop-in's half of the layout gate.
///
/// Writes at most `cap` entries through `out` (ignored when null) and returns
/// the number this build actually has. A caller whose buffer is short gets a
/// truncated prefix and a count that says so; it never gets its frame written
/// past.
///
/// # Safety
/// `out` must be null, or valid and writable for `cap` `usize`s.
#[no_mangle]
pub unsafe extern "C" fn wz_capi_c_layout(out: *mut usize, cap: usize) -> usize {
    let values = layout_values();
    if !out.is_null() {
        let n = cap.min(values.len());
        // SAFETY: the caller's contract bounds `out` at `cap`, and `n <= cap`.
        unsafe { std::ptr::copy_nonoverlapping(values.as_ptr(), out, n) };
    }
    values.len()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The names and the values are two lists that must stay the same length.
    ///
    /// Until R311y543 `layout_values` was an array SIZED from the names, so a
    /// forgotten value failed to compile. The two-half split (base + unstable)
    /// gives up that coupling — a `Vec` has no length in its type — so the
    /// length equality is asserted here instead, and it is the check that
    /// catches an entry added to one half and forgotten in the other.
    ///
    /// The distinctness half catches the other mistake: a name added and a
    /// value added in the WRONG position, which compiles and would silently
    /// compare `z_owned_mutex_t` against a condvar. Duplicate names are what
    /// that looks like.
    #[test]
    fn every_layout_entry_has_a_distinct_name() {
        let names = layout_names();
        let mut seen = std::collections::BTreeSet::new();
        for name in &names {
            assert!(seen.insert(*name), "duplicate layout entry name: {name}");
        }
        assert_eq!(
            names.len(),
            layout_values().len(),
            "the name table and the value table disagree on length — an entry \
             was added to one half and forgotten in the other"
        );
        assert_eq!(seen.len(), layout_values().len());
    }

    /// The names a C-side gate reads through `wz_capi_c_layout_name` must BE
    /// the names this build has, at the same indices — the export is the only
    /// thing standing between the arms gate and a second, drifting copy of the
    /// table.
    #[test]
    fn the_exported_names_match_the_table_index_for_index() {
        let names = layout_names();
        for (i, expected) in names.iter().enumerate() {
            // SAFETY: `i` is in range and the returned pointer is 'static.
            let ptr = unsafe { wz_capi_c_layout_name(i) };
            assert!(
                !ptr.is_null(),
                "entry {i} ({expected}) exported a NULL name"
            );
            // SAFETY: a 'static NUL-terminated ASCII literal from this file.
            let got = unsafe { std::ffi::CStr::from_ptr(ptr) };
            assert_eq!(got.to_str().expect("ASCII"), *expected);
        }
        // SAFETY: one past the end is the documented end-of-table signal.
        assert!(unsafe { wz_capi_c_layout_name(names.len()) }.is_null());
    }

    /// A short buffer is TRUNCATED, not overrun, and the true count still comes
    /// back. This is the property the struct form did not have.
    #[test]
    fn a_short_buffer_is_truncated_and_the_true_count_is_returned() {
        let mut buf = [usize::MAX; 4];
        // SAFETY: `buf` is a valid, writable 4-slot array and `cap` says so.
        let total = unsafe { wz_capi_c_layout(buf.as_mut_ptr(), 3) };
        assert_eq!(total, layout_names().len());
        assert_eq!(buf[0], std::mem::size_of::<z_owned_session_t>());
        assert_eq!(
            buf[3],
            usize::MAX,
            "the fourth slot was outside `cap` and must not have been written"
        );
        // SAFETY: null is the documented "count only" call.
        assert_eq!(unsafe { wz_capi_c_layout(std::ptr::null_mut(), 0) }, total);
    }
}
