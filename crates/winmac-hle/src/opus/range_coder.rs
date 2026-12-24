//! The range decoder (RFC 6716 §4.1), libopus `entdec.c`.

const EC_SYM_BITS: u32 = 8;
const EC_CODE_BITS: u32 = 32;
const EC_SYM_MAX: u32 = (1 << EC_SYM_BITS) - 1;
const EC_CODE_TOP: u32 = 1 << (EC_CODE_BITS - 1);
const EC_CODE_BOT: u32 = EC_CODE_TOP >> EC_SYM_BITS;
const EC_CODE_EXTRA: u32 = (EC_CODE_BITS - 2) % EC_SYM_BITS + 1;
pub const BITRES: i32 = 3;

/// Bits read so far in eighths of a bit, rounded up, for the two CELT sites
/// that ask inside a loop.
macro_rules! tell_frac_inline {
    ($rc:expr) => {{
        static CORRECTION: [u32; 8] = [35733, 38967, 42495, 46340, 50535, 55109, 60097, 65535];
        let nbits = $rc.nbits_total << $crate::opus::range_coder::BITRES;
        let l = 32 - $rc.rng.leading_zeros() as i32;
        let r = $rc.rng >> (l - 16);
        let b = (r >> 12).wrapping_sub(8);

        // `r` is `rng` normalized to [0x8000, 0xFFFF], so `r >> 12` is in
        // [8, 15] and `b` is in [0, 7]. The mask says that to the compiler,
        // which drops the bounds check without a `get_unchecked` to audit.
        let b = b + (r > CORRECTION[(b & 7) as usize]) as u32;
        nbits - (l << 3) - b as i32
    }};
}
pub(crate) use tell_frac_inline;

pub struct RangeCoder<'a> {
    buf: &'a [u8],
    /// Bytes of the frame.
    pub storage: u32,
    end_offs: u32,
    end_window: u32,
    nend_bits: i32,
    pub nbits_total: i32,
    offs: u32,
    pub rng: u32,
    val: u32,
    ext: u32,
    rem: u32,
}

impl<'a> RangeCoder<'a> {
    pub fn new_decoder(data: &'a [u8]) -> Self {
        let mut rc = RangeCoder {
            buf: data,
            storage: data.len() as u32,
            end_offs: 0,
            end_window: 0,
            nend_bits: 0,
            nbits_total: (EC_CODE_BITS + 1
                - ((EC_CODE_BITS - EC_CODE_EXTRA) / EC_SYM_BITS) * EC_SYM_BITS)
                as i32,
            offs: 0,
            rng: 1 << EC_CODE_EXTRA,
            val: 0,
            ext: 0,
            rem: 0,
        };
        rc.rem = rc.read_byte();
        rc.val = rc
            .rng
            .wrapping_sub(1)
            .wrapping_sub(rc.rem >> (EC_SYM_BITS - EC_CODE_EXTRA));
        rc.normalize_decoder();
        rc
    }

    /// Leaves the last `bytes` to somebody else, a redundant frame.
    pub fn give_up_tail(&mut self, bytes: usize) {
        self.storage -= bytes as u32;
        self.buf = &self.buf[..self.storage as usize];
    }

    #[inline(always)]
    fn normalize_decoder(&mut self) {
        if self.rng <= EC_CODE_BOT {
            self.refill();
        }
    }

    /// The bytes that bring `rng` back above [`EC_CODE_BOT`]. A range of zero,
    /// which only a broken frame gets to, never comes back; opus-pure gives up
    /// on it after a hundred of them.
    #[inline(always)]
    fn refill(&mut self) {
        let mut guard = 0u32;
        while self.rng <= EC_CODE_BOT {
            guard += 1;
            if guard > 100 {
                self.rng = EC_CODE_BOT + 1;
                break;
            }
            self.nbits_total += EC_SYM_BITS as i32;
            self.rng <<= EC_SYM_BITS;

            let sym = self.rem;
            self.rem = self.read_byte();

            let combined = ((sym << EC_SYM_BITS) | self.rem) >> (EC_SYM_BITS - EC_CODE_EXTRA);
            self.val =
                (self.val << EC_SYM_BITS).wrapping_add(EC_SYM_MAX & !combined) & (EC_CODE_TOP - 1);
        }
    }

    #[inline(always)]
    fn read_byte(&mut self) -> u32 {
        match self.buf.get(self.offs as usize) {
            Some(&byte) => {
                self.offs += 1;
                byte as u32
            }
            None => 0,
        }
    }

