// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The faces of an engine that tells its watchers snapshots outside its own lock
//! ([`FaceRecord`]), as its watchers were last told them: the state a history of the faces is read
//! from, and the one teller of the changes after it.
//!
//! Such an engine (the tokio engine's session and its router node) tells a face's snapshot from
//! the task that brought the face up or let it go, with no lock of its own held, so what a history
//! read of the engine shows and what a watcher is told after it are not ordered by the engine. The
//! record orders them: it watches the engine once, numbers each change as it is fed one, tells
//! them one at a time in that order, and keeps the faces as the changes told so far left them
//! ([`FaceRecord::announced_face_link_at`]). A history begun ([`FaceRecord::begin_history`])
//! holds the telling until it ends, so the state it reads is the one the changes numbered below its
//! point announced, and its watcher is owed exactly the changes numbered at that point and past.
//!
//! A change that does not change the faces as last told is not told: an arrival of a face that
//! stands as told, or a departure of one that does not. So the engine's watch, made with its faces
//! read in the record's span, may tell the record a change those faces already hold, and no
//! watcher hears a face come twice or go without having come.

use alloc::collections::VecDeque;
use alloc::sync::Arc;
use alloc::vec::Vec;

use wz_session_core::face::{
    FaceEventKind, FaceEventSink, FaceLinkRow, FaceRowSink, FaceSnapshot, LinkTexts, NumberedRow,
};

use wz_platform::os::Mutex;

/// What an engine whose faces a [`FaceRecord`] keeps answers it: a watch of its faces' snapshots
/// and the faces that stand.
pub trait FaceFeed {
    /// Tell `sink` each face that comes up or goes, from now on: the record's one watch of the
    /// engine, held for the engine's life.
    fn feed_faces(&self, sink: FaceEventSink);

    /// The faces that stand, each unicast face then each member of a group the engine joined.
    fn standing_faces(&self) -> Vec<FaceSnapshot>;
}

/// A watcher the record tells, of either form.
#[derive(Clone)]
enum Watcher {
    Faces(FaceEventSink),
    Rows(FaceRowSink),
}

/// A change taken out to be told: its number, its kind, the face, and the watchers it is told to.
type Taken = (u64, FaceEventKind, FaceSnapshot, Vec<(u64, Watcher)>);

/// The record's state, under its lock.
struct Record {
    /// Whether the engine's watch feeds the record: made with the first watcher or history.
    fed: bool,
    /// The number the next change fed is given.
    next: u64,
    /// How many changes were taken out to be told: those numbered below it.
    taken: u64,
    /// How many histories are being read: while any is, nothing is taken out.
    histories: u32,
    /// Whether a caller tells the watchers now: the one that takes the changes out.
    telling: bool,
    /// The changes fed and not taken out, in the order of their numbers.
    queue: VecDeque<(u64, FaceEventKind, FaceSnapshot)>,
    /// The faces as the changes taken out left them, in the order they came.
    announced: Vec<FaceSnapshot>,
    /// The id the last watcher was given, `0` before the first.
    last: u64,
    watchers: Vec<(u64, Watcher)>,
}

/// Whether `a` and `b` are one face of the record: one peer, as a unicast face or as a member of
/// a joined group.
fn same_face(a: &FaceSnapshot, b: &FaceSnapshot) -> bool {
    a.zid == b.zid && a.is_multicast == b.is_multicast
}

impl Record {
    /// Take the change `face` makes out of the faces as told: `true` when it changes them, an
    /// arrival of a face that does not stand as told or a departure of one that does.
    fn announce(&mut self, kind: FaceEventKind, face: &FaceSnapshot) -> bool {
        let at = self.announced.iter().position(|held| same_face(held, face));
        match (kind, at) {
            (FaceEventKind::Up, None) => {
                self.announced.push(face.clone());
                true
            }
            (FaceEventKind::Down, Some(at)) => {
                self.announced.remove(at);
                true
            }
            _ => false,
        }
    }

