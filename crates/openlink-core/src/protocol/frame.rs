//! Length-prefixed framing (specification §3).

use std::io;

use bytes::{Buf, BufMut, BytesMut};
use tokio_util::codec::{Decoder, Encoder};

use super::error_code::ErrorCode;
use super::limits::{MAX_FIRST_FRAME_LEN, MAX_FRAME_LEN};

const HEADER_LEN: usize = 4;

/// A framing failure.
#[derive(Debug, thiserror::Error)]
pub enum FrameError {
    /// Declared length 0.
    #[error("zero-length frame")]
    Empty,
    /// Declared length above the applicable maximum. Detected before reading the payload.
    #[error("frame of {declared} bytes exceeds the limit of {limit}")]
    TooLarge {
        /// Declared payload length.
        declared: usize,
        /// Limit that applied to this frame.
        limit: usize,
    },
    /// The stream ended inside a length prefix or payload.
    #[error("stream ended inside a frame")]
    Truncated,
    /// A local message exceeded the frame limit; nothing was written.
    #[error("outbound payload of {0} bytes exceeds the frame limit")]
    OutboundTooLarge(usize),
    /// Transport error.
    #[error(transparent)]
    Io(#[from] io::Error),
}

impl FrameError {
    /// Protocol error code to report to the peer, for errors caused by the peer's input.
    pub fn peer_code(&self) -> Option<ErrorCode> {
        match self {
            Self::Empty => Some(ErrorCode::MalformedFrame),
            Self::TooLarge { .. } => Some(ErrorCode::FrameTooLarge),
            Self::Truncated | Self::OutboundTooLarge(_) | Self::Io(_) => None,
        }
    }
}

/// Codec for `u32` big-endian length + payload frames.
///
/// The first decoded frame is limited to 64 KiB, later frames to 1 MiB. Lengths are validated
/// before any payload buffer is reserved.
#[derive(Debug)]
pub struct FrameCodec {
    first_frame: bool,
}

impl FrameCodec {
    /// A codec positioned at the start of a connection.
    pub fn new() -> Self {
        Self { first_frame: true }
    }

    fn limit(&self) -> usize {
        if self.first_frame {
            MAX_FIRST_FRAME_LEN
        } else {
            MAX_FRAME_LEN
        }
    }
}

impl Default for FrameCodec {
    fn default() -> Self {
        Self::new()
    }
}

impl Decoder for FrameCodec {
    type Item = BytesMut;
    type Error = FrameError;

    fn decode(&mut self, src: &mut BytesMut) -> Result<Option<BytesMut>, FrameError> {
        let Some(header) = src.get(..HEADER_LEN) else {
            return Ok(None);
        };
        let declared = u32::from_be_bytes([header[0], header[1], header[2], header[3]]) as usize;
        if declared == 0 {
            return Err(FrameError::Empty);
        }
        let limit = self.limit();
        if declared > limit {
            return Err(FrameError::TooLarge { declared, limit });
        }
        let total = HEADER_LEN + declared;
        if src.len() < total {
            src.reserve(total - src.len());
            return Ok(None);
        }
        src.advance(HEADER_LEN);
        self.first_frame = false;
        Ok(Some(src.split_to(declared)))
    }

    fn decode_eof(&mut self, src: &mut BytesMut) -> Result<Option<BytesMut>, FrameError> {
        match self.decode(src)? {
            Some(frame) => Ok(Some(frame)),
            None if src.is_empty() => Ok(None),
            None => Err(FrameError::Truncated),
        }
    }
}

impl Encoder<Vec<u8>> for FrameCodec {
    type Error = FrameError;

    fn encode(&mut self, payload: Vec<u8>, dst: &mut BytesMut) -> Result<(), FrameError> {
        let len = payload.len();
        if len == 0 || len > MAX_FRAME_LEN {
            return Err(FrameError::OutboundTooLarge(len));
        }
        dst.reserve(HEADER_LEN + len);
        // `len <= MAX_FRAME_LEN` fits in u32.
        dst.put_u32(len as u32);
        dst.extend_from_slice(&payload);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn feed(codec: &mut FrameCodec, bytes: &[u8]) -> Result<Option<BytesMut>, FrameError> {
        let mut buf = BytesMut::from(bytes);
        codec.decode(&mut buf)
    }

    #[test]
    fn first_frame_limit_applies_once() {
        let mut codec = FrameCodec::new();
        let header = (MAX_FIRST_FRAME_LEN as u32 + 1).to_be_bytes();
        assert!(matches!(
            feed(&mut codec, &header),
            Err(FrameError::TooLarge {
                limit: MAX_FIRST_FRAME_LEN,
                ..
            })
        ));

        let mut codec = FrameCodec::new();
        let mut first = 2u32.to_be_bytes().to_vec();
        first.extend_from_slice(b"{}");
        assert!(feed(&mut codec, &first).unwrap().is_some());
        // A second frame above 64 KiB is only checked against 1 MiB; the header alone is incomplete.
        let header = (MAX_FIRST_FRAME_LEN as u32 + 1).to_be_bytes();
        assert!(feed(&mut codec, &header).unwrap().is_none());
    }

    #[test]
    fn length_is_checked_before_reserving() {
        let mut codec = FrameCodec::new();
        let mut buf = BytesMut::from(&u32::MAX.to_be_bytes()[..]);
        let before = buf.capacity();
        assert!(matches!(
            codec.decode(&mut buf),
            Err(FrameError::TooLarge { .. })
        ));
        assert_eq!(buf.capacity(), before);
    }

    #[test]
    fn encode_rejects_oversized_and_empty_payloads() {
        let mut codec = FrameCodec::new();
        let mut dst = BytesMut::new();
        assert!(codec.encode(vec![0; MAX_FRAME_LEN + 1], &mut dst).is_err());
        assert!(codec.encode(Vec::new(), &mut dst).is_err());
        assert!(dst.is_empty());
        codec.encode(b"{}".to_vec(), &mut dst).unwrap();
        assert_eq!(&dst[..], &[0, 0, 0, 2, b'{', b'}']);
    }
}
