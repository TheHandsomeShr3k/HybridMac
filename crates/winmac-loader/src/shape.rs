//! The shapes the title's picture can have, and every size that goes with each: the one table for the loader
//! ([`crate::resolution`]), for the size the title renders at (`apps/winmac` `hooks.rs`) and for the fallback to 16:9.
//!
//! Every display mode of the title is 16:9. The screen of a MacBook is higher and an ultrawide one is wider, so there are
//! bars beside the picture. In a [`Shape`] the title puts out another size, its interface gets a plane as wide and high in
//! proportion, and it renders at a size of that shape too. The steps go by height, or where that would be more than FSR 4
//! and AMD's generated frames take (3840x2160), by what fits in there. They stand in the same order in every shape, so that
//! whoever changes the shape keeps the step, and a run in which a shape does not go has its 16:9 one ([`own`]).
//!
//! A size to render at is a multiple of 16 wide, the title's tiles, and none of 64 high: two such sizes went wrong in the
//! original, 1536x960 with black skin and 1332x832 with coloured water, and nobody knows why. No side has more than 4096
//! points, where the title's lists of lights end.

/// The switch: the [`Shape::name`] of one of [`SHAPES`]. Off unless set, and `16x9` is off too.
pub const SWITCH: &str = "WINMAC_PICTURE_ASPECT";

/// Width and height, in points.
pub type Size = (u32, u32);

/// A size the title puts out, and its interface's plane over it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Output {
    pub size: Size,
    pub plane: [u32; 2],
}

/// One shape of the picture.
#[derive(Debug, PartialEq, Eq)]
pub struct Shape {
    /// What [`SWITCH`] calls it.
    pub name: &'static str,
    /// What the log calls it. HybridMac looks for these words in the program: one without them does not know the shape.
    pub said: &'static str,
    /// Width to height, as near as all its sizes are.
    pub form: Size,
    pub outputs: [Output; 3],
    /// What the title renders at behind them.
    pub renders: &'static [Size],
}

const fn output(width: u32, height: u32, plane_width: u32, plane_height: u32) -> Output {
    Output { size: (width, height), plane: [plane_width, plane_height] }
}

/// The title's own: 1080p, 1440p and 4K, with one plane for all. The last of what it renders at has no size in the others.
/// 16:10 would be a multiple of 64 high there, and 21:9 takes too long.
pub static OWN: Shape = Shape {
    name: "16x9",
    said: "picture shape 16x9",
    form: (16, 9),
    outputs: [output(1920, 1080, 3840, 2160), output(2560, 1440, 3840, 2160), output(3840, 2160, 3840, 2160)],
    renders: &[(960, 544), (992, 560), (1120, 624), (1280, 720), (1472, 828), (1664, 936), (1920, 1080), (2560, 1440)],
};

/// The others.
pub static SHAPES: [Shape; 3] = [
    Shape {
        name: "16x10",
        said: "picture shape 16x10",
        form: (16, 10),
        outputs: [output(1920, 1200, 3840, 2400), output(2560, 1600, 3840, 2400), output(3456, 2160, 3840, 2400)],
        renders: &[(960, 600), (992, 620), (1120, 700), (1280, 800), (1472, 920), (1664, 1040), (1920, 1200)],
    },
    Shape {
        name: "21x9",
        said: "picture shape 21x9",
        form: (43, 18),
        outputs: [output(2560, 1080, 5120, 2160), output(3440, 1440, 5160, 2160), output(3840, 1600, 5184, 2160)],
        renders: &[(1296, 544), (1344, 560), (1488, 624), (1712, 720), (1984, 828), (2240, 936), (2560, 1080)],
    },
    // The whole screen of a MacBook with a camera in it, the strip beside the camera too. Those screens are 1.538 to 1.547 wide
    // for 1 high, and the bridge lets this picture reach their edges.
    Shape {
        name: "20x13",
        said: "picture shape 20x13",
        form: (20, 13),
        outputs: [output(1920, 1248, 3840, 2496), output(2560, 1664, 3840, 2496), output(3200, 2080, 3840, 2496)],
        renders: &[(960, 624), (992, 644), (1120, 728), (1280, 828), (1472, 956), (1664, 1080), (1920, 1248)],
    },
];

