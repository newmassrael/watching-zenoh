// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A watcher of rows that lies where its maker put it ([`RowWatcher`], [`row_sink_of`]), and a
//! watcher of snapshots made of one ([`snapshots_of_rows`]): an engine that tells its faces a row
//! at a time answers a watch of snapshots through it, so each fact of a face is read once, by the
//! engine, in the form it tells. An engine that tells snapshots answers both forms from the record
//! of its faces (`face_record`, a host's).

use core::ffi::c_void;
use core::ptr::{addr_of_mut, NonNull};

use wz_session_core::face::{
    FaceEventKind, FaceEventSink, FaceRowSink, FaceSnapshot, LinkSnapshot, NumberedRow,
};

use crate::lodge::{Lent, Strong};
use wz_platform::os::Mutex;

/// A watcher of rows that lies where its maker put it, counted there ([`Strong`]): what
/// [`row_sink_of`] hands an engine as a [`FaceRowSink`], so a watcher in a place its session lent
/// is told its rows with nothing taken of the heap.
pub trait RowWatcher: Send + Sync {
    /// A row of a face that came up or went, by the number of its change.
    fn row(&self, kind: FaceEventKind, row: &NumberedRow);
}

/// The sink of the watcher `count` counts: one more count of it for each copy an engine takes,
/// and the watcher let go of with the last, as its place says.
pub fn row_sink_of<T: RowWatcher>(count: Strong<T>) -> FaceRowSink {
    // SAFETY: `into_raw` gives up a count of a lodging, which is never null, to the sink; the
    // watcher is reached from any thread (`RowWatcher: Send + Sync`) and stands while a count of
    // it is held; the three functions tell, take and let go of a count of that lodging's `T`.
    unsafe {
        FaceRowSink::counted(
            NonNull::new_unchecked(Strong::into_raw(count)),
            tell_raw::<T>,
            crate::lodge::retain_raw::<T>,
            crate::lodge::release_raw::<T>,
        )
    }
}

/// Tell the watcher lodged at `raw` a row.
///
/// # Safety
/// `raw` names a lodging of a `T` of which the caller holds a count for the call.
unsafe fn tell_raw<T: RowWatcher>(raw: *const c_void, kind: FaceEventKind, row: &NumberedRow) {
    // SAFETY: the caller's count holds the value.
    unsafe { Strong::<T>::value_of(raw) }.row(kind, row);
}

/// A watcher of snapshots told through a watch of rows: the rows of a face gathered into its
/// snapshot, from its first row on, and handed on at its last. What an engine that tells rows
/// answers a watch of snapshots with; what a row does not hold reads as not known in the snapshot
/// ([`LinkSnapshot::of_row`]). A row met with no face begun, whose face's first row was not
/// seen, is let go of, and so is its face.
///
/// The gathering lies in `place`, which its holder lent ([`Lent`]) and gets back with the
/// last count of the watch.
pub fn snapshots_of_rows(sink: FaceEventSink, place: Lent<Gathering>) -> FaceRowSink {
    let make = |at: NonNull<Gathering>| {
        let at = at.as_ptr();
        // SAFETY: the place is the lent one's, valid for one `Gathering` and never moved while it
        // is counted; each field is written once through a pointer to it, not null as it is
        // inside the place.
        unsafe {
            addr_of_mut!((*at).sink).write(sink);
            wz_platform::os::mutex_in(NonNull::new_unchecked(addr_of_mut!((*at).face)), |face| {
                face.write(None)
            });
        }
    };
    // SAFETY: `make` writes both fields of the `Gathering` in the place it is handed.
    row_sink_of(unsafe { Strong::lodge_at(place, make) })
}

/// What a watcher of snapshots told through rows holds between rows: the face whose rows are
/// being gathered, under a lock made in place ([`wz_platform::os::mutex_in`]), and the watcher
/// it is handed on to.
pub struct Gathering {
    face: Mutex<Option<FaceSnapshot>>,
    sink: FaceEventSink,
}

impl RowWatcher for Gathering {
    fn row(&self, kind: FaceEventKind, told: &NumberedRow) {
        let row = &told.row;
        let whole = {
            let mut held = self.face.lock();
            let face: &mut Option<FaceSnapshot> = &mut held;
            if row.link == 0 {
                *face = Some(FaceSnapshot::of_face_row(row));
            }
            if let (Some(face), Some(link)) =
                (face.as_mut(), LinkSnapshot::of_row(row, &told.texts))
            {
                face.links.push(link);
            }
            if row.is_last_of_face() {
                face.take()
            } else {
                None
            }
        };
        // Called with the gathering let go of: the sink may reach back into the session, whose
        // next face's rows would wait on it.
        if let Some(face) = whole {
            self.sink.tell(kind, &face);
        }
    }
}

#[cfg(test)]
mod tests {
    extern crate std;

    use super::*;
    use alloc::string::String;
    use alloc::sync::Arc;
    use alloc::vec::Vec;
    use std::sync::Mutex as StdMutex;
    use wz_session_core::face::{FaceLinkRow, GroupLink};
    use wz_session_core::link::LinkKind;

