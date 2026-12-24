// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 bobaknabe (https://github.com/TheHandsomeShr3k). Additional terms: NOTICE
//! mac: a small title of our own hands out work with events, through the whole chain a title's calls take (loader, the
//! modules, `title_events` or the host), and every wake is accounted for. The same test with and without
//! `WINMAC_OWN_EVENTS=1` says what the switch changes.
//!
//! `title_events/title.c` stands for the title; it is x86-64 code whatever this program is built for, and is named by
//! `WINMAC_EVENTS_TITLE` (how it is compiled stands in the file; without the variable nothing is tested). `WINMAC_EVENTS_ROUNDS`
//! says how often work is handed out (20000), `WINMAC_EVENTS_WORK` how many steps each worker makes a round (300),
//! `WINMAC_EVENTS_WORKERS` how many there are (`1,4,9`), `WINMAC_EVENTS_KINDS` which kinds are run (`0,1,2`).
#![cfg(all(windows, any(target_arch = "x86_64", target_arch = "arm64ec")))]

use std::time::Instant;

use winmac_hle::HleResolver;
use winmac_loader::{UnimplementedPolicy, prepare};

fn asked(name: &str, usual: &str) -> Vec<i32> {
    let said = std::env::var(name).unwrap_or_else(|_| usual.into());
    said.split(',').filter_map(|n| n.trim().parse().ok()).collect()
}

#[test]
fn a_title_hands_out_work_and_no_wake_is_lost() {
    let Some(file) = std::env::var_os("WINMAC_EVENTS_TITLE") else {
        println!("no WINMAC_EVENTS_TITLE");
        return;
    };
    winmac_loader::report_crashes();
    let prepared = prepare(&std::fs::read(file).unwrap()).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let image = winmac_loader::load(&prepared, dir.path()).unwrap();
    let bound = image.bind_imports(&HleResolver::default(), UnimplementedPolicy::ReturnZero).unwrap();
    assert!(bound.missing.is_empty(), "{:?}", bound.missing);
    // SAFETY: the function of `title.c`, whose imports are bound; the image stays loaded.
    let hand_out: extern "system" fn(i32, i32, i32, i32) -> i32 = unsafe { std::mem::transmute(image.export("hand_out").unwrap()) };
    let rounds = asked("WINMAC_EVENTS_ROUNDS", "20000")[0];
    let work = asked("WINMAC_EVENTS_WORK", "300")[0];
    let mut wrong = 0;
    for kind in asked("WINMAC_EVENTS_KINDS", "0,1,2") {
        for &workers in &asked("WINMAC_EVENTS_WORKERS", "1,4,9") {
            let t = Instant::now();
            let faults = hand_out(workers, rounds, work, kind);
            println!(
                "kind {kind}, {workers} workers, {rounds} rounds: {} wrong, {:.2} us a round; {}",
                faults,
                t.elapsed().as_secs_f64() * 1e6 / f64::from(rounds),
                winmac_gpu::title_events::line()
            );
            wrong += faults;
        }
    }
    std::mem::forget((image, dir));
    assert_eq!(wrong, 0);
}
