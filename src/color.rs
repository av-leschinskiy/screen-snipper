//! A color with components in 0..=1: what the tools draw with and the config keeps.
use serde::{Deserialize, Serialize};

/// Red, green, blue and opacity, each in 0..=1. Saved as an `[r, g, b, a]` array.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(from = "[f32; 4]", into = "[f32; 4]")]
pub struct Color {
    pub r: f32,
    pub g: f32,
    pub b: f32,
    pub a: f32,
}

impl Color {
    pub const BLACK: Color = Color::new(0.0, 0.0, 0.0, 1.0);
    pub const WHITE: Color = Color::new(1.0, 1.0, 1.0, 1.0);

    pub const fn new(r: f32, g: f32, b: f32, a: f32) -> Self {
        Self { r, g, b, a }
    }

    /// An opaque color from 8-bit components, as in `#rrggbb`.
    pub const fn rgb8(r: u8, g: u8, b: u8) -> Self {
        Self::new(r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0, 1.0)
    }

    pub const fn with_alpha(self, a: f32) -> Self {
        Self { a, ..self }
    }

    pub const fn opaque(self) -> Self {
        self.with_alpha(1.0)
    }

    /// False when a component is outside 0..=1, as in a hand-edited config.
    pub fn is_valid(self) -> bool {
        <[f32; 4]>::from(self)
            .iter()
            .all(|v| (0.0..=1.0).contains(v))
    }

    /// Perceived brightness: 0 for black, 1 for white.
    pub fn luminance(self) -> f32 {
        0.2126 * self.r + 0.7152 * self.g + 0.0722 * self.b
    }

    /// Makes the color the source of what `cr` draws next.
    pub fn set_source(self, cr: &cairo::Context) {
        cr.set_source_rgba(self.r.into(), self.g.into(), self.b.into(), self.a.into());
    }

    /// `#rrggbb`, without the opacity.
    pub fn hex(self) -> String {
        let [r, g, b] = self.rgb8_components();
        format!("#{r:02x}{g:02x}{b:02x}")
    }

    /// The color as a CSS `rgba(r,g,b,a)` value.
    pub fn css(self) -> String {
        let [r, g, b] = self.rgb8_components();
        format!("rgba({r},{g},{b},{})", self.a)
    }

    fn rgb8_components(self) -> [u8; 3] {
        [self.r, self.g, self.b].map(|v| (v * 255.0).round() as u8)
    }
}

impl From<[f32; 4]> for Color {
    fn from([r, g, b, a]: [f32; 4]) -> Self {
        Self::new(r, g, b, a)
    }
}

impl From<Color> for [f32; 4] {
    fn from(c: Color) -> Self {
        [c.r, c.g, c.b, c.a]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_color_is_saved_as_an_array() {
        let color = Color::new(1.0, 0.2, 0.2, 1.0);
        let json = serde_json::to_string(&color).unwrap();
        assert_eq!(json, "[1.0,0.2,0.2,1.0]");
        assert_eq!(serde_json::from_str::<Color>(&json).unwrap(), color);
    }

    #[test]
    fn test_hex_and_css_keep_8_bit_components() {
        assert_eq!(Color::rgb8(0xe8, 0x59, 0x0c).hex(), "#e8590c");
        assert_eq!(Color::rgb8(0xe8, 0x59, 0x0c).css(), "rgba(232,89,12,1)");
        for v in 0..=255 {
            assert_eq!(Color::rgb8(v, v, v).rgb8_components(), [v, v, v]);
        }
    }

    #[test]
    fn test_css_carries_the_opacity() {
        assert_eq!(Color::WHITE.with_alpha(0.5).css(), "rgba(255,255,255,0.5)");
    }

    #[test]
    fn test_is_valid_rejects_components_outside_the_range() {
        assert!(Color::new(0.0, 0.5, 1.0, 1.0).is_valid());
        assert!(!Color::new(2.0, 0.0, 0.0, 1.0).is_valid());
        assert!(!Color::new(0.0, -0.1, 0.0, 1.0).is_valid());
        assert!(!Color::new(0.0, 0.0, f32::NAN, 1.0).is_valid());
    }

    #[test]
    fn test_opaque_drops_only_the_transparency() {
        assert_eq!(
            Color::new(0.1, 0.2, 0.3, 0.4).opaque(),
            Color::new(0.1, 0.2, 0.3, 1.0)
        );
    }
}
