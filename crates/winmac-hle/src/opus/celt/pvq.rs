#[cfg(any(target_arch = "x86_64", target_arch = "aarch64", target_arch = "arm64ec"))]
use super::have_avx2_fma;
use crate::opus::lanes::F4;
use crate::opus::range_coder::RangeCoder;
use std::sync::atomic::{AtomicU64, Ordering};

pub const CELT_PVQ_U_DATA: [u32; 1272] = [
    1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1,
    1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1,
    1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1,
    1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1,
    1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1,
    1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1,
    1, 3, 5, 7, 9, 11, 13, 15, 17, 19, 21, 23, 25, 27, 29, 31, 33, 35, 37, 39, 41, 43, 45, 47, 49,
    51, 53, 55, 57, 59, 61, 63, 65, 67, 69, 71, 73, 75, 77, 79, 81, 83, 85, 87, 89, 91, 93, 95, 97,
    99, 101, 103, 105, 107, 109, 111, 113, 115, 117, 119, 121, 123, 125, 127, 129, 131, 133, 135,
    137, 139, 141, 143, 145, 147, 149, 151, 153, 155, 157, 159, 161, 163, 165, 167, 169, 171, 173,
    175, 177, 179, 181, 183, 185, 187, 189, 191, 193, 195, 197, 199, 201, 203, 205, 207, 209, 211,
    213, 215, 217, 219, 221, 223, 225, 227, 229, 231, 233, 235, 237, 239, 241, 243, 245, 247, 249,
    251, 253, 255, 257, 259, 261, 263, 265, 267, 269, 271, 273, 275, 277, 279, 281, 283, 285, 287,
    289, 291, 293, 295, 297, 299, 301, 303, 305, 307, 309, 311, 313, 315, 317, 319, 321, 323, 325,
    327, 329, 331, 333, 335, 337, 339, 341, 343, 345, 347, 349, 351, 13, 25, 41, 61, 85, 113, 145,
    181, 221, 265, 313, 365, 421, 481, 545, 613, 685, 761, 841, 925, 1013, 1105, 1201, 1301, 1405,
    1513, 1625, 1741, 1861, 1985, 2113, 2245, 2381, 2521, 2665, 2813, 2965, 3121, 3281, 3445, 3613,
    3785, 3961, 4141, 4325, 4513, 4705, 4901, 5101, 5305, 5513, 5725, 5941, 6161, 6385, 6613, 6845,
    7081, 7321, 7565, 7813, 8065, 8321, 8581, 8845, 9113, 9385, 9661, 9941, 10225, 10513, 10805,
    11101, 11401, 11705, 12013, 12325, 12641, 12961, 13285, 13613, 13945, 14281, 14621, 14965,
    15313, 15665, 16021, 16381, 16745, 17113, 17485, 17861, 18241, 18625, 19013, 19405, 19801,
    20201, 20605, 21013, 21425, 21841, 22261, 22685, 23113, 23545, 23981, 24421, 24865, 25313,
    25765, 26221, 26681, 27145, 27613, 28085, 28561, 29041, 29525, 30013, 30505, 31001, 31501,
    32005, 32513, 33025, 33541, 34061, 34585, 35113, 35645, 36181, 36721, 37265, 37813, 38365,
    38921, 39481, 40045, 40613, 41185, 41761, 42341, 42925, 43513, 44105, 44701, 45301, 45905,
    46513, 47125, 47741, 48361, 48985, 49613, 50245, 50881, 51521, 52165, 52813, 53465, 54121,
    54781, 55445, 56113, 56785, 57461, 58141, 58825, 59513, 60205, 60901, 61601, 63, 129, 231, 377,
    575, 833, 1159, 1561, 2047, 2625, 3303, 4089, 4991, 6017, 7175, 8473, 9919, 11521, 13287,
    15225, 17343, 19649, 22151, 24857, 27775, 30913, 34279, 37881, 41727, 45825, 50183, 54809,
    59711, 64897, 70375, 76153, 82239, 88641, 95367, 102425, 109823, 117569, 125671, 134137,
    142975, 152193, 161799, 171801, 182207, 193025, 204263, 215929, 228031, 240577, 253575, 267033,
    280959, 295361, 310247, 325625, 341503, 357889, 374791, 392217, 410175, 428673, 447719, 467321,
    487487, 508225, 529543, 551449, 573951, 597057, 620775, 645113, 670079, 695681, 721927, 748825,
    776383, 804609, 833511, 863097, 893375, 924353, 956039, 988441, 1021567, 1055425, 1090023,
    1125369, 1161471, 1198337, 1235975, 1274393, 1313599, 1353601, 1394407, 1436025, 1478463,
    1521729, 1565831, 1610777, 1656575, 1703233, 1750759, 1799161, 1848447, 1898625, 1949703,
    2001689, 2054591, 2108417, 2163175, 2218873, 2275519, 2333121, 2391687, 2451225, 2511743,
    2573249, 2635751, 2699257, 2763775, 2829313, 2895879, 2963481, 3032127, 3101825, 3172583,
    3244409, 3317311, 3391297, 3466375, 3542553, 3619839, 3698241, 3777767, 3858425, 3940223,
    4023169, 4107271, 4192537, 4278975, 4366593, 4455399, 4545401, 4636607, 4729025, 4822663,
    4917529, 5013631, 5110977, 5209575, 5309433, 5410559, 5512961, 5616647, 5721625, 5827903,
    5935489, 6044391, 6154617, 6266175, 6379073, 6493319, 6608921, 6725887, 6844225, 6963943,
    7085049, 7207551, 321, 681, 1289, 2241, 3649, 5641, 8361, 11969, 16641, 22569, 29961, 39041,
    50049, 63241, 78889, 97281, 118721, 143529, 172041, 204609, 241601, 283401, 330409, 383041,
    441729, 506921, 579081, 658689, 746241, 842249, 947241, 1061761, 1186369, 1321641, 1468169,
    1626561, 1797441, 1981449, 2179241, 2391489, 2618881, 2862121, 3121929, 3399041, 3694209,
    4008201, 4341801, 4695809, 5071041, 5468329, 5888521, 6332481, 6801089, 7295241, 7815849,
    8363841, 8940161, 9545769, 10181641, 10848769, 11548161, 12280841, 13047849, 13850241,
    14689089, 15565481, 16480521, 17435329, 18431041, 19468809, 20549801, 21675201, 22846209,
    24064041, 25329929, 26645121, 28010881, 29428489, 30899241, 32424449, 34005441, 35643561,
    37340169, 39096641, 40914369, 42794761, 44739241, 46749249, 48826241, 50971689, 53187081,
    55473921, 57833729, 60268041, 62778409, 65366401, 68033601, 70781609, 73612041, 76526529,
    79526721, 82614281, 85790889, 89058241, 92418049, 95872041, 99421961, 103069569, 106816641,
    110664969, 114616361, 118672641, 122835649, 127107241, 131489289, 135983681, 140592321,
    145317129, 150160041, 155123009, 160208001, 165417001, 170752009, 176215041, 181808129,
    187533321, 193392681, 199388289, 205522241, 211796649, 218213641, 224775361, 231483969,
    238341641, 245350569, 252512961, 259831041, 267307049, 274943241, 282741889, 290705281,
    298835721, 307135529, 315607041, 324252609, 333074601, 342075401, 351257409, 360623041,
    370174729, 379914921, 389846081, 399970689, 410291241, 420810249, 431530241, 442453761,
    453583369, 464921641, 476471169, 488234561, 500214441, 512413449, 524834241, 537479489,
    550351881, 563454121, 576788929, 590359041, 604167209, 618216201, 632508801, 1683, 3653, 7183,
    13073, 22363, 36365, 56695, 85305, 124515, 177045, 246047, 335137, 448427, 590557, 766727,
    982729, 1244979, 1560549, 1937199, 2383409, 2908411, 3522221, 4235671, 5060441, 6009091,
    7095093, 8332863, 9737793, 11326283, 13115773, 15124775, 17372905, 19880915, 22670725,
    25765455, 29189457, 32968347, 37129037, 41699767, 46710137, 52191139, 58175189, 64696159,
    71789409, 79491819, 87841821, 96879431, 106646281, 117185651, 128542501, 140763503, 153897073,
    167993403, 183104493, 199284183, 216588185, 235074115, 254801525, 275831935, 298228865,
    322057867, 347386557, 374284647, 402823977, 433078547, 465124549, 499040399, 534906769,
    572806619, 612825229, 655050231, 699571641, 746481891, 795875861, 847850911, 902506913,
    959946283, 1020274013, 1083597703, 1150027593, 1219676595, 1292660325, 1369097135, 1449108145,
    1532817275, 1620351277, 1711839767, 1807415257, 1907213187, 2011371957, 2120032959, 8989,
    19825, 40081, 75517, 134245, 227305, 369305, 579125, 880685, 1303777, 1884961, 2668525,
    3707509, 5064793, 6814249, 9041957, 11847485, 15345233, 19665841, 24957661, 31388293, 39146185,
    48442297, 59511829, 72616013, 88043969, 106114625, 127178701, 151620757, 179861305, 212358985,
    249612805, 292164445, 340600625, 395555537, 457713341, 527810725, 606639529, 695049433,
    793950709, 904317037, 1027188385, 1163673953, 1314955181, 1482288821, 1667010073, 1870535785,
    2094367717, 48639, 108545, 224143, 433905, 795455, 1392065, 2340495, 3800305, 5984767, 9173505,
    13726991, 20103025, 28875327, 40754369, 56610575, 77500017, 104692735, 139703809, 184327311,
    240673265, 311207743, 398796225, 506750351, 638878193, 799538175, 993696769, 1226990095,
    1505789553, 1837271615, 2229491905, 265729, 598417, 1256465, 2485825, 4673345, 8405905,
    14546705, 24331777, 39490049, 62390545, 96220561, 145198913, 214828609, 312193553, 446304145,
    628496897, 872893441, 1196924561, 1621925137, 2173806145, 1462563, 3317445, 7059735, 14218905,
    27298155, 50250765, 89129247, 152951073, 254831667, 413442773, 654862247, 1014889769,
    1541911931, 2300409629, 3375210671, 8097453, 18474633, 39753273, 81270333, 158819253,
    298199265, 540279585, 948062325, 1616336765, 45046719, 103274625, 224298231, 464387817,
    921406335, 1759885185, 3248227095, 251595969, 579168825, 1267854873, 2653649025, 1409933619,
];

