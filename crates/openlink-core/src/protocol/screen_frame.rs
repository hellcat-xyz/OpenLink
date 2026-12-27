//! Binary framing of `openlink-screen/1` connections (specification §11.11.3). Pure and
//! allocation-free: callers read the fixed-size headers, validate them here, and only then read
//! a payload whose length has already been bounded.
//!
//! ```text
//! connection header (phone → PC, once): "OLS1" | stream id (16) | token (16)      = 36 bytes
//! frame header (phone → PC, per access unit), big-endian:
//!   u8 version (1) | u8 flags | u16 generation | u16 width | u16 height
//!   | u32 sequence | u64 pts_us | u32 length                                       = 24 bytes
//! payload: `length` bytes of H.264 Annex B (start-code delimited NAL units)
//! ```

use super::files::Key16;

/// Magic of the connection header.
pub const MAGIC: [u8; 4] = *b"OLS1";
/// Connection header length.
pub const STREAM_HEADER_LEN: usize = 36;
/// Frame header length.
pub const FRAME_HEADER_LEN: usize = 24;
/// Frame format version.
pub const FRAME_VERSION: u8 = 1;
/// Flag: the access unit is an IDR (random-access point).
pub const FLAG_KEY: u8 = 0x01;
/// Flag: the payload is codec configuration (SPS and PPS), not a picture.
pub const FLAG_CONFIG: u8 = 0x02;
/// Flag: an idle keepalive, with no video payload or picture metadata.
pub const FLAG_KEEPALIVE: u8 = 0x04;
/// Largest access unit. A 1080p IDR at 12 Mbit/s is typically below 300 KiB.
pub const MAX_ACCESS_UNIT: u32 = 2 * 1024 * 1024;
/// Largest codec configuration.
pub const MAX_CONFIG: u32 = 4096;
/// Largest width or height.
pub const MAX_DIMENSION: u16 = 4096;

/// Builds the connection header.
pub fn stream_header(stream: &Key16, token: &Key16) -> [u8; STREAM_HEADER_LEN] {
    let mut out = [0u8; STREAM_HEADER_LEN];
    out[..4].copy_from_slice(&MAGIC);
    out[4..20].copy_from_slice(&stream.0);
    out[20..].copy_from_slice(&token.0);
    out
}

/// Parses the connection header into `(stream, token)`.
pub fn parse_stream_header(bytes: &[u8; STREAM_HEADER_LEN]) -> Option<(Key16, Key16)> {
    if bytes[..4] != MAGIC {
        return None;
    }
    let stream: [u8; 16] = bytes[4..20].try_into().ok()?;
    let token: [u8; 16] = bytes[20..].try_into().ok()?;
    Some((Key16(stream), Key16(token)))
}

/// One frame header.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FrameHeader {
    /// [`FLAG_KEY`], [`FLAG_CONFIG`] or [`FLAG_KEEPALIVE`].
    pub flags: u8,
    /// Encoder configuration generation; changes when size or encoder change.
    pub generation: u16,
    /// Coded width.
    pub width: u16,
    /// Coded height.
    pub height: u16,
    /// Sequence number, +1 per frame on the connection, starting at 0.
    pub sequence: u32,
    /// Presentation time, microseconds on the phone's monotonic clock.
    pub pts_us: u64,
    /// Payload length.
    pub length: u32,
}

impl FrameHeader {
    /// Whether this is codec configuration.
    pub fn is_config(&self) -> bool {
        self.flags & FLAG_CONFIG != 0
    }

    /// Whether this is a random-access point.
    pub fn is_key(&self) -> bool {
        self.flags & FLAG_KEY != 0
    }

    /// Whether this is a liveness signal.
    pub fn is_keepalive(&self) -> bool {
        self.flags == FLAG_KEEPALIVE
    }

    /// Encodes the header.
    pub fn encode(&self) -> [u8; FRAME_HEADER_LEN] {
        let mut o = [0u8; FRAME_HEADER_LEN];
        o[0] = FRAME_VERSION;
        o[1] = self.flags;
        o[2..4].copy_from_slice(&self.generation.to_be_bytes());
        o[4..6].copy_from_slice(&self.width.to_be_bytes());
        o[6..8].copy_from_slice(&self.height.to_be_bytes());
        o[8..12].copy_from_slice(&self.sequence.to_be_bytes());
        o[12..20].copy_from_slice(&self.pts_us.to_be_bytes());
        o[20..24].copy_from_slice(&self.length.to_be_bytes());
        o
    }
}

