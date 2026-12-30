#![no_std]

use core::sync::atomic::{AtomicU64, AtomicUsize, Ordering::Relaxed};

type Fmodf = unsafe extern "C" fn(f32, f32) -> f32;

const SIGN: u32 = 0x8000_0000;
const NORMAL: u32 = 0x0080_0000;
const NORMALS: u32 = 0x7f00_0000;

unsafe extern "C" {
    #[link_name = "winmac_x64_FMODF_HOST"]
    static HOST: AtomicUsize;
    #[link_name = "winmac_x64_CALLS"]
    static CALLS: [AtomicU64; 7];
}

fn host_fallback() -> Option<Fmodf> {
    let address = unsafe { HOST.load(Relaxed) };
    (address != 0).then(|| unsafe { core::mem::transmute(address) })
}

fn record_call(index: usize) {
    let counter = unsafe {
        match index {
            0 => &CALLS[0],
            1 => &CALLS[1],
            2 => &CALLS[2],
            3 => &CALLS[3],
            4 => &CALLS[4],
            5 => &CALLS[5],
            _ => &CALLS[6],
        }
    };
    counter.fetch_add(1, Relaxed);
}

#[path = "../../../crates/winmac-hle/src/modules/fmodf_direct_core.rs"]
mod fmodf_core;

#[unsafe(export_name = "winmac_x64_fmodf")]
#[target_feature(enable = "sse4.1")]
unsafe extern "C" fn fmodf_plain(x: f32, y: f32) -> f32 {
    unsafe { fmodf_core::fmodf::<false>(x, y) }
}

#[unsafe(export_name = "winmac_x64_counted")]
#[target_feature(enable = "sse4.1")]
unsafe extern "C" fn counted_plain(x: f32, y: f32) -> f32 {
    unsafe { fmodf_core::counted::<false>(x, y) }
}

#[unsafe(export_name = "winmac_x64_fmodf_below")]
#[target_feature(enable = "sse4.1")]
unsafe extern "C" fn fmodf_below(x: f32, y: f32) -> f32 {
    unsafe { fmodf_core::fmodf::<true>(x, y) }
}

#[unsafe(export_name = "winmac_x64_counted_below")]
#[target_feature(enable = "sse4.1")]
unsafe extern "C" fn counted_below(x: f32, y: f32) -> f32 {
    unsafe { fmodf_core::counted::<true>(x, y) }
}