const CELT_PVQ_U_ROW: [u32; 15] = [
    0, 176, 351, 525, 698, 870, 1041, 1131, 1178, 1207, 1226, 1240, 1248, 1254, 1257,
];

#[inline(always)]
pub fn celt_pvq_u_lookup(n: u32, k: u32) -> u32 {
    let r = n.min(k) as usize;
    let c = n.max(k) as usize;

    if r >= CELT_PVQ_U_ROW.len() {
        return compute_u(n, k);
    }
    // Both indices are bounds-checked on the lines above, so the compiler
    // folds the indexing checks away and the table reads need no `unsafe`.
    let row_base = CELT_PVQ_U_ROW[r];
    let idx = row_base as usize + c;
    if idx >= CELT_PVQ_U_DATA.len() {
        return compute_u(n, k);
    }
    CELT_PVQ_U_DATA[idx]
}

const MAX_PVQ_K: usize = 128;
const MAX_PVQ_U: usize = MAX_PVQ_K + 2;
pub const MAX_PVQ_N: usize = 352;

fn compute_u(n: u32, k: u32) -> u32 {
    if n == 0 {
        return if k == 0 { 1 } else { 0 };
    }
    if n == 1 {
        return 1;
    }
    let mut u = [0u32; MAX_PVQ_U];
    u[0] = 0;
    u[1] = 1;
    for ki in 2..=(k + 1) as usize {
        u[ki] = (ki as u32 * 2).wrapping_sub(1);
    }
    let mut curr_n = n;
    while curr_n > 2 {
        unext(&mut u[1..], (k + 1) as usize, 1);
        curr_n -= 1;
    }
    u[k as usize]
}

