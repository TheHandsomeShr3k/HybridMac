//! Adaptive mid/side stereo on the encoder side (libopus `silk/stereo_LR_to_MS.c`,
//! `stereo_find_predictor.c` and `stereo_quant_pred.c`).
//!
//! SILK does not code left and right. It codes a mid channel plus a *predicted*
//! side channel: two prediction weights, one for a low-passed band and one for a
//! high-passed band, are sent per frame, and only what those weights fail to
//! predict is coded as the side channel. When the weights predict the side
//! signal well enough — an amplitude-panned source, or simply too little bitrate
//! to spare — the side channel is dropped entirely and `mid_only_flag` says so.
//!
//! The decoder half lives in [`crate::opus::silk::decode_indices`]; the two are exact
//! inverses, which is what [`stereo_tests`] checks.

use crate::opus::silk::macros::*;
use crate::opus::silk::tables::SILK_STEREO_PRED_QUANT_Q13;

/// Quantize the two prediction weights and emit the index triples the bitstream
/// carries (libopus `silk_stereo_quant_pred`). `pred_q13` is replaced by the
/// quantized values, with the second subtracted from the first so the caller can
/// apply them directly.
/// Level `j` of the `STEREO_QUANT_SUB_STEPS` sub-steps between prediction-table
/// entries `i` and `i + 1`, in Q13.
///
/// The encoder searches these levels and the decoder reproduces the one the
/// encoder chose, so the two sides must agree exactly — any drift between them
/// corrupts the bitstream silently. Keep this the single definition instead of
/// transcribing the arithmetic on each side. (`stereo_tests::all_levels` is a
/// deliberately independent transcription, and is the oracle for this one.)
#[inline]
pub(crate) fn stereo_pred_level_q13(i: usize, j: i32) -> i32 {
    let low_q13 = SILK_STEREO_PRED_QUANT_Q13[i] as i32;
    // SILK_FIX_CONST(0.5 / STEREO_QUANT_SUB_STEPS, 16) = round(0.1 * 65536)
    let step_q13 = silk_smulwb(SILK_STEREO_PRED_QUANT_Q13[i + 1] as i32 - low_q13, 6554);
    silk_smlabb(low_q13, step_q13, 2 * j + 1)
}
