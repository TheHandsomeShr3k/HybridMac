//! mac: D3D12's conservative rasterization, on graphics chips that have none (`WINMAC_CONSERVATIVE_RASTER`).
//!
//! A pipeline may ask that every pixel a triangle touches is drawn, not only those whose centre it covers. The title asks
//! it for two things. Wires and rails are thinner than a pixel: with centres only, most of their pixels are missing, so
//! the upscaler and frame generation get a dotted line. And lights are sorted into the cells of a coarse grid: a cell a
//! light reaches without covering its centre does not get that light, which then ends at a straight edge. Apple's chips
//! draw centres only, and until now what was asked was dropped without a word.
//!
//! What is missing is drawn after the draw itself, by the same pipeline with the same arguments:
//!
//! - [`Touched::Thin`], solid geometry with depth: the edges of its triangles as lines. A line has a pixel in every column
//!   (or row) it crosses, so nothing of a wire is missing, however thin it is. For wires that are nearly level or upright
//!   this is what D3D12 draws; slanted ones come out a little thinner than there. `WINMAC_WIRE_OVERLAY`, which draws the
//!   wires over the upscaled picture nine times each, has nothing left to do then and is not used.
//! - [`Touched::Cells`], no colour target and a pixel program that writes memory: the draw again, moved to the four corners
//!   of a cell. A straight edge then reaches each cell it touches. Such a program is asked more than once for a cell in any
//!   case: with conservative rasterization, triangles that share an edge touch the same cells. With no colour and no depth
//!   target there is nothing but memory a pixel program could write ([`Asked::pixel`]), whatever is known of it: views of a
//!   descriptor table are not.
//!
//! `WINMAC_CONSERVATIVE_RASTER=wires`, `cells` or `1` (both); unset or `0`: off.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};

/// What is drawn again of a pipeline that asks for conservative rasterization.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Touched {
    /// Nothing: not asked for, or drawing it twice would not be the same as once.
    #[default]
    No,
    /// Its triangles' edges, as lines.
    Thin,
    /// All of it, at the four corners of a pixel.
    Cells,
}

/// What a pipeline that asks for conservative rasterization draws.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Asked {
    /// Filled triangles, one sample a pixel, by a program of the title's (no rectangles, no geometry program).
    pub(crate) triangles: bool,
    /// Its colour targets.
    pub(crate) targets: u32,
    /// It has a depth target.
    pub(crate) depth: bool,
    /// A target's colour is mixed with what it holds.
    pub(crate) blends: bool,
    /// Its stencil operations give the same when done twice.
    pub(crate) stencil_twice: bool,
    /// One of its programs is known to write memory.
    pub(crate) writes: bool,
    /// It has a pixel program.
    pub(crate) pixel: bool,
}

/// What of `a` is drawn again.
pub(crate) fn kind(a: Asked) -> Touched {
    if !a.triangles || a.blends || !a.stencil_twice {
        return Touched::No;
    }
    match (a.writes || a.pixel && a.targets == 0 && !a.depth, a.targets, a.depth) {
        (true, 0, _) => Touched::Cells,
        (false, _, true) => Touched::Thin,
        _ => Touched::No,
    }
}

/// Whether the drawings of such a pipeline may go side by side, each to a layer of its own, so that all cores of the GPU take part
/// (`WINMAC_M4_GRID_LAYERS`, tools/metal/bridge/lamp-grid.h): it sorts into cells, and which of two drawings writes first is
/// nobody's to say. `ordered`: it has locks, or goes in the GPU's order. `layered`: its first program says itself which layer.
pub(crate) fn apart(t: Touched, ordered: bool, layered: impl FnOnce() -> bool) -> bool {
    t == Touched::Cells && !ordered && !layered()
}

/// Where a draw goes again, in pixels: a hair inside the corners, so that what only borders on a pixel stays out of it.
pub(crate) const CORNERS: [(f32, f32); 4] = [(-0.499, -0.499), (0.499, -0.499), (-0.499, 0.499), (0.499, 0.499)];

const THIN: u32 = 1;
const CELLS: u32 = 2;

/// `WINMAC_CONSERVATIVE_RASTER`'s rule.
fn parse(text: &str) -> u32 {
    text.split(',').fold(0, |all, word| {
        all | match word.trim() {
            "1" => THIN | CELLS,
            "wires" => THIN,
            "cells" => CELLS,
            _ => 0,
        }
    })
}

/// What was asked for while the title runs; [`ENVIRONMENT`]: what the environment says.
static ASKED: AtomicU32 = AtomicU32::new(ENVIRONMENT);
const ENVIRONMENT: u32 = u32::MAX;