/// Whether the title may render at `render` behind `output`: never at more, and the upscaler makes less than three times as
/// much a side. FSR 4 has other weights from there on, and neither MetalFX nor AMD's generated frames go further.
pub fn goes(output: Size, render: Size) -> bool {
    render.0 <= output.0 && render.1 <= output.1 && !too_small(output, render)
}

fn too_small(output: Size, render: Size) -> bool {
    output.0 >= 3 * render.0 || output.1 >= 3 * render.1
}

/// `<w>x<h>`.
pub fn size(value: &str) -> Option<Size> {
    let (w, h) = value.trim().split_once(['x', 'X'])?;
    Some((w.trim().parse().ok()?, h.trim().parse().ok()?))
}

/// A run's picture in another shape than the title's own.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Picture {
    pub shape: &'static Shape,
    pub output: Output,
    pub render: Size,
}

/// What [`SWITCH`] at `value` asks for, beside `WINMAC_OUTPUT` at `output` and `WINMAC_RENDER_AT` at `render`. `None` if it
/// asks for nothing. Says why where it is refused.
pub fn wanted(value: Option<&str>, output: Option<&str>, render: Option<&str>) -> Result<Option<Picture>, String> {
    let value = value.unwrap_or_default().trim();
    if value.is_empty() || value == OWN.name {
        return Ok(None);
    }
    let Some(shape) = SHAPES.iter().find(|shape| shape.name == value) else {
        return Err(format!("there is no shape {value}, only {}", SHAPES.each_ref().map(|shape| shape.name).join(" and ")));
    };
    let listed = |sizes: &[Size]| sizes.iter().map(|(w, h)| format!("{w}x{h}")).collect::<Vec<_>>().join(", ");
    let named = |value: Option<&str>| value.map(str::trim).filter(|value| !value.is_empty()).unwrap_or("nothing").to_owned();
    let Some(asked) = shape.outputs.iter().find(|out| output.and_then(size) == Some(out.size)) else {
        let sizes = listed(&shape.outputs.map(|out| out.size));
        return Err(format!("its output is one of {sizes}, not {}", named(output)));
    };
    let Some(&render) = shape.renders.iter().find(|&&at| render.and_then(size) == Some(at)) else {
        return Err(format!("it is rendered at one of {}, not {}", listed(shape.renders), named(render)));
    };
    if !goes(asked.size, render) {
        return Err(format!("{} does not go behind {}", listed(&[render]), listed(&[asked.size])));
    }
    Ok(Some(Picture { shape, output: *asked, render }))
}

