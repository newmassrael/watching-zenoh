// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The load configuration directory of a PE image (`IMAGE_LOAD_CONFIG_DIRECTORY64` and
//! `IMAGE_LOAD_CONFIG_DIRECTORY32` of the Windows SDK's `winnt.h`): what the loader reads of an
//! image beyond its headers, among it the buffer security check's cookie, x86's table of safe
//! exception handlers, and Control Flow Guard's check and dispatch pointers, its table of the
//! functions an indirect call may reach and its flags. Visual Studio's C runtime defines an image's
//! directory (`_load_config_used`, which the linker points the image's header at); this crate
//! defines it in its place (`crate::symbols`), at these structures' offsets, so a DLL linked with
//! `/guard:cf` and no Visual Studio takes part in Control Flow Guard as one of Visual Studio's does.
//!
//! Both widths are here on any host, each field of a fixed width and at its natural alignment, so
//! the tests hold both to the SDK's offsets wherever they run.

/// `IMAGE_LOAD_CONFIG_CODE_INTEGRITY`.
#[repr(C)]
pub struct CodeIntegrity {
    pub flags: u16,
    pub catalog: u16,
    pub catalog_offset: u32,
    pub reserved: u32,
}

/// `IMAGE_LOAD_CONFIG_DIRECTORY64` to its last field Visual Studio 2022's C runtime states
/// (`GuardMemcpyFunctionPointer`), 0x140 bytes: the size it gives the directory of an x64 image.
#[repr(C)]
pub struct LoadConfigDirectory64 {
    pub size: u32,
    pub time_date_stamp: u32,
    pub major_version: u16,
    pub minor_version: u16,
    pub global_flags_clear: u32,
    pub global_flags_set: u32,
    pub critical_section_default_timeout: u32,
    pub de_commit_free_block_threshold: u64,
    pub de_commit_total_free_threshold: u64,
    pub lock_prefix_table: u64,
    pub maximum_allocation_size: u64,
    pub virtual_memory_threshold: u64,
    pub process_affinity_mask: u64,
    pub process_heap_flags: u32,
    pub csd_version: u16,
    pub dependent_load_flags: u16,
    pub edit_list: u64,
    pub security_cookie: u64,
    pub se_handler_table: u64,
    pub se_handler_count: u64,
    pub guard_cf_check_function_pointer: u64,
    pub guard_cf_dispatch_function_pointer: u64,
    pub guard_cf_function_table: u64,
    pub guard_cf_function_count: u64,
    pub guard_flags: u32,
    pub code_integrity: CodeIntegrity,
    pub guard_address_taken_iat_entry_table: u64,
    pub guard_address_taken_iat_entry_count: u64,
    pub guard_long_jump_target_table: u64,
    pub guard_long_jump_target_count: u64,
    pub dynamic_value_reloc_table: u64,
    pub chpe_metadata_pointer: u64,
    pub guard_rf_failure_routine: u64,
    pub guard_rf_failure_routine_function_pointer: u64,
    pub dynamic_value_reloc_table_offset: u32,
    pub dynamic_value_reloc_table_section: u16,
    pub reserved2: u16,
    pub guard_rf_verify_stack_pointer_function_pointer: u64,
    pub hot_patch_table_offset: u32,
    pub reserved3: u32,
    pub enclave_configuration_pointer: u64,
    pub volatile_metadata_pointer: u64,
    pub guard_eh_continuation_table: u64,
    pub guard_eh_continuation_count: u64,
    pub guard_xfg_check_function_pointer: u64,
    pub guard_xfg_dispatch_function_pointer: u64,
    pub guard_xfg_table_dispatch_function_pointer: u64,
    pub cast_guard_os_determined_failure_mode: u64,
    pub guard_memcpy_function_pointer: u64,
}

