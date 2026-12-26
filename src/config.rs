//! Settings kept between runs: brush color and width, window border color.
use gtk4::glib;
use serde::{Deserialize, Serialize};
use std::io::Write;
use std::path::PathBuf;

use crate::color::Color;
use crate::files::write_atomic;
use crate::APP_NAME;

/// Settings kept between runs. A field missing from the file, as after adding a new
/// setting, gets its default and leaves the others alone.
#[derive(Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub color: Color,        // brush
    pub width: f64,          // brush width
    pub border_color: Color, // window border
}

impl Default for Config {
    fn default() -> Self {
        Self {
            color: Color::new(1.0, 0.2, 0.2, 1.0),
            width: 2.0,
            border_color: Color::rgb8(0xe8, 0x59, 0x0c),
        }
    }
}

fn config_path() -> PathBuf {
    glib::user_config_dir().join(APP_NAME).join("config.json")
}

impl Config {
    /// The saved settings; the defaults when the file is missing or unreadable.
    pub fn load() -> Self {
        std::fs::read_to_string(config_path())
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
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
    fn test_config_file_format() {
        let json = r#"{"color":[0.1,0.2,0.3,1.0],"width":4.0,"border_color":[0.9,0.35,0.05,1.0]}"#;
        let cfg: Config = serde_json::from_str(json).unwrap();
        assert_eq!(cfg.color, Color::new(0.1, 0.2, 0.3, 1.0));
        assert_eq!(cfg.width, 4.0);
        assert_eq!(cfg.border_color, Color::new(0.9, 0.35, 0.05, 1.0));
        assert_eq!(serde_json::to_string(&cfg).unwrap(), json);
    }

    #[test]
    fn test_missing_field_keeps_the_others() {
        let cfg: Config = serde_json::from_str(r#"{"width":8.0}"#).unwrap();
        assert_eq!(cfg.width, 8.0);
        assert_eq!(cfg.color, Config::default().color);
        assert_eq!(cfg.border_color, Config::default().border_color);
    }
}