/// The 16:9 sizes in the place of `output` and `render`, for a run that asked for a shape and does not get it: the same
/// steps, whichever shape's sizes these are. One that is in no list becomes the largest that has no more points. The
/// title's own 3840x2160 does not go with all that 3456x2160 and 3840x1600 go with: then it is the next output below.
pub fn own(output: Size, render: Option<Size>) -> (Size, Option<Size>) {
    let points = |(w, h): Size| u64::from(w) * u64::from(h);
    let below = |sizes: &[Size], size: Size| sizes.iter().rposition(|&own| points(own) <= points(size)).unwrap_or(0);
    let outputs = OWN.outputs.map(|out| out.size);
    let every = || std::iter::once(&OWN).chain(&SHAPES);
    let mut step = every()
        .find_map(|shape| shape.outputs.iter().position(|out| out.size == output))
        .unwrap_or_else(|| below(&outputs, output));
    let Some(render) = render else { return (outputs[step], None) };
    let at = every()
        .find_map(|shape| shape.renders.iter().position(|&at| at == render))
        .unwrap_or_else(|| below(OWN.renders, render));
    let mut render = OWN.renders[at];
    while step > 0 && too_small(outputs[step], render) {
        step -= 1;
    }
    if !goes(outputs[step], render) {
        render = *OWN.renders.iter().rfind(|&&at| goes(outputs[step], at)).expect("one goes behind every output");
    }
    (outputs[step], Some(render))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// How far `size` is from the shape `form`, in thousandths.
    fn off((w, h): Size, (across, down): Size) -> f64 {
        ((f64::from(w) * f64::from(down)) / (f64::from(h) * f64::from(across)) - 1.0).abs() * 1000.0
    }

    #[test]
    fn every_size_keeps_to_the_rules() {
        for shape in &SHAPES {
            assert_eq!(shape.said, format!("picture shape {}", shape.name));
            for out in shape.outputs {
                let ((w, h), [plane_w, plane_h]) = (out.size, out.plane);
                assert!(w <= 3840 && h <= 2160 && w % 2 == 0 && h % 2 == 0, "{w}x{h}: more than FSR 4 and AMD's frames take");
                assert!(u64::from(w) * u64::from(h) > 1920 * 1080, "{w}x{h}: with the memory for the larger outputs");
                assert!(off(out.size, shape.form) <= 8.0, "{w}x{h}");
                // The title lays its interface out 2160 high. Its plane is never smaller than that, nor than the picture.
                assert_eq!(u64::from(w) * u64::from(plane_h), u64::from(h) * u64::from(plane_w), "{w}x{h}: the plane's shape");
                assert!(plane_h >= 2160 && plane_w >= 3840 && plane_w >= w && plane_h >= h && plane_w % 8 == 0, "{plane_w}x{plane_h}");
            }
            for &(w, h) in shape.renders {
                assert!(w % 16 == 0 && h % 2 == 0 && h % 64 != 0, "{w}x{h}");
                assert!(w < 4096 && h < 4096, "{w}x{h}");
                assert!(off((w, h), shape.form) <= 8.0, "{w}x{h}");
            }
            assert!(shape.renders.is_sorted_by(|a, b| a.0 < b.0 && a.1 < b.1));
            assert!(shape.outputs.is_sorted_by(|a, b| a.size.0 < b.size.0 && a.size.1 < b.size.1));
        }
        assert!(OWN.renders.iter().all(|&(w, h)| w % 16 == 0 && h % 64 != 0 && off((w, h), OWN.form) < 10.0));
    }

    #[test]
    fn the_steps_of_all_shapes_go_together() {
        for shape in &SHAPES {
            assert_eq!(shape.renders.len() + 1, OWN.renders.len(), "all but the largest");
            for (i, out) in shape.outputs.iter().enumerate() {
                for (k, &render) in shape.renders.iter().enumerate() {
                    // What goes in 16:9 goes here, and some more.
                    let (own_goes, here) = (goes(OWN.outputs[i].size, OWN.renders[k]), goes(out.size, render));
                    assert!(here || !own_goes, "{render:?} behind {:?}", out.size);
                }
            }
            for (&render, &of) in shape.renders.iter().zip(OWN.renders) {
                let height = if shape.form.0 * 9 < shape.form.1 * 16 { render.0 == of.0 } else { render.1 == of.1 };
                assert!(height, "{render:?} is the step of {of:?}: as wide in 16:10 and 20:13, as high in 21:9");
            }
        }
        let pairs = |shape: &Shape, i: usize| shape.renders.iter().filter(|&&at| goes(shape.outputs[i].size, at)).count();
        assert_eq!([0, 1, 2].map(|i| pairs(&OWN, i)), [7, 8, 4]);
        assert_eq!([0, 1, 2].map(|i| pairs(&SHAPES[0], i)), [7, 7, 4]);
        assert_eq!([0, 1, 2].map(|i| pairs(&SHAPES[1], i)), [7, 7, 7]);
        assert_eq!([0, 1, 2].map(|i| pairs(&SHAPES[2], i)), [7, 7, 5]);
    }

    fn text((w, h): Size) -> String {
        format!("{w}x{h}")
    }

    #[test]
    fn a_picture_is_asked_for_by_three_switches_that_go_together() {
        let ask = |shape: &str, output: &str, render: &str| wanted(Some(shape), Some(output), Some(render));
        for shape in &SHAPES {
            for out in shape.outputs {
                for &render in shape.renders {
                    let got = ask(shape.name, &text(out.size), &text(render));
                    if goes(out.size, render) {
                        let picture = got.unwrap().unwrap();
                        assert_eq!((picture.shape.name, picture.output, picture.render), (shape.name, out, render));
                    } else {
                        assert!(got.unwrap_err().contains("does not go behind"), "{render:?} behind {:?}", out.size);
                    }
                }
            }
            // The sizes of any other shape do not go with it.
            for other in std::iter::once(&OWN).chain(&SHAPES).filter(|other| other.name != shape.name) {
                for out in other.outputs {
                    let why = ask(shape.name, &text(out.size), &text(shape.renders[3])).unwrap_err();
                    assert!(why.contains(&text(shape.outputs[0].size)) && why.contains(&text(out.size)), "{why}");
                }
                for &render in other.renders {
                    let why = ask(shape.name, &text(shape.outputs[0].size), &text(render));
                    assert!(why.is_err_and(|why| why.contains("rendered at one of")), "{render:?}");
                }
            }
            assert!(wanted(Some(shape.name), None, None).unwrap_err().ends_with("not nothing"));
            assert!(wanted(Some(shape.name), Some(&text(shape.outputs[0].size)), None).unwrap_err().ends_with("not nothing"));
        }
        assert!(ask(" 16x10 ", " 1920x1200 ", " 1280X800 ").unwrap().is_some());
        for value in ["16:10", "1", "16x100", "on", "21x10"] {
            assert!(ask(value, "1920x1200", "1280x800").unwrap_err().ends_with("only 16x10 and 21x9 and 20x13"), "{value}");
        }
    }

    #[test]
    fn without_the_switch_nothing_is_asked_for() {
        for value in [None, Some(""), Some(" "), Some("16x9")] {
            for output in [None, Some("1920x1080"), Some("1920x1200"), Some("nonsense")] {
                assert_eq!(wanted(value, output, Some("1280x800")), Ok(None), "{value:?} {output:?}");
            }
        }
    }

    #[test]
    fn what_does_not_go_becomes_the_same_step_in_16_9() {
        for shape in &SHAPES {
            for (i, out) in shape.outputs.iter().enumerate() {
                assert_eq!(own(out.size, None), (OWN.outputs[i].size, None));
                for (k, &render) in shape.renders.iter().enumerate() {
                    let (output, Some(at)) = own(out.size, Some(render)) else { panic!() };
                    assert_eq!(at, OWN.renders[k], "{render:?}");
                    // 4K from less than a third is 1440p, as in HybridMac's window.
                    let small = i == 2 && k < 4;
                    assert_eq!(output, OWN.outputs[if small { 1 } else { i }].size, "{render:?} behind {:?}", out.size);
                    assert!(goes(output, at));
                }
            }
        }
        // What is 16:9 already stays, if it goes.
        for out in OWN.outputs {
            for &render in OWN.renders.iter().filter(|&&render| goes(out.size, render)) {
                assert_eq!(own(out.size, Some(render)), (out.size, Some(render)));
            }
        }
        // And sizes nobody has heard of: the largest with no more points, that goes.
        assert_eq!(own((3840, 2400), Some((1280, 800))), ((2560, 1440), Some((1280, 720))));
        assert_eq!(own((5120, 2160), Some((2560, 1600))), ((3840, 2160), Some((2560, 1440))));
        assert_eq!(own((1920, 1201), Some((1281, 800))), ((1920, 1080), Some((1280, 720))));
        assert_eq!(own((1, 1), Some((1, 1))), ((1920, 1080), Some((960, 544))));
        assert_eq!(own((1920, 1200), Some((9999, 9999))), ((1920, 1080), Some((1920, 1080))));
        assert_eq!(own((u32::MAX, u32::MAX), None), ((3840, 2160), None));
    }
}