    #[inline(always)]
    pub fn dec_uint(&mut self, ft: u32) -> u32 {
        if ft <= 1 {
            return 0;
        }
        let ft_minus_1 = ft - 1;
        let ftb = 32 - ft_minus_1.leading_zeros() as i32;
        if ftb > 8 {
            let s = ftb - 8;
            let ft = (ft_minus_1 >> s) + 1;
            let fs = self.decode(ft);
            self.update(fs, fs.wrapping_add(1), ft);
            let r = self.dec_bits(s as u32);
            (fs << s) | r
        } else {
            let fs = self.decode(ft);
            self.update(fs, fs.wrapping_add(1), ft);
            fs
        }
    }

    #[inline(always)]
    pub fn dec_bits(&mut self, bits: u32) -> u32 {
        if bits == 0 {
            return 0;
        }
        let mut window = self.end_window;
        let mut used = self.nend_bits;
        if used < bits as i32 {
            loop {
                let byte = if self.end_offs < self.storage {
                    self.end_offs += 1;
                    self.buf[(self.storage - self.end_offs) as usize]
                } else {
                    0
                };
                window |= (byte as u32) << used;
                used += 8;
                if used > 32 - 8 {
                    break;
                }
            }
        }
        let ret = window & ((1 << bits) - 1);
        self.end_window = window >> bits;
        self.nend_bits = used - bits as i32;
        self.nbits_total += bits as i32;
        ret
    }

    #[inline(always)]
    pub fn tell(&self) -> i32 {
        self.nbits_total - (32 - self.rng.leading_zeros() as i32)
    }

    /// [`Self::tell`] in eighths of a bit.
    #[inline(always)]
    pub fn tell_frac(&self) -> i32 {
        tell_frac_inline!(self)
    }

    #[inline(always)]
    pub fn decode_bit_logp(&mut self, logp: u32) -> bool {
        let s = self.rng >> logp;
        let ret = self.val < s;
        if !ret {
            self.val = self.val.wrapping_sub(s);
            self.rng = self.rng.wrapping_sub(s);
        } else {
            self.rng = s;
        }
        self.normalize_decoder();
        ret
    }

    #[inline(always)]
    pub fn decode_icdf(&mut self, icdf: &[u8], ftb: u32) -> i32 {
        let mut s = self.rng;
        let d = self.val;
        let r = s >> ftb;
        let mut ret = 0;
        let mut t;
        loop {
            t = s;
            s = r.wrapping_mul(icdf[ret] as u32);
            ret += 1;
            if d >= s {
                break;
            }
        }
        self.val = d.wrapping_sub(s);
        self.rng = t.wrapping_sub(s);
        self.normalize_decoder();
        (ret - 1) as i32
    }

    #[inline(always)]
    pub fn decode(&mut self, ft: u32) -> u32 {
        let r = self.rng / ft;
        self.ext = r;
        let s = self.val / r;
        ft - ft.min(s.wrapping_add(1))
    }

    #[inline(always)]
    pub fn update(&mut self, fl: u32, fh: u32, ft: u32) {
        let s = self.ext.wrapping_mul(ft.wrapping_sub(fh));
        self.val = self.val.wrapping_sub(s);
        self.rng = if fl > 0 {
            self.ext.wrapping_mul(fh.wrapping_sub(fl))
        } else {
            self.rng.wrapping_sub(s)
        };
        self.normalize_decoder();
    }

    fn laplace_get_freq1(fs0: u32, decay: i32) -> u32 {
        let ft = 32768 - (2 * 16) - fs0;
        ((ft as i32 * (16384 - decay)) >> 15) as u32
    }

    pub fn laplace_decode(&mut self, fs: u32, decay: i32) -> i32 {
        let fm = self.decode(1 << 15);
        let mut fl = 0;
        let mut fs_val = fs;
        let mut val = 0;

        if fm >= fs_val {
            val += 1;
            fl = fs_val;
            fs_val = Self::laplace_get_freq1(fs_val, decay) + 1;

            while fs_val > 1 && fm >= fl + 2 * fs_val {
                fs_val *= 2;
                fl += fs_val;
                fs_val = (((fs_val as i32 - 2) * decay) >> 15) as u32 + 1;
                val += 1;
            }

            if fs_val <= 1 {
                let di = (fm - fl) >> 1;
                val += di as i32;
                fl += 2 * di;
            }

            if fm < fl + fs_val {
                val = -val;
            } else {
                fl += fs_val;
            }
        }

        self.update(fl, fl.wrapping_add(fs_val.min(32768 - fl)), 1 << 15);
        val
    }
}