#[inline(always)]
pub fn celt_pvq_v(n: u32, k: u32) -> u32 {
    celt_pvq_u_lookup(n, k).wrapping_add(celt_pvq_u_lookup(n, k + 1))
}

fn unext(u: &mut [u32], len: usize, mut u0: u32) {
    let mut j = 1;
    while j < len {
        let u1 = u[j].wrapping_add(u[j - 1]).wrapping_add(u0);
        u[j - 1] = u0;
        u0 = u1;
        j += 1;
    }
    u[j - 1] = u0;
}

/// Where each row of [`CELT_PVQ_U_DATA`] ends.
const CELT_PVQ_U_END: [u32; 15] = {
    let mut end = [CELT_PVQ_U_DATA.len() as u32; 15];
    let mut row = 0;
    while row < 14 {
        // Row `r` begins with column `r`.
        end[row] = CELT_PVQ_U_ROW[row + 1] + row as u32 + 1;
        row += 1;
    }
    end
};

/// Number `i` of the vectors of `n` whole numbers whose sizes add up to `k`,
/// into `y` (libopus `cwrsi`).
///
/// What [`cwrsi_by_lookup`] does, in fewer steps: which row of the table has
/// `U(n, k)` depends on whether fewer numbers are left or fewer units. As long
/// as the numbers are zero, and most are, the two rows to read stay the same,
/// and once no unit is left all the others are zero.
#[inline(always)]
fn cwrsi(n: u32, k: u32, mut i: u32, y: &mut [i32]) {
    debug_assert!(k > 0, "cwrsi: k must be > 0");
    const U: &[u32; 1272] = &CELT_PVQ_U_DATA;
    let row = |k: usize| CELT_PVQ_U_ROW[k] as usize;
    let (mut n, mut k) = (n as usize, k as usize);
    // `n` and `k` only get smaller, and the rows get longer the smaller they
    // are: if the table has what the first number needs, it has all.
    let (short, long) = (n.min(k + 1), n.max(k + 1));
    if n < 2 || short >= 15 || row(short) + long >= CELT_PVQ_U_END[short] as usize {
        return cwrsi_by_lookup(n as u32, k as u32, i, y);
    }
    let y = &mut y[..n];
    let mut at = 0;
    'numbers: while n > 2 {
        let (before, mut p, minus);
        if k >= n {
            let of_n = &U[row(n)..];
            let negative = of_n[k + 1];
            minus = -i32::from(i >= negative);
            i -= negative & minus as u32;
            before = k;
            if of_n[n] > i {
                k = n - 1;
                p = U[row(k) + n];
                while p > i {
                    k -= 1;
                    p = U[row(k) + n];
                }
            } else {
                p = of_n[k];
                while p > i {
                    k -= 1;
                    p = of_n[k];
                }
            }
        } else {
            if k == 0 {
                y[at..].fill(0);
                return;
            }
            let (of_k, of_next) = (&U[row(k)..], &U[row(k + 1)..]);
            let negative = loop {
                let (zero, negative) = (of_k[n], of_next[n]);
                let rest = i.wrapping_sub(zero);
                if rest >= negative - zero {
                    break negative;
                }
                i = rest;
                y[at] = 0;
                at += 1;
                n -= 1;
                if n <= k.max(2) {
                    continue 'numbers;
                }
            };
            minus = -i32::from(i >= negative);
            i -= negative & minus as u32;
            before = k;
            k -= 1;
            p = U[row(k) + n];
            while p > i {
                k -= 1;
                p = U[row(k) + n];
            }
        }
        i -= p;
        y[at] = ((before - k) as i32 + minus) ^ minus;
        at += 1;
        n -= 1;
    }
    cwrsi_last_two(k as i32, i, &mut y[at..]);
}