/// Why a stream was rejected. Every error ends the connection.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum FrameError {
    /// Unknown version or flag bits.
    #[error("unsupported frame version or flags")]
    Unsupported,
    /// Zero, odd or oversized dimensions.
    #[error("invalid dimensions")]
    Dimensions,
    /// Empty or oversized payload.
    #[error("invalid payload length")]
    Length,
    /// Sequence gap or presentation time going backwards.
    #[error("frame out of order")]
    Order,
    /// A picture before configuration, a non-IDR first picture of a generation, or a size
    /// that differs from the generation's configuration.
    #[error("frame does not follow its configuration")]
    State,
    /// The codec configuration is not valid Annex B SPS and PPS.
    #[error("invalid codec configuration")]
    Config,
}

/// Decodes and range-checks a header. Stateless.
pub fn parse_frame_header(b: &[u8; FRAME_HEADER_LEN]) -> Result<FrameHeader, FrameError> {
    if b[0] != FRAME_VERSION || !matches!(b[1], 0 | FLAG_KEY | FLAG_CONFIG | FLAG_KEEPALIVE) {
        return Err(FrameError::Unsupported);
    }
    let u16_at = |i: usize| u16::from_be_bytes([b[i], b[i + 1]]);
    let h = FrameHeader {
        flags: b[1],
        generation: u16_at(2),
        width: u16_at(4),
        height: u16_at(6),
        sequence: u32::from_be_bytes([b[8], b[9], b[10], b[11]]),
        pts_us: u64::from_be_bytes([b[12], b[13], b[14], b[15], b[16], b[17], b[18], b[19]]),
        length: u32::from_be_bytes([b[20], b[21], b[22], b[23]]),
    };
    if h.is_keepalive() {
        if h.length != 0 || h.pts_us != 0 || h.generation != 0 || h.width != 0 || h.height != 0 {
            return Err(FrameError::State);
        }
        return Ok(h);
    }
    let dim_ok = |d: u16| (2..=MAX_DIMENSION).contains(&d) && d.is_multiple_of(2);
    if !dim_ok(h.width) || !dim_ok(h.height) {
        return Err(FrameError::Dimensions);
    }
    let max = if h.is_config() {
        MAX_CONFIG
    } else {
        MAX_ACCESS_UNIT
    };
    if h.length == 0 || h.length > max {
        return Err(FrameError::Length);
    }
    Ok(h)
}

/// What the receiver must do with a validated frame.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Accepted {
    /// A liveness signal, which must not reach the decoder or count as video.
    Keepalive,
    /// New codec configuration; `codec` is the RFC 6381 string (`avc1.PPCCLL`).
    Config {
        /// Codec string for the decoder.
        codec: String,
    },
    /// A picture of the current configuration.
    Picture,
}

/// Stateful ordering and configuration checks of one connection.
#[derive(Debug, Default)]
pub struct StreamValidator {
    next_sequence: u32,
    last_pts: u64,
    config: Option<(u16, u16, u16)>,
    awaiting_key: bool,
}

impl StreamValidator {
    /// Checks a header and (for configuration) its payload against the stream so far.
    pub fn accept(&mut self, h: &FrameHeader, payload: &[u8]) -> Result<Accepted, FrameError> {
        if h.sequence != self.next_sequence {
            return Err(FrameError::Order);
        }
        if h.is_keepalive() {
            self.next_sequence = self.next_sequence.wrapping_add(1);
            return Ok(Accepted::Keepalive);
        }
        // Configuration carries the time of the next picture on some encoders; pictures must
        // never go backwards.
        if !h.is_config() && h.pts_us < self.last_pts {
            return Err(FrameError::Order);
        }
        if h.is_config() {
            let codec = codec_string(payload).ok_or(FrameError::Config)?;
            self.next_sequence = self.next_sequence.wrapping_add(1);
            self.config = Some((h.generation, h.width, h.height));
            self.awaiting_key = true;
            return Ok(Accepted::Config { codec });
        }
        let Some((generation, width, height)) = self.config else {
            return Err(FrameError::State);
        };
        if h.generation != generation || h.width != width || h.height != height {
            return Err(FrameError::State);
        }
        if (self.awaiting_key && !h.is_key())
            || (h.is_key()
                && !payload
                    .windows(4)
                    .any(|n| n[..3] == [0, 0, 1] && n[3] & 0x1f == 5))
        {
            return Err(FrameError::State);
        }
        // State advances only for accepted frames (every error ends the connection anyway).
        self.next_sequence = self.next_sequence.wrapping_add(1);
        self.awaiting_key = false;
        self.last_pts = h.pts_us;
        Ok(Accepted::Picture)
    }
}

