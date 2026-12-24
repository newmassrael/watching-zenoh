// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a bounded read of a large message copies of it, at the door.

use core::cell::{Cell, RefCell};
use core::ffi::{c_char, c_int};
use std::alloc::{GlobalAlloc, Layout, System};
use wz_capi_dissect::live::LiveDissection;
use wz_capi_dissect::{
    wz_dissect_live_close, wz_dissect_live_field_values_asked, wz_dissect_live_open_with,
    wz_dissect_live_push, wz_dissect_live_row_facts_limited, wz_dissect_string_free,
    WzDissectLiveOptions, WZ_DISSECT_LIMITS_LIVE_TAP, WZ_DISSECT_OK,
};
use wz_capture::fixtures::large_message_stream_capture;

thread_local! {
    static ASKED: Cell<usize> = const { Cell::new(0) };
    static ON: Cell<bool> = const { Cell::new(false) };
    static SITES: RefCell<Vec<(usize, String)>> = const { RefCell::new(Vec::new()) };
}

struct Counting;

fn note(size: usize) {
    if ON.try_with(Cell::get).unwrap_or(false) {
        ASKED.with(|a| a.set(a.get() + size));
        if size >= 32 * 1024 {
            ON.with(|on| on.set(false));
            let trace = std::backtrace::Backtrace::force_capture().to_string();
            let mut site = String::new();
            for line in trace.lines() {
                let line = line.trim();
                if line.contains("wz_")
                    && !line.contains("value_copies")
                    && !line.starts_with("at ")
                {
                    site.push_str(line.split_once(": ").map_or(line, |(_, s)| s));
                    site.push_str(" < ");
                }
            }
            SITES.with(|s| s.borrow_mut().push((size, site)));
            ON.with(|on| on.set(true));
        }
    }
}

unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        note(layout.size());
        unsafe { System.alloc(layout) }
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        unsafe { System.dealloc(ptr, layout) }
    }
    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        note(new_size);
        unsafe { System.realloc(ptr, layout, new_size) }
    }
}

#[global_allocator]
static ALLOCATOR: Counting = Counting;

fn counted<R>(what: &str, call: impl FnOnce() -> R) -> R {
    ASKED.with(|a| a.set(0));
    ON.with(|on| on.set(true));
    let r = call();
    ON.with(|on| on.set(false));
    println!("== {what}: {} bytes asked", ASKED.with(Cell::get));
    let mut sites: Vec<(usize, usize, String)> = Vec::new();
    for (size, site) in SITES.with(|s| core::mem::take(&mut *s.borrow_mut())) {
        match sites.iter_mut().find(|(_, _, s)| *s == site) {
            Some(row) => {
                row.0 += size;
                row.1 += 1;
            }
            None => sites.push((size, 1, site)),
        }
    }
    sites.sort_by(|a, b| b.0.cmp(&a.0));
    for (bytes, times, site) in sites {
        println!(
            "SITE {bytes} in {times}: {}",
            site.chars().take(1500).collect::<String>()
        );
    }
    r
}

#[test]
fn probe() {
    let size = 2_000_000;
    let file = large_message_stream_capture(3, size);
    let options = WzDissectLiveOptions {
        size: core::mem::size_of::<WzDissectLiveOptions>(),
        limits: WZ_DISSECT_LIMITS_LIVE_TAP,
        serial_link_type_count: 0,
        serial_link_types: core::ptr::null(),
        frames_per_flow: 0,
        frames_total: 0,
        stream_bytes_per_direction: 0,
        reassembly_window_ms: 0,
        chain_bytes: 2 * size as u64,
        stream_bytes_total: 0,
    };
    let mut handle: *mut LiveDissection = core::ptr::null_mut();
    let rc = unsafe { wz_dissect_live_open_with(&options, &mut handle) };
    assert_eq!(rc, WZ_DISSECT_OK);
    let mut at = 24;
    let mut n = 0u64;
    while at < file.len() {
        let len = u32::from_le_bytes(file[at + 8..at + 12].try_into().unwrap()) as usize;
        let p = &file[at + 16..at + 16 + len];
        let rc = unsafe { wz_dissect_live_push(handle, 1, 1_000 + n, p.as_ptr(), p.len()) };
        assert_eq!(rc, WZ_DISSECT_OK);
        n += 1;
        at += 16 + len;
    }
    let declarations = c"large/**=text";
    let ask = |max_rows: u64| {
        let question = wz_capi_dissect::WzDissectValueQuestion {
            path: c"$".as_ptr(),
            keyexpr: c"large/message".as_ptr(),
        };
        let mut out: *mut c_char = core::ptr::null_mut();
        let rc: c_int = unsafe {
            wz_dissect_live_field_values_asked(
                handle,
                declarations.as_ptr(),
                c"".as_ptr(),
                &question,
                1,
                64,
                0,
                max_rows,
                &mut out,
            )
        };
        assert_eq!(rc, WZ_DISSECT_OK);
        let text = unsafe { std::ffi::CStr::from_ptr(out) }
            .to_str()
            .unwrap()
            .to_string();
        unsafe { wz_dissect_string_free(out) };
        text
    };
    let text = counted("values, first", || ask(0));
    println!(
        "values document {} bytes, decoded {}",
        text.len(),
        text.matches("\"decoded\"").count()
    );
    println!("{}", &text[..text.len().min(900)]);
    counted("values, again", || ask(0));
    let mut doc = vec![0u8; 1 << 20];
    let mut needed = 0;
    let mut facts = || unsafe {
        wz_dissect_live_row_facts_limited(
            handle,
            core::ptr::null(),
            0,
            declarations.as_ptr(),
            0,
            0,
            0,
            64,
            doc.as_mut_ptr(),
            doc.len(),
            &mut needed,
        )
    };
    let rc = counted("facts, first", &mut facts);
    assert_eq!(rc, WZ_DISSECT_OK);
    let rc = counted("facts, again", &mut facts);
    assert_eq!(rc, WZ_DISSECT_OK);
    println!("facts document {needed} bytes");
    unsafe { wz_dissect_live_close(handle) };
}
