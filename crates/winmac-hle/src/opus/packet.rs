//! A packet's frames (RFC 6716 §3), libopus `opus_packet_parse_impl`.

use crate::opus::{Error, Result};

/// opus_packet_get_samples_per_frame(toc, Fs).
pub(crate) fn samples_per_frame(toc: u8, fs: i32) -> i32 {
    if toc & 0x80 != 0 {
        let a = ((toc >> 3) & 0x3) as i32;
        (fs << a) / 400
    } else if toc & 0x60 == 0x60 {
        if toc & 0x08 != 0 { fs / 50 } else { fs / 100 }
    } else {
        let a = ((toc >> 3) & 0x3) as i32;
        if a == 3 {
            fs * 60 / 1000
        } else {
            (fs << a) / 100
        }
    }
}

/// Decode one frame-length field (libopus `parse_size`): how many bytes it
/// takes and the length it gives.
fn parse_size(data: &[u8]) -> Result<(usize, usize)> {
    match *data {
        [short, ..] if short < 252 => Ok((1, short as usize)),
        [low, high, ..] => Ok((2, high as usize * 4 + low as usize)),
        _ => Err(INVALID),
    }
}

const INVALID: Error = Error::InvalidPacket("invalid packet");

/// Most frames one packet can hold: 120 ms of 2.5 ms frames (RFC 6716 §3.2.5).
const MAX_FRAMES: usize = 48;
/// The longest a frame may be (RFC 6716 §3.4).
const MAX_FRAME_BYTES: usize = 1275;

/// The frames of a packet, one behind the other in its bytes.
pub(crate) struct Frames<'a> {
    bytes: &'a [u8],
    sizes: [u16; MAX_FRAMES],
    count: usize,
}

impl<'a> Frames<'a> {
    pub(crate) fn of(packet: &'a [u8]) -> Result<Frames<'a>> {
        let [toc, bytes @ ..] = packet else {
            return Err(INVALID);
        };
        let mut bytes = bytes;
        let mut sizes = [0u16; MAX_FRAMES];
        let count = match toc & 3 {
            0 => {
                sizes[0] = bytes.len().min(u16::MAX as usize) as u16;
                1
            }
            1 => {
                if bytes.len() & 1 != 0 {
                    return Err(INVALID);
                }
                sizes[..2].fill((bytes.len() / 2).min(u16::MAX as usize) as u16);
                2
            }
            2 => {
                let (taken, first) = parse_size(bytes)?;
                bytes = &bytes[taken..];
                let last = bytes.len().checked_sub(first).ok_or(INVALID)?;
                sizes[0] = first as u16;
                sizes[1] = last.min(u16::MAX as usize) as u16;
                2
            }
            _ => {
                let [head, rest @ ..] = bytes else {
                    return Err(INVALID);
                };
                bytes = rest;
                let count = (head & 0x3f) as usize;
                if count == 0 || samples_per_frame(*toc, 48_000) * count as i32 > 5760 {
                    return Err(INVALID);
                }
                if head & 0x40 != 0 {
                    // Padding: its length up front, itself behind the frames.
                    let mut padding = 0;
                    loop {
                        let [p, rest @ ..] = bytes else {
                            return Err(INVALID);
                        };
                        bytes = rest;
                        padding += if *p == 255 { 254 } else { *p as usize };
                        if *p != 255 {
                            break;
                        }
                    }
                    let kept = bytes.len().checked_sub(padding).ok_or(INVALID)?;
                    bytes = &bytes[..kept];
                }
                let sizes = &mut sizes[..count];
                if head & 0x80 != 0 {
                    let (last, others) = sizes.split_last_mut().expect("count is not zero");
                    let mut sum = 0;
                    for size in others {
                        let (taken, this) = parse_size(bytes)?;
                        bytes = &bytes[taken..];
                        if this > bytes.len() {
                            return Err(INVALID);
                        }
                        *size = this as u16;
                        sum += this;
                    }
                    let left = bytes.len().checked_sub(sum).ok_or(INVALID)?;
                    *last = left.min(u16::MAX as usize) as u16;
                } else {
                    if !bytes.len().is_multiple_of(count) {
                        return Err(INVALID);
                    }
                    sizes.fill((bytes.len() / count).min(u16::MAX as usize) as u16);
                }
                count
            }
        };
        // Coded lengths cannot be more, so what is over it is a last frame.
        if sizes[count - 1] as usize > MAX_FRAME_BYTES {
            return Err(INVALID);
        }
        Ok(Frames {
            bytes,
            sizes,
            count,
        })
    }

    pub(crate) fn len(&self) -> usize {
        self.count
    }

    pub(crate) fn iter(&self) -> impl Iterator<Item = &'a [u8]> {
        let mut bytes = self.bytes;
        self.sizes[..self.count].iter().map(move |&size| {
            let (frame, rest) = bytes.split_at(size as usize);
            bytes = rest;
            frame
        })
    }
}
