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

use std::collections::BTreeSet;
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

/// What a `link{...}` line of upstream's `z_info.c` says the link starts at and is of.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct MemberEnds {
    pub src: String,
    /// Empty where the line names no group.
    pub group: String,
}

impl MemberEnds {
    pub fn of(src: &str, group: &str) -> Self {
        Self {
            src: src.to_owned(),
            group: group.to_owned(),
        }
    }
}

/// The lines `z_info.c` printed of a group's member with what the two libraries answer apart taken
/// out of each `link{...}` line, and what was taken out. A text of a raweth endpoint holds commas,
/// so each is read up to the name of the field the program prints next.
#[track_caller]
pub fn member_ends_apart(lines: &BTreeSet<String>) -> (BTreeSet<String>, BTreeSet<MemberEnds>) {
    let mut ends = BTreeSet::new();
    let rest = lines
        .iter()
        .map(|line| {
            if !line.starts_with("link{") {
                return line.clone();
            }
            let read = || {
                let (zid, after) = line.split_once(", src=")?;
                let (src, after) = after.split_once(", dst=")?;
                let (dst, after) = after.split_once(", interfaces=[")?;
                let (dst, group) = dst.split_once(", group=").unwrap_or((dst, ""));
                Some((
                    format!("{zid}, dst={dst}, interfaces=[{after}"),
                    MemberEnds::of(src, group),
                ))
            };
            let (rest, end) =
                read().unwrap_or_else(|| panic!("no link line of z_info.c: {line:?}"));
            ends.insert(end);
            rest
        })
        .collect();
    (rest, ends)
}

#[cfg(test)]
mod tests {
    use super::{
        each_its_own, lines_agree, member_ends_apart, Answer, BTreeSet, JudgedCell, MemberEnds,
    };

    /// Two lines that say the same of a member but for its source and its group read as one rest
    /// and two ends, commas of an endpoint's own kept, and a transport's line is left as it is.
    #[test]
    fn a_members_ends_are_read_out_of_its_line() {
        let line = |ends: &str, group: &str| {
            BTreeSet::from([
                format!(
                    "link{{zid=01, src={ends}, dst=, {group}interfaces=[], mtu=1514, is_streamed=false}}"
                ),
                "transport{zid=01, is_multicast=true}".to_owned(),
            ])
        };
        let (rest, ends) = member_ends_apart(&line("reth/a#iface=lo;whitelist=b,", "group=g,c, "));
        let (other, bare) = member_ends_apart(&line("reth/aiface=lo;whitelist=b,", ""));
        assert_eq!(rest, other);
        assert_eq!(rest.len(), 2);
        assert_eq!(
            ends,
            BTreeSet::from([MemberEnds::of("reth/a#iface=lo;whitelist=b,", "g,c")])
        );
        assert_eq!(
            bare,
            BTreeSet::from([MemberEnds::of("reth/aiface=lo;whitelist=b,", "")])
        );
    }

    #[test]
    #[should_panic(expected = "no link line of z_info.c")]
    fn a_link_line_of_another_form_is_told() {
        member_ends_apart(&BTreeSet::from(["link{zid=01}".to_owned()]));
    }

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
