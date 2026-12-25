// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 bobaknabe (https://github.com/TheHandsomeShr3k). Additional terms: NOTICE
// Part of `bind`'s tests: draws of the title into colour targets its pipeline was not made for
// (`crate::pipeline::targets`), on the GPU.

/// With the format of a target of [`one_colour`]: the pipeline has the target, but writes nothing into it.
#[cfg(winmac_dxc_metal)]
const UNWRITTEN: i32 = 1 << 8;
/// The same: the pipeline blends there, but without what the target holds.
#[cfg(winmac_dxc_metal)]
const REPLACED: i32 = 1 << 9;

/// A title pipeline for targets of these DXGI formats: a triangle over all of them, in the colour of root
/// parameter 0 (metal/draw-test.hlsl).
#[cfg(winmac_dxc_metal)]
fn one_colour(formats: &[i32]) -> This {
    use windows::Win32::Graphics::Direct3D12::{D3D12_CULL_MODE_NONE, D3D12_PRIMITIVE_TOPOLOGY_TYPE_TRIANGLE};
    use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT;
    let stage = |kind, dxil: &[u8], words: u32| {
        let mut host = bare();
        host.dxil = dxil.to_vec();
        let word = |k| UserData { index: k, slot: 0, root: RootType::Constants, dword: k };
        host.user_data = (0..words).map(word).collect();
        Shader::for_test(kind, Translated { host, packed: None, used: Vec::new(), format: false })
    };
    let shaders = vec![
        stage("vertex", include_bytes!(concat!(env!("OUT_DIR"), "/metal-draw-vs.dxil")), 0),
        stage("pixel", include_bytes!(concat!(env!("OUT_DIR"), "/metal-draw-ps.dxil")), 4),
    ];
    let mut state = crate::pipeline::host::GraphicsState::default();
    state.topology = D3D12_PRIMITIVE_TOPOLOGY_TYPE_TRIANGLE;
    state.rasterizer.CullMode = D3D12_CULL_MODE_NONE;
    state.depth.DepthEnable = false.into();
    state.targets.NumRenderTargets = formats.len() as u32;
    state.blend.IndependentBlendEnable = true.into();
    for (i, &format) in formats.iter().enumerate() {
        state.targets.RTFormats[i] = DXGI_FORMAT(format & !(UNWRITTEN | REPLACED));
        state.blend.RenderTarget[i].BlendEnable = (format & REPLACED != 0).into();
        if format & UNWRITTEN != 0 {
            state.blend.RenderTarget[i].RenderTargetWriteMask = 0;
        }
    }
    crate::pipeline::drawn_for_test(shaders, state)
}

