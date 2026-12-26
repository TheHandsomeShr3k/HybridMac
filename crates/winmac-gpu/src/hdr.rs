//! mac (`WINMAC_HDR=1`, off unless set): HDR output on the native Metal
//! backend.
//!
//! The title asks once at its start whether the display shows HDR
//! (`XDisplayTryEnableHdrMode`, `winmac_hle::modules::display`). Without the
//! switch it hears no, as it always did. With it the bridge answers
//! ([`enable`]): it knows the screen the game's window is on and what frame
//! generation does, and names the brightest the title may draw. It also holds
//! the rest: the window's layer, the one fitting to the screen and the blending
//! of the interface in light (tools/metal/bridge/hdr.h).
//!
//! What is left here is which of the title's planes hold PQ codes ([`pq`]):
//! the title heard yes, the plane has 10 bits a colour, and its description
//! does not call it an SDR one ([`colours`]). So a title that heard yes and
//! goes back to SDR is shown in SDR, whatever its planes are made of. The first
//! planes of each kind are described in the log, with the numbers the title
//! hands over beside them.
//!
//! The rules are plain std, so their tests run everywhere.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};

/// The title was told yes. It stays so: a later no only means that it may go
/// back to SDR, which its planes then show.
static TOLD: AtomicBool = AtomicBool::new(false);

/// Whether the switch is on.
pub fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| crate::switch::on("WINMAC_HDR"))
}

/// Whether the title draws HDR as far as it was told.
pub fn told() -> bool {
    TOLD.load(Ordering::Relaxed)
}

/// What the display shows, in nits, for a title that asks for HDR: the
/// darkest, the brightest, and the brightest over the whole of it. The first is
/// the usual value of the public documentation of `XDisplayHdrModeInfo`, which
/// also has the last two alike. `None`: SDR, as without the switch.
pub fn enable() -> Option<[f32; 3]> {
    if !on() {
        return None;
    }
    #[cfg(windows)]
    let peak = if crate::metal::on() {
        crate::metal::metal().and_then(|m| m.hdr_peak())
    } else {
        None
    };
    #[cfg(not(windows))]
    let peak: Option<u64> = None;
    let peak = peak? as f32;
    TOLD.store(true, Ordering::Relaxed);
    Some([0.01, peak, peak])
}

/// R10G10B10A2, typeless and UNORM.
fn ten_bits(format: Option<u32>) -> bool {
    matches!(format, Some(23 | 24))
}

/// How long the description of one plane is, and where in it the number of its
/// colours stands. No documentation says so for us, both are read off the lines
/// [`planes`] writes into the log: there the picture of 10 bits has a 12 and the
/// interface of 8 bits a 0, which the public `DXGI_COLOR_SPACE_TYPE` calls PQ
/// with the colours of BT.2020 and ordinary sRGB.
const PLANE: usize = 0x48;
const COLOURS_AT: usize = 0x28;

/// One of the title's planes: its DXGI format, and the number of its colours.
type Said = (Option<u32>, Option<u32>);

/// The number of the colours of each of the `count` planes in `described`. The
/// planes of one present begin with the same frame token: where that is not so,
/// the description is not the one known, and none of its numbers is taken.
fn colours(described: &[u8], count: usize) -> Vec<Option<u32>> {
    let planes: Vec<&[u8]> = described.chunks_exact(PLANE).take(count).collect();
    if planes.len() < count || planes.iter().any(|p| p[..8] != planes[0][..8]) {
        return vec![None; count];
    }
    let number = |p: &&[u8]| p[COLOURS_AT..].first_chunk::<4>().map(|b| u32::from_le_bytes(*b));
    planes.iter().map(number).collect()
}

/// Whether a plane holds PQ codes. 0 and 17 are the SDR colours, those of
/// BT.709 and of BT.2020; a plane that says anything else goes by its 10 bits.
fn pq(told: bool, (format, colours): Said) -> bool {
    told && ten_bits(format) && !matches!(colours, Some(0 | 17))
}

