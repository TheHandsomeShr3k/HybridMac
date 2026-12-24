//! mac: `2^x` for ARM64 with the bits Wine's C library has for x86-64, which
//! is what the decoder gets there: the function's argument is any gain of a
//! stream, so no table can hold its values, and Apple's own rounds the other
//! way for one argument in some hundred.
//!
//! The shape is the usual one, a power of the 32nd root of two times a cubic
//! in what is left. The three coefficients were found from the results alone:
//! each result says between which two values the cubic times the root must
//! lie, and they are the point farthest from all of those bounds. That this
//! gives every bit is not proven by that but by going through all 2^32
//! arguments (tools/macos/kerne/pruefung/libm.rs).

/// `2^(i/32)`, rounded.
const ROOTS: [u64; 32] = [
    0x3ff0000000000000, 0x3ff059b0d3158574, 0x3ff0b5586cf9890f, 0x3ff11301d0125b51,
    0x3ff172b83c7d517b, 0x3ff1d4873168b9aa, 0x3ff2387a6e756238, 0x3ff29e9df51fdee1,
    0x3ff306fe0a31b715, 0x3ff371a7373aa9cb, 0x3ff3dea64c123422, 0x3ff44e086061892d,
    0x3ff4bfdad5362a27, 0x3ff5342b569d4f82, 0x3ff5ab07dd485429, 0x3ff6247eb03a5585,
    0x3ff6a09e667f3bcd, 0x3ff71f75e8ec5f74, 0x3ff7a11473eb0187, 0x3ff82589994cce13,
    0x3ff8ace5422aa0db, 0x3ff93737b0cdc5e5, 0x3ff9c49182a3f090, 0x3ffa5503b23e255d,
    0x3ffae89f995ad3ad, 0x3ffb7f76f2fb5e47, 0x3ffc199bdd85529c, 0x3ffcb720dcef9069,
    0x3ffd5818dcfba487, 0x3ffdfc97337b9b5f, 0x3ffea4afa2a490da, 0x3fff50765b6e4540,
];
const C1: f64 = f64::from_bits(0x3fe62e42ff0c55ce);
const C2: f64 = f64::from_bits(0x3fcebfce50f41236);
const C3: f64 = f64::from_bits(0x3fac6af84c108140);

#[inline]
pub(crate) fn exp2(x: f32) -> f32 {
    if !(x.abs() < 150.0) {
        return if x.is_nan() {
            x
        } else if x > 0.0 {
            f32::INFINITY
        } else {
            0.0
        };
    }
    let x = f64::from(x);
    let k = (x * 32.0).round_ties_even();
    let r = x - k * (1.0 / 32.0);
    let k = k as i64;
    let scale = f64::from_bits(ROOTS[(k & 31) as usize].wrapping_add(((k >> 5) as u64) << 52));
    (((C3 * r + C2) * (r * r) + (C1 * r + 1.0)) * scale) as f32
}
