//! Settings kept between runs: brush color and width, window border color.
use serde::{Deserialize, Serialize};
use std::io::Write;
use std::path::PathBuf;

use crate::files::write_atomic;
use crate::APP_NAME;

/// Default window border color (#e8590c).
fn default_border_color() -> [f32; 4] {
    [
        0xe8 as f32 / 255.0,
        0x59 as f32 / 255.0,
        0x0c as f32 / 255.0,
        1.0,
    ]
}

/// Settings kept between runs.
#[derive(Serialize, Deserialize)]
pub struct Config {
    pub color: [f32; 4], // brush RGBA
    pub width: f64,      // brush width
    #[serde(default = "default_border_color")]
    pub border_color: [f32; 4], // window border RGBA
}

impl Config {
    /// A hand-edited or broken value falls back to its default, not to an
    /// invisible brush: width must be positive, color components within 0..=1.
    fn sanitized(self) -> Self {
        let default = Self::default();
        let color_ok = |c: &[f32; 4]| c.iter().all(|v| (0.0..=1.0).contains(v));
        Self {
            color: Some(self.color).filter(color_ok).unwrap_or(default.color),
            width: Some(self.width)
                .filter(|w| w.is_finite() && *w > 0.0)
                .unwrap_or(default.width),
            border_color: Some(self.border_color)
                .filter(color_ok)
                .unwrap_or(default.border_color),
        }
    }
}

impl Default for Config {
    fn default() -> Self {
        Self {
            color: [1.0, 0.2, 0.2, 1.0],
            width: 2.0,
            border_color: default_border_color(),
        }
    }
}

fn config_path() -> PathBuf {
    let config_dir = dirs::config_dir().unwrap_or_else(|| {
        dirs::home_dir()
            .unwrap_or_else(|| PathBuf::from("/tmp"))
            .join(".config")
    });
    config_dir.join(APP_NAME).join("config.json")
}

impl Config {
    /// The saved settings; the defaults when the file is missing or unreadable.
    pub fn load() -> Self {
        std::fs::read_to_string(config_path())
            .ok()
            .and_then(|s| serde_json::from_str::<Config>(&s).ok())
            .map(Config::sanitized)
            .unwrap_or_default()
    }

    pub fn save(&self) -> std::io::Result<()> {
        let path = config_path();
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let json = serde_json::to_string(self)?;
        write_atomic(&path, |file| file.write_all(json.as_bytes()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_config_roundtrip_with_border_color() {
        let cfg = Config {
            color: [0.1, 0.2, 0.3, 1.0],
            width: 4.0,
            border_color: [0.9, 0.35, 0.05, 1.0],
        };
        let json = serde_json::to_string(&cfg).unwrap();
        let back: Config = serde_json::from_str(&json).unwrap();
        assert_eq!(back.color, cfg.color);
        assert_eq!(back.width, cfg.width);
        assert_eq!(back.border_color, cfg.border_color);
    }

    #[test]
    fn test_config_sanitized_replaces_invalid_fields() {
        let json = r#"{"color":[2.0,0.0,0.0,1.0],"width":0.0,"border_color":[0.1,0.2,0.3,1.0]}"#;
        let cfg = serde_json::from_str::<Config>(json).unwrap().sanitized();
        assert_eq!(cfg.color, Config::default().color);
        assert_eq!(cfg.width, Config::default().width);
        assert_eq!(cfg.border_color, [0.1, 0.2, 0.3, 1.0]);
    }

    #[test]
    fn test_config_legacy_json_gets_default_border_color() {
        // Old format without border_color must get the default
        let json = r#"{"color":[1.0,0.2,0.2,1.0],"width":2.0}"#;
        let cfg: Config = serde_json::from_str(json).unwrap();
        assert_eq!(cfg.border_color, default_border_color());
    }
}