/// The targets' views say how colours are stored, whatever formats the pipeline was made for: every texel is the
/// one a pipeline made for these targets leaves. A target the pipeline has not, or does not write, keeps what it
/// held.
#[cfg(winmac_dxc_metal)]
#[test]
fn a_draw_is_stored_in_the_formats_of_its_targets() {
    let name = "a_draw_is_stored_in_the_formats_of_its_targets";
    let Some(m) = crate::metal::metal() else {
        println!("SKIPPED {name}: no Metal bridge (WINMAC_METAL_DLL, WINEDLLPATH)");
        return;
    };
    const RGBA16_FLOAT: i32 = 10;
    const RGB10A2: i32 = 24;
    const RG11B10_FLOAT: i32 = 26;
    const RGBA8: i32 = 28;
    const RGBA8_SRGB: i32 = 29;
    const SIDE: u32 = 32;
    /// 32 rows of 32 texels, 8 bytes at most.
    const PITCH: u32 = 256;
    let list = crate::list::for_test();
    let views = memory(128);
    let texels = crate::resource::test_buffer(1 << 16);
    let (at, len) = crate::resource::buffer_bytes(texels).expect("a buffer");
    crate::metal::memory::wrap(at as usize, len as usize);
    let texture = |&format: &i32| crate::resource::test_texture_for(SIDE.into(), SIDE, format as u32, 0, 1);
    let pixel = |&format: &i32| crate::metal::format::pixel(format as u32);
    // What targets of `formats` hold after a draw with a pipeline made for `made`, cleared to a colour before.
    let drawn = |made: &[i32], formats: &[i32]| -> Vec<Vec<u8>> {
        // SAFETY: the buffer's memory; the GPU is done with it. (Rows of small texels do not fill their pitch.)
        unsafe { at.write_bytes(0, len as usize) };
        let textures: Vec<This> = formats.iter().map(texture).collect();
        let colors: Vec<u64> = (0..textures.len() as u64).map(|k| views + k * 128).collect();
        for (&t, &view) in textures.iter().zip(&colors) {
            crate::descriptor::create_rtv(std::ptr::null(), t, std::ptr::null(), view);
            clear_rtv(list, view, &[0.125, 0.25, 0.5, 1.0], 0, std::ptr::null());
        }
        targets(list, colors.len() as u32, colors.as_ptr(), 0, std::ptr::null());
        let pipeline = one_colour(made);
        let bound = crate::pipeline::targets::Bound::new(formats.iter().map(pixel));
        // A draw waits for its pipelines only as long as a frame may: here they are made before.
        let made = || {
            let again = |p| crate::pipeline::metal_handle(pipeline, p, bound) != p.handle;
            crate::pipeline::metal_pipeline(pipeline).is_some_and(|p| p.targets.fits(bound) || again(p))
        };
        let begin = std::time::Instant::now();
        while begin.elapsed().as_secs() < 20 && !made() {
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        with(list, |r| {
            (r.pipeline, r.topology) = (pipeline as usize, 4);
            r.viewports = vec![[0.0, 0.0, SIDE as f32, SIDE as f32, 0.0, 1.0]];
            r.scissors = vec![[0, 0, SIDE, SIDE]];
            r.roots[0] = vec![Root::Constants([0.25f32, 0.5, 0.75, 1.0].map(f32::to_bits).to_vec())];
        });
        draw(list, 3, 1, 0, 0);
        let size = PITCH * SIDE;
        for (k, (&t, &format)) in textures.iter().zip(formats).enumerate() {
            let (offset, format, [width, height, depth]) = ((k as u32 * size).into(), format as u32, [SIDE, SIDE, 1]);
            let rows = crate::resource::PlacedFootprint { offset, format, width, height, depth, row_pitch: PITCH };
            let (to, from) = (crate::list::CopyLocation::placed(texels, rows), crate::list::CopyLocation::whole(t));
            copy_texture_region(list, &to, 0, 0, 0, &from, std::ptr::null());
        }
        close(list);
        for segment in segments(list) {
            let serial = m.submit_words(segment.stream.words()).expect("the stream decodes");
            assert!(m.wait(serial, std::time::Duration::from_secs(5)) >= serial, "the GPU did not finish");
        }
        reset(list, std::ptr::null(), std::ptr::null());
        assert_eq!(m.errors(), 0, "a command buffer ended in an error");
        (0..formats.len()).map(|k| {
            // SAFETY: the rows just copied into the buffer; the GPU is done.
            unsafe { std::slice::from_raw_parts(at.add(k * size as usize), size as usize) }.to_vec()
        }).collect()
    };
    let word = |rows: &[u8]| u32::from_le_bytes(rows[..4].try_into().unwrap());
    // (0.25, 0.5, 0.75) as floats of 11, 11 and 10 bits.
    assert_eq!(word(&drawn(&[RG11B10_FLOAT], &[RG11B10_FLOAT])[0]), 0x741c_0340, "the test's own draw");
    let words = |of: &[Vec<u8>]| of.iter().map(|rows| format!("{:#010x}", word(rows))).collect::<Vec<_>>();
    let pairs = [(RGB10A2, RG11B10_FLOAT), (RG11B10_FLOAT, RGB10A2), (RGBA8, RGBA8_SRGB), (RGBA8, RGBA16_FLOAT)];
    for (made, target) in pairs {
        let (got, want) = (drawn(&[made], &[target]), drawn(&[target], &[target]));
        assert!(got == want, "made for {made}, drawn into {target}: {:?} for {:?}", words(&got), words(&want));
    }
    // A pipeline without targets leaves the colour the target was cleared to.
    let kept: [(&[i32], [i32; 2]); 4] = [
        (&[RGBA8], [RGBA8, RGB10A2]),
        (&[RGB10A2, RGBA8 | UNWRITTEN], [RG11B10_FLOAT, RGBA8]),
        (&[RGBA8 | REPLACED], [RGBA8, RGB10A2]),
        (&[RGBA8, RG11B10_FLOAT | UNWRITTEN], [RGBA8, RGBA8_SRGB]),
    ];
    for (made, [first, second]) in kept {
        let (got, want) = (drawn(made, &[first, second]), [drawn(&[first], &[first]), drawn(&[], &[second])].concat());
        assert!(got == want, "made for {made:?}, {second} not written: {:?} for {:?}", words(&got), words(&want));
    }
}