/// `IMAGE_LOAD_CONFIG_DIRECTORY32` to the same last field, 0xC0 bytes: the size Visual Studio
/// 2022's C runtime gives the directory of an x86 image.
#[repr(C)]
pub struct LoadConfigDirectory32 {
    pub size: u32,
    pub time_date_stamp: u32,
    pub major_version: u16,
    pub minor_version: u16,
    pub global_flags_clear: u32,
    pub global_flags_set: u32,
    pub critical_section_default_timeout: u32,
    pub de_commit_free_block_threshold: u32,
    pub de_commit_total_free_threshold: u32,
    pub lock_prefix_table: u32,
    pub maximum_allocation_size: u32,
    pub virtual_memory_threshold: u32,
    pub process_heap_flags: u32,
    pub process_affinity_mask: u32,
    pub csd_version: u16,
    pub dependent_load_flags: u16,
    pub edit_list: u32,
    pub security_cookie: u32,
    pub se_handler_table: u32,
    pub se_handler_count: u32,
    pub guard_cf_check_function_pointer: u32,
    pub guard_cf_dispatch_function_pointer: u32,
    pub guard_cf_function_table: u32,
    pub guard_cf_function_count: u32,
    pub guard_flags: u32,
    pub code_integrity: CodeIntegrity,
    pub guard_address_taken_iat_entry_table: u32,
    pub guard_address_taken_iat_entry_count: u32,
    pub guard_long_jump_target_table: u32,
    pub guard_long_jump_target_count: u32,
    pub dynamic_value_reloc_table: u32,
    pub chpe_metadata_pointer: u32,
    pub guard_rf_failure_routine: u32,
    pub guard_rf_failure_routine_function_pointer: u32,
    pub dynamic_value_reloc_table_offset: u32,
    pub dynamic_value_reloc_table_section: u16,
    pub reserved2: u16,
    pub guard_rf_verify_stack_pointer_function_pointer: u32,
    pub hot_patch_table_offset: u32,
    pub reserved3: u32,
    pub enclave_configuration_pointer: u32,
    pub volatile_metadata_pointer: u32,
    pub guard_eh_continuation_table: u32,
    pub guard_eh_continuation_count: u32,
    pub guard_xfg_check_function_pointer: u32,
    pub guard_xfg_dispatch_function_pointer: u32,
    pub guard_xfg_table_dispatch_function_pointer: u32,
    pub cast_guard_os_determined_failure_mode: u32,
    pub guard_memcpy_function_pointer: u32,
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::mem::offset_of;

    /// Each field the directory of `crate::symbols` writes, at the offset `winnt.h` gives it, and
    /// the size Visual Studio 2022 gives the x64 directory. Turned red by a field dropped, added or
    /// widened before any of them, which would move what the loader reads.
    #[test]
    fn the_x64_directory_has_the_sdk_offsets() {
        type D = LoadConfigDirectory64;
        assert_eq!(size_of::<D>(), 0x140);
        assert_eq!(size_of::<CodeIntegrity>(), 12);
        assert_eq!(offset_of!(D, security_cookie), 88);
        assert_eq!(offset_of!(D, se_handler_table), 96);
        assert_eq!(offset_of!(D, se_handler_count), 104);
        assert_eq!(offset_of!(D, guard_cf_check_function_pointer), 112);
        assert_eq!(offset_of!(D, guard_cf_dispatch_function_pointer), 120);
        assert_eq!(offset_of!(D, guard_cf_function_table), 128);
        assert_eq!(offset_of!(D, guard_cf_function_count), 136);
        assert_eq!(offset_of!(D, guard_flags), 144);
        assert_eq!(offset_of!(D, code_integrity), 148);
        assert_eq!(offset_of!(D, guard_address_taken_iat_entry_table), 160);
        assert_eq!(offset_of!(D, guard_address_taken_iat_entry_count), 168);
        assert_eq!(offset_of!(D, guard_long_jump_target_table), 176);
        assert_eq!(offset_of!(D, guard_long_jump_target_count), 184);
        assert_eq!(offset_of!(D, guard_eh_continuation_table), 264);
        assert_eq!(offset_of!(D, guard_eh_continuation_count), 272);
        assert_eq!(offset_of!(D, guard_memcpy_function_pointer), 312);
    }

    /// The same of the x86 directory, 0xC0 bytes. Turned red as the x64 one is.
    #[test]
    fn the_x86_directory_has_the_sdk_offsets() {
        type D = LoadConfigDirectory32;
        assert_eq!(size_of::<D>(), 0xC0);
        assert_eq!(offset_of!(D, security_cookie), 60);
        assert_eq!(offset_of!(D, se_handler_table), 64);
        assert_eq!(offset_of!(D, se_handler_count), 68);
        assert_eq!(offset_of!(D, guard_cf_check_function_pointer), 72);
        assert_eq!(offset_of!(D, guard_cf_dispatch_function_pointer), 76);
        assert_eq!(offset_of!(D, guard_cf_function_table), 80);
        assert_eq!(offset_of!(D, guard_cf_function_count), 84);
        assert_eq!(offset_of!(D, guard_flags), 88);
        assert_eq!(offset_of!(D, code_integrity), 92);
        assert_eq!(offset_of!(D, guard_address_taken_iat_entry_table), 104);
        assert_eq!(offset_of!(D, guard_address_taken_iat_entry_count), 108);
        assert_eq!(offset_of!(D, guard_long_jump_target_table), 112);
        assert_eq!(offset_of!(D, guard_long_jump_target_count), 116);
        assert_eq!(offset_of!(D, guard_eh_continuation_table), 164);
        assert_eq!(offset_of!(D, guard_eh_continuation_count), 168);
        assert_eq!(offset_of!(D, guard_memcpy_function_pointer), 188);
    }
}
