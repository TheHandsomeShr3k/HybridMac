//! SILK layer, the speech half of Opus (RFC 6716 §4.3 decoder). Module names
//! mirror the reference C files so the two can be diffed against each other.

pub(crate) mod cng;
pub(crate) mod dec_api;
pub(crate) mod decode_core;
pub(crate) mod decode_frame;
pub(crate) mod decode_indices;
pub(crate) mod decode_parameters;
pub(crate) mod decode_pulses;
pub(crate) mod decoder_structs;
pub(crate) mod define;
pub(crate) mod gain_quant;
pub(crate) mod init_decoder;
pub(crate) mod lpc_analysis;
pub(crate) mod lpc_fit;
pub(crate) mod macros;
pub(crate) mod nlsf;
pub(crate) mod nlsf_decode;
pub(crate) mod nlsf_unpack;
pub(crate) mod plc;
pub(crate) mod resampler;
pub(crate) mod sigproc_fix;
pub(crate) mod stereo;
pub(crate) mod structs;
pub(crate) mod tables;
pub(crate) mod tables_nlsf;

use define::{MAX_FRAME_LENGTH, MAX_LPC_ORDER, MAX_SUB_FRAME_LENGTH};

/// What a SILK frame is worked out in; a frame reads nothing in it that it did
/// not write.
pub(crate) struct SilkScratch {
    channel: ChannelScratch,
    side: [i16; MAX_FRAME_LENGTH],
    /// Mid and side behind their two samples of history, then left and right,
    /// one sample further to the front each.
    pub(crate) left_right: [[i16; MAX_FRAME_LENGTH + 2]; 2],
}

/// The part one channel's frame needs.
pub(crate) struct ChannelScratch {
    pulses: [i16; MAX_FRAME_LENGTH],
    /// The long-term predictor's history and the frame behind it.
    s_ltp_q15: [i32; 2 * MAX_FRAME_LENGTH],
    s_ltp: [i16; MAX_FRAME_LENGTH],
    s_lpc_q14: [i32; MAX_SUB_FRAME_LENGTH + MAX_LPC_ORDER],
    res_q14: [i32; MAX_SUB_FRAME_LENGTH],
}

impl SilkScratch {
    pub(crate) const fn new() -> Self {
        Self {
            channel: ChannelScratch {
                pulses: [0; MAX_FRAME_LENGTH],
                s_ltp_q15: [0; 2 * MAX_FRAME_LENGTH],
                s_ltp: [0; MAX_FRAME_LENGTH],
                s_lpc_q14: [0; MAX_SUB_FRAME_LENGTH + MAX_LPC_ORDER],
                res_q14: [0; MAX_SUB_FRAME_LENGTH],
            },
            side: [0; MAX_FRAME_LENGTH],
            left_right: [[0; MAX_FRAME_LENGTH + 2]; 2],
        }
    }
}
