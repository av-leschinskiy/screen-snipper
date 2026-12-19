//! Where screenshots live and what they are called.
use std::path::{Path, PathBuf};

use crate::files::free_path;
use crate::APP_NAME;

/// Screenshots directory: XDG_PICTURES_DIR/Screenshots/APP_NAME/
pub fn screenshots_dir() -> PathBuf {
    let pictures = dirs::picture_dir().unwrap_or_else(|| {
        dirs::home_dir()
            .unwrap_or_else(|| PathBuf::from("/tmp"))
            .join("Pictures")
    });
    pictures.join("Screenshots").join(APP_NAME)
}

/// Screenshot name format without extension (chrono): APP_NAME-YYYY-MM-DD_HH-MM-SS
fn screenshot_stem_format() -> String {
    format!("{APP_NAME}-%Y-%m-%d_%H-%M-%S")
}

fn screenshot_filename() -> String {
    let format = screenshot_stem_format();
    format!("{}.png", chrono::Local::now().format(&format))
}

/// Window title for a file: "Screenshot 10:46" for our own screenshots, otherwise the file name.
pub fn display_title(path: &Path) -> String {
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| "Screen Snipper".to_string());
    // After the time comes ".png" or the free-name suffix "-2.png" (free_path)
    let own = chrono::NaiveDateTime::parse_and_remainder(&name, &screenshot_stem_format())
        .ok()
        .filter(|(_, rest)| {
            *rest == ".png"
                || rest
                    .strip_prefix('-')
                    .and_then(|r| r.strip_suffix(".png"))
                    .is_some_and(|n| n.parse::<u32>().is_ok())
        });
    match own {
        Some((t, _)) => format!("Screenshot {}", t.format("%H:%M")),
        None => name,
    }
}

/// Path for a new screenshot not taken by an existing file. Creates the directory.
/// Checking without reserving is enough: files are written by one process on the
/// main thread, right after the name is chosen.
pub fn new_screenshot_path() -> std::io::Result<PathBuf> {
    let dir = screenshots_dir();
    std::fs::create_dir_all(&dir)?;
    Ok(free_path(&dir.join(screenshot_filename())))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_screenshots_dir_ends_with_screenshots() {
        let dir = screenshots_dir();
        assert_eq!(dir.file_name().unwrap(), APP_NAME);
    }

    #[test]
    fn test_display_title() {
        assert_eq!(
            display_title(std::path::Path::new(
                "/x/screen-snipper-2026-10-11_10-46-33.png"
            )),
            "Screenshot 10:46"
        );
        assert_eq!(
            display_title(std::path::Path::new(
                "/x/screen-snipper-2026-10-11_10-46-33-2.png"
            )),
            "Screenshot 10:46"
        );
        assert_eq!(
            display_title(std::path::Path::new("/x/photo.png")),
            "photo.png"
        );
    }

    #[test]
    fn test_screenshot_filename_format() {
        let name = screenshot_filename();
        assert!(name.starts_with("screen-snipper-"));
        assert!(name.ends_with(".png"));
        assert_eq!(name.len(), "screen-snipper-2026-04-02_14-35-22.png".len());
    }
}