/// Which of the title's planes is the picture: with HDR the only one of 10 bits
/// a colour, or of several the only one in PQ. The title hands its planes over
/// the other way round then, the interface first (seen in the game). `None`:
/// this rule has nothing to say, and the usual one holds.
fn picture_of(told: bool, planes: &[Said]) -> Option<usize> {
    let only = |is: fn(Said) -> bool| {
        let mut all = planes.iter().enumerate().filter(|(_, p)| told && is(**p)).map(|(i, _)| i);
        all.next().filter(|_| all.next().is_none())
    };
    only(|(format, _)| ten_bits(format)).or_else(|| only(|p| pq(true, p)))
}

/// What the title says of the planes of a present, each with its resources, in
/// the bytes at `described`.
#[cfg(windows)]
fn said(described: *const u8, planes: &[Vec<crate::object::This>]) -> (Vec<Kind>, Vec<Said>, Vec<u8>) {
    let kinds: Vec<Kind> = planes.iter().map(|p| p.first().and_then(|&r| crate::resource::texture_kind(r))).collect();
    let mut bytes = vec![0u8; planes.len() * PLANE];
    if !crate::host::read_into(described, &mut bytes) {
        bytes.clear();
    }
    let said = kinds.iter().map(|k| k.map(|(_, _, format)| format)).zip(colours(&bytes, planes.len())).collect();
    (kinds, said, bytes)
}
/// A plane's width, height and DXGI format.
#[cfg(windows)]
type Kind = Option<(u64, u32, u32)>;

/// [`picture_of`] the planes of a present.
#[cfg(windows)]
pub(crate) fn picture(described: *const u8, planes: &[Vec<crate::object::This>]) -> Option<usize> {
    if !told() {
        return None;
    }
    picture_of(true, &said(described, planes).1)
}

/// Which planes hold PQ codes, for the bridge: 1 the picture, 2 the interface
/// over it.
fn marks(told: bool, picture: Said, interface: Said) -> u64 {
    u64::from(pq(told, picture)) | u64::from(pq(told, interface)) << 1
}

/// The numbers of `bytes` that are not 0, each with its place.
#[cfg(any(windows, test))]
fn numbers(bytes: &[u8]) -> String {
    let words = bytes.as_chunks::<4>().0.iter().enumerate();
    let all: Vec<String> = words
        .map(|(i, w)| (i * 4, u32::from_le_bytes(*w)))
        .filter(|&(_, v)| v != 0)
        .map(|(at, v)| format!("{at:#x}={v:#x}"))
        .collect();
    all.join(" ")
}

