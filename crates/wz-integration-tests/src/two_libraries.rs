// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! How a test that runs one program on wz's pico library and on the real one judges what the two
//! answered.
//!
//! The verdict on two answers stands in one place, the cell's row in
//! `deploy/capi-pico-differential/cells.toml` (docs/capi-pico-differential.md, section 5). A test has
//! two doors to it: [`lines_agree`], where the answers are one, and [`each_its_own`], which holds each
//! library to an answer of its own and takes the cell that says so. `capi_pico_differential.py --check`
//! reads the cell each [`JudgedCell`] names and refuses one whose row does not judge two answers.

use std::fmt::Debug;

/// The key of a row of `cells.toml` whose verdict is that the two libraries answer apart. Written as
/// a literal at the call, which is where the gate reads it.
#[derive(Clone, Copy)]
pub struct JudgedCell(&'static str);

impl JudgedCell {
    pub const fn named(row: &'static str) -> Self {
        Self(row)
    }
}

/// What one library said, beside the answer that is its own in the cell.
#[derive(Debug)]
pub struct Answer<T> {
    pub said: T,
    pub own: T,
}

/// Each library said its own answer in `cells`, and the two are not one. A library that comes to say
/// the other's fails here, so the row is read again when either moves.
#[track_caller]
pub fn each_its_own<T: PartialEq + Debug>(cells: &[JudgedCell], pico: Answer<T>, wz: Answer<T>) {
    assert!(!cells.is_empty(), "no cell judges the two answers");
    let cells: Vec<&str> = cells.iter().map(|cell| cell.0).collect();
    assert_eq!(pico.said, pico.own, "zenoh-pico, in {cells:?}");
    assert_eq!(wz.said, wz.own, "wz, in {cells:?}");
    assert_ne!(
        pico.own, wz.own,
        "the two answers of {cells:?} are one, which its row does not say"
    );
}

/// wz printed line for line what the real library did.
#[track_caller]
pub fn lines_agree(wz: &[&str], pico: &[&str]) {
    let line = |of: &[&str], at: usize| of.get(at).copied().unwrap_or("<missing>").to_owned();
    let apart: Vec<String> = (0..wz.len().max(pico.len()))
        .filter(|&at| wz.get(at) != pico.get(at))
        .map(|at| format!("  wz: {}\n  ref: {}", line(wz, at), line(pico, at)))
        .collect();
    assert!(
        apart.is_empty(),
        "{} of {} probe line(s) are not the same on wz's pico ABI and on the real libzenohpico:\n{}",
        apart.len(),
        pico.len(),
        apart.join("\n")
    );
}

#[cfg(test)]
mod tests {
    use super::{each_its_own, lines_agree, Answer, JudgedCell};

    const CELL: JudgedCell = JudgedCell::named("z_put 0 scene-unnamed-congestion");

    fn held(said: i32, own: i32) -> Answer<i32> {
        Answer { said, own }
    }

    #[test]
    fn two_answers_each_librarys_own_are_held() {
        each_its_own(&[CELL], held(0, 0), held(-75, -75));
    }

    #[test]
    #[should_panic(expected = "zenoh-pico, in")]
    fn zenoh_pico_moved_to_wzs_answer_is_told() {
        each_its_own(&[CELL], held(-75, 0), held(-75, -75));
    }

    #[test]
    #[should_panic(expected = "wz, in")]
    fn wz_moved_to_zenoh_picos_answer_is_told() {
        each_its_own(&[CELL], held(0, 0), held(0, -75));
    }

    #[test]
    #[should_panic(expected = "are one, which its row does not say")]
    fn one_answer_is_not_held_as_two() {
        each_its_own(&[CELL], held(0, 0), held(0, 0));
    }

    #[test]
    #[should_panic(expected = "no cell judges")]
    fn two_answers_without_a_cell_are_refused() {
        each_its_own(&[], held(0, 0), held(-75, -75));
    }

    #[test]
    fn the_same_lines_agree() {
        lines_agree(&["a", "b"], &["a", "b"]);
    }

    #[test]
    #[should_panic(expected = "1 of 2 probe line(s) are not the same")]
    fn a_line_of_another_text_is_told() {
        lines_agree(&["a", "c"], &["a", "b"]);
    }

    #[test]
    #[should_panic(expected = "  wz: <missing>\n  ref: b")]
    fn a_line_wz_lacks_is_told() {
        lines_agree(&["a"], &["a", "b"]);
    }

    #[test]
    #[should_panic(expected = "  wz: b\n  ref: <missing>")]
    fn a_line_only_wz_has_is_told() {
        lines_agree(&["a", "b"], &["a"]);
    }
}
