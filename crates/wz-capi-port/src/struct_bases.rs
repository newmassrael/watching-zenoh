// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The base of each struct of the C ABIs that a program sizes (its first field is `struct_size`):
//! the bytes a program must state for a door to take the struct.
//!
//! A base is a number and never `size_of` of the struct or an offset in it. A field added at the
//! struct's end moves its size, so a base read from the layout would grow with it and refuse every
//! program built before the field. Each is written here once, and a door of either ABI reads it here.
//!
//! A row is the struct's C name and its base where a pointer has 64 bits, then where it has 32. Two
//! numbers are all the widths have because a struct a program sizes names its own padding: a
//! 64-bit field lies at a multiple of 8 and the struct ends at one, so a target that aligns
//! `uint64_t` to 4 (i386 System V) lays it out as one that aligns it to 8.
#![allow(non_upper_case_globals)]

/// One constant for each row, by the struct's C name, and the rows themselves for the check of them.
macro_rules! struct_bases {
    ($($name:ident: $wide:literal, $narrow:literal;)*) => {
        $(
            #[doc = concat!("The base of `", stringify!($name), "`.")]
            pub const $name: usize = if usize::BITS == 64 { $wide } else { $narrow };
        )*

        #[cfg(test)]
        const ROWS: &[(&str, usize, usize)] = &[$((stringify!($name), $wide, $narrow)),*];
    };
}

struct_bases! {
    zext_link_facts_t: 48, 48;
    zext_session_links_t: 64, 48;
    wz_capi_c_segment_result_t: 32, 24;
    wz_capi_c_segment_put_options_t: 16, 8;
    wz_capi_c_member_options_t: 40, 32;
    wz_capi_c_event_t: 32, 32;
    wz_capi_c_lifecycle_words_t: 64, 40;
    wz_capi_c_lifecycle_read_t: 96, 80;
    wz_capi_c_identity_t: 64, 52;
    wz_capi_c_entity_ext_t: 16, 16;
    wz_capi_c_publish_ext_t: 32, 32;
    wz_capi_c_query_ext_t: 40, 40;
    wz_capi_c_offload_options_t: 16, 12;
    wz_capi_c_offload_stats_t: 96, 96;
    wz_capi_c_time_base_t: 24, 12;
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Each struct has one row, whose numbers hold `struct_size` at least and end where the longest
    /// field of the ABIs may end. Turned red by a struct written twice, or by a number of the wrong
    /// width's column.
    #[test]
    fn each_struct_has_one_row_of_whole_words() {
        for (at, (name, wide, narrow)) in ROWS.iter().enumerate() {
            assert!(
                ROWS.iter().skip(at + 1).all(|(other, ..)| other != name),
                "{name} is written twice"
            );
            assert!(
                narrow <= wide,
                "{name}: {narrow} bytes of 32 bits, {wide} of 64"
            );
            assert!(*wide >= 8 && wide % 8 == 0, "{name}: {wide}");
            assert!(*narrow >= 4 && narrow % 4 == 0, "{name}: {narrow}");
        }
        assert_eq!(
            zext_session_links_t,
            if usize::BITS == 64 { 64 } else { 48 }
        );
    }
}