/// Any `n` and `k`, also what the table does not have.
#[cold]
#[inline(never)]
fn cwrsi_by_lookup(n: u32, k: u32, mut i: u32, y: &mut [i32]) {
    debug_assert!(k > 0, "cwrsi: k must be > 0");

    if n == 1 {
        let s = -(i as i32);
        y[0] = ((k as i32) + s) ^ s;
        return;
    }

    let mut curr_n = n;

    let mut curr_k = k as i32;
    let mut j = 0usize;

    while curr_n > 2 {
        if curr_k >= curr_n as i32 {
            let p_kp1 = celt_pvq_u_lookup(curr_n, (curr_k + 1) as u32);
            let s: i32 = if i >= p_kp1 {
                i -= p_kp1;
                -1
            } else {
                0
            };
            let k0 = curr_k;
            let q = celt_pvq_u_lookup(curr_n, curr_n);
            let mut p;
            if q > i {
                curr_k = curr_n as i32;
                loop {
                    curr_k -= 1;
                    p = celt_pvq_u_lookup(curr_n, curr_k.max(0) as u32);
                    if p <= i || curr_k <= 0 {
                        break;
                    }
                }
            } else {
                p = celt_pvq_u_lookup(curr_n, curr_k as u32);
                while p > i && curr_k > 0 {
                    curr_k -= 1;
                    p = celt_pvq_u_lookup(curr_n, curr_k as u32);
                }
            }
            i -= p;
            let val = k0 - curr_k;
            y[j] = (val + s) ^ s;
        } else {
            let p_k = celt_pvq_u_lookup(curr_k as u32, curr_n);
            let p_kp1 = celt_pvq_u_lookup((curr_k + 1) as u32, curr_n);
            if p_k <= i && i < p_kp1 {
                i -= p_k;
                y[j] = 0;
                j += 1;
                curr_n -= 1;
                continue;
            }
            let s: i32 = if i >= p_kp1 {
                i -= p_kp1;
                -1
            } else {
                0
            };
            let k0 = curr_k;

            let mut p;
            loop {
                curr_k -= 1;
                p = celt_pvq_u_lookup(curr_k.max(0) as u32, curr_n);
                if p <= i || curr_k <= 0 {
                    break;
                }
            }
            i -= p;
            let val = k0 - curr_k;
            y[j] = (val + s) ^ s;
        }
        j += 1;
        curr_n -= 1;
    }
    cwrsi_last_two(curr_k, i, &mut y[j..]);
}