    /// Feed the record from `engine`, once: its watch made and its faces read in this span, so a
    /// change the watch tells that the faces read already hold changes nothing.
    fn feed_from(&mut self, record: &Arc<FaceRecord>, engine: &dyn FaceFeed) {
        if self.fed {
            return;
        }
        let into = Arc::clone(record);
        engine.feed_faces(FaceEventSink::of_arc(Arc::new(
            move |kind: FaceEventKind, face: &FaceSnapshot| into.note(kind, face),
        )));
        self.announced = engine.standing_faces();
        self.fed = true;
    }
}

/// The faces of an engine as its watchers were last told them, and the one teller of their
/// changes (see the module doc).
pub struct FaceRecord {
    state: Mutex<Record>,
}

impl FaceRecord {
    /// A record fed by nothing yet, that tells nobody.
    pub const fn new() -> Self {
        Self {
            state: Mutex::new(Record {
                fed: false,
                next: 0,
                taken: 0,
                histories: 0,
                telling: false,
                queue: VecDeque::new(),
                announced: Vec::new(),
                last: 0,
                watchers: Vec::new(),
            }),
        }
    }

    /// Tell `sink` each face that comes up or goes from now on, as a snapshot, under the id that
    /// stops it ([`Self::unwatch`]); the record is fed by `engine` from its first watcher on.
    pub fn watch_faces(self: &Arc<Self>, engine: &dyn FaceFeed, sink: FaceEventSink) -> u64 {
        self.watch(engine, Watcher::Faces(sink))
    }

    /// Tell `sink` each face that comes up or goes from now on, a row at a time, each row by the
    /// number of its change, under the id that stops it ([`Self::unwatch`]).
    pub fn watch_face_rows(self: &Arc<Self>, engine: &dyn FaceFeed, sink: FaceRowSink) -> u64 {
        self.watch(engine, Watcher::Rows(sink))
    }

    fn watch(self: &Arc<Self>, engine: &dyn FaceFeed, watcher: Watcher) -> u64 {
        let mut record = self.state.lock();
        record.feed_from(self, engine);
        let id = record.last.wrapping_add(1);
        record.last = id;
        record.watchers.push((id, watcher));
        id
    }

    /// Stop watcher `id`: `true` when one was registered under it. Its sink is let go of with
    /// the record's lock let go of.
    pub fn unwatch(&self, id: u64) -> bool {
        let gone = {
            let mut record = self.state.lock();
            let at = record.watchers.iter().position(|(held, _)| *held == id);
            at.map(|at| record.watchers.remove(at))
        };
        gone.is_some()
    }

    /// The change `kind` of `face` the engine's watch tells: numbered next and told in turn.
    fn note(&self, kind: FaceEventKind, face: &FaceSnapshot) {
        {
            let mut record = self.state.lock();
            let at = record.next;
            record.next = at.wrapping_add(1);
            record.queue.push_back((at, kind, face.clone()));
        }
        self.hand_out();
    }

    /// Tell the changes fed, one caller at a time and in the order of their numbers, each to the
    /// watchers with the record's lock let go of, so a watcher may reach back into the session. A
    /// caller that finds another telling leaves what it fed to it, and the teller looks again once
    /// it lets go, so no change is left untold with no teller; while a history is read nothing is
    /// told, and the history's end tells what waited.
    fn hand_out(&self) {
        loop {
            {
                let mut record = self.state.lock();
                if record.telling || record.histories > 0 || record.queue.is_empty() {
                    return;
                }
                record.telling = true;
            }
            let telling = Telling(self);
            while let Some((at, kind, face, watchers)) = self.take_next() {
                for (_, watcher) in &watchers {
                    match watcher {
                        Watcher::Faces(sink) => sink.tell(kind, &face),
                        Watcher::Rows(sink) => {
                            FaceLinkRow::each_of_snapshot(&face, |row, texts| {
                                sink.tell(kind, &NumberedRow::new(at, row, texts))
                            })
                        }
                    }
                }
            }
            drop(telling);
        }
    }

    /// The next change to tell, taken out, with the watchers that stand: `None` when none is fed
    /// or a history is read. A change that does not change the faces as told is taken out and not
    /// told.
    fn take_next(&self) -> Option<Taken> {
        let mut record = self.state.lock();
        loop {
            if record.histories > 0 {
                return None;
            }
            let (at, kind, face) = record.queue.pop_front()?;
            record.taken = at.wrapping_add(1);
            if record.announce(kind, &face) {
                return Some((at, kind, face, record.watchers.clone()));
            }
        }
    }

