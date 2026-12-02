// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

use super::*;

#[test]
fn a_place_at_or_past_the_length_is_refused() {
    places(3, |scope| {
        assert_eq!(scope.len(), 3);
        assert_eq!(scope.admit(Place::new(2)).map(Branded::get), Some(2));
        assert!(scope.admit(Place::new(3)).is_none());
        assert!(scope.admit(Place::new(u32::MAX)).is_none());
    });
}

#[test]
fn an_empty_scope_admits_no_place() {
    places(0, |scope| {
        assert!(scope.is_empty());
        assert!(scope.admit(Place::new(0)).is_none());
        assert_eq!(scope.iter().count(), 0);
    });
}

#[test]
fn a_column_shorter_than_the_scope_is_refused() {
    let short = [1u8, 2];
    let long = [1u8, 2, 3, 4];
    places(3, |scope| {
        assert!(scope.column(&short).is_none());
        assert!(scope.column(&long).is_some());
    });
    let mut short = [1u8, 2];
    places(3, |scope| assert!(scope.column_mut(&mut short).is_none()));
}

#[test]
fn a_branded_place_reads_its_row_in_every_column_of_the_scope() {
    let names = ["a", "b", "c"];
    let counts = [7u32, 8, 9, 10];
    places(names.len(), |scope| {
        let names = scope.column(&names).unwrap();
        let counts = scope.column(&counts).unwrap();
        let at = scope.admit(Place::new(1)).unwrap();
        assert_eq!((*names.at(at), *counts.at(at)), ("b", 8));
        assert_eq!(at.place(), Place::new(1));
    });
}

#[test]
fn a_written_column_keeps_what_its_place_wrote() {
    let mut rows = [None, None, None];
    places(rows.len(), |scope| {
        let mut column = scope.column_mut(&mut rows).unwrap();
        for at in scope.iter() {
            *column.at_mut(at) = Some(at.get());
        }
        let last = scope.admit(Place::new(2)).unwrap();
        assert_eq!(*column.at(last), Some(2));
    });
    assert_eq!(rows, [Some(0), Some(1), Some(2)]);
}

#[test]
fn the_places_of_a_scope_are_its_rows_in_order() {
    places(4, |scope| {
        let got: [u32; 4] = core::array::from_fn(|i| scope.iter().nth(i).unwrap().get());
        assert_eq!(got, [0, 1, 2, 3]);
        assert_eq!(scope.iter().len(), 4);
        assert_eq!(scope.iter().next_back().map(Branded::get), Some(3));
    });
}

#[test]
fn a_scope_over_rows_has_their_length_and_reads_them() {
    let rows = [3u8, 4, 5];
    over(&rows, |scope, column| {
        assert_eq!(scope.len(), 3);
        let read: [u8; 3] = core::array::from_fn(|i| *column.at(scope.iter().nth(i).unwrap()));
        assert_eq!(read, rows);
        assert!(scope.admit(Place::new(3)).is_none());
    });
    let none: [u8; 0] = [];
    over(&none, |scope, _| {
        assert!(scope.admit(Place::new(0)).is_none())
    });
}

#[test]
fn a_scope_over_rows_to_write_writes_them_and_reads_them_back() {
    let mut rows = [0u32; 3];
    over_mut(&mut rows, |scope, mut column| {
        for at in scope.iter() {
            *column.at_mut(at) = at.get() * 10;
        }
        let first = scope.admit(Place::new(0)).unwrap();
        assert_eq!(*column.as_column().at(first), 0);
        assert_eq!(*column.at(scope.admit(Place::new(2)).unwrap()), 20);
    });
    assert_eq!(rows, [0, 10, 20]);
}

#[cfg(target_pointer_width = "64")]
#[test]
fn a_length_past_u32_max_admits_no_place_past_it() {
    places(usize::MAX, |scope| {
        assert_eq!(scope.len(), u32::MAX as usize);
        assert!(scope.admit(Place::new(u32::MAX)).is_none());
        assert!(scope.admit(Place::new(u32::MAX - 1)).is_some());
    });
}
