//! Shorter rounding sequences for normalized loads and binary16 results.
//! Keep the floating operations free of reassociation and relaxed precision.

use super::{Bin, Cast, Lower, V, pred};

/// Divide 2^23 by the format's denominator once, at translation time.
/// The integral quotient uses at most 24 - width significant bits, so
/// multiplying it by any width-bit code is exact in binary32. The second
/// constant supplies just the remainder, including for widths 11 and 12.
fn reciprocal_parts(width: u32) -> (f32, f32) {
    const GRID: u32 = 1 << 23;
    let d = (1 << width) - 1;
    let integral = GRID / d;
    let residual = GRID % d;
    let scale = f64::from(GRID);
    (
        (f64::from(integral) / scale) as f32,
        (f64::from(residual) / (scale * f64::from(d))) as f32,
    )
}

impl Lower<'_> {
    /// The caller applies SNORM's sign and saturates endpoints.
    pub(super) fn split_quotient(&mut self, magnitude: V, width: u32) -> V {
        let block = self.cur;
        let code = self.s.m.cast(block, Cast::UiToFp, magnitude, self.s.t.f32);
        if width == 1 {
            return self.as_int(code);
        }
        let (whole, rest) = reciprocal_parts(width);
        let whole = self.s.m.f32(whole.to_bits());
        let rest = self.s.m.f32(rest.to_bits());
        let correction = self.s.m.bin(block, Bin::Mul, code, rest);
        let rounded = self.fmad(code, whole, correction);
        self.as_int(rounded)
    }

    /// For an f16 step of 2^(e-10), add 2^(e+13) in f32. Its 23 fraction
    /// bits then count those steps with nearest-even rounding. The exponent
    /// stays fixed and the count can carry into the next half exponent.
    /// The scale bottoms out at e=-14 for subnormals. Saturating the input
    /// at 65520 rounds all overflows, including infinity, to the same code.
    pub(super) fn half_by_addition(&mut self, input: V) -> V {
        let bits = self.as_int(input);
        let c = self.cur;
        let m = &mut self.s.m;
        let mag_mask = m.i32(0x7fff_ffff);
        let abs = m.bin(c, Bin::And, bits, mag_mask);
        let limit = m.i32(65520.0f32.to_bits());
        let over = m.cmp(c, pred::IUGT, abs, limit);
        let capped = m.select(c, over, limit, abs);

        let e_shift = m.i32(23);
        let exponent = m.bin(c, Bin::LShr, capped, e_shift);
        let floor = m.i32(127 - 14);
        let tiny = m.cmp(c, pred::IULT, exponent, floor);
        let e = m.select(c, tiny, floor, exponent);
        let thirteen = m.i32(13);
        let bias_exponent = m.bin(c, Bin::Add, e, thirteen);
        let bias_bits = m.bin(c, Bin::Shl, bias_exponent, e_shift);
        let value = self.as_float(capped);
        let bias = self.as_float(bias_bits);
        let sum = self.s.m.bin(c, Bin::Add, value, bias);
        let rounded = self.as_int(sum);

        let m = &mut self.s.m;
        let fraction = m.i32(0x007f_ffff);
        let steps = m.bin(c, Bin::And, rounded, fraction);
        let base = m.bin(c, Bin::Sub, e, floor);
        let ten = m.i32(10);
        let base = m.bin(c, Bin::Shl, base, ten);
        let half = m.bin(c, Bin::Add, base, steps);

        // Keep the sign (even on zero) and quiet NaNs with their payload.
        let infinity = m.i32(f32::INFINITY.to_bits());
        let is_nan = m.cmp(c, pred::IUGT, abs, infinity);
        let payload = m.bin(c, Bin::LShr, abs, thirteen);
        let payload_mask = m.i32(0x03ff);
        let payload = m.bin(c, Bin::And, payload, payload_mask);
        let qnan = m.i32(0x7e00);
        let nan = m.bin(c, Bin::Or, payload, qnan);
        let unsigned = m.select(c, is_nan, nan, half);
        let sixteen = m.i32(16);
        let upper = m.bin(c, Bin::LShr, bits, sixteen);
        let sign_mask = m.i32(0x8000);
        let sign = m.bin(c, Bin::And, upper, sign_mask);
        m.bin(c, Bin::Or, unsigned, sign)
    }
}

#[cfg(test)]
mod tests {
    use super::reciprocal_parts;

    #[test]
    fn norm_split_rounds_every_code_with_or_without_contraction() {
        for width in 1..=16 {
            let (whole, rest) = reciprocal_parts(width);
            let max = (1u32 << width) - 1;
            for code in 0..=max {
                let expected = (f64::from(code) / f64::from(max)) as f32;
                let input = code as f32;
                let delta = input * rest;
                for value in [input * whole + delta, input.mul_add(whole, delta)] {
                    assert_eq!(value.to_bits(), expected.to_bits(), "width {width}, code {code}");
                }
            }
        }
    }
}