/// The last two of them, which need no table.
#[inline(always)]
fn cwrsi_last_two(mut curr_k: i32, mut i: u32, y: &mut [i32]) {
    let p2 = (2u32).wrapping_mul(curr_k as u32).wrapping_add(1);
    let s2: i32 = if i >= p2 {
        i -= p2;
        -1
    } else {
        0
    };
    let k0 = curr_k;
    curr_k = ((i + 1) >> 1) as i32;
    if curr_k > 0 {
        i -= 2 * curr_k as u32 - 1;
    }
    y[0] = ((k0 - curr_k) + s2) ^ s2;

    let s1 = -(i as i32);
    y[1] = (curr_k + s1) ^ s1;
}

#[inline(always)]
pub fn decode_pulses(y: &mut [i32], n: u32, k: u32, rc: &mut RangeCoder) {
    if k == 0 {
        for i in 0..n as usize {
            y[i] = 0;
        }
        return;
    }
    let ft = celt_pvq_v(n, k);
    let fl = rc.dec_uint(ft).min(ft.saturating_sub(1));
    cwrsi(n, k, fl, y);
}

/// Lengths a partition of a band can have, as `length -> 1 + index`: the
/// widths of the bands at the four frame sizes, halved up to four times.
const LENGTHS: ([u8; 177], usize) = {
    let mut index = [0u8; 177];
    let mut count = 0;
    let edges = crate::opus::celt::modes::EBAND_5MS;
    let mut band = 0;
    while band + 1 < edges.len() {
        let width = (edges[band + 1] - edges[band]) as usize;
        let mut lm = 0;
        while lm <= 3 {
            let mut halved = 0;
            while halved <= 4 {
                let length = (width << lm) >> halved;
                if index[length] == 0 {
                    count += 1;
                    index[length] = count as u8;
                }
                halved += 1;
            }
            lm += 1;
        }
        band += 1;
    }
    (index, count)
};

static LENGTH_INDEX: [u8; 177] = LENGTHS.0;

/// The rotation is a function of three small numbers and costs a `cosf` and a
/// `sinf`, for every vector of every band; so each is worked out once and kept,
/// cosine and sine in one word. Zero stands for "not yet": the angle is at most
/// an eighth of a turn, where no cosine is zero.
static ANGLES: [[[AtomicU64; 88]; 3]; LENGTHS.1] =
    [const { [const { [const { AtomicU64::new(0) }; 88] }; 3] }; LENGTHS.1];

