//! `winmac_loader::resolution::patch_shape` in a made-up title: refused, nothing in it changes, and placed, nothing but its
//! places does. The title's block then runs, and goes back to 16:9 where the title's settings are not what its code says.
#![cfg(all(windows, target_arch = "x86_64"))]

mod made_up;

use made_up::*;
use winmac_loader::resolution::{give_shape_up, patch_shape, patch_with_plane, shape_lost, shape_placed};
use winmac_loader::shape::{self, Picture, SHAPES};

/// Every output of every shape, each with the size of the fourth step, as both consoles.
fn cases() -> Vec<String> {
    let mut cases = Vec::new();
    for shape in &SHAPES {
        for out in shape.outputs {
            for console in ["x", "s"] {
                let ((w, h), (render_w, render_h)) = (out.size, shape.renders[3]);
                cases.push(format!("{} {w}x{h} {render_w}x{render_h} {console}", shape.name));
            }
        }
    }
    assert_eq!(cases.len(), 18);
    cases
}

/// The picture of a case, and whether it is a Series S.
fn picture(case: &str) -> (Picture, bool) {
    let parts: Vec<_> = case.split(' ').collect();
    let [shape, output, render, console] = parts[..] else { panic!("{case}") };
    (shape::wanted(Some(shape), Some(output), Some(render)).unwrap().unwrap(), console == "s")
}

/// The title's settings as it starts: a Series S has its plane already.
fn settings(series_s: bool) -> [u32; 16] {
    let mut settings = [0; 16];
    settings[OUTPUT..OUTPUT + 2].copy_from_slice(&[3840, 2160]);
    if series_s {
        settings[PLANE..PLANE + 3].copy_from_slice(&[1, 3840, 2160]);
    }
    settings
}

#[test]
fn a_shape_is_placed_whole_or_not_at_all() {
    each_alone("a_shape_is_placed_whole_or_not_at_all", &cases(), |case| {
        let (picture, series_s) = picture(case);
        let ((w, h), [plane_w, plane_h]) = (picture.output.size, picture.output.plane);
        let (title, table, info) = (Title::new(), table(), info());
        let patch = || patch_shape(title.base as u64, &info, picture, series_s, &table);

        // No list of display modes, then two of them. Then another byte at each place of the code that is compared.
        let refused = |why: &str| {
            let before = title.whole();
            let said = patch().unwrap_err();
            assert!(said.contains(why), "{said}");
            assert!(title.whole() == before && title.data_is_read_only(), "{why}: something was changed");
            assert_eq!((shape_placed(), shape_lost()), (None, None));
        };
        refused("has 0 lists");
        for rva in LISTS {
            title.put(rva, &list(&MODES));
        }
        refused("has 2 lists");
        title.put(LISTS[1], &[0; 80]);
        for (rva, bytes) in [&table.output, &table.pool_check, &table.divide, &table.padding] {
            for at in [0, bytes.len() - 1] {
                title.put(*rva as usize + at, &[bytes[at] ^ 0x40]);
                refused("not the build");
                title.put(*rva as usize + at, &bytes[at..=at]);
            }
        }
        title.put(0x100, &[0x90]);
        refused("0 places in the title's code ask for the second plane");
        title.put(0x100, &[0x80]);
        title.put(0x1f00, &[0x90]);
        refused("the title's choice of the planes' memory");
        title.put(0x1f00, &[0xb9]);
        if series_s {
            title.put(0x7000, &[0x90]);
            refused("the title's choice of its pool's pages");
            title.put(0x7000, &[0xb8]);
            title.put(HEAPS, &[1]);
            refused("the title's list of its heaps");
            title.put(HEAPS, &[0]);
        }

        // One list, and everything as it is known.
        let before = title.whole();
        let placed = patch().unwrap();
        assert!(title.data_is_read_only(), "the page is as it was");
        assert_eq!(shape_placed(), Some(picture));
        assert_eq!((placed.modes, placed.heap), (2, series_s.then_some((30, 50))));
        let after = title.whole();
        let mut modes = MODES;
        modes[3..].fill((w, h));
        assert_eq!(after[LISTS[0]..LISTS[0] + 80], list(&modes));
        assert_eq!([word(&after, 0x1f01), word(&after, 0x1f06)], [placed.planes << 20; 2]);
        let blocks = |w: u32, h: u32| 2 * w.div_ceil(128) * h.div_ceil(128) * 64;
        assert!(blocks(w, h) + blocks(plane_w, plane_h) <= placed.planes << 10, "in blocks of 128 x 128 points, twice each");
        // Apart from that only the four places in the code, and as a Series S the two that give it the memory of a Series X.
        let mut places = vec![(0x1000, 61), (0x1f01, 4), (0x1f06, 4), (0x2000, 9), (0x3000, 6), (0x4000, 16), (LISTS[0], 80)];
        if series_s {
            places.extend([(0x7001, 4), (HEAPS + 24, 8)]);
            assert_eq!((word(&after, 0x7001), word(&after, HEAPS + 24)), (0x2c60, 50 << 20));
        }
        for (rva, (was, now)) in before.iter().zip(&after).enumerate() {
            assert!(was == now || places.iter().any(|&(first, len)| (first..first + len).contains(&rva)), "{rva:#x}");
        }

        // The title comes to the block more than once while it starts.
        let mut now = settings(series_s);
        for _ in 0..2 {
            title.run(&mut now);
            let mut want = [0u32; 16];
            want[PLANE..PLANE + 3].copy_from_slice(&[1, plane_w, plane_h]);
            want[OUTPUT..OUTPUT + 2].copy_from_slice(&[w, h]);
            assert_eq!(now, want);
        }
        let screen: Vec<u8> = [w, h, 1].into_iter().flat_map(u32::to_le_bytes).collect();
        assert_eq!(title.whole()[0x9000..0x900c], screen, "the title's own path for a changed size");
        assert_eq!(shape_lost(), None);
    });
}

