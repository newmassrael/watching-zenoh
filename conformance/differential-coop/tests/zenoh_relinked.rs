// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `zenoh`, a peer that dials another again once its link is lost, on the cooperative engine:
//! a listening peer of upstream's crate (`up_zenoh`) or of wz's on the cooperative engine
//! (`wz_zenoh`) and a dialling peer of either, on the loopback. The listener closes, so the
//! dialler's link is lost; the dialler puts while it holds no link; a new listener of the same
//! crate opens on the same endpoint. What the dialler does is compared with what an upstream
//! dialler does with upstream listeners, which dials its `connect` endpoints again after a loss
//! (`connect/retry`, a period from a second to four):
//!
//! * the dialler counts the lost listener gone;
//! * it links to the new listener;
//! * its subscriber, declared before the loss, is handed the new listener's put, and the new
//!   listener's subscriber is handed its put, so each side's declarations reach the other again;
//! * its liveliness token, declared before the loss, is told to the new listener's liveliness
//!   subscriber;
//! * the put it made while it held no link is never handed to anyone, as zenoh keeps no put for
//!   a node it is not linked to.

#![cfg(target_os = "linux")]

use std::{
    sync::{Mutex, MutexGuard},
    time::Duration,
};

use wz_family_differential_coop::{
    config, free_endpoint, handed, next_told, node, open, until_told, within, Crate, Node, CRATES,
    WAIT,
};

node!(up, up_zenoh);
node!(wz, wz_zenoh);

static LOCK: Mutex<()> = Mutex::new(());

fn serial() -> MutexGuard<'static, ()> {
    LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

/// How long the dialler has to link again: past upstream's longest retry period (four seconds)
/// twice over, with the new listener's open.
const RELINK: Duration = Duration::from_secs(10);

/// How long a put made while unlinked is waited for once the link is back: it was never kept,
/// so any arrival at all is a difference.
const STALE: Duration = Duration::from_secs(2);

fn listener(of: Crate, endpoint: &str) -> Result<Box<dyn Node>, String> {
    open(of, up::open, wz::open, &config("peer", &[endpoint], &[]))
}

/// A listener of `listening` and a dialler of `dialling`: the listener closes, the dialler puts
/// while unlinked, and a new listener of `listening` opens on the same endpoint; what the
/// dialler and the new listener hand each other, in order.
fn relinked(listening: Crate, dialling: Crate, tag: &str) -> Vec<String> {
    let endpoint = free_endpoint(27_000);
    let key = |what: &str| format!("diff/coop/relinked/{tag}/{what}");
    let body: Vec<u8> = (0..64u8).collect();
    let (Ok(mut first), Ok(mut dialler)) = (
        listener(listening, &endpoint),
        open(
            dialling,
            up::open,
            wz::open,
            &config("peer", &[], &[&endpoint]),
        ),
    ) else {
        return vec!["a peer did not open".to_owned()];
    };
    let mut out = Vec::new();
    let heard = dialler.subscribe(&key("to-dialler"));
    dialler.declare_token(&key("token"));
    out.push(format!(
        "before the loss, the listener's put to the dialler: {}",
        handed(
            until_told(|| first.put(&key("to-dialler"), &body), &heard),
            &body
        )
    ));
    let gone = first.subscribe(&key("unlinked"));
    first.close();
    out.push(format!(
        "the listener closed, the dialler counts it {}",
        if within(WAIT, || dialler.peers() == 0) {
            "gone"
        } else {
            "still linked"
        }
    ));
    drop(gone);
    dialler.put(&key("unlinked"), &body);

    let Ok(mut second) = listener(listening, &endpoint) else {
        out.push("the new listener did not open".to_owned());
        dialler.close();
        return out;
    };
    let stale = second.subscribe(&key("unlinked"));
    let watched = second.watch_liveliness(&key("token"));
    out.push(format!(
        "a new listener on the endpoint, the dialler {}",
        if within(RELINK, || dialler.peers() > 0 && second.peers() > 0) {
            "links to it"
        } else {
            "never links to it"
        }
    ));
    out.push(format!(
        "the new listener's put to the dialler's old subscriber: {}",
        handed(
            until_told(|| second.put(&key("to-dialler"), &body), &heard),
            &body
        )
    ));
    let back = second.subscribe(&key("to-listener"));
    out.push(format!(
        "the dialler's put to the new listener's subscriber: {}",
        handed(
            until_told(|| dialler.put(&key("to-listener"), &body), &back),
            &body
        )
    ));
    out.push(
        format!(
            "the dialler's old token, to the new listener: {}",
            next_told(&watched, WAIT)
        )
        .replace(&key("token"), "told alive"),
    );
    out.push(format!(
        "the put made while unlinked: {}",
        handed(stale.recv_timeout(STALE).ok(), &body)
    ));
    second.close();
    dialler.close();
    out
}

/// What an upstream dialler does with upstream listeners: the reference every pair is held to.
const RELINKED: [&str; 7] = [
    "before the loss, the listener's put to the dialler: handed over",
    "the listener closed, the dialler counts it gone",
    "a new listener on the endpoint, the dialler links to it",
    "the new listener's put to the dialler's old subscriber: handed over",
    "the dialler's put to the new listener's subscriber: handed over",
    "the dialler's old token, to the new listener: put told alive",
    "the put made while unlinked: never handed over",
];

#[test]
fn a_dialler_links_again_and_its_declarations_reach_the_new_listener_as_upstreams_do() {
    let _g = serial();
    let reference = relinked(Crate::Up, Crate::Up, "up-up");
    assert_eq!(
        reference, RELINKED,
        "an upstream dialler with upstream listeners"
    );
    let mut differ = Vec::new();
    for listening in CRATES {
        for dialling in CRATES {
            if (listening, dialling) == (Crate::Up, Crate::Up) {
                continue;
            }
            let tag = format!("{listening:?}-{dialling:?}").to_lowercase();
            let seen = relinked(listening, dialling, &tag);
            if seen != reference {
                differ.push(format!(
                    "listener {listening:?}, dialler {dialling:?}: {seen:#?}"
                ));
            }
        }
    }
    assert!(
        differ.is_empty(),
        "{} of 3 differ from an upstream dialler with upstream listeners:\n{}",
        differ.len(),
        differ.join("\n")
    );
}
