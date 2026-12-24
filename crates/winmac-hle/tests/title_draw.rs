//! mac: a small title draws through the whole chain (loader, the layer's D3D12.X, the bridge, the GPU) and checks every pixel.
//!
//! `title_draw/title.c` stands for the title; it is x86-64 code whatever this program is built for, and is named by
//! `WINMAC_DRAW_TITLE` (without the variable nothing is tested). It creates the device, a queue, heaps, buffers and textures, two pipelines and a fence through the tables a
//! title calls, records on threads of its own, and compares what comes back with what the CPU makes of the same numbers.
//! Its three shaders are the list benchmark's, assembled by hand (`winmac-gpu/src/list_bench/gfx10.rs`).
//!
//! Needs a GPU: `WINMAC_GPU=metal` and the bridge (`WINMAC_METAL_DLL`). `WINMAC_DRAW_FRAMES` says how many frames each
//! round has (40), `WINMAC_DRAW_THREADS` how many threads record (`1,4,8`). `WINMAC_DRAW_DUMP=<folder>` writes the shaders
//! there, for the title built as a program of its own.
#![cfg(all(windows, any(target_arch = "x86_64", target_arch = "arm64ec")))]

use winmac_hle::HleResolver;
use winmac_loader::{UnimplementedPolicy, prepare};

#[path = "../../winmac-gpu/src/list_bench/gfx10.rs"]
mod gfx10;

/// The sizes `gfx10` puts into its shaders: the target's width and height, the compute shader's group.
const SIZE: u32 = 64;
const GROUP: u32 = 8;

/// A shader as the title takes it.
#[repr(C)]
struct Shader {
    data: *const u8,
    len: u64,
}

#[test]
fn a_title_draws_and_finds_its_pixels() {
    let shaders = [gfx10::vertex_container(), gfx10::pixel_container(), gfx10::compute_container()];
    if let Some(dir) = std::env::var_os("WINMAC_DRAW_DUMP") {
        for (name, shader) in ["vs.bin", "ps.bin", "cs.bin"].iter().zip(&shaders) {
            std::fs::write(std::path::Path::new(&dir).join(name), shader).unwrap();
        }
        println!("ZEICHNEN Programme geschrieben");
    }
    let Some(file) = std::env::var_os("WINMAC_DRAW_TITLE") else {
        println!("no WINMAC_DRAW_TITLE");
        return;
    };
    winmac_loader::report_crashes();
    let prepared = prepare(&std::fs::read(file).unwrap()).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let image = winmac_loader::load(&prepared, dir.path()).unwrap();
    let bound = image.bind_imports(&HleResolver::default(), UnimplementedPolicy::ReturnZero).unwrap();
    assert!(bound.missing.is_empty(), "{:?}", bound.missing);
    // SAFETY: the function of `title.c`, whose imports are bound; the image stays loaded.
    let draw: extern "system" fn(*const Shader, i32, i32, *mut u8, i32) -> i32 = unsafe { std::mem::transmute(image.export("zeichne").unwrap()) };
    let list = shaders.each_ref().map(|s| Shader { data: s.as_ptr(), len: s.len() as u64 });
    let frames = std::env::var("WINMAC_DRAW_FRAMES").ok().and_then(|v| v.parse().ok()).unwrap_or(40);
    let threads = std::env::var("WINMAC_DRAW_THREADS").unwrap_or_else(|_| "1,4,8".into());
    let mut wrong = 0;
    for threads in threads.split(',').filter_map(|n| n.trim().parse::<i32>().ok()) {
        let mut text = [0u8; 2048];
        let faults = draw(list.as_ptr(), frames, threads, text.as_mut_ptr(), text.len() as i32);
        let text = String::from_utf8_lossy(text.split(|&b| b == 0).next().unwrap()).into_owned();
        println!("ZEICHNEN {} {text}", if faults == 0 { "gut   " } else { "FALSCH" });
        wrong += faults;
    }
    std::mem::forget((image, dir));
    assert_eq!(wrong, 0);
}
