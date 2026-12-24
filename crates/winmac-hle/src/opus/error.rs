//! What can be wrong with a call or a packet.

use std::fmt;

#[derive(Debug)]
pub enum Error {
    /// A sample rate or channel count that Opus does not have.
    InvalidArgument(&'static str),
    /// The caller's output cannot hold the packet, in samples per channel.
    BufferTooSmall { needed: usize, provided: usize },
    /// The packet is not Opus: a truncated or inconsistent length, an
    /// impossible frame count, more than 120 ms.
    InvalidPacket(&'static str),
    /// A stage failed, which no packet should be able to bring about.
    Internal(&'static str),
}

impl Error {
    pub(crate) fn buffer_too_small(needed: usize, provided: usize) -> Self {
        Error::BufferTooSmall { needed, provided }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::InvalidArgument(what) => write!(f, "invalid argument: {what}"),
            Error::BufferTooSmall { needed, provided } => {
                write!(f, "buffer too small: need {needed}, got {provided}")
            }
            Error::InvalidPacket(what) => write!(f, "invalid packet: {what}"),
            Error::Internal(what) => write!(f, "internal codec error: {what}"),
        }
    }
}

impl std::error::Error for Error {}

pub type Result<T> = std::result::Result<T, Error>;