#[test]
fn settings_that_are_something_else_bring_16_9_back() {
    each_alone("settings_that_are_something_else_bring_16_9_back", &cases(), |case| {
        let (picture, series_s) = picture(case);
        let (title, table, info) = (Title::new(), table(), info());
        title.put(LISTS[0], &list(&MODES));
        patch_shape(title.base as u64, &info, picture, series_s, &table).unwrap();
        let (own, render) = shape::own(picture.output.size, Some(picture.render));

        let mut now = settings(series_s);
        now[PLANE..PLANE + 3].copy_from_slice(&[5, 6, 7]);
        for _ in 0..2 {
            title.run(&mut now);
            assert_eq!(now[PLANE..PLANE + 3], [5, 6, 7], "not written over");
            assert_eq!(now[OUTPUT..OUTPUT + 2], [own.0, own.1]);
        }
        assert_eq!(shape_lost(), Some((own, render.unwrap())));
        let after = title.whole();
        assert_eq!(after[LISTS[0]..LISTS[0] + 80], list(&MODES), "the title has its own display modes back");
        assert!(title.data_is_read_only());
        assert_eq!([word(&after, 0x9000), word(&after, 0x9004)], [own.0, own.1]);
        // It stays that way, also if the settings are right the next time: then with the plane of 16:9.
        now[PLANE..PLANE + 3].copy_from_slice(&[0, 0, 0]);
        title.run(&mut now);
        assert_eq!(now[PLANE..PLANE + 3], [1, 3840, 2160]);
        assert_eq!(now[OUTPUT..OUTPUT + 2], [own.0, own.1]);
    });
}

/// What the program does where the size to render at could not be set after all: it takes the shape back before the title starts.
#[test]
fn given_up_before_the_start_the_title_has_16_9() {
    each_alone("given_up_before_the_start_the_title_has_16_9", &cases(), |case| {
        let (picture, series_s) = picture(case);
        let (title, table, info) = (Title::new(), table(), info());
        title.put(LISTS[0], &list(&MODES));
        let before = title.whole();
        give_shape_up("nothing is placed yet");
        assert!(title.whole() == before && shape_lost().is_none());
        patch_shape(title.base as u64, &info, picture, series_s, &table).unwrap();
        let (own, render) = shape::own(picture.output.size, Some(picture.render));
        for _ in 0..2 {
            give_shape_up("a test");
            assert_eq!(shape_lost(), Some((own, render.unwrap())));
            assert_eq!(title.whole()[LISTS[0]..LISTS[0] + 80], list(&MODES), "the title has its own display modes back");
            assert!(title.data_is_read_only());
        }
        // The title starts, and its settings are what they should be.
        let mut now = settings(series_s);
        for _ in 0..2 {
            title.run(&mut now);
            let mut want = [0u32; 16];
            want[PLANE..PLANE + 3].copy_from_slice(&[1, 3840, 2160]);
            want[OUTPUT..OUTPUT + 2].copy_from_slice(&[own.0, own.1]);
            assert_eq!(now, want);
        }
        let after = title.whole();
        assert_eq!([word(&after, 0x9000), word(&after, 0x9004)], [own.0, own.1]);
    });
}

/// What the program does where a shape is refused: it asks for the 16:9 size of the same step, in the same title.
#[test]
fn after_a_refusal_the_same_title_takes_16_9() {
    each_alone("after_a_refusal_the_same_title_takes_16_9", &cases()[..1], |case| {
        let (picture, _) = picture(case);
        let (title, table, info) = (Title::new(), table(), info());
        assert!(patch_shape(title.base as u64, &info, picture, false, &table).is_err());
        let ((w, h), _) = shape::own(picture.output.size, Some(picture.render));
        assert_eq!(patch_with_plane(title.base as u64, &info, w, h, &table), Ok(82));
        let mut now = settings(false);
        title.run(&mut now);
        assert_eq!((&now[PLANE..PLANE + 3], &now[OUTPUT..OUTPUT + 2]), (&[1, 3840, 2160][..], &[1920, 1080][..]));
        assert_eq!((shape_placed(), shape_lost()), (None, None));
    });
}