const SPREAD_FACTOR: [i32; 3] = [15, 10, 5];

#[cold]
fn worked_out(length: usize, k: i32, spread: i32) -> (f32, f32) {
    let factor = SPREAD_FACTOR[spread as usize - 1];
    let gain = (length as f32) / (length as f32 + factor as f32 * k as f32);
    let theta = 0.5 * gain * gain;
    (
        (0.5 * std::f32::consts::PI * theta).cos(),
        (0.5 * std::f32::consts::PI * theta).sin(),
    )
}

/// Calls `each` with the place and the numbers of every rotation there is.
fn rotations(mut each: impl FnMut(&AtomicU64, usize, i32, i32)) {
    for (length, &index) in LENGTH_INDEX.iter().enumerate().filter(|(_, index)| **index != 0) {
        for spread in 1..=3 {
            for k in (1..88).take_while(|k| 2 * k < length) {
                each(&ANGLES[index as usize - 1][spread - 1][k], length, k as i32, spread as i32);
            }
        }
    }
}

/// The cosine and the sine of every rotation there is.
pub(crate) fn rotation_values(add: &mut impl FnMut(f32)) {
    rotations(|_, length, k, spread| {
        let (c, s) = angle(length, k, spread);
        add(c);
        add(s);
    });
}

/// Takes the [`rotation_values`] of another build; `false` if they are not
/// these.
pub(crate) fn adopt_rotations(values: &[f32]) -> bool {
    let mut pairs = values.as_chunks::<2>().0.iter();
    let mut enough = values.len() % 2 == 0;
    rotations(|place, _, _, _| match pairs.next() {
        Some([c, s]) => place.store(u64::from(c.to_bits()) | u64::from(s.to_bits()) << 32, Ordering::Relaxed),
        None => enough = false,
    });
    enough && pairs.next().is_none()
}

#[inline(always)]
fn angle(length: usize, k: i32, spread: i32) -> (f32, f32) {
    let index = LENGTH_INDEX.get(length).copied().unwrap_or(0) as usize;
    let place = ANGLES
        .get(index.wrapping_sub(1))
        .and_then(|of_length| of_length[(spread - 1) as usize].get(k as usize));
    let Some(place) = place else {
        return worked_out(length, k, spread);
    };
    let kept = place.load(Ordering::Relaxed);
    if kept != 0 {
        return (
            f32::from_bits(kept as u32),
            f32::from_bits((kept >> 32) as u32),
        );
    }
    let (c, s) = worked_out(length, k, spread);
    place.store(
        u64::from(c.to_bits()) | u64::from(s.to_bits()) << 32,
        Ordering::Relaxed,
    );
    (c, s)
}

/// `exp_rotation1` over neighbours: up through the vector and back down. The
/// value that goes from step to step stays in a register; read back from memory
/// it cost the chain a store and a load a step.
#[inline(always)]
fn rotate_neighbours(x: &mut [f32], c: f32, s: f32) {
    let len = x.len();
    if len < 2 {
        return;
    }
    let mut carried = x[0];
    for i in 0..len - 1 {
        let next = x[i + 1];
        x[i] = c * carried - s * next;
        carried = c * next + s * carried;
    }
    x[len - 1] = carried;
    if len < 3 {
        return;
    }
    // Down from `len - 3`: here it is the upper value that is final and the
    // lower one that goes on.
    let mut upper = x[len - 2];
    for i in (0..len - 2).rev() {
        let lower = x[i];
        x[i + 1] = c * upper + s * lower;
        upper = c * lower - s * upper;
    }
    x[0] = upper;
}