    /// A face of `links` TCP links, each from `tcp/a<n>`.
    fn face(first: u8, links: usize) -> FaceSnapshot {
        FaceSnapshot {
            zid: [first; 16],
            whatami: 1,
            is_qos: false,
            is_multicast: false,
            is_shm: false,
            links: (0..links)
                .map(|at| {
                    let mut link =
                        LinkSnapshot::unicast(&alloc::format!("tcp/a{at}"), "tcp/b", None, 1500);
                    link.kind = Some(LinkKind::Tcp);
                    link
                })
                .collect(),
        }
    }

    /// A place for a gathering, in a box of its own.
    fn heap_place<T>() -> Lent<T> {
        Lent::try_boxed().expect("the test's heap")
    }

    /// What a watcher of a test is told, in the order it was told it.
    type Told<T> = Arc<StdMutex<Vec<T>>>;

    /// Snapshots told through a watch of rows are the faces the rows were made of, each told once
    /// at its last row, a face with no link by its one row. Turned red by a snapshot handed on
    /// before its last link, or by a face with no link told as none.
    #[test]
    fn a_watcher_of_snapshots_is_told_the_faces_its_rows_make() {
        let faces_told: Told<(FaceEventKind, u8, Vec<String>)> = Arc::default();
        let into = Arc::clone(&faces_told);
        let by_row = snapshots_of_rows(
            FaceEventSink::of_arc(Arc::new(move |kind: FaceEventKind, face: &FaceSnapshot| {
                let srcs = face.links.iter().map(|link| link.src.clone()).collect();
                into.lock().unwrap().push((kind, face.zid[0], srcs));
            })),
            heap_place(),
        );
        for (kind, told) in [
            (FaceEventKind::Up, face(3, 2)),
            (FaceEventKind::Down, face(4, 0)),
        ] {
            FaceLinkRow::each_of_snapshot(&told, |row, texts| {
                by_row.tell(kind, &NumberedRow { at: 0, row, texts });
            });
        }
        assert_eq!(
            *faces_told.lock().unwrap(),
            [
                (
                    FaceEventKind::Up,
                    3,
                    alloc::vec![String::from("tcp/a0"), String::from("tcp/a1")]
                ),
                (FaceEventKind::Down, 4, Vec::new()),
            ]
        );
    }

    /// A group member's row makes a link of the group it was joined by, whose locator is the
    /// endpoint without its config; a row whose face's first row was not seen tells nothing.
    #[test]
    fn a_snapshot_made_of_rows_keeps_the_group_and_drops_a_face_begun_unseen() {
        let told: Arc<StdMutex<Vec<FaceSnapshot>>> = Arc::default();
        let into = Arc::clone(&told);
        let by_row = snapshots_of_rows(
            FaceEventSink::of_arc(Arc::new(move |_: FaceEventKind, face: &FaceSnapshot| {
                into.lock().unwrap().push(face.clone());
            })),
            heap_place(),
        );
        let mut member = face(5, 1);
        member.links[0].group = Some(GroupLink {
            locator: String::from("udp/224.0.0.224:7447"),
            endpoint: String::from("udp/224.0.0.224:7447#iface=lo"),
        });
        let mut rows = Vec::new();
        FaceLinkRow::each_of_snapshot(&member, |row, texts| rows.push((row, texts)));
        let (row, texts) = rows.swap_remove(0);
        let first = NumberedRow { at: 0, row, texts };
        by_row.tell(FaceEventKind::Up, &first);
        let mut second = first;
        second.row.link = 1;
        second.row.links = 2;
        by_row.tell(FaceEventKind::Up, &second);
        let told = told.lock().unwrap();
        assert_eq!(told.len(), 1, "the row with no face begun tells nothing");
        assert_eq!(told[0].links[0].group, member.links[0].group);
    }

    /// A gathering lodged in its place is one watcher however many copies of its sink an engine
    /// takes: the watcher of snapshots it hands on to is let go of with the last of them, not
    /// before. Turned red by a sink whose copy takes no count of the gathering, which lets the
    /// watcher go with the first drop.
    #[test]
    fn a_gathering_is_let_go_of_with_the_last_copy_of_its_sink() {
        let held = Arc::new(());
        let in_watcher = Arc::clone(&held);
        let by_row = snapshots_of_rows(
            FaceEventSink::of_arc(Arc::new(move |_: FaceEventKind, _: &FaceSnapshot| {
                let _ = Arc::strong_count(&in_watcher);
            })),
            heap_place(),
        );
        let copy = by_row.clone();
        drop(by_row);
        assert_eq!(
            Arc::strong_count(&held),
            2,
            "a copy still holds the gathering"
        );
        FaceLinkRow::each_of_snapshot(&face(6, 1), |row, texts| {
            copy.tell(FaceEventKind::Up, &NumberedRow { at: 0, row, texts })
        });
        drop(copy);
        assert_eq!(Arc::strong_count(&held), 1, "the last copy let it go");
    }
}
