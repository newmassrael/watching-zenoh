// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A listener's read that comes to its client's Interest while a send of another host thread holds
//! the place of the client's face (the client of `tests::link_interest`, asking as zenoh-pico's
//! client asks): the read takes the Interest, waits on nothing for the place, and is woken to
//! answer by the holder's let go. The holder on a thread of its own is the subject, as a place a
//! read finds held is one another thread's send holds; the link, the client and the clock are the
//! simulated world's, read on the test's thread.

use std::sync::atomic::Ordering;

use wz_session_core::interest_build::InterestKinds;
use wz_session_core::WhatAmI;

use super::link_interest::{
    answering, the_client_asks, CLIENT_HOST, FILTER_INTEREST, FILTER_KEY, LISTENER_AT,
};
use super::sim::{each_seed, Sim, SESSION_HOST};
use super::{client_config, config_zid};
use crate::CoopConfig;

/// Where a test lets go of the place of the client's face it held while the listener read the
/// client's Interest (`a_held_place_let_go_answers_at_once`).
#[derive(Clone, Copy)]
enum LetGo {
    /// Inside the read's wait, once the wait looked and found nothing ready: the read asleep.
    WhileAsleep,
    /// At the turn of the world the read's wait makes, after the read's step and before the wait
    /// looks: the read on its way to sleep.
    BeforeTheLook,
}

/// A listener read by the test on its own thread, whose client's face's place another thread
/// holds while the read comes to the client's Interest, takes the Interest and waits on nothing
/// for the place; the holder lets go where `let_go` says, and the read is woken by that let go
/// and answers with no bound of a wait spent: the world's clock when the client heard the
/// `DeclareFinal` is its clock at the let go. Where the let go woke no read, the wait spends the
/// listener's bound of 10 s before the read steps the face again. Run under each seed of `SEEDS`.
fn a_held_place_let_go_answers_at_once(let_go: LetGo) {
    use std::cell::RefCell;
    use std::rc::Rc;
    use std::sync::mpsc;
    use std::time::Duration;
    use wz_runtime_coop::ClockSource;
    use wz_session_core::driver_loop::RecordKind;

    const READS: usize = 256;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let listener = sim
            .open_ip_keyed(
                SESSION_HOST,
                client_config()
                    .with(|config| CoopConfig {
                        whatami: WhatAmI::Peer,
                        zid: config_zid(0xa1),
                        initial_final: crate::InitialFinal::EVERY_PEER_LINK,
                        idle_wait_ms: 10_000,
                        lease_ms: 60_000,
                        ..config
                    })
                    .listen(vec![format!("tcp/{LISTENER_AT}")]),
                answering(),
                crate::OpenKeyIds::none(),
            )
            .expect("the listener opens");
        let client = {
            let turned = sim.beside(&listener);
            let client = sim.tcp_stand_in_dialling(CLIENT_HOST, LISTENER_AT, 0xc1, WhatAmI::Client);
            sim.turns_until("the listener to hold the client's face", || {
                listener.faces_up() == 1
            });
            sim.turns_to_rest();
            drop(turned);
            Rc::new(client)
        };
        sim.spend_idle_waits();
        let counted = listener.clone();
        let entries = move || {
            counted.takes.record_entries[RecordKind::Interest as usize].load(Ordering::SeqCst)
        };
        let before = entries();
        let (release, released) = mpsc::channel::<()>();
        let (gone_tx, gone) = mpsc::channel::<()>();
        let let_go_us = Rc::new(RefCell::new(None::<u64>));
        let answered_us = Rc::new(RefCell::new(None::<u64>));
        // Let go, note when on the world's clock, and watch for the answer at the first wait at
        // rest after it.
        let letting_go = {
            let (clock, let_go_us, answered_us, client) = (
                sim.clock(),
                let_go_us.clone(),
                answered_us.clone(),
                client.clone(),
            );
            move || {
                assert!(
                    !client.seen(|s| s.interest_finals.contains(&FILTER_INTEREST)),
                    "CONTROL: no answer while the place is held"
                );
                release.send(()).expect("the holder waits to let go");
                gone.recv().expect("the holder let go");
                *let_go_us.borrow_mut() = Some(clock.now_us());
                let clock = clock.clone();
                super::sim::beside_a_later_idle_wait(
                    move || client.seen(|s| s.interest_finals.contains(&FILTER_INTEREST)),
                    move || *answered_us.borrow_mut() = Some(clock.now_us()),
                );
            }
        };
        let engine: &super::sim::IpEngine = &listener;
        std::thread::scope(|scope| {
            let (held_tx, held) = mpsc::channel();
            scope.spawn(move || {
                engine
                    .holding_the_send_place_of(1, || {
                        held_tx.send(()).expect("the test waits for the hold");
                        // Let go of by the test, or past any bound a read waits for, so a read
                        // that waits for the place ends.
                        let _ = released.recv_timeout(Duration::from_secs(60));
                    })
                    .expect(
                        "the client's face holds its link at the first place past the dial role's",
                    );
                let _ = gone_tx.send(());
            });
            held.recv().expect("the holder holds the place");
            the_client_asks(
                &sim,
                &client,
                FILTER_KEY,
                FILTER_INTEREST,
                InterestKinds::SUBSCRIBERS,
            );
            let _turns = match let_go {
                LetGo::WhileAsleep => {
                    sim.beside_idle_wait(move || entries() > before, letting_go);
                    None
                }
                LetGo::BeforeTheLook => {
                    let once = RefCell::new(Some(letting_go));
                    Some(sim.beside_each_turn(move || {
                        if entries() > before {
                            if let Some(letting_go) = once.borrow_mut().take() {
                                letting_go();
                            }
                        }
                    }))
                }
            };
            let mut reads = 0;
            while answered_us.borrow().is_none() {
                assert!(reads < READS, "the answer heard by the client");
                let _ = wz_capi_port::SessionDrive::read(engine, false);
                reads += 1;
            }
        });
        let let_go_us = let_go_us
            .borrow()
            .expect("the place let go of inside a read");
        assert_eq!(
            *answered_us.borrow(),
            Some(let_go_us),
            "the read woken by the let go answered with no wait's bound spent"
        );
    });
}

/// [`a_held_place_let_go_answers_at_once`], the place let go of while the read sleeps in its wait,
/// the wait having looked and found nothing ready: only the let go's wake ends it. Turned red by
/// a let go that wakes no read (`FaceSite::tell_reader_or_next` not left by
/// `DirectSink::answer_under_place`, or not carried out by the holder), or a read that waits for the
/// place, which never reaches the wait the let go is made in.
#[test]
fn a_read_asleep_is_woken_to_answer_as_its_faces_place_is_let_go_of() {
    a_held_place_let_go_answers_at_once(LetGo::WhileAsleep);
}

/// [`a_held_place_let_go_answers_at_once`], the place let go of after the read's step left its tell
/// and before its wait looks: the wake made then is kept for the look. Turned red by a wake the
/// wait does not find (one made before the wait began and lost), after which the wait spends its
/// bound.
#[test]
fn a_place_let_go_of_before_the_reads_wait_looks_wakes_it_all_the_same() {
    a_held_place_let_go_answers_at_once(LetGo::BeforeTheLook);
}