/// `exp_rotation1` over a distance of `stride`: up to `stride` steps do not
/// meet, so four go together where it is four or more.
#[inline(always)]
fn rotate_apart(x: &mut [f32], stride: usize, c: f32, s: f32) {
    let len = x.len();
    let up = len - stride;
    let down = if len >= 2 * stride {
        len - 2 * stride
    } else {
        0
    };
    let step = |x: &mut [f32], i: usize| {
        let (x1, x2) = (x[i], x[i + stride]);
        x[i + stride] = c * x2 + s * x1;
        x[i] = c * x1 - s * x2;
    };
    if stride < 4 {
        for i in 0..up {
            step(x, i);
        }
        for i in (0..down).rev() {
            step(x, i);
        }
        return;
    }
    let (vc, vs) = (F4::all(c), F4::all(s));
    let four = |x: &mut [f32], i: usize| {
        let p = x[i..i + stride + 4].as_mut_ptr();
        // SAFETY: both fours are inside the slice just taken, and they do not
        // overlap, `stride` being four at least.
        unsafe {
            let (x1, x2) = (F4::load(p), F4::load(p.add(stride)));
            vc.mul(x2).add(vs.mul(x1)).store(p.add(stride));
            vc.mul(x1).sub(vs.mul(x2)).store(p);
        }
    };
    let mut i = 0;
    while i + 4 <= up {
        four(x, i);
        i += 4;
    }
    while i < up {
        step(x, i);
        i += 1;
    }
    let mut i = down;
    while i >= 4 {
        i -= 4;
        four(x, i);
    }
    while i > 0 {
        i -= 1;
        step(x, i);
    }
}

/// `exp_rotation` in the decoder's direction.
#[inline(always)]
fn exp_rotation(x: &mut [f32], length: usize, stride: usize, k: i32, spread: i32) {
    if 2 * k >= length as i32 || spread <= 0 || spread > 3 {
        return;
    }
    let (c, s) = angle(length, k, spread);

    let mut stride2 = 0;
    if length >= 8 * stride {
        stride2 = 1;
        while (stride2 * stride2 + stride2) * stride + (stride >> 2) < length {
            stride2 += 1;
        }
    }

    let block = length / stride;
    for x in x[..block * stride].chunks_exact_mut(block) {
        if stride2 != 0 {
            rotate_apart(x, stride2, s, c);
        }
        rotate_neighbours(x, c, s);
    }
}

#[inline(always)]
pub fn extract_collapse_mask(iy: &[i32], n: usize, b: usize) -> u32 {
    if b <= 1 {
        return 1;
    }

    {
        let n0 = n / b;
        let mut collapse_mask = 0u32;
        for i in 0..b {
            let mut tmp = 0i32;
            let base = i * n0;
            for j in 0..n0 {
                tmp |= iy[base + j];
            }
            if tmp != 0 {
                collapse_mask |= 1 << i;
            }
        }
        collapse_mask
    }
}

#[cfg(any(target_arch = "x86_64", target_arch = "aarch64", target_arch = "arm64ec"))]
#[cfg_attr(target_arch = "x86_64", target_feature(enable = "avx2,fma"))]
#[allow(unsafe_op_in_unsafe_fn)]
unsafe fn alg_quant_resynth_avx2(y: &[i32], x: &mut [f32], n: usize, gain: f32) {
    use crate::opus::x86_intrinsics::*;

    // The kernel reads `n` pulses and writes `n` samples; trimming to `n` here
    // is what puts the loads and stores below in bounds.
    let y = &y[..n];
    let x = &mut x[..n];

    let mut acc0 = _mm256_setzero_ps();
    let mut i = 0;

    while i + 8 <= n {
        let yi = _mm256_loadu_si256(y.as_ptr().add(i) as *const __m256i);
        let yf = _mm256_cvtepi32_ps(yi);
        _mm256_storeu_ps(x.as_mut_ptr().add(i), yf);
        acc0 = _mm256_fmadd_ps(yf, yf, acc0);
        i += 8;
    }

    let lo = _mm256_castps256_ps128(acc0);
    let hi = _mm256_extractf128_ps(acc0, 1);
    let s4 = _mm_add_ps(lo, hi);
    let s2 = _mm_add_ps(s4, _mm_movehl_ps(s4, s4));
    let s1 = _mm_add_ss(s2, _mm_shuffle_ps(s2, s2, 1));
    let mut ryy = _mm_cvtss_f32(s1);

    for j in i..n {
        let v = y[j] as f32;
        x[j] = v;
        ryy += v * v;
    }

    let g = gain / (1e-15f32 + ryy).sqrt();
    let vg = _mm256_set1_ps(g);

    i = 0;
    while i + 8 <= n {
        let v = _mm256_loadu_ps(x.as_ptr().add(i));
        _mm256_storeu_ps(x.as_mut_ptr().add(i), _mm256_mul_ps(v, vg));
        i += 8;
    }
    for j in i..n {
        x[j] *= g;
    }
}

