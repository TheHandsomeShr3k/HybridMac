//! mac: the title's movies in the shape of a MacBook's whole screen (`WINMAC_PICTURE_ASPECT=20x13`).
//!
//! The movies of its start are 16:9. The title makes each picture of one in a 16:9 texture and lays that over all of the plane
//! of its displays with a single rectangle, so in a higher plane everything in it is too high, by an eighth. Words, menus and
//! the drawings it shows while it loads are made of many small shapes and come out right, so the plane as a whole has to stay
//! as it is. Only that one rectangle is drawn as wide as a 16:9 picture of the plane's height is, and what stands out at both
//! sides is cut off.

use std::sync::OnceLock;

/// D3D's triangle strip: the rectangle has four corners.
const STRIP: u32 = 5;
/// A corner: place (3 numbers), colour, where in the picture (2 numbers).
pub(crate) const CORNER: usize = 24;
/// What is looked at of the title's block of numbers: two matrices, the picture's own and the plane's.
pub(crate) const BLOCK: usize = 128;

fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var("WINMAC_PICTURE_ASPECT").is_ok_and(|v| v == "20x13"))
}

/// Asked at every draw: nearly all end here.
#[inline]
pub(crate) fn may(topology: u32, vertices: u32, instances: u32, first: u32) -> bool {
    vertices == 4 && instances == 1 && first == 0 && topology == STRIP && on()
}

/// For the log, once.
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn say(plane: (u32, u32), picture: (u32, u32), wide: f32) {
    tracing::info!(?plane, ?picture, wide, "picture shape: the title's movies keep theirs, and lose their sides");
}

fn number(bytes: &[u8], at: usize) -> f32 {
    bytes.get(at..at + 4).map_or(f32::NAN, |b| f32::from_le_bytes([b[0], b[1], b[2], b[3]]))
}