/// [`marks`] of the planes of a present, of which `shown` is the picture, and a
/// line in the log whenever they change. 0 without the switch.
#[cfg(windows)]
pub(crate) fn planes(frame: u64, described: *const u8, planes: &[Vec<crate::object::This>], shown: usize) -> u64 {
    use std::sync::Mutex;
    static LAST: Mutex<(u32, Vec<(Kind, Said)>)> = Mutex::new((0, Vec::new()));
    if !on() {
        return 0;
    }
    let (kinds, said, bytes) = said(described, planes);
    // Of more than two planes none is laid over the picture.
    let two: Vec<(Kind, Said)> = [Some(shown), (planes.len() == 2).then(|| 1 - shown)]
        .into_iter()
        .map(|i| i.and_then(|i| Some((*kinds.get(i)?, *said.get(i)?))).unwrap_or_default())
        .collect();
    let marks = marks(told(), two[0].1, two[1].1);
    let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
    if last.1 != two && last.0 < 24 {
        // Under this name every level of the starter's log has it.
        tracing::info!(
            target: "winmac_gpu::metal",
            frame,
            told = told(),
            planes = planes.len(),
            picture = ?two[0].0,
            interface = ?two[1].0,
            picture_is = if marks & 1 != 0 { "PQ" } else { "SDR" },
            interface_is = if marks & 2 != 0 { "PQ" } else { "SDR" },
            described = numbers(&bytes),
            "HDR: the title's planes as (width, height, DXGI format), and how it describes them (place=number)"
        );
        *last = (last.0 + 1, two);
    }
    marks
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Planes of 10 and of 8 bits, as the title describes them in HDR and in SDR.
    const PQ: Said = (Some(24), Some(12));
    const TEN: Said = (Some(24), Some(0));
    const EIGHT: Said = (Some(28), Some(0));
    /// Planes with a description that is not the one known.
    const DEEP: Said = (Some(24), None);
    const PLAIN: Said = (Some(28), None);

    #[test]
    fn only_a_title_that_heard_yes_and_draws_in_10_bits_has_pq_planes() {
        for deep in [PQ, DEEP, (Some(23), None)] {
            assert_eq!(marks(true, deep, EIGHT), 1);
            assert_eq!(marks(true, deep, deep), 3);
            assert_eq!(marks(true, deep, (None, None)), 1);
        }
        // The title stays with SDR, or shows a film or a menu in it.
        for picture in [EIGHT, PLAIN, (Some(87), None), (Some(10), None), (None, None)] {
            assert_eq!(marks(true, picture, EIGHT), 0);
        }
        // Without a yes nothing the title shows changes anything.
        for picture in [PQ, DEEP, EIGHT, (None, None)] {
            assert_eq!(marks(false, picture, PQ), 0);
        }
    }

    #[test]
    fn a_plane_of_10_bits_that_is_called_sdr_is_shown_as_sdr() {
        // The title heard yes, and its player switches HDR off: its planes stay what they are, their colours do not.
        assert_eq!(marks(true, TEN, EIGHT), 0);
        assert_eq!(marks(true, (Some(24), Some(17)), EIGHT), 0);
        assert_eq!(picture_of(true, &[EIGHT, TEN]), Some(1));
        // An interface of 10 bits over a picture in PQ, on either side of it.
        assert_eq!(marks(true, PQ, TEN), 1);
        assert_eq!(picture_of(true, &[TEN, PQ]), Some(1));
        assert_eq!(picture_of(true, &[PQ, TEN]), Some(0));
    }

    #[test]
    fn with_hdr_the_plane_of_10_bits_is_the_picture_wherever_it_stands() {
        for (deep, plain) in [(PQ, EIGHT), (DEEP, PLAIN)] {
            assert_eq!(picture_of(true, &[plain, deep]), Some(1));
            assert_eq!(picture_of(true, &[deep, plain]), Some(0));
            assert_eq!(picture_of(true, &[deep]), Some(0));
            assert_eq!(picture_of(false, &[plain, deep]), None);
        }
        // No interface at the moment, and its place is empty.
        assert_eq!(picture_of(true, &[(None, Some(0)), PQ]), Some(1));
        assert_eq!(marks(true, PQ, (None, Some(0))), 1);
        // Nothing to tell them apart by, or SDR: the usual rule.
        for planes in [&[PQ, PQ][..], &[DEEP, DEEP], &[EIGHT, EIGHT], &[EIGHT], &[(None, None), EIGHT], &[]] {
            assert_eq!(picture_of(true, planes), None);
        }
    }

    #[test]
    fn a_plane_says_its_colours_where_the_log_showed_them() {
        let mut two = [0u8; 2 * PLANE];
        (two[0], two[PLANE]) = (7, 7);
        two[PLANE + COLOURS_AT] = 12;
        assert_eq!(colours(&two, 2), [Some(0), Some(12)]);
        assert_eq!(colours(&two[..PLANE], 1), [Some(0)]);
        // The second plane does not begin where it should, or nothing could be read.
        two[PLANE] = 8;
        assert_eq!(colours(&two, 2), [None, None]);
        assert_eq!(colours(&[], 2), [None, None]);
        assert_eq!(colours(&[], 0), []);
    }

    #[test]
    fn off_unless_asked_for() {
        assert_eq!(enable(), None);
        assert!(!told());
    }

    #[test]
    fn a_description_is_told_by_its_numbers() {
        let mut bytes = [0u8; 18];
        bytes[4] = 12;
        bytes[13] = 1;
        bytes[16] = 9;
        assert_eq!(numbers(&bytes), "0x4=0xc 0xc=0x100");
        assert_eq!(numbers(&[]), "");
    }
}