    /// Begin a history of the faces, fed by `engine` from here if nothing fed the record yet, and
    /// hand `register` the number its watcher starts at: the changes numbered below it were taken
    /// out, and the faces as they left them are read with [`Self::announced_face_link_at`] until
    /// [`Self::end_history`], nothing being told meanwhile. `register` runs under the record's
    /// lock, so no change is taken out between the number and the watcher it registers.
    pub fn begin_history(self: &Arc<Self>, engine: &dyn FaceFeed, register: &mut dyn FnMut(u64)) {
        let mut record = self.state.lock();
        record.feed_from(self, engine);
        record.histories = record.histories.saturating_add(1);
        register(record.taken);
    }

    /// The row at cursor `at` of the faces as the changes taken out left them: each face's links
    /// in order, a face with no link one row, the faces in the order they came; `None` past the
    /// last.
    pub fn announced_face_link_at(&self, at: usize) -> Option<(FaceLinkRow, LinkTexts)> {
        let record = self.state.lock();
        let mut at = at;
        for face in &record.announced {
            let rows = face.links.len().max(1);
            match at.checked_sub(rows) {
                Some(rest) => at = rest,
                None if face.links.is_empty() => {
                    return Some((FaceLinkRow::of_face_alone(face), LinkTexts::none()))
                }
                None => return FaceLinkRow::of_snapshot(face, at),
            }
        }
        None
    }

    /// End a history begun with [`Self::begin_history`], and tell what waited for it.
    pub fn end_history(&self) {
        {
            let mut record = self.state.lock();
            record.histories = record.histories.saturating_sub(1);
        }
        self.hand_out();
    }
}

impl Default for FaceRecord {
    fn default() -> Self {
        Self::new()
    }
}

/// The telling of a record's changes, held by one caller and let go of as it drops, so a watcher
/// that unwinds lets it go too.
struct Telling<'a>(&'a FaceRecord);

impl Drop for Telling<'_> {
    fn drop(&mut self) {
        self.0.state.lock().telling = false;
    }
}

#[cfg(test)]
mod tests {
    extern crate std;

    use super::*;
    use std::sync::Mutex as StdMutex;
    use wz_session_core::face::{FaceLinks, LinkSnapshot, FACE_LINKS};

    /// An engine a test drives: the watch the record made of it, and the faces it says stand.
    struct Engine {
        feed: StdMutex<Option<FaceEventSink>>,
        standing: Vec<FaceSnapshot>,
        fed: StdMutex<usize>,
    }

    impl Engine {
        fn with(standing: Vec<FaceSnapshot>) -> Self {
            Self {
                feed: StdMutex::new(None),
                standing,
                fed: StdMutex::new(0),
            }
        }

        /// The engine tells its watch that `face` came or went.
        fn tell(&self, kind: FaceEventKind, face: &FaceSnapshot) {
            let feed = self
                .feed
                .lock()
                .unwrap()
                .clone()
                .expect("the record watches");
            feed.tell(kind, face);
        }
    }

    impl FaceFeed for Engine {
        fn feed_faces(&self, sink: FaceEventSink) {
            *self.fed.lock().unwrap() += 1;
            *self.feed.lock().unwrap() = Some(sink);
        }

        fn standing_faces(&self) -> Vec<FaceSnapshot> {
            self.standing.clone()
        }
    }

    /// A unicast face of `first`'s zid with `links` links, as many of them as a face of the build
    /// holds (`FACE_LINKS`).
    fn face(first: u8, links: usize) -> FaceSnapshot {
        let mut held = FaceLinks::new();
        for _ in 0..links.min(FACE_LINKS) {
            assert!(held.push(LinkSnapshot::unicast("tcp/a", "tcp/b", None, 1500)));
        }
        FaceSnapshot {
            zid: [first; 16],
            whatami: 1,
            is_qos: false,
            is_multicast: false,
            is_shm: false,
            links: held,
            closed_whole: false,
        }
    }

    /// What a watcher of rows was told: the kind, the zid's first byte, the link and the number.
    type Told = Arc<StdMutex<Vec<(FaceEventKind, u8, usize, u64)>>>;