/// Where the rectangle with these four `corners` goes in `plane`, as the left side and the width of a viewport as high as the
/// plane. `None`: it is no 16:9 `picture` laid whole over all of a higher plane, and stays as the title wants it.
pub(crate) fn place(plane: (u32, u32), picture: (u32, u32), corners: &[u8], block: &[u8]) -> Option<(f32, f32)> {
    let (w, h) = plane;
    if picture.0 == 0 || picture.0 * 9 != picture.1 * 16 || w == 0 || w * 9 >= h * 16 || corners.len() < 4 * CORNER {
        return None;
    }
    let (wide, high) = (w as f32, h as f32);
    // Its own matrix moves and scales nothing, and the plane's counts in the plane's points.
    let same = |at: usize, is: f32, near: f32| (number(block, at * 4) - is).abs() <= near;
    if !(0..16).all(|i| same(i, if i % 5 == 0 { 1.0 } else { 0.0 }, 1e-6)) || !same(16, 2.0 / wide, 1e-6) || !same(21, 2.0 / high, 1e-6) {
        return None;
    }
    // Each corner of the plane once, with the corner of the picture on the same side.
    let (mut seen, mut turned) = (0u8, None);
    for corner in corners.chunks_exact(CORNER).take(4) {
        let side = |is: f32, far: f32, near: f32| if is.abs() <= near { Some(0u8) } else if (is - far).abs() <= near { Some(1) } else { None };
        let (x, y) = (side(number(corner, 0), wide, 0.5)?, side(number(corner, 4), high, 0.5)?);
        let (u, v) = (side(number(corner, 16), 1.0, 0.001)?, side(number(corner, 20), 1.0, 0.001)?);
        if u != x || *turned.get_or_insert(v ^ y) != v ^ y {
            return None;
        }
        seen |= 1 << (x | y << 1);
    }
    let whole = high * 16.0 / 9.0;
    (seen == 15).then_some(((wide - whole) / 2.0, whole))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bytes(numbers: &[f32]) -> Vec<u8> {
        numbers.iter().flat_map(|n| n.to_le_bytes()).collect()
    }

    /// As the title was seen to draw a movie: corners of 0 and the plane's size, the picture upside down.
    fn corners(w: f32, h: f32) -> Vec<u8> {
        bytes(&[0., 0., 0., 1., 0., 1., 0., h, 0., 1., 0., 0., w, 0., 0., 1., 1., 1., w, h, 0., 1., 1., 0.])
    }

    fn block(w: f32, h: f32) -> Vec<u8> {
        let mut b = vec![0.0f32; 32];
        for i in [0, 5, 10, 15] {
            b[i] = 1.0;
        }
        (b[16], b[21], b[26]) = (2.0 / w, 2.0 / h, -1.0);
        bytes(&b)
    }

    const PLANE: (u32, u32) = (3840, 2496);
    const MOVIE: (u32, u32) = (3840, 2160);

    #[test]
    fn a_movie_over_all_of_the_plane_is_as_wide_as_it_has_to_be() {
        let (left, wide) = place(PLANE, MOVIE, &corners(3840., 2495.9998), &block(3840., 2496.)).unwrap();
        assert!((wide / 2496.0 - 16.0 / 9.0).abs() < 1e-4);
        assert!((left * 2.0 + wide - 3840.0).abs() < 0.01 && (left + 298.667).abs() < 0.01);
        // In any size of movie, and the right way up.
        assert!(place(PLANE, (1920, 1080), &corners(3840., 2496.), &block(3840., 2496.)).is_some());
        let up = bytes(&[0., 0., 0., 1., 0., 0., 0., 2496., 0., 1., 0., 1., 3840., 0., 0., 1., 1., 0., 3840., 2496., 0., 1., 1., 1.]);
        assert!(place(PLANE, MOVIE, &up, &block(3840., 2496.)).is_some());
    }

    #[test]
    fn everything_else_stays_as_the_title_wants_it() {
        let (c, b) = (corners(3840., 2496.), block(3840., 2496.));
        // A plane of 16:9, a picture that is not, and nothing at all.
        assert!(place((3840, 2160), MOVIE, &corners(3840., 2160.), &block(3840., 2160.)).is_none());
        for picture in [(3840, 2496), (1024, 1024), (2048, 512), (0, 0)] {
            assert!(place(PLANE, picture, &c, &b).is_none());
        }
        // A movie in a part of the plane, or a part of the movie.
        assert!(place(PLANE, MOVIE, &corners(1920., 1080.), &b).is_none());
        assert!(place(PLANE, MOVIE, &corners(3840., 2160.), &b).is_none());
        let mut part = c.clone();
        part[16..20].copy_from_slice(&0.25f32.to_le_bytes());
        assert!(place(PLANE, MOVIE, &part, &b).is_none());
        // Three corners and one twice; mirrored.
        let mut twice = c.clone();
        twice.copy_within(0..CORNER, 3 * CORNER);
        assert!(place(PLANE, MOVIE, &twice, &b).is_none());
        let mirrored = bytes(&[0., 0., 0., 1., 1., 1., 0., 2496., 0., 1., 1., 0., 3840., 0., 0., 1., 0., 1., 3840., 2496., 0., 1., 0., 0.]);
        assert!(place(PLANE, MOVIE, &mirrored, &b).is_none());
        // Moved or made smaller by its matrix; another plane's numbers; fewer bytes than that.
        for (at, n) in [(0, 0.5f32), (12, 0.1), (3, 0.1)] {
            let mut moved = b.clone();
            moved[at * 4..at * 4 + 4].copy_from_slice(&n.to_le_bytes());
            assert!(place(PLANE, MOVIE, &c, &moved).is_none());
        }
        assert!(place(PLANE, MOVIE, &c, &block(1920., 1080.)).is_none());
        assert!(place(PLANE, MOVIE, &c[..90], &b).is_none() && place(PLANE, MOVIE, &c, &b[..40]).is_none() && place(PLANE, MOVIE, &c, &[]).is_none());
    }

    #[test]
    fn only_a_strip_of_four_is_looked_at() {
        // (Without the switch none is.)
        assert!(!may(STRIP, 4, 1, 0) || on());
        assert!(!may(4, 4, 1, 0) && !may(STRIP, 3, 1, 0) && !may(STRIP, 4, 2, 0) && !may(STRIP, 4, 1, 4));
    }
}