fn wanted() -> u32 {
    static SAID: OnceLock<u32> = OnceLock::new();
    match ASKED.load(Relaxed) {
        ENVIRONMENT => *SAID.get_or_init(|| std::env::var("WINMAC_CONSERVATIVE_RASTER").map_or(0, |v| parse(&v))),
        v => v,
    }
}

/// Asks for the parts in `value` (1 wires, 2 cells, 3 both, 0 none) from the next draw recorded on; `None`: what the
/// environment says. From any thread: a frame under way may have both for once, which harms nothing.
pub fn ask(value: Option<u32>) {
    ASKED.store(value.map_or(ENVIRONMENT, |v| v & (THIN | CELLS)), Relaxed);
}

/// The parts that are on now, as [`ask`] takes them.
pub fn now() -> u32 {
    wanted()
}

/// Whether draws of kind `t` are drawn again now.
#[inline]
pub(crate) fn on(t: Touched) -> bool {
    match t {
        Touched::No => false,
        Touched::Thin => wanted() & THIN != 0,
        Touched::Cells => wanted() & CELLS != 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const WIRE: Asked = Asked { triangles: true, targets: 4, depth: true, blends: false, stencil_twice: true, writes: false, pixel: true };
    const LIGHT: Asked = Asked { triangles: true, targets: 0, depth: false, blends: false, stencil_twice: true, writes: true, pixel: true };

    #[test]
    fn only_what_sorts_into_cells_goes_side_by_side() {
        let all = [Touched::No, Touched::Thin, Touched::Cells];
        assert_eq!(all.map(|t| apart(t, false, || false)), [false, false, true]);
        assert_eq!(all.map(|t| apart(t, true, || false)), [false; 3]);
        assert_eq!(all.map(|t| apart(t, false, || true)), [false; 3]);
    }

    #[test]
    fn wires_and_light_cells_are_told_apart() {
        assert_eq!(kind(WIRE), Touched::Thin);
        assert_eq!(kind(Asked { targets: 0, ..WIRE }), Touched::Thin);
        assert_eq!(kind(LIGHT), Touched::Cells);
        assert_eq!(kind(Asked { depth: true, ..LIGHT }), Touched::Cells);
        // The title's own: its lights write a view of a table, which its programs' notes do not say. A shadow map without a
        // pixel program is a wire's, and with no target at all and no pixel program there is nothing to draw.
        assert_eq!(kind(Asked { writes: false, ..LIGHT }), Touched::Cells);
        assert_eq!(kind(Asked { targets: 0, pixel: false, ..WIRE }), Touched::Thin);
        assert_eq!(kind(Asked { writes: false, pixel: false, ..LIGHT }), Touched::No);
    }

    #[test]
    fn what_may_not_be_drawn_twice_is_left_alone() {
        for a in [WIRE, LIGHT] {
            assert_eq!(kind(Asked { triangles: false, ..a }), Touched::No);
            assert_eq!(kind(Asked { blends: true, ..a }), Touched::No);
            assert_eq!(kind(Asked { stencil_twice: false, ..a }), Touched::No);
        }
        // Colours and memory at once; a picture without depth.
        assert_eq!(kind(Asked { writes: true, ..WIRE }), Touched::No);
        assert_eq!(kind(Asked { depth: false, ..WIRE }), Touched::No);
    }

    #[test]
    fn the_switch_names_its_parts() {
        assert_eq!(["", "0", "off", "wires", "cells", "wires, cells", "1"].map(parse), [0, 0, 0, THIN, CELLS, THIN | CELLS, THIN | CELLS]);
    }

    #[test]
    fn it_can_be_asked_for_while_the_title_runs() {
        for v in [0, 1, 2, 3] {
            ask(Some(v));
            assert_eq!((now(), on(Touched::Thin), on(Touched::Cells), on(Touched::No)), (v, v & 1 != 0, v & 2 != 0, false));
        }
        ask(None);
        assert_eq!(now(), std::env::var("WINMAC_CONSERVATIVE_RASTER").map_or(0, |v| parse(&v)));
    }

    /// A straight edge at any slant: a cell it touches has its centre inside the shape moved to one of the corners.
    #[test]
    fn the_corners_reach_every_cell_a_straight_edge_touches() {
        for step in 0..360 {
            let (ny, nx) = (step as f32).to_radians().sin_cos();
            // The shape is all of `n * p <= d`; the cell is the unit square around the origin, its corner nearest the shape at -reach.
            let reach = 0.5 * (nx.abs() + ny.abs());
            for d in [-reach + 0.003, -0.25 * reach, 0.0, 0.5] {
                assert!(CORNERS.iter().any(|(x, y)| -(nx * x + ny * y) <= d), "slant {step}, distance {d}");
            }
            assert!(CORNERS.iter().all(|(x, y)| -(nx * x + ny * y) > -reach - 0.003), "slant {step}: too far");
        }
    }
}
