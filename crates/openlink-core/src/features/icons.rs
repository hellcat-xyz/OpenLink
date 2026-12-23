//! App icons received with `notification_icon` (specification §11.5.4). Each icon is decoded
//! completely before it is kept, so only well-formed, small PNG images ever reach the UI.

use std::collections::VecDeque;
use std::sync::Arc;

use crate::protocol::limits::{MAX_ICON_BYTES, MAX_ICON_DIMENSION};
use crate::protocol::{NotificationIcon, OpaqueId};

/// Icons kept per device.
pub const MAX_ICONS: usize = 64;

/// Why an icon was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum IconError {
    /// Not a complete, valid PNG within the limits.
    #[error("invalid icon image")]
    Invalid,
}

/// Decodes the whole PNG with memory limits and checks its dimensions.
pub fn validate_png(bytes: &[u8]) -> Result<(), IconError> {
    if bytes.len() > MAX_ICON_BYTES {
        return Err(IconError::Invalid);
    }
    // Decoded RGBA of the largest allowed image, plus headroom for the decoder.
    let limits = png::Limits {
        bytes: (MAX_ICON_DIMENSION as usize).pow(2) * 8 + 64 * 1024,
    };
    let decoder = png::Decoder::new_with_limits(std::io::Cursor::new(bytes), limits);
    let mut reader = decoder.read_info().map_err(|_| IconError::Invalid)?;
    let info = reader.info();
    if !(1..=MAX_ICON_DIMENSION).contains(&info.width)
        || !(1..=MAX_ICON_DIMENSION).contains(&info.height)
    {
        return Err(IconError::Invalid);
    }
    let size = reader.output_buffer_size().ok_or(IconError::Invalid)?;
    let mut buffer = vec![0; size];
    reader
        .next_frame(&mut buffer)
        .map_err(|_| IconError::Invalid)?;
    Ok(())
}

/// Icons of one device, least recently added evicted first.
#[derive(Debug, Default)]
pub struct IconCache {
    icons: VecDeque<(OpaqueId, Arc<[u8]>)>,
}

impl IconCache {
    /// Validates and stores an icon. Returns whether it was new.
    pub fn insert(&mut self, icon: &NotificationIcon) -> Result<bool, IconError> {
        if self.icons.iter().any(|(id, _)| id == &icon.icon) {
            return Ok(false);
        }
        validate_png(&icon.png)?;
        if self.icons.len() == MAX_ICONS {
            self.icons.pop_front();
        }
        self.icons
            .push_back((icon.icon.clone(), Arc::from(icon.png.as_slice())));
        Ok(true)
    }

    /// The PNG bytes of an icon.
    pub fn get(&self, id: &OpaqueId) -> Option<Arc<[u8]>> {
        self.icons
            .iter()
            .find(|(i, _)| i == id)
            .map(|(_, b)| Arc::clone(b))
    }

    /// Removes all icons.
    pub fn clear(&mut self) {
        self.icons.clear();
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    /// Encodes a solid RGBA image with the png crate.
    pub fn png_of(width: u32, height: u32) -> Vec<u8> {
        let mut out = Vec::new();
        {
            let mut encoder = png::Encoder::new(&mut out, width, height);
            encoder.set_color(png::ColorType::Rgba);
            encoder.set_depth(png::BitDepth::Eight);
            let mut writer = encoder.write_header().unwrap();
            writer
                .write_image_data(&vec![0x80; (width * height * 4) as usize])
                .unwrap();
        }
        out
    }

    fn icon(id: &str, png: Vec<u8>) -> NotificationIcon {
        let (width, height) = crate::protocol::png_dimensions(&png).unwrap_or((0, 0));
        NotificationIcon {
            icon: OpaqueId::new(id).unwrap(),
            png,
            width,
            height,
        }
    }

    #[test]
    fn valid_icons_are_kept_and_bounded() {
        let mut cache = IconCache::default();
        assert_eq!(cache.insert(&icon("a", png_of(64, 64))), Ok(true));
        assert_eq!(cache.insert(&icon("a", png_of(64, 64))), Ok(false));
        for i in 0..(MAX_ICONS + 10) {
            cache.insert(&icon(&format!("i{i}"), png_of(2, 2))).unwrap();
        }
        assert_eq!(cache.icons.len(), MAX_ICONS);
        assert!(
            cache.get(&OpaqueId::new("a").unwrap()).is_none(),
            "oldest evicted"
        );
    }

    #[test]
    fn malformed_and_oversized_images_are_refused() {
        let good = png_of(8, 8);
        // Valid header, truncated data.
        let truncated = good[..good.len() - 20].to_vec();
        assert_eq!(validate_png(&truncated), Err(IconError::Invalid));
        // Corrupted image data (CRC mismatch).
        let mut corrupt = good.clone();
        let n = corrupt.len();
        corrupt[n - 20] ^= 0xFF;
        assert_eq!(validate_png(&corrupt), Err(IconError::Invalid));
        // Too large.
        assert_eq!(validate_png(&png_of(129, 1)), Err(IconError::Invalid));
        assert_eq!(validate_png(b"not a png"), Err(IconError::Invalid));
        assert_eq!(validate_png(&good), Ok(()));
    }
}
