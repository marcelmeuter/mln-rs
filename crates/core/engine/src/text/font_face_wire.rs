//! The records the browser build's shaper module (`ffi/web-shaper`) returns
//! to the map's instance: fixed-length runs of floats in JavaScript typed
//! arrays, one run per glyph.

use mln_style::size::Size;

use crate::text::GlyphAdjust;
use crate::text::glyph::GlyphMetrics;

/// A shaped glyph: `[code, x_offset, y_offset, advance]` as `f32`.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct WireGlyph {
    pub code: u16,
    pub adjust: GlyphAdjust,
}

impl WireGlyph {
    pub const LEN: usize = 4;

    #[must_use]
    pub fn encode(self) -> [f32; Self::LEN] {
        let GlyphAdjust { x_offset, y_offset, advance } = self.adjust;
        [f32::from(self.code), x_offset, y_offset, advance]
    }

    #[must_use]
    pub fn decode(record: [f32; Self::LEN]) -> Self {
        let [code, x_offset, y_offset, advance] = record;
        WireGlyph { code: code as u16, adjust: GlyphAdjust::new(x_offset, y_offset, advance) }
    }

    /// The whole records in `wire`; a trailing partial record is left out.
    #[must_use]
    pub fn records(wire: &[f32]) -> &[[f32; Self::LEN]] {
        wire.as_chunks().0
    }
}

/// A rasterized glyph's metrics and its bitmap's size: `[width, height,
/// left, top, advance, double resolution (0 or 1), bitmap width, bitmap
/// height]` as `f64`.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct WireMetrics {
    pub metrics: GlyphMetrics,
    pub bitmap: Size,
}

impl WireMetrics {
    pub const LEN: usize = 8;

    #[must_use]
    pub fn encode(&self) -> [f64; Self::LEN] {
        let m = &self.metrics;
        [
            f64::from(m.width),
            f64::from(m.height),
            f64::from(m.left),
            f64::from(m.top),
            f64::from(m.advance),
            f64::from(u8::from(m.is_double_resolution)),
            f64::from(self.bitmap.width),
            f64::from(self.bitmap.height),
        ]
    }

    #[must_use]
    pub fn decode(record: [f64; Self::LEN]) -> Self {
        let [width, height, left, top, advance, double_resolution, bitmap_width, bitmap_height] = record;
        WireMetrics {
            metrics: GlyphMetrics {
                width: width as u32,
                height: height as u32,
                left: left as f32,
                top: top as f32,
                advance: advance as u32,
                is_double_resolution: double_resolution != 0.0,
            },
            bitmap: Size::new(bitmap_width as u32, bitmap_height as u32),
        }
    }

    /// The whole records in `wire`; a trailing partial record is left out.
    #[must_use]
    pub fn records(wire: &[f64]) -> &[[f64; Self::LEN]] {
        wire.as_chunks().0
    }

    /// The one record `wire` holds: `None` unless it is exactly one record
    /// long.
    #[must_use]
    pub fn decode_one(wire: &[f64]) -> Option<Self> {
        <[f64; Self::LEN]>::try_from(wire).ok().map(Self::decode)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn glyph_record_is_code_then_offsets_then_advance() {
        let glyph = WireGlyph { code: 513, adjust: GlyphAdjust::new(1.5, -2.25, 12.0) };
        assert_eq!(glyph.encode(), [513.0, 1.5, -2.25, 12.0]);
        assert_eq!(WireGlyph::decode(glyph.encode()), glyph);
    }

    #[test]
    fn metrics_record_is_metrics_then_bitmap_size() {
        let metrics = WireMetrics {
            metrics: GlyphMetrics {
                width: 10,
                height: 14,
                left: -1.5,
                top: -20.0,
                advance: 11,
                is_double_resolution: true,
            },
            bitmap: Size::new(16, 20),
        };
        assert_eq!(metrics.encode(), [10.0, 14.0, -1.5, -20.0, 11.0, 1.0, 16.0, 20.0]);
        assert_eq!(WireMetrics::decode(metrics.encode()), metrics);
    }

    #[test]
    fn records_leave_out_a_trailing_partial_record() {
        assert_eq!(WireGlyph::records(&[1.0, 2.0, 3.0, 4.0, 5.0, 6.0]), &[[1.0, 2.0, 3.0, 4.0]]);
        assert_eq!(WireMetrics::records(&[0.0; 15]).len(), 1);
    }

    #[test]
    fn decode_one_needs_exactly_one_record() {
        for len in [0, 7, 9, 16] {
            assert_eq!(WireMetrics::decode_one(&vec![0.0; len]), None, "{len} values");
        }
        assert!(WireMetrics::decode_one(&[0.0; 8]).is_some());
    }
}