    fn rows_into(told: &Told) -> FaceRowSink {
        let into = Arc::clone(told);
        FaceRowSink::of_arc(Arc::new(move |kind: FaceEventKind, row: &NumberedRow| {
            into.lock()
                .unwrap()
                .push((kind, row.row.zid[0], row.row.link, row.at));
        }))
    }

    /// The changes the engine feeds are told in order, each face's rows by its change's number,
    /// and a change that does not change the faces as told is not told: the engine's watch told a
    /// face its read of the faces already held, or a departure of a face never told came. The
    /// engine is watched once, whatever the watchers. Turned red by a record that tells every
    /// change fed (the face that stood told it came again), or one that numbers rows apart.
    #[test]
    fn a_change_is_told_once_by_its_number_and_only_when_it_changes_the_faces() {
        let engine = Engine::with(alloc::vec![face(1, 1)]);
        let record = Arc::new(FaceRecord::new());
        let told = Told::default();
        let first = record.watch_face_rows(&engine, rows_into(&told));
        let second = record.watch_face_rows(&engine, rows_into(&Told::default()));
        assert_eq!((first, second), (1, 2));
        assert_eq!(*engine.fed.lock().unwrap(), 1, "the engine is watched once");
        engine.tell(FaceEventKind::Up, &face(1, 1));
        engine.tell(FaceEventKind::Down, &face(3, 1));
        engine.tell(FaceEventKind::Up, &face(2, 2));
        engine.tell(FaceEventKind::Down, &face(1, 1));
        let mut rows = alloc::vec![(FaceEventKind::Up, 2, 0, 2)];
        if FACE_LINKS > 1 {
            rows.push((FaceEventKind::Up, 2, 1, 2));
        }
        rows.push((FaceEventKind::Down, 1, 0, 3));
        assert_eq!(*told.lock().unwrap(), rows);
        assert!(record.unwatch(first));
        assert!(!record.unwatch(first), "a watcher is stopped once");
    }

    /// A history holds the telling: it starts after the changes taken out, reads the faces as they
    /// left them while the engine goes on changing, and its end tells what waited, by the numbers
    /// past its start. Turned red by a record that tells while a history is read (the arrival
    /// told before the history ended), or one whose history reads the faces the engine holds now
    /// (the face that came meanwhile read in it, and told after it too).
    #[test]
    fn a_history_reads_the_faces_as_told_and_the_rest_is_told_after_it() {
        let engine = Engine::with(alloc::vec![face(1, 0)]);
        let record = Arc::new(FaceRecord::new());
        let told = Told::default();
        record.watch_face_rows(&engine, rows_into(&told));
        engine.tell(FaceEventKind::Up, &face(2, 1));
        let mut since = None;
        record.begin_history(&engine, &mut |at| since = Some(at));
        assert_eq!(since, Some(1), "after the one change taken out");
        engine.tell(FaceEventKind::Up, &face(3, 1));
        assert_eq!(
            told.lock().unwrap().len(),
            1,
            "nothing told while it is read"
        );
        let read: Vec<_> = (0..)
            .map_while(|at| record.announced_face_link_at(at))
            .map(|(row, _)| (row.zid[0], row.links))
            .collect();
        assert_eq!(
            read,
            [(1, 0), (2, 1)],
            "the faces as told, a face alone one row"
        );
        record.end_history();
        assert_eq!(
            told.lock().unwrap().last(),
            Some(&(FaceEventKind::Up, 3, 0, 1)),
            "the arrival that waited, by its number"
        );
    }

    /// A history begun before any watch makes the engine's watch and reads the faces that stood.
    /// Turned red by a record that reads no face until a watcher came.
    #[test]
    fn a_history_begun_first_reads_the_faces_that_stand() {
        let engine = Engine::with(alloc::vec![face(4, 1)]);
        let record = Arc::new(FaceRecord::new());
        let mut since = None;
        record.begin_history(&engine, &mut |at| since = Some(at));
        assert_eq!(since, Some(0));
        assert_eq!(
            record.announced_face_link_at(0).map(|(row, _)| row.zid[0]),
            Some(4)
        );
        assert!(record.announced_face_link_at(1).is_none());
        record.end_history();
        assert_eq!(*engine.fed.lock().unwrap(), 1);
    }
}