/// Iterates Annex B NAL units (without start codes).
pub fn nal_units(data: &[u8]) -> impl Iterator<Item = &[u8]> {
    let mut starts = Vec::new();
    let mut i = 0;
    while i + 3 <= data.len() {
        if data[i] == 0 && data[i + 1] == 0 && data[i + 2] == 1 {
            starts.push(i + 3);
            i += 3;
        } else {
            i += 1;
        }
    }
    let ends: Vec<usize> = starts
        .iter()
        .skip(1)
        .map(|&s| {
            // Trim the start code and a leading zero of a 4-byte start code.
            let mut e = s - 3;
            if e > 0 && data[e - 1] == 0 {
                e -= 1;
            }
            e
        })
        .chain(std::iter::once(data.len()))
        .collect();
    starts
        .into_iter()
        .zip(ends)
        .filter(|(s, e)| s < e)
        .map(move |(s, e)| &data[s..e])
}

/// The RFC 6381 codec string of an Annex B configuration that contains an SPS and a PPS.
pub fn codec_string(config: &[u8]) -> Option<String> {
    if !(config.starts_with(&[0, 0, 1]) || config.starts_with(&[0, 0, 0, 1])) {
        return None;
    }
    let mut sps = None;
    let mut pps = false;
    for nal in nal_units(config) {
        let header = *nal.first()?;
        if header & 0x80 != 0 {
            return None;
        }
        match header & 0x1f {
            7 if nal.len() >= 4 => sps = Some([nal[1], nal[2], nal[3]]),
            8 => pps = true,
            _ => {}
        }
    }
    let [profile, constraints, level] = sps?;
    // Known H.264 profiles (ITU-T H.264 Annex A); anything else is not decodable here.
    const PROFILES: [u8; 10] = [66, 77, 88, 100, 110, 122, 244, 44, 118, 128];
    if !pps || !PROFILES.contains(&profile) || level == 0 {
        return None;
    }
    Some(format!("avc1.{profile:02X}{constraints:02X}{level:02X}"))
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    const IDR: &[u8] = &[0, 0, 1, 0x65, 1];

    const CONFIG: &[u8] = &[
        0, 0, 0, 1, 0x67, 0x42, 0xC0, 0x1F, 0xDA, 0, 0, 0, 1, 0x68, 0xCE, 0x3C, 0x80,
    ];

    fn header(flags: u8, generation: u16, sequence: u32, pts_us: u64, length: u32) -> FrameHeader {
        FrameHeader {
            flags,
            generation,
            width: 720,
            height: 1600,
            sequence,
            pts_us,
            length,
        }
    }

    #[test]
    fn codec_string_from_sps() {
        assert_eq!(codec_string(CONFIG).as_deref(), Some("avc1.42C01F"));
        assert_eq!(codec_string(&CONFIG[..13]), None, "PPS missing");
        assert_eq!(codec_string(&[0x67, 0x42]), None, "no start code");
        assert_eq!(
            codec_string(&[0, 0, 1, 0x67, 9, 0, 31, 0, 0, 1, 0x68]),
            None
        );
    }

    #[test]
    fn header_round_trip_and_limits() {
        let h = header(FLAG_KEY, 3, 9, 1234, 5000);
        assert_eq!(parse_frame_header(&h.encode()), Ok(h));
        let mut bad = h.encode();
        bad[0] = 2;
        assert_eq!(parse_frame_header(&bad), Err(FrameError::Unsupported));
        let mut bad = h.encode();
        bad[1] = 0x80;
        assert_eq!(parse_frame_header(&bad), Err(FrameError::Unsupported));
        let big = header(0, 0, 0, 0, MAX_ACCESS_UNIT + 1);
        assert_eq!(parse_frame_header(&big.encode()), Err(FrameError::Length));
        let big_config = header(FLAG_CONFIG, 0, 0, 0, MAX_CONFIG + 1);
        assert_eq!(
            parse_frame_header(&big_config.encode()),
            Err(FrameError::Length)
        );
        let empty = header(0, 0, 0, 0, 0);
        assert_eq!(parse_frame_header(&empty.encode()), Err(FrameError::Length));
        let mut odd = header(0, 0, 0, 0, 1);
        odd.width = 721;
        assert_eq!(
            parse_frame_header(&odd.encode()),
            Err(FrameError::Dimensions)
        );
        odd.width = 0;
        assert_eq!(
            parse_frame_header(&odd.encode()),
            Err(FrameError::Dimensions)
        );
    }

    #[test]
    fn stream_header_round_trip() {
        let (s, t) = (Key16([1; 16]), Key16([2; 16]));
        assert_eq!(parse_stream_header(&stream_header(&s, &t)), Some((s, t)));
        let mut bad = stream_header(&s, &t);
        bad[0] = b'X';
        assert_eq!(parse_stream_header(&bad), None);
    }

    #[test]
    fn validator_requires_config_then_key() {
        let mut v = StreamValidator::default();
        assert_eq!(
            v.accept(&header(0, 0, 0, 0, 1), &[1]),
            Err(FrameError::State)
        );
        let mut v = StreamValidator::default();
        assert!(matches!(
            v.accept(&header(FLAG_CONFIG, 0, 0, 0, 17), CONFIG),
            Ok(Accepted::Config { .. })
        ));
        assert_eq!(
            v.accept(&header(0, 0, 1, 10, 1), &[1]),
            Err(FrameError::State),
            "delta first"
        );
        let mut v = StreamValidator::default();
        v.accept(&header(FLAG_CONFIG, 0, 0, 0, 17), CONFIG).unwrap();
        assert_eq!(
            v.accept(&header(FLAG_KEY, 0, 1, 10, 5), &[0, 0, 1, 0x41, 1]),
            Err(FrameError::State),
            "a claimed keyframe must contain an IDR"
        );
        assert_eq!(
            v.accept(&header(FLAG_KEY, 0, 1, 10, 5), IDR),
            Ok(Accepted::Picture)
        );
        assert_eq!(
            v.accept(&header(0, 0, 2, 20, 1), &[1]),
            Ok(Accepted::Picture)
        );
        assert_eq!(
            v.accept(&header(0, 0, 4, 30, 1), &[1]),
            Err(FrameError::Order),
            "gap"
        );
    }

    #[test]
    fn validator_handles_reconfiguration_and_rotation() {
        let mut v = StreamValidator::default();
        v.accept(&header(FLAG_CONFIG, 0, 0, 0, 17), CONFIG).unwrap();
        v.accept(&header(FLAG_KEY, 0, 1, 10, 5), IDR).unwrap();
        // Rotation: new generation, swapped size.
        let mut c = header(FLAG_CONFIG, 1, 2, 20, 17);
        (c.width, c.height) = (1600, 720);
        v.accept(&c, CONFIG).unwrap();
        let mut stale = header(0, 0, 3, 30, 1);
        assert_eq!(
            v.accept(&stale, &[1]),
            Err(FrameError::State),
            "old generation"
        );
        let mut v2 = StreamValidator::default();
        v2.accept(&header(FLAG_CONFIG, 0, 0, 0, 17), CONFIG)
            .unwrap();
        v2.accept(&header(FLAG_KEY, 0, 1, 10, 5), IDR).unwrap();
        v2.accept(&c.clone_with_seq(2), CONFIG).unwrap();
        stale = header(FLAG_KEY, 1, 3, 30, 5);
        assert_eq!(v2.accept(&stale, IDR), Err(FrameError::State), "old size");
        let mut ok = stale;
        (ok.width, ok.height) = (1600, 720);
        assert_eq!(v2.accept(&ok, IDR), Ok(Accepted::Picture));
        let mut back = header(0, 1, 4, 5, 1);
        (back.width, back.height) = (1600, 720);
        assert_eq!(
            v2.accept(&back, &[1]),
            Err(FrameError::Order),
            "pts backwards"
        );
        assert_eq!(
            v2.accept(&header(FLAG_CONFIG, 2, 5, 40, 3), &[0, 0, 1]),
            Err(FrameError::Order)
        );
    }

    #[test]
    fn keepalive_preserves_codec_state() {
        let mut v = StreamValidator::default();
        v.accept(&header(FLAG_CONFIG, 0, 0, 0, 17), CONFIG).unwrap();
        let mut idle = header(FLAG_KEEPALIVE, 0, 1, 0, 0);
        idle.width = 0;
        idle.height = 0;
        assert_eq!(parse_frame_header(&idle.encode()), Ok(idle));
        assert_eq!(v.accept(&idle, &[]), Ok(Accepted::Keepalive));
        assert_eq!(
            v.accept(&header(0, 0, 2, 10, 1), &[1]),
            Err(FrameError::State)
        );
        assert_eq!(
            v.accept(&header(FLAG_KEY, 0, 2, 10, 5), IDR),
            Ok(Accepted::Picture)
        );
        idle.length = 1;
        assert_eq!(parse_frame_header(&idle.encode()), Err(FrameError::State));
    }

    impl FrameHeader {
        fn clone_with_seq(&self, sequence: u32) -> Self {
            Self { sequence, ..*self }
        }
    }
}