#[inline(always)]
fn alg_quant_resynth_scalar(y: &[i32], x: &mut [f32], n: usize, gain: f32) {
    #[cfg(any(target_arch = "x86_64", target_arch = "aarch64", target_arch = "arm64ec"))]
    unsafe {
        if have_avx2_fma() {
            alg_quant_resynth_avx2(y, x, n, gain);
            return;
        }
    }
    let mut ryy = 0.0f32;
    for i in 0..n {
        let v = y[i] as f32;
        x[i] = v;
        ryy += v * v;
    }
    let g = gain / (1e-15 + ryy).sqrt();
    for i in 0..n {
        x[i] *= g;
    }
}

#[inline]
/// `y` is scratch for the pulse vector, at least [`MAX_PVQ_N`] long, which
/// the caller keeps so that it is not made anew for every partition.
pub fn alg_unquant(
    y: &mut [i32],
    x: &mut [f32],
    n: usize,
    k: i32,
    spread: i32,
    stride: usize,
    rc: &mut RangeCoder,
    gain: f32,
) -> u32 {
    decode_pulses(&mut y[..n], n as u32, k as u32, rc);

    let mask = extract_collapse_mask(&y[..n], n, stride);

    alg_quant_resynth_scalar(&y[..n], x, n, gain);

    exp_rotation(x, n, stride, k, spread);

    mask
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every size a partition can have, with every number of units the table
    /// covers: the first and last vectors and many between.
    #[test]
    fn the_vectors_are_the_ones_by_lookup() {
        let mut state = 0x9e37_79b9_7f4a_7c15u64;
        let mut next = || {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state
        };
        let (mut a, mut b) = ([7i32; MAX_PVQ_N], [9i32; MAX_PVQ_N]);
        let (mut books, mut zeros, mut dense) = (0, 0u64, 0);
        for n in 2..=176usize {
            for k in 1..=128u32 {
                let (short, long) = (n.min(k as usize + 1), n.max(k as usize + 1));
                if short >= 15
                    || CELT_PVQ_U_ROW[short] as usize + long >= CELT_PVQ_U_END[short] as usize
                {
                    continue;
                }
                // Those whose count does not fit 32 bits do not exist.
                let u = |k: u32| u64::from(celt_pvq_u_lookup(n as u32, k));
                assert_eq!(u(k) as u32, compute_u(n as u32, k), "U({n}, {k})");
                let count = u(k) + u(k + 1);
                if count > u64::from(u32::MAX) {
                    continue;
                }
                books += 1;
                dense += usize::from(k as usize >= n);
                for round in 0..600 {
                    let i = match round {
                        0..100 => round.min(count - 1),
                        100..200 => count - 1 - (round - 100).min(count - 1),
                        _ => (u128::from(next()) * u128::from(count) >> 64) as u64,
                    } as u32;
                    cwrsi_by_lookup(n as u32, k, i, &mut a);
                    cwrsi(n as u32, k, i, &mut b);
                    assert_eq!(a[..n], b[..n], "n {n} k {k} i {i}");
                    assert_eq!(a[..n].iter().map(|v| v.unsigned_abs()).sum::<u32>(), k);
                    zeros += a[..n].iter().filter(|&&v| v == 0).count() as u64;
                }
            }
        }
        println!("{books} codebooks, {dense} of them with a unit for every number; {zeros} zeros");
        assert!(books > 700 && dense > 200);
    }

    #[test]
    fn no_table_is_needed_beyond_it() {
        let (mut a, mut b) = ([7i32; 40], [9i32; 40]);
        for (n, k) in [(1, 5), (40, 20), (16, 15), (15, 40)] {
            for i in 0..4 {
                cwrsi_by_lookup(n, k, i, &mut a);
                cwrsi(n, k, i, &mut b);
                assert_eq!(a[..n as usize], b[..n as usize]);
            }
        }
    }
}
